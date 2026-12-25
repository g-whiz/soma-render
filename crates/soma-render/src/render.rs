//! Rendering a scene into an image.
//!
//! A [`RenderTarget`] says what to render, and a [`Render`] renders it on a
//! [`GpuContext`]. The result is a [`RenderedImage`], which
//! [`write_exr`](crate::output::write_exr) writes to a file. A [`Channel`] is
//! one kind of value that the image holds for each pixel.

use std::fmt;
use std::num::NonZeroU32;

use slango::Buffer;

use crate::gpu::GpuContext;
use crate::gpu::kernel::KernelSource;
use crate::output::{Layer, RenderedImage};
use crate::scene::Scene;
use crate::{Error, ErrorKind, Result};

mod albedo;
mod camera;
mod grid;
mod spectrum;
mod target;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod upload;

pub use target::{Channel, FilmSettings, RenderTarget};

use camera::CameraFrame;
use upload::{Geometry, Memory, SceneBuffers};

const PASS: &str = "render a pass";
const READ: &str = "read the image";

pub(crate) const DEBUG: KernelSource = KernelSource {
    file: "debug.slang",
    body: r#"
ParameterBlock<SceneData> scene;
ParameterBlock<DebugData> debug;

[shader("compute")]
[numthreads(8, 8, 1)]
void showChannel(uint3 thread : SV_DispatchThreadID)
{
    debugStage(scene, debug, thread.xy);
}
"#,
};

/// One image that a GPU renders, from a copy of the scene in its memory.
///
/// Call [`Render::render_pass`] until it returns [`PassStatus::Finished`], and
/// then [`Render::read_image`]. A render does not follow later edits of the
/// scene, so create a new one after an edit.
///
/// # Examples
///
/// This example needs a GPU driver, so it is compiled but not run:
///
/// ```no_run
/// use soma_render::gpu::{GpuContext, GpuOptions};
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
///
///     let mut render = Render::new(&context, &scene, &target)?;
///     while render.render_pass()? != PassStatus::Finished {}
///     write_exr("/tmp/image.exr", &render.read_image()?)?;
/// }
/// # Ok::<(), soma_render::Error>(())
/// ```
pub struct Render<'gpu> {
    context: &'gpu GpuContext,
    film: FilmSettings,
    camera: CameraFrame,
    scene: SceneBuffers,
    layers: Vec<(Channel, Buffer<[u32; 4]>)>,
    fence: Buffer<u32>,
    progress: Progress,
}

#[derive(Clone, Copy, Debug)]
enum Progress {
    Waiting,
    Complete,
    Failed(ErrorKind),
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
    /// Hidden instances are left out. Depth of field is not rendered, so every
    /// camera acts as a pinhole camera. The width of its film and the size of
    /// the image give the height of the film, so that pixels are square.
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
    ///   camera, the target names no channel, the image is larger than a GPU
    ///   can hold, or the field of view of the camera is too wide.
    /// - [`ErrorKind::SceneTooLarge`] when the scene has 2^24 or more visible
    ///   instances, or more points or triangles than a buffer of the GPU can
    ///   hold.
    /// - [`ErrorKind::InvalidValue`] when the placement of an instance relative
    ///   to the camera overflows an [`f32`] or has no inverse in single
    ///   precision.
    /// - [`ErrorKind::OutOfGpuMemory`] when the GPU does not provide the
    ///   memory. The text of the error says how much the scene and the image
    ///   need.
    /// - [`ErrorKind::GpuFailure`] when the GPU fails in another way.
    pub fn new(context: &'gpu GpuContext, scene: &Scene, target: &RenderTarget) -> Result<Self> {
        let camera = target.camera_in(scene)?;
        let channels = target.channels()?;
        let pixel_count = target.film.pixel_count()?;
        let frame = CameraFrame::new(camera, target.film.resolution)?;
        let geometry = Geometry::new(scene, camera.transform.matrix().translation)?;

        let layer_bytes = u64::from(pixel_count) * target::PIXEL_BYTES;
        let memory = Memory {
            device: context.device(),
            geometry_bytes: geometry.byte_count(),
            film_bytes: channels.iter().map(|_| layer_bytes).sum(),
        };
        let layers = channels
            .into_iter()
            .map(|channel| Ok((channel, memory.film(pixel_count)?)))
            .collect::<Result<_>>()?;
        Ok(Self {
            context,
            film: target.film,
            camera: frame,
            scene: geometry.upload(&memory)?,
            layers,
            fence: memory.film(1)?,
            progress: Progress::Waiting,
        })
    }

    /// Renders the next pass and waits until the GPU has finished it.
    ///
    /// The first call also compiles the shaders, which can take seconds. After
    /// a failure, every later call on this render fails with the same kind, so
    /// create a new [`GpuContext`] to try again.
    ///
    /// # Examples
    ///
    /// See the example of [`Render`].
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] of one of these kinds:
    ///
    /// - [`ErrorKind::GpuFailure`] when the GPU or its driver fails.
    /// - [`ErrorKind::GpuUnsupported`] when the GPU lacks a feature that the
    ///   shaders need.
    /// - [`ErrorKind::Shader`] when a shader does not compile, which is a
    ///   defect of this crate.
    pub fn render_pass(&mut self) -> Result<PassStatus> {
        match self.progress {
            Progress::Complete => return Ok(PassStatus::Finished),
            Progress::Failed(kind) => return Err(earlier_failure(kind, PASS)),
            Progress::Waiting => {}
        }
        match self.run_pass() {
            Ok(()) => {
                self.progress = Progress::Complete;
                Ok(PassStatus::Added { samples: 1 })
            }
            Err(error) => {
                self.progress = Progress::Failed(error.kind());
                Err(error)
            }
        }
    }

    fn run_pass(&self) -> Result<()> {
        let failed = |error: slango::Error| gpu_failure(PASS, &error);
        let module = self.context.load_kernel(&DEBUG, None)?;
        let kernel = module.kernel("showChannel").map_err(failed)?;
        let resolution = self.film.resolution.map(NonZeroU32::get);
        for (channel, pixels) in &self.layers {
            let mut call = kernel.call();
            self.scene.bind(&mut call);
            call.set("debug.camera.corner", self.camera.corner)
                .set("debug.camera.right", self.camera.right)
                .set("debug.camera.down", self.camera.down)
                .set("debug.camera.clippingRange", self.camera.clipping_range)
                .set("debug.resolution", resolution)
                .set("debug.channel", channel.shader_value())
                .bind("debug.pixels", pixels)
                .dispatch([resolution[0], resolution[1], 1])
                .map_err(failed)?;
        }
        self.fence.read().map_err(failed)?;
        Ok(())
    }

    /// Copies the image of the complete passes from the GPU.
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
        match self.progress {
            Progress::Waiting => {
                let problem = "no pass is complete";
                return Err(Error::new(ErrorKind::NoCompletePass, READ, problem));
            }
            Progress::Failed(kind) => return Err(earlier_failure(kind, READ)),
            Progress::Complete => {}
        }
        let layers = self
            .layers
            .iter()
            .map(|(channel, pixels)| {
                Ok(Layer {
                    channel: *channel,
                    pixels: pixels.read().map_err(|error| gpu_failure(READ, &error))?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(RenderedImage {
            resolution: self.film.resolution,
            layers,
        })
    }
}

impl fmt::Debug for Render<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Render")
            .field("context", &self.context)
            .field("film", &self.film)
            .field("progress", &self.progress)
            .finish_non_exhaustive()
    }
}

fn gpu_failure(operation: &'static str, error: &slango::Error) -> Error {
    Error::new(ErrorKind::GpuFailure, operation, "the GPU failed").caused_by(error)
}

fn earlier_failure(kind: ErrorKind, operation: &'static str) -> Error {
    Error::new(kind, operation, "an earlier pass of this render failed")
}
