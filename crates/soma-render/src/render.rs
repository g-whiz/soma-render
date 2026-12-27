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
use crate::scene::Scene;
use crate::{Error, ErrorKind, Result};

mod albedo;
mod camera;
#[cfg(test)]
mod channel_tests;
mod color;
#[cfg(test)]
mod color_tests;
mod grid;
mod identifier;
mod material;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod offset_tests;
#[cfg(test)]
mod ray_caster;
mod spectrum;
mod target;
#[cfg(test)]
mod testing;
mod upload;
mod view;
#[cfg(test)]
mod view_tests;

pub use color::{ColorMode, WavelengthCount};
pub(crate) use identifier::IDENTIFIER_COLORS;
pub use material::check_materials;
pub(crate) use spectrum::shader_constants;
pub(crate) use target::Values;
pub use target::{Channel, FilmSettings, MaterialOverride, Region, RenderTarget, SamplingSettings};
pub use view::{DebugSettings, Kernel, SolidColoring, View, WireframeBackground};

use camera::CameraFrame;
use grid::round;
use material::MaterialTable;
use upload::{Demand, Geometry, Memory, SceneBuffers};
use view::{ShaderView, studio_lights};

const PASS: &str = "render a pass";
const READ: &str = "read the image";

const ACCUMULATION_BUFFERS: u64 = 2;
const DEFAULT_OCCLUSION_FRACTION: f64 = 0.1;

pub(crate) const DEBUG: KernelSource = KernelSource {
    file: "debug.slang",
    body: r#"
ParameterBlock<SceneData> scene;
ParameterBlock<Frame> frame;
ParameterBlock<DebugData> debug;
ParameterBlock<ViewSettings> view;
ParameterBlock<Film> film;

[shader("compute")]
[numthreads(8, 8, 1)]
void showChannel(uint3 thread : SV_DispatchThreadID)
{
    debugStage(scene, frame, debug, thread.xy);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void showView(uint3 thread : SV_DispatchThreadID)
{
    viewStage(scene, frame, view, film, thread.xy);
}
"#,
    color: None,
};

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

/// One image that a GPU renders, from a copy of the scene in its memory.
///
/// Call [`Render::render_pass`] until it returns [`PassStatus::Finished`], and
/// then [`Render::read_image`]. A render does not follow later edits of the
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
/// use soma_render::render::{Channel, PassStatus, Render, RenderTarget};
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
///     while render.render_pass()? != PassStatus::Finished {}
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
    layers: Vec<(Channel, Buffer<[u32; 4]>)>,
    accumulation: Option<Accumulation>,
    module: Module,
    fence: Buffer<u32>,
    progress: Progress,
    thread_bound: PhantomData<*const ()>,
}

struct Accumulation {
    view: ShaderView,
    occlusion_distance: f32,
    lights: [[f32; 3]; 3],
    sampling: SamplingSettings,
    sums: Buffer<[f32; 4]>,
    compensations: Buffer<[f32; 4]>,
}

#[derive(Clone, Copy, Debug)]
enum Progress {
    Complete { passes: u32 },
    Failed(ErrorKind),
}

impl Progress {
    fn advance(
        &mut self,
        pass_count: NonZeroU32,
        run_pass: impl FnOnce(u32) -> Result<()>,
    ) -> Result<PassStatus> {
        let complete = match *self {
            Self::Complete { passes } => passes,
            Self::Failed(kind) => return Err(earlier_failure(kind, PASS)),
        };
        if complete >= pass_count.get() {
            return Ok(PassStatus::Finished);
        }
        if let Err(error) = run_pass(complete) {
            *self = Self::Failed(error.kind());
            return Err(error);
        }
        let samples = complete + 1;
        *self = Self::Complete { passes: samples };
        Ok(PassStatus::Added { samples })
    }
}

/// What a call of [`Render::render_pass`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PassStatus {
    /// The call rendered one more pass.
    Added {
        /// The number of samples of each pixel, which is the number of rays
        /// from the camera, in all passes so far.
        samples: u32,
    },
    /// The image was complete before the call, which did nothing.
    Finished,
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
    /// as [`NodeLibrary::check`] does. The views use [`ColorMode::Rgb`], so the
    /// call does not find a mistake that only another type of colours shows. A
    /// later change of the file has no effect on this render.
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
    ///   [`View::check`] rejects the view, or the field of view of the camera is
    ///   too wide.
    /// - [`ErrorKind::UnsupportedMaterial`] when the image shows a parameter of a
    ///   material, such as [`Channel::BaseColor`] or [`SolidColoring::Texture`],
    ///   and a visible instance has a material that the renderer does not
    ///   support. The text of the error lists the first 100 parts that are not
    ///   supported and the number of the others.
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
    ///   precision.
    /// - [`ErrorKind::OutOfGpuMemory`] when the GPU does not provide the
    ///   memory. The text of the error says how much the scene and the image
    ///   need.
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
        target.view().check()?;
        let frame = CameraFrame::new(camera, target.film.resolution)?;
        let camera_position = camera.transform.matrix().translation;
        let geometry = Geometry::new(scene, camera_position, target.material_override)?;
        let materials = if target.reads_materials() {
            MaterialTable::new(scene, geometry.instance_materials())?
        } else {
            MaterialTable::default()
        };
        let module = context.load_kernel(&DEBUG, nodes.texture())?;

        let channels = target.channels();
        let shader_view = target.view().shader_view();
        let accumulation_buffers = shader_view.map_or(0, |_| ACCUMULATION_BUFFERS);
        let layer_bytes = u64::from(pixel_count) * target::PIXEL_BYTES;
        let layer_total: u64 = channels.iter().map(|_| layer_bytes).sum();
        let memory = Memory {
            device: context.device(),
            film: target.film,
            demand: Demand {
                geometry_bytes: geometry.byte_count(&materials),
                film_bytes: layer_total + accumulation_buffers * layer_bytes,
            },
        };
        let layers = channels
            .into_iter()
            .map(|channel| Ok((channel, memory.film(pixel_count)?)))
            .collect::<Result<_>>()?;
        let accumulation = shader_view
            .map(|view| {
                Ok(Accumulation {
                    view,
                    occlusion_distance: occlusion_distance(target.view(), &geometry),
                    lights: studio_lights(camera),
                    sampling: target.sampling,
                    sums: memory.film(pixel_count)?,
                    compensations: memory.film(pixel_count)?,
                })
            })
            .transpose()?;
        Ok(Self {
            context,
            film: target.film,
            camera: frame,
            camera_position,
            scene: geometry.upload(&materials, &memory)?,
            layers,
            accumulation,
            module,
            fence: memory.film(1)?,
            progress: Progress::Complete { passes: 0 },
            thread_bound: PhantomData,
        })
    }

    /// Renders the next pass and waits until the GPU has finished it.
    ///
    /// Each pass adds one sample to each pixel of a view, and there are as many
    /// passes as [`SamplingSettings::samples`] says. A render that shows only
    /// channels has one pass.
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
    pub fn render_pass(&mut self) -> Result<PassStatus> {
        let mut progress = self.progress;
        let status = progress.advance(self.pass_count(), |sample| self.run_pass(sample));
        self.progress = progress;
        status
    }

    fn pass_count(&self) -> NonZeroU32 {
        self.accumulation
            .as_ref()
            .map_or(NonZeroU32::MIN, |accumulation| {
                accumulation.sampling.samples
            })
    }

    fn run_pass(&self, sample: u32) -> Result<()> {
        let failed = |error: slango::Error| gpu_failure(PASS, &error);
        let [width, height] = self.film.rendered_region().size.map(NonZeroU32::get);
        if sample == 0 {
            let kernel = self.module.kernel("showChannel").map_err(failed)?;
            for (channel, pixels) in &self.layers {
                let mut call = kernel.call();
                self.bind_scene(&mut call);
                call.set("debug.channel", channel.shader_value())
                    .bind("debug.pixels", pixels)
                    .dispatch([width, height, 1])
                    .map_err(failed)?;
            }
        }
        if let Some(accumulation) = &self.accumulation {
            let mut call = self.module.kernel("showView").map_err(failed)?.call();
            self.bind_scene(&mut call);
            call.set("view.view", accumulation.view.view)
                .set("view.coloring", accumulation.view.coloring)
                .set("view.occlusionDistance", accumulation.occlusion_distance)
                .set("view.sample", sample)
                .set("view.seed", accumulation.sampling.seed)
                .set("view.lights", accumulation.lights)
                .set("view.identifierSteps", IDENTIFIER_COLORS.shader_steps())
                .set("view.identifierRanges", IDENTIFIER_COLORS.shader_ranges())
                .bind("film.sums", &accumulation.sums)
                .bind("film.compensations", &accumulation.compensations)
                .dispatch([width, height, 1])
                .map_err(failed)?;
        }
        self.fence.read().map_err(failed)?;
        Ok(())
    }

    fn bind_scene<'a>(&'a self, call: &mut Call<'a>) {
        let region = self.film.rendered_region();
        self.scene.bind(call);
        call.set("frame.camera.corner", self.camera.corner)
            .set("frame.camera.right", self.camera.right)
            .set("frame.camera.down", self.camera.down)
            .set("frame.camera.clippingRange", self.camera.clipping_range)
            .set("frame.regionOffset", region.offset)
            .set("frame.regionSize", region.size.map(NonZeroU32::get))
            .set("frame.imageWidth", self.film.resolution[0].get());
    }

    /// Copies the image of the complete passes from the GPU.
    ///
    /// The colours of a view are the mean of the samples so far, so an image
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
        let samples = match self.progress {
            Progress::Complete { passes: 0 } => {
                let problem = "no pass is complete";
                return Err(Error::new(ErrorKind::NoCompletePass, READ, problem));
            }
            Progress::Complete { passes } => passes,
            Progress::Failed(kind) => return Err(earlier_failure(kind, READ)),
        };
        let layers = self
            .layers
            .iter()
            .map(|&(channel, ref pixels)| {
                let mut pixels = pixels.read().map_err(|error| gpu_failure(READ, &error))?;
                if channel == Channel::Position {
                    move_to_world(&mut pixels, self.camera_position);
                }
                Ok(Layer { channel, pixels })
            })
            .collect::<Result<_>>()?;
        let colors = self
            .accumulation
            .as_ref()
            .map(|accumulation| accumulation.read(samples))
            .transpose()?;
        Ok(RenderedImage {
            resolution: self.film.resolution,
            region: self.film.rendered_region(),
            colors,
            layers,
        })
    }
}

impl Accumulation {
    fn read(&self, samples: u32) -> Result<Colors> {
        let read =
            |buffer: &Buffer<[f32; 4]>| buffer.read().map_err(|error| gpu_failure(READ, &error));
        let pixels = read(&self.sums)?
            .into_iter()
            .zip(read(&self.compensations)?);
        let mean = |(sum, compensation): ([f32; 4], [f32; 4])| {
            [0, 1, 2, 3].map(|component| {
                let total = f64::from(sum[component]) - f64::from(compensation[component]);
                round(total / f64::from(samples)).to_bits()
            })
        };
        Ok(Colors {
            pixels: pixels.map(mean).collect(),
            samples,
            seed: self.sampling.seed,
            mode: ColorMode::Rgb,
        })
    }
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
            accumulation: _,
            module: _,
            fence: _,
            progress,
            thread_bound: _,
        } = self;
        f.debug_struct("Render")
            .field("context", context)
            .field("film", film)
            .field("progress", progress)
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

fn earlier_failure(kind: ErrorKind, operation: &'static str) -> Error {
    Error::new(kind, operation, "an earlier pass of this render failed")
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::target::THREAD_GROUP_SIDE;
    use super::{DEBUG, PassStatus, Progress};
    use crate::{Error, ErrorKind};

    #[test]
    fn thread_groups_have_the_side_that_limits_the_image() {
        let attribute = format!("[numthreads({THREAD_GROUP_SIDE}, {THREAD_GROUP_SIDE}, 1)]");
        assert_eq!(DEBUG.body.matches(&attribute).count(), 2, "{attribute}");
        assert_eq!(DEBUG.body.matches("[numthreads(").count(), 2);
    }

    #[test]
    fn advance_repeats_the_kind_of_a_failure_without_another_pass() {
        let mut progress = Progress::Complete { passes: 0 };
        let failed = Error::new(ErrorKind::Shader, "test", "it failed");
        let error = progress
            .advance(NonZeroU32::MIN, |_| Err(failed))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
        let error = progress
            .advance(NonZeroU32::MIN, |_| panic!("a pass ran"))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
    }

    #[test]
    fn advance_numbers_the_passes_and_is_finished_after_the_last_one() {
        let count = NonZeroU32::new(3).unwrap();
        let mut progress = Progress::Complete { passes: 0 };
        for sample in 0..3 {
            let mut seen = None;
            let run = |sample| {
                seen = Some(sample);
                Ok(())
            };
            let status = progress.advance(count, run).unwrap();
            let samples = sample + 1;
            assert_eq!(status, PassStatus::Added { samples });
            assert_eq!(seen, Some(sample));
        }
        let status = progress.advance(count, |_| panic!("a pass ran")).unwrap();
        assert_eq!(status, PassStatus::Finished);
    }

    mod gpu {
        use std::num::NonZeroU32;

        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions};
        use crate::math::Affine3;
        use crate::node::NodeLibrary;
        use crate::output::RenderedImage;
        use crate::render::ray_caster::{
            Expected, HEIGHT, Surface, WIDTH, cast, film_ray, length, minus,
        };
        use crate::render::testing::{at, camera, layer, mesh, render, scene, triangle};
        use crate::render::{Channel, PassStatus, Progress, Render, RenderTarget, View};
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
                render.render_pass().unwrap(),
                PassStatus::Added { samples: 1 }
            );
            assert_eq!(render.render_pass().unwrap(), PassStatus::Finished);
            assert!(render.read_image().is_ok());
        }

        #[test]
        fn gpu_render_repeats_the_kind_of_an_earlier_failure() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[], camera());
            let mut render =
                Render::new(&context, &scene, &target(id), &NodeLibrary::new()).unwrap();
            render.progress = Progress::Failed(ErrorKind::Shader);
            assert_eq!(render.render_pass().unwrap_err().kind(), ErrorKind::Shader);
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
                render.render_pass().unwrap();
                let counts = compare(&render.read_image().unwrap(), |_, _| Expected::Nothing);
                assert_eq!(counts, [0, 6144, 0], "{corner}");
            }
        }
    }
}
