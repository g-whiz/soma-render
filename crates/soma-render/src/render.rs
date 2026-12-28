//! Rendering a scene into an image.
//!
//! A [`RenderTarget`] says what to render, and a [`Render`] renders it on a
//! [`GpuContext`]. The result is a [`RenderedImage`], which
//! [`write_exr`](crate::output::write_exr) writes to a file. A [`View`] is a
//! colour image that shows the scene to a person, and a [`Channel`] is one kind
//! of value that the image holds for each pixel.

use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroU32;

use slango::{Buffer, Call, Module};

use crate::gpu::GpuContext;
use crate::gpu::kernel::KernelSource;
use crate::node::NodeLibrary;
use crate::output::{Colors, Layer, RenderedImage};
use crate::scene::{Camera, Scene};
use crate::{Error, ErrorKind, Result};

mod albedo;
mod camera;
#[cfg(test)]
mod channel_tests;
mod color;
#[cfg(test)]
mod color_tests;
mod dome;
#[cfg(test)]
mod glass_path_tests;
#[cfg(test)]
mod glass_tests;
mod grid;
mod identifier;
mod light;
#[cfg(test)]
mod lobe_tests;
mod material;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod offset_tests;
mod path;
#[cfg(test)]
mod path_tests;
mod problems;
mod progress;
#[cfg(test)]
mod random_port;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod ray_caster;
#[cfg(test)]
mod sampling_tests;
mod spectrum;
mod target;
#[cfg(test)]
mod testing;
mod upload;
mod view;
#[cfg(test)]
mod view_tests;
#[cfg(test)]
mod world;

pub use color::{ColorMode, WavelengthCount};
pub(crate) use identifier::IDENTIFIER_COLORS;
pub use light::check_lights;
pub use material::check_materials;
pub(crate) use path::path;
pub use progress::{CancelToken, PassStatus, Warning};
pub(crate) use target::Values;
pub use target::{Channel, FilmSettings, MaterialOverride, Region, RenderTarget, SamplingSettings};
pub use view::{
    DebugSettings, Kernel, PathTracingSettings, SolidColoring, View, WireframeBackground,
};

use albedo::SpecularAlbedo;
use camera::CameraFrame;
use grid::round;
use light::LightTable;
use material::MaterialTable;
use path::PathTracer;
use progress::{Progress, Stop};
use target::{Diagnostic, SplitChannels};
use upload::{Demand, Geometry, Memory, SceneBuffers};
use view::{ShaderView, studio_lights};

const PASS: &str = "render a pass";
const READ: &str = "read the image";
const READ_PASS: &str = "read the pass";

const ACCUMULATION_BUFFERS: u64 = 3;
const SEQUENCE_BUFFERS: u64 = 2;
const SEQUENCES: u32 = 4;
const DEFAULT_OCCLUSION_FRACTION: f64 = 0.1;

pub(crate) const DEBUG: KernelSource = KernelSource {
    file: "debug.slang",
    body: r#"
ParameterBlock<DebugInputs> inputs;
ParameterBlock<DebugOutputs> outputs;

[shader("compute")]
[numthreads(8, 8, 1)]
void showChannel(uint3 thread : SV_DispatchThreadID)
{
    debugStage(inputs.scene, inputs.frame, outputs.debug, thread.xy);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void showView(uint3 thread : SV_DispatchThreadID)
{
    viewStage(inputs.scene, inputs.frame, inputs.view, outputs.film, thread.xy);
}
"#,
    color: None,
};

#[cfg(test)]
pub(crate) const fn texture_check(color: ColorMode) -> KernelSource {
    KernelSource {
        file: "texture_check.slang",
        body: r#"
ParameterBlock<TextureCheckInputs> inputs;
ParameterBlock<TextureCheckOutputs> outputs;

[shader("compute")]
[numthreads(1, 1, 1)]
void checkTexture(uint3 thread : SV_DispatchThreadID)
{
    textureCheckStage(inputs, outputs, thread.x);
}
"#,
        color: Some(color),
    }
}

pub(crate) fn shader_constants() -> String {
    [
        spectrum::shader_constants(),
        albedo::shader_constants(),
        light::shader_constants(),
        dome::shader_constants(),
        path::shader_constants(),
    ]
    .concat()
}

/// One image that a GPU renders, from a copy of the scene in its memory.
///
/// Call [`Render::render_pass`] as long as it returns [`PassStatus::Added`], and
/// then [`Render::read_image`]. It returns [`PassStatus::Finished`] after the last
/// pass, and [`PassStatus::Cancelled`] once its token is cancelled. A render does not follow later edits of the
/// scene, so create a new one after an edit.
///
/// A render is neither [`Send`] nor [`Sync`], because it uses the
/// [`GpuContext`], which stays on one thread. Its [`RenderedImage`] can move to
/// another thread.
///
/// This program does not compile, because a render is not `Send`:
///
/// ```compile_fail,E0277
/// fn assert_send<T: Send>() {}
/// assert_send::<soma_render::render::Render<'static>>();
/// ```
///
/// This program does not compile either, because a render is not `Sync`:
///
/// ```compile_fail,E0277
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<soma_render::render::Render<'static>>();
/// ```
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// use soma_render::gpu::{GpuContext, GpuOptions};
/// use soma_render::node::NodeLibrary;
/// use soma_render::output::write_exr;
/// use soma_render::render::{CancelToken, Channel, PassStatus, Render, RenderTarget};
/// # use soma_render::scene::{Scene, SceneMetadata, UpAxis};
/// # let scene = Scene::new(SceneMetadata {
/// #     up_axis: UpAxis::Y,
/// #     metres_per_unit: 1.0,
/// #     time_codes_per_second: 24.0,
/// #     time_range: None,
/// # })?;
///
/// let context = GpuContext::new(&GpuOptions::default())?;
/// if let Some((camera, _)) = scene.cameras().next() {
///     let mut target = RenderTarget::new(camera);
///     target.aovs = vec![Channel::Depth, Channel::NormalGeometric];
///     target.sampling.samples = std::num::NonZeroU32::MIN;
///
///     let mut render = Render::new(&context, &scene, &target, &NodeLibrary::new())?;
///     let cancel = CancelToken::new();
///     while let PassStatus::Added { .. } = render.render_pass(&cancel)? {}
///     write_exr("/tmp/image.exr", &render.read_image()?)?;
/// }
/// # Ok::<(), soma_render::Error>(())
/// ```
pub struct Render<'gpu> {
    context: &'gpu GpuContext,
    film: FilmSettings,
    camera: CameraFrame,
    camera_position: [f64; 3],
    scene: SceneBuffers,
    layers: Option<DebugLayers>,
    diagnostics: Vec<(Channel, Diagnostic)>,
    accumulation: Option<Accumulation>,
    invalid_samples: Buffer<u32>,
    counted_invalid_samples: u32,
    warnings: Vec<Warning>,
    progress: Progress,
    thread_bound: PhantomData<*const ()>,
}

struct DebugLayers {
    module: Module,
    layers: Vec<DebugLayer>,
}

struct DebugLayer {
    channel: Channel,
    shader_value: u32,
    pixels: Buffer<[u32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SampleId {
    index: u32,
    seed: u32,
    sequence: u32,
}

impl SampleId {
    fn new(sample: u32, seed: u32, sequences: u32) -> Self {
        Self {
            index: sample / sequences,
            seed,
            sequence: sample % sequences,
        }
    }

    fn set(self, call: &mut Call<'_>, path: &str) {
        call.set(format!("{path}.index"), self.index)
            .set(format!("{path}.seed"), self.seed)
            .set(format!("{path}.sequence"), self.sequence);
    }
}

struct Accumulation {
    source: Source,
    sampling: SamplingSettings,
    pass: Buffer<[f32; 4]>,
    sums: Buffer<[f32; 4]>,
    compensations: Buffer<[f32; 4]>,
    has_sequences: bool,
    sequence_sums: Buffer<[f32; 4]>,
    sequence_compensations: Buffer<[f32; 4]>,
}

enum Source {
    View {
        module: Module,
        view: ViewSource,
    },
    Paths {
        module: Module,
        tracer: Box<PathTracer>,
    },
}

#[derive(Clone, Copy)]
struct ViewSource {
    view: ShaderView,
    occlusion_distance: f32,
    lights: [[f32; 3]; 3],
}

struct Pass<'a> {
    film: FilmSettings,
    camera: &'a CameraFrame,
    scene: &'a SceneBuffers,
    invalid_samples: &'a Buffer<u32>,
    sample: u32,
    is_cancelled: &'a dyn Fn() -> bool,
}

impl<'gpu> Render<'gpu> {
    /// Copies a scene to the GPU and reserves the memory for the image.
    ///
    /// Hidden instances are left out. The [`lens`](crate::scene::Camera::lens)
    /// of the camera is ignored, so everything in the image is sharp, whatever
    /// its distance. The width of the film and the size of the image give the
    /// height of the film, so that pixels are square.
    ///
    /// The call also compiles the shaders, which can take seconds the first
    /// time on a context. When `nodes` replaces a node, it checks the file first,
    /// as [`NodeLibrary::check`] does, but only for the colours that the image
    /// uses. The views use [`ColorMode::Rgb`], and [`PathTracingSettings::color`]
    /// selects the colours of the path tracer. A later change of the file has no
    /// effect on this render.
    ///
    /// # Examples
    ///
    /// See the example of [`Render`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::InvalidRenderTarget`] when the scene does not have the
    ///   camera, [`FilmSettings::check`] rejects the film,
    ///   [`SamplingSettings::check`] rejects the number of samples,
    ///   [`View::check`] rejects the view, [`PathTracingSettings::check`] rejects
    ///   the settings, the field of view of the camera is too wide, or the
    ///   debug kernel is asked for a channel that only the path tracer has, such
    ///   as [`Channel::Variance`].
    /// - [`ErrorKind::UnsupportedMaterial`] when a visible instance has a material
    ///   that the renderer does not support. This applies to the path tracer, and
    ///   to an image that shows a parameter of a material, such as
    ///   [`Channel::BaseColor`] or [`SolidColoring::Texture`]. The text of the
    ///   error lists the first 100 parts that are not supported and the number of
    ///   the others.
    /// - Every kind that [`check_lights`] returns, when the path tracer renders the
    ///   image. A light that is far from the camera can also fail only here.
    /// - [`ErrorKind::InvalidNode`] when [`NodeLibrary::check`] rejects a file
    ///   in `nodes`, or when the file or one that it imports changes during this
    ///   call.
    /// - [`ErrorKind::Shader`] when a shader does not compile without a node
    ///   file, which is a defect of this crate, or when `nodes` replaces a node
    ///   and the shader compiler does not start or does not list the files that
    ///   it read.
    /// - [`ErrorKind::GpuUnsupported`] when the GPU lacks a feature that the
    ///   shaders need.
    /// - [`ErrorKind::SceneTooLarge`] when the scene has 2^24 or more visible
    ///   instances, or more data of one kind, such as points, than a buffer of
    ///   the GPU can hold.
    /// - [`ErrorKind::InvalidValue`] when the placement of an instance relative
    ///   to the camera overflows an [`f32`] or has no inverse in single
    ///   precision, or when a material that the path tracer uses has a value
    ///   outside its range, such as a reflectance above 1.
    /// - [`ErrorKind::OutOfGpuMemory`] when the GPU does not provide the
    ///   memory. The text of the error says how much the scene, the images of its
    ///   dome lights, and the rendered image need.
    /// - [`ErrorKind::GpuFailure`] when the GPU fails in another way.
    pub fn new(
        context: &'gpu GpuContext,
        scene: &Scene,
        target: &RenderTarget,
        nodes: &NodeLibrary,
    ) -> Result<Self> {
        let camera = target.camera_in(scene)?;
        let pixel_count = target.film.pixel_count()?;
        target.sampling.check()?;
        target.kernel.check()?;
        target.check_channels()?;
        let frame = CameraFrame::new(camera, target.film.resolution)?;
        let camera_position = camera.transform.matrix().translation;
        let geometry = Geometry::new(scene, camera_position, target.material_override)?;
        let materials = target
            .material_use()
            .map(|purpose| MaterialTable::new(scene, geometry.instance_materials(), purpose))
            .transpose()?
            .unwrap_or_default();
        let SplitChannels { shown, diagnostics } = target.split_channels();
        let source = Plan::new(target, scene, camera, &geometry, &materials)?;
        let warnings = source
            .as_ref()
            .map_or_else(Vec::new, |plan| plan.warnings(&materials));
        let load = |kernel: &KernelSource| context.load_kernel(kernel, nodes.texture());
        let shows_view = matches!(source, Some(Plan::View(_)));
        let debug_module = (shows_view || !shown.is_empty())
            .then(|| load(&DEBUG))
            .transpose()?;
        let source_module = match &source {
            Some(Plan::Paths { settings, .. }) => Some(load(&path(settings.color))?),
            Some(Plan::View(_)) | None => debug_module.clone(),
        };
        let has_sequences = diagnostics
            .iter()
            .any(|&(_, diagnostic)| diagnostic == Diagnostic::Variance);
        let sequence_pixels = if has_sequences { pixel_count } else { 1 };

        let layer_bytes = u64::from(pixel_count) * target::PIXEL_BYTES;
        let layer_total: u64 = shown.iter().map(|_| layer_bytes).sum();
        let memory = Memory {
            device: context.device(),
            film: target.film,
            demand: Demand {
                geometry: geometry.byte_count(&materials)
                    + source.as_ref().map_or(0, Plan::geometry_bytes),
                domes: source.as_ref().map_or(0, Plan::dome_bytes),
                film: layer_total
                    + source
                        .as_ref()
                        .map_or(0, |plan| plan.film_bytes(pixel_count, has_sequences)),
            },
        };
        let layers: Vec<_> = shown
            .into_iter()
            .map(|(channel, shader_value)| {
                Ok(DebugLayer {
                    channel,
                    shader_value,
                    pixels: memory.film(pixel_count)?,
                })
            })
            .collect::<Result<_>>()?;
        let accumulation = source
            .zip(source_module)
            .map(|(plan, module)| {
                Ok(Accumulation {
                    source: plan.allocate(module, pixel_count, &memory)?,
                    sampling: target.sampling,
                    pass: memory.film(pixel_count)?,
                    sums: memory.film(pixel_count)?,
                    compensations: memory.film(pixel_count)?,
                    has_sequences,
                    sequence_sums: memory.film(sequence_pixels)?,
                    sequence_compensations: memory.film(sequence_pixels)?,
                })
            })
            .transpose()?;
        Ok(Self {
            context,
            film: target.film,
            camera: frame,
            camera_position,
            scene: geometry.upload(&materials, &memory)?,
            layers: debug_module.map(|module| DebugLayers { module, layers }),
            diagnostics,
            accumulation,
            invalid_samples: memory.film(1)?,
            counted_invalid_samples: 0,
            warnings,
            progress: Progress::Complete { passes: 0 },
            thread_bound: PhantomData,
        })
    }

    /// Renders the next pass and waits until the GPU has finished it.
    ///
    /// Each pass adds one sample to each pixel of the image, and there are as many
    /// passes as [`Render::pass_count`] says.
    ///
    /// The call looks at `cancel` before each step of the pass. When the token is
    /// cancelled by then, the call returns [`PassStatus::Cancelled`] and leaves
    /// the image as it was. A later call with another token renders the pass
    /// again with the same random numbers, so the final image does not change.
    /// The GPU still finishes the step that it has started.
    ///
    /// After a failure, every later call on this render fails with the same kind,
    /// so create a new [`GpuContext`] to try again.
    ///
    /// # Examples
    ///
    /// See the example of [`Render`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of the kind [`ErrorKind::GpuFailure`] when the GPU or
    /// its driver fails.
    pub fn render_pass(&mut self, cancel: &CancelToken) -> Result<PassStatus> {
        self.render_pass_unless(&|| cancel.is_cancelled())
    }

    fn render_pass_unless(&mut self, is_cancelled: &dyn Fn() -> bool) -> Result<PassStatus> {
        let mut progress = self.progress;
        let status = progress.advance(self.pass_count(), |sample| {
            self.run_pass(sample, is_cancelled)
        });
        self.progress = progress;
        status
    }

    /// Returns how many passes the finished image has.
    ///
    /// This is [`SamplingSettings::samples`], or 1 when the image has only
    /// channels.
    #[must_use]
    pub fn pass_count(&self) -> NonZeroU32 {
        self.accumulation
            .as_ref()
            .map_or(NonZeroU32::MIN, |accumulation| {
                accumulation.sampling.samples
            })
    }

    fn pass<'a>(&'a self, sample: u32, is_cancelled: &'a dyn Fn() -> bool) -> Pass<'a> {
        Pass {
            film: self.film,
            camera: &self.camera,
            scene: &self.scene,
            invalid_samples: &self.invalid_samples,
            sample,
            is_cancelled,
        }
    }

    fn run_pass(
        &mut self,
        sample: u32,
        is_cancelled: &dyn Fn() -> bool,
    ) -> std::result::Result<(), Stop> {
        let pass = self.pass(sample, is_cancelled);
        if let Some(DebugLayers { module, layers }) = &self.layers
            && sample == 0
        {
            pass.show_channels(module, layers)?;
        }
        if let Some(accumulation) = &self.accumulation {
            match &accumulation.source {
                Source::View { module, view } => pass.show_view(module, view, accumulation)?,
                Source::Paths { module, tracer } => tracer.run(module, &pass, accumulation)?,
            }
        }
        let invalid = self.invalid_samples.read();
        let invalid = invalid.map_err(|error| gpu_failure(PASS, &error))?;
        self.count_invalid_samples(invalid[0]);
        Ok(())
    }

    fn count_invalid_samples(&mut self, counted: u32) {
        let added = u64::from(counted.wrapping_sub(self.counted_invalid_samples));
        self.counted_invalid_samples = counted;
        if added == 0 {
            return;
        }
        for warning in &mut self.warnings {
            if let Warning::InvalidSamples { count } = warning {
                *count += added;
                return;
            }
        }
        self.warnings.push(Warning::InvalidSamples { count: added });
    }

    /// Returns the problems that did not stop the render, at most one of each
    /// kind.
    ///
    /// The numbers in them cover the complete passes so far. [`Warning::NoLight`]
    /// and [`Warning::IgnoredDispersion`] are known before the first pass. A new warning comes after the earlier ones.
    ///
    /// # Examples
    ///
    /// This example prints every warning of a render:
    ///
    /// ```
    /// # fn example(render: &soma_render::render::Render<'_>) {
    /// for warning in render.warnings() {
    ///     eprintln!("warning: {warning}");
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Copies the colours of the last complete pass from the GPU, without those
    /// of the passes before it.
    ///
    /// The pixels are in rows from the top left corner of the rendered
    /// [`Region`]. The first three numbers of a pixel are the red, green, and
    /// blue value of its one sample. The fourth is 1, or 0 when the sample was
    /// infinite, not a number, or above 10^30, and then the colour is black.
    ///
    /// The mean of these colours over all passes is the image, apart from
    /// rounding, so a program can combine the samples in a way of its own.
    ///
    /// # Examples
    ///
    /// This example needs a GPU driver, so it is compiled but not run:
    ///
    /// ```no_run
    /// use soma_render::render::{CancelToken, PassStatus, Render};
    ///
    /// /// Returns the largest red value of any sample.
    /// fn brightest_red(render: &mut Render<'_>, cancel: &CancelToken) -> soma_render::Result<f32> {
    ///     let mut brightest = 0.0_f32;
    ///     while let PassStatus::Added { .. } = render.render_pass(cancel)? {
    ///         for [red, _, _, _] in render.read_pass()? {
    ///             brightest = brightest.max(red);
    ///         }
    ///     }
    ///     Ok(brightest)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::InvalidRenderTarget`] when the render shows only channels,
    ///   which have no samples.
    /// - Every kind that [`Render::read_image`] returns, in the same cases.
    pub fn read_pass(&self) -> Result<Vec<[f32; 4]>> {
        let Some(accumulation) = &self.accumulation else {
            let problem = "the render shows only channels, which have no samples";
            let kind = ErrorKind::InvalidRenderTarget;
            return Err(Error::new(kind, READ_PASS, problem));
        };
        self.progress.complete_passes(READ_PASS)?;
        let pixels = accumulation.pass.read();
        pixels.map_err(|error| gpu_failure(READ_PASS, &error))
    }

    /// Copies the image of the complete passes from the GPU.
    ///
    /// The colours of the image are the mean of the samples so far, so an image
    /// before the last pass has more noise than the finished one.
    ///
    /// # Examples
    ///
    /// See the example of [`Render`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::NoCompletePass`] before the first call of
    ///   [`Render::render_pass`] that succeeds.
    /// - [`ErrorKind::GpuFailure`] when the GPU or its driver fails.
    /// - The kind of the error of [`Render::render_pass`] after that method
    ///   failed.
    pub fn read_image(&self) -> Result<RenderedImage> {
        let samples = self.progress.complete_passes(READ)?;
        let mut layers = self
            .layers
            .iter()
            .flat_map(|debug| &debug.layers)
            .map(|layer| {
                let channel = layer.channel;
                let mut pixels = layer
                    .pixels
                    .read()
                    .map_err(|error| gpu_failure(READ, &error))?;
                if channel == Channel::Position {
                    move_to_world(&mut pixels, self.camera_position);
                }
                Ok(Layer { channel, pixels })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut colors = None;
        if let Some(accumulation) = &self.accumulation {
            let (accumulated, diagnostics) = accumulation.read(samples, &self.diagnostics)?;
            colors = Some(accumulated);
            layers.extend(diagnostics);
        }
        Ok(RenderedImage {
            resolution: self.film.resolution,
            region: self.film.rendered_region(),
            colors,
            layers,
        })
    }
}

enum Plan {
    View(ViewSource),
    Paths {
        settings: PathTracingSettings,
        lights: LightTable,
        has_glass: bool,
    },
}

impl Plan {
    fn new(
        target: &RenderTarget,
        scene: &Scene,
        camera: &Camera,
        geometry: &Geometry<'_>,
        materials: &MaterialTable,
    ) -> Result<Option<Self>> {
        match target.kernel {
            Kernel::Debug(DebugSettings { view }) => Ok(view.shader_view().map(|shader_view| {
                Self::View(ViewSource {
                    view: shader_view,
                    occlusion_distance: occlusion_distance(view, geometry),
                    lights: studio_lights(camera),
                })
            })),
            Kernel::PathTracing(settings) => {
                let lights =
                    LightTable::new(scene, camera.transform.matrix().translation, settings.color)?;
                Ok(Some(Self::Paths {
                    settings,
                    lights,
                    has_glass: materials.has_glass,
                }))
            }
        }
    }

    fn warnings(&self, materials: &MaterialTable) -> Vec<Warning> {
        let Self::Paths {
            settings, lights, ..
        } = self
        else {
            return Vec::new();
        };
        let mut warnings = if lights.is_empty() && !materials.emits_light {
            vec![Warning::NoLight]
        } else {
            lights.warnings()
        };
        if settings.color == ColorMode::Rgb && materials.dispersive_count > 0 {
            warnings.push(Warning::IgnoredDispersion {
                count: materials.dispersive_count,
            });
        }
        warnings
    }

    fn geometry_bytes(&self) -> u64 {
        match self {
            Self::View(_) => 0,
            Self::Paths {
                lights, has_glass, ..
            } => lights.byte_count() + SpecularAlbedo::byte_count(*has_glass),
        }
    }

    fn dome_bytes(&self) -> u64 {
        match self {
            Self::View(_) => 0,
            Self::Paths { lights, .. } => lights.dome_byte_count(),
        }
    }

    fn film_bytes(&self, pixel_count: u32, has_sequences: bool) -> u64 {
        let buffers = ACCUMULATION_BUFFERS + SEQUENCE_BUFFERS * u64::from(has_sequences);
        let sums = buffers * u64::from(pixel_count) * target::PIXEL_BYTES;
        match self {
            Self::View(_) => sums,
            Self::Paths {
                settings,
                has_glass,
                ..
            } => sums + PathTracer::byte_count(settings.color, pixel_count, *has_glass),
        }
    }

    fn allocate(self, module: Module, pixel_count: u32, memory: &Memory<'_>) -> Result<Source> {
        Ok(match self {
            Self::View(view) => Source::View { module, view },
            Self::Paths {
                settings,
                lights,
                has_glass,
            } => Source::Paths {
                module,
                tracer: Box::new(PathTracer::new(
                    settings,
                    &lights,
                    pixel_count,
                    has_glass,
                    memory,
                )?),
            },
        })
    }
}

impl<'a> Pass<'a> {
    fn size(&self) -> [u32; 2] {
        self.film.rendered_region().size.map(NonZeroU32::get)
    }

    fn show_channels(
        &self,
        module: &Module,
        layers: &[DebugLayer],
    ) -> std::result::Result<(), Stop> {
        let failed = |error: slango::Error| gpu_failure(PASS, &error);
        let [width, height] = self.size();
        let kernel = module.kernel("showChannel").map_err(failed)?;
        for layer in layers {
            self.check_cancelled()?;
            let mut call = kernel.call();
            self.bind_scene(&mut call);
            call.set("outputs.debug.channel", layer.shader_value)
                .bind("outputs.debug.pixels", &layer.pixels)
                .dispatch([width, height, 1])
                .map_err(failed)?;
        }
        Ok(())
    }

    fn show_view(
        &self,
        module: &Module,
        source: &ViewSource,
        accumulation: &'a Accumulation,
    ) -> std::result::Result<(), Stop> {
        self.check_cancelled()?;
        let failed = |error: slango::Error| gpu_failure(PASS, &error);
        let [width, height] = self.size();
        let mut call = module.kernel("showView").map_err(failed)?.call();
        self.bind_scene(&mut call);
        self.bind_film(&mut call, accumulation);
        let sample = accumulation.sample_id(self.sample);
        sample.set(&mut call, "inputs.view.sample");
        call.set("inputs.view.view", source.view.view)
            .set("inputs.view.coloring", source.view.coloring)
            .set("inputs.view.occlusionDistance", source.occlusion_distance)
            .set("inputs.view.lights", source.lights)
            .set(
                "inputs.view.identifierSteps",
                IDENTIFIER_COLORS.shader_steps(),
            )
            .set(
                "inputs.view.identifierRanges",
                IDENTIFIER_COLORS.shader_ranges(),
            )
            .dispatch([width, height, 1])
            .map_err(failed)?;
        Ok(())
    }

    fn bind_scene(&self, call: &mut Call<'a>) {
        self.scene.bind(call);
        self.set_frame(call);
    }

    fn check_cancelled(&self) -> std::result::Result<(), Stop> {
        if (self.is_cancelled)() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn bind_film(&self, call: &mut Call<'a>, accumulation: &'a Accumulation) {
        accumulation.bind(call);
        call.bind("outputs.film.invalidSamples", self.invalid_samples)
            .set(
                "outputs.film.sequence",
                accumulation.sample_id(self.sample).sequence,
            );
    }

    fn set_frame(&self, call: &mut Call<'_>) {
        let region = self.film.rendered_region();
        call.set("inputs.frame.camera.corner", self.camera.corner)
            .set("inputs.frame.camera.right", self.camera.right)
            .set("inputs.frame.camera.down", self.camera.down)
            .set(
                "inputs.frame.camera.clippingRange",
                self.camera.clipping_range,
            )
            .set("inputs.frame.regionOffset", region.offset)
            .set("inputs.frame.regionSize", region.size.map(NonZeroU32::get))
            .set("inputs.frame.imageWidth", self.film.resolution[0].get());
    }
}

impl Accumulation {
    fn bind<'a>(&'a self, call: &mut Call<'a>) {
        call.bind("outputs.film.pass", &self.pass)
            .bind("outputs.film.sums", &self.sums)
            .bind("outputs.film.compensations", &self.compensations)
            .bind("outputs.film.sequenceSums", &self.sequence_sums)
            .bind(
                "outputs.film.sequenceCompensations",
                &self.sequence_compensations,
            )
            .set("outputs.film.hasSequences", u32::from(self.has_sequences));
    }

    fn sample_id(&self, sample: u32) -> SampleId {
        let sequences = if self.has_sequences { SEQUENCES } else { 1 };
        SampleId::new(sample, self.sampling.seed, sequences)
    }

    fn read(
        &self,
        samples: u32,
        diagnostics: &[(Channel, Diagnostic)],
    ) -> Result<(Colors, Vec<Layer>)> {
        let sums = read(&self.sums)?;
        let compensations = read(&self.compensations)?;
        let mut layers = Vec::with_capacity(diagnostics.len());
        for &(channel, diagnostic) in diagnostics {
            let values: Vec<_> = match diagnostic {
                Diagnostic::Variance => {
                    let sums = read(&self.sequence_sums)?;
                    let compensations = read(&self.sequence_compensations)?;
                    let sequences = sums.iter().zip(&compensations);
                    sequences
                        .map(|(sums, compensations)| variance(samples, sums, compensations))
                        .collect()
                }
                Diagnostic::Invalid => compensations.iter().map(count).collect(),
                Diagnostic::Count => sums.iter().map(count).collect(),
            };
            let pixels = values.into_iter().map(|value| [value, 0, 0, 0]).collect();
            layers.push(Layer { channel, pixels });
        }
        let mean = |(sum, compensation): ([f32; 4], [f32; 4])| {
            let component = |index: usize| {
                let total = f64::from(sum[index]) - f64::from(compensation[index]);
                round(total / f64::from(samples)).to_bits()
            };
            [component(0), component(1), component(2), 0]
        };
        let colors = Colors {
            pixels: sums.into_iter().zip(compensations).map(mean).collect(),
            samples,
            seed: self.sampling.seed,
            path_tracing: match &self.source {
                Source::View { .. } => None,
                Source::Paths { tracer, .. } => Some(tracer.settings()),
            },
        };
        Ok((colors, layers))
    }
}

fn read(buffer: &Buffer<[f32; 4]>) -> Result<Vec<[f32; 4]>> {
    buffer.read().map_err(|error| gpu_failure(READ, &error))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the shader counts from 0 up to 2^24 in steps of 1"
)]
fn count(&[_, _, _, count]: &[f32; 4]) -> u32 {
    count as u32
}

fn variance(samples: u32, sums: &[f32; 4], compensations: &[f32; 4]) -> u32 {
    if samples < 2 {
        return f32::INFINITY.to_bits();
    }
    let used = SEQUENCES.min(samples);
    let sequences =
        (0..used)
            .zip(sums.iter().zip(compensations))
            .map(|(sequence, (&sum, &compensation))| {
                let count = f64::from((samples - sequence).div_ceil(SEQUENCES));
                [count, f64::from(sum) - f64::from(compensation)]
            });
    let mean = sequences.clone().map(|[_, sum]| sum).sum::<f64>() / f64::from(samples);
    let squares = sequences.map(|[count, sum]| count * (sum / count - mean).powi(2));
    round(squares.sum::<f64>() / f64::from(samples) / f64::from(used - 1)).to_bits()
}

fn occlusion_distance(view: View, geometry: &Geometry<'_>) -> f32 {
    match view {
        View::Occlusion { distance } => {
            distance.unwrap_or_else(|| round(geometry.diagonal() * DEFAULT_OCCLUSION_FRACTION))
        }
        View::Channel(_) | View::Solid { .. } | View::Wireframe { .. } => 0.0,
    }
}

impl fmt::Debug for Render<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            context,
            film,
            camera: _,
            camera_position: _,
            scene: _,
            layers: _,
            diagnostics: _,
            accumulation: _,
            invalid_samples: _,
            counted_invalid_samples: _,
            warnings,
            progress,
            thread_bound: _,
        } = self;
        f.debug_struct("Render")
            .field("context", context)
            .field("film", film)
            .field("progress", progress)
            .field("warnings", warnings)
            .finish_non_exhaustive()
    }
}

fn move_to_world(pixels: &mut [[u32; 4]], camera_position: [f64; 3]) {
    for [x, y, z, has_surface] in pixels {
        if *has_surface == 0 {
            continue;
        }
        for (bits, origin) in [x, y, z].into_iter().zip(camera_position) {
            *bits = round(f64::from(f32::from_bits(*bits)) + origin).to_bits();
        }
    }
}

fn gpu_failure(operation: &'static str, error: &slango::Error) -> Error {
    Error::new(ErrorKind::GpuFailure, operation, "the GPU failed").caused_by(error)
}

#[cfg(test)]
mod tests {
    use super::target::THREAD_GROUP_SIDE;
    use super::{ColorMode, DEBUG, SEQUENCES, SampleId, path, variance};

    #[test]
    fn samples_take_the_points_of_the_sequences_in_turn() {
        let split = |sequences| {
            (0..=8)
                .map(|sample| {
                    let id = SampleId::new(sample, 7, sequences);
                    assert_eq!(id.seed, 7);
                    (id.index, id.sequence)
                })
                .collect::<Vec<_>>()
        };
        let alone: Vec<_> = (0..=8).map(|index| (index, 0)).collect();
        assert_eq!(split(1), alone);
        assert_eq!(
            split(SEQUENCES),
            [
                (0, 0),
                (0, 1),
                (0, 2),
                (0, 3),
                (1, 0),
                (1, 1),
                (1, 2),
                (1, 3),
                (2, 0)
            ]
        );
    }

    #[test]
    fn variance_is_that_of_the_mean_of_the_sequences() {
        let variance = |samples, sums: [f32; 4], compensations: [f32; 4]| {
            f32::from_bits(variance(samples, &sums, &compensations))
        };
        assert_eq!(variance(1, [3.0, 0.0, 0.0, 0.0], [0.0; 4]), f32::INFINITY);
        assert_eq!(variance(2, [3.0, 1.0, 0.0, 0.0], [0.0; 4]), 1.0);
        assert_eq!(variance(3, [3.0, 0.0, 0.0, 0.0], [0.0; 4]), 1.0);
        assert_eq!(variance(4, [0.0, 0.0, 6.0, 6.0], [0.0; 4]), 3.0);
        assert_eq!(variance(8, [0.0, 0.0, 12.0, 12.0], [0.0; 4]), 3.0);
        assert_eq!(
            variance(8, [0.0, 0.0, 14.0, 12.0], [0.0, 0.0, 2.0, 0.0]),
            3.0
        );
        assert_eq!(variance(6, [4.0, 4.0, 2.0, 2.0], [0.0; 4]), 0.0);
        assert_eq!(variance(6, [0.0, 0.0, 3.0, 3.0], [0.0; 4]), 2.0 / 3.0);
        assert_eq!(
            variance(4, [1.0e30, 0.0, 0.0, 0.0], [0.0; 4]),
            f32::INFINITY
        );
    }

    #[test]
    fn thread_groups_have_the_side_that_limits_the_image() {
        let attribute = format!("[numthreads({THREAD_GROUP_SIDE}, {THREAD_GROUP_SIDE}, 1)]");
        for (kernel, count, others) in [(DEBUG, 2, 0), (path(ColorMode::Rgb), 5, 1)] {
            let found = kernel.body.matches(&attribute).count();
            assert_eq!(found, count, "{attribute} in {}", kernel.file);
            assert_eq!(kernel.body.matches("[numthreads(").count(), count + others);
        }
    }

    mod gpu {
        use std::num::NonZeroU32;

        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions};
        use crate::math::Affine3;
        use crate::node::NodeLibrary;
        use crate::output::RenderedImage;
        use crate::render::progress::Progress;
        use crate::render::ray_caster::{
            Expected, HEIGHT, Surface, WIDTH, cast, film_ray, length, minus,
        };
        use crate::render::testing::{at, camera, layer, mesh, render, scene, triangle};
        use crate::render::{CancelToken, Channel, PassStatus, Render, RenderTarget, View};
        use crate::scene::{Camera, CameraId, Mesh, Transform};

        const DEPTH_TOLERANCE: f64 = 2.0e-5;
        const NORMAL_TOLERANCE: f64 = 2.0e-6;

        fn target(camera: CameraId) -> RenderTarget {
            let mut target = RenderTarget::new(camera);
            target.film.resolution = [WIDTH, HEIGHT].map(|side| NonZeroU32::new(side).unwrap());
            target.kernel = View::Channel(Channel::NormalGeometric).into();
            target.aovs = vec![Channel::NormalGeometric, Channel::Depth];
            target
        }

        fn pixels(image: &RenderedImage, channel: Channel) -> Vec<[f32; 3]> {
            let pixels = layer(image, channel);
            assert_eq!(pixels.len(), usize::try_from(WIDTH * HEIGHT).unwrap());
            let vector = |&[x, y, z, _]: &[u32; 4]| [x, y, z].map(f32::from_bits);
            pixels.iter().map(vector).collect()
        }

        fn compare(image: &RenderedImage, expected: impl Fn(u32, u32) -> Expected) -> [usize; 3] {
            let depths = pixels(image, Channel::Depth);
            let normals = pixels(image, Channel::NormalGeometric);
            let coordinates =
                (0..HEIGHT).flat_map(|row| (0..WIDTH).map(move |column| (column, row)));
            let [mut hits, mut misses, mut skipped] = [0; 3];
            let [mut depth_error, mut normal_error] = [0.0_f64; 2];
            for (((column, row), [depth, ..]), normal) in coordinates.zip(depths).zip(normals) {
                match expected(column, row) {
                    Expected::Uncertain => skipped += 1,
                    Expected::Nothing => {
                        misses += 1;
                        assert_eq!(depth.to_bits(), f32::INFINITY.to_bits(), "{column},{row}");
                        assert_eq!(normal.map(f32::to_bits), [0; 3], "{column},{row}");
                    }
                    Expected::Surface(surface) => {
                        hits += 1;
                        let off = (f64::from(depth) - surface.depth).abs() / surface.depth;
                        assert!(
                            off <= DEPTH_TOLERANCE,
                            "{column},{row}: depth {depth}, not {}",
                            surface.depth
                        );
                        depth_error = depth_error.max(off);
                        let off = length(minus(normal.map(f64::from), surface.normal));
                        assert!(
                            off <= NORMAL_TOLERANCE,
                            "{column},{row}: normal {normal:?}, not {:?}",
                            surface.normal
                        );
                        normal_error = normal_error.max(off);
                    }
                }
            }
            println!(
                "{hits} hits, {misses} misses, {skipped} skipped, largest errors: depth {depth_error:e}, normal {normal_error:e}"
            );
            [hits, misses, skipped]
        }

        fn square(size: f32) -> Mesh {
            mesh(
                &[
                    [-size, -size, 0.0],
                    [size, -size, 0.0],
                    [size, size, 0.0],
                    [-size, size, 0.0],
                ],
                &[[0, 1, 2], [0, 2, 3]],
            )
        }

        #[test]
        fn gpu_render_shows_the_depth_and_the_front_of_a_plane_from_both_sides() {
            const DISTANCE: f64 = 4.0;

            let camera = Camera {
                focal_length: 0.8,
                aperture_offset: [0.125, -0.25],
                ..camera()
            };
            let turned = Affine3 {
                x_axis: [-1.0, 0.0, 0.0],
                z_axis: [0.0, 0.0, -1.0],
                ..at([0.0, 0.0, -DISTANCE])
            };
            for (matrix, front) in [(at([0.0, 0.0, -DISTANCE]), 1.0), (turned, -1.0)] {
                let (scene, id) = scene(&[(square(100.0), matrix)], camera.clone());
                let counts = compare(&render(&scene, &target(id)), |column, row| {
                    let [x, y, z] = film_ray(&camera, column, row);
                    Expected::Surface(Surface {
                        depth: DISTANCE * (x * x + y * y + z * z).sqrt() / -z,
                        normal: [0.0, 0.0, front],
                        ..Surface::default()
                    })
                });
                assert_eq!(counts, [6144, 0, 0]);
            }
        }

        #[test]
        fn gpu_render_shows_a_triangle_and_nothing_around_it() {
            let placed = [(triangle(), at([-0.4, -0.3, -1.5]))];
            let (scene, id) = scene(&placed, camera());
            let [hits, misses, skipped] = compare(&render(&scene, &target(id)), |column, row| {
                cast(&placed, &camera(), column, row)
            });
            assert!(hits > 500 && misses > 500 && skipped < 100);
        }

        #[test]
        fn gpu_render_matches_a_ray_caster_for_mirrored_instances_far_from_the_origin() {
            let far = [3.0e7, -2.0e7, 5.0e7];
            let near_far = |offset: [f64; 3]| [0, 1, 2].map(|axis| far[axis] + offset[axis]);
            let corner = mesh(
                &[
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                ],
                &[[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            );
            let sheared = |x_scale: f64, offset| Affine3 {
                x_axis: [0.8 * x_scale, 0.6 * x_scale, 0.0],
                y_axis: [-0.9, 1.2, 0.3],
                z_axis: [0.1, 0.0, 0.7],
                translation: near_far(offset),
            };
            let placed = [
                (corner.clone(), sheared(-1.5, [0.25, -0.5, -4.0])),
                (corner.clone(), sheared(0.75, [0.5, 0.1, -5.0])),
                (corner, sheared(2.0, [-1.5, -1.0, -6.0])),
                (square(1.0), at(near_far([0.0, 0.0, -7.0]))),
            ];
            let camera = Camera {
                transform: Transform::new(Affine3 {
                    x_axis: [2.88, 0.0, 0.84],
                    y_axis: [0.0, 3.0, 0.0],
                    z_axis: [-0.84, 0.0, 2.88],
                    translation: near_far([-1.25, 0.1, 0.5]),
                })
                .unwrap(),
                focal_length: 1.5,
                aperture_offset: [0.05, 0.02],
                ..camera()
            };
            let (scene, id) = scene(&placed, camera.clone());
            let [hits, misses, skipped] = compare(&render(&scene, &target(id)), |column, row| {
                cast(&placed, &camera, column, row)
            });
            assert!(hits > 1000 && misses > 1000 && skipped < 300);
        }

        #[test]
        fn gpu_render_clips_along_the_axis_of_the_camera() {
            let camera = Camera {
                aperture: [4.0, 4.0],
                clipping_range: [2.0, 5.0],
                ..camera()
            };
            let slope = Affine3 {
                x_axis: [1.0, 0.0, 1.5],
                ..at([0.0, 0.0, -3.5])
            };
            let placed = [(square(50.0), slope), (square(0.5), at([0.0, 0.0, -1.0]))];
            let (scene, id) = scene(&placed, camera.clone());
            let [hits, misses, _] = compare(&render(&scene, &target(id)), |column, row| {
                cast(&placed, &camera, column, row)
            });
            assert!(hits > 500 && misses > 500);
        }

        #[test]
        fn gpu_render_reaches_a_surface_when_the_far_distance_is_the_largest_number() {
            let camera = Camera {
                clipping_range: [0.0, f32::MAX],
                ..camera()
            };
            let placed = [(square(100.0), at([0.0, 0.0, -4.0]))];
            let (scene, id) = scene(&placed, camera.clone());
            let [hits, ..] = compare(&render(&scene, &target(id)), |column, row| {
                cast(&placed, &camera, column, row)
            });
            assert!(hits > 5000);
        }

        #[test]
        fn gpu_render_of_an_empty_scene_has_no_surface() {
            let (scene, id) = scene(&[], camera());
            let counts = compare(&render(&scene, &target(id)), |_, _| Expected::Nothing);
            assert_eq!(counts, [0, 6144, 0]);
        }

        #[test]
        fn gpu_read_image_needs_a_complete_pass() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[(triangle(), Affine3::IDENTITY)], camera());
            let mut render =
                Render::new(&context, &scene, &target(id), &NodeLibrary::new()).unwrap();
            let error = render.read_image().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NoCompletePass);

            assert_eq!(
                render.render_pass(&CancelToken::new()).unwrap(),
                PassStatus::Added { samples: 1 }
            );
            assert_eq!(
                render.render_pass(&CancelToken::new()).unwrap(),
                PassStatus::Finished
            );
            assert!(render.read_image().is_ok());
            let error = render.read_pass().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);

            let mut target = target(id);
            target.kernel = View::default().into();
            let mut render = Render::new(&context, &scene, &target, &NodeLibrary::new()).unwrap();
            let error = render.read_pass().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NoCompletePass);
            render.render_pass(&CancelToken::new()).unwrap();
            assert_eq!(render.read_pass().unwrap().len(), 6144);
        }

        #[test]
        fn gpu_render_repeats_the_kind_of_an_earlier_failure() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[], camera());
            let mut render =
                Render::new(&context, &scene, &target(id), &NodeLibrary::new()).unwrap();
            render.progress = Progress::Failed(ErrorKind::Shader);
            assert_eq!(
                render.render_pass(&CancelToken::new()).unwrap_err().kind(),
                ErrorKind::Shader
            );
            assert_eq!(render.read_image().unwrap_err().kind(), ErrorKind::Shader);
        }

        #[test]
        fn gpu_render_has_no_surface_for_a_ray_without_a_direction() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[(square(100.0), at([0.0, 0.0, -1.0]))], camera());
            for corner in [0.0, f32::NAN, f32::INFINITY] {
                let mut render =
                    Render::new(&context, &scene, &target(id), &NodeLibrary::new()).unwrap();
                render.camera.corner = [corner; 3];
                render.camera.right = [0.0; 3];
                render.camera.down = [0.0; 3];
                render.render_pass(&CancelToken::new()).unwrap();
                let counts = compare(&render.read_image().unwrap(), |_, _| Expected::Nothing);
                assert_eq!(counts, [0, 6144, 0], "{corner}");
            }
        }
    }
}
