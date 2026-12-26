//! Rendering a scene into an image.
//!
//! A [`RenderTarget`] says what to render, and a [`Render`] renders it on a
//! [`GpuContext`]. The result is a [`RenderedImage`], which
//! [`write_exr`](crate::output::write_exr) writes to a file. A [`Channel`] is
//! one kind of value that the image holds for each pixel.

use std::fmt;
use std::marker::PhantomData;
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
mod upload;

pub use target::{Channel, FilmSettings, RenderTarget};

use camera::CameraFrame;
use upload::{Demand, Geometry, Memory, SceneBuffers};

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
    thread_bound: PhantomData<*const ()>,
}

#[derive(Clone, Copy, Debug)]
enum Progress {
    Waiting,
    Complete,
    Failed(ErrorKind),
}

impl Progress {
    fn advance(&mut self, pass: impl FnOnce() -> Result<()>) -> Result<PassStatus> {
        match *self {
            Self::Complete => return Ok(PassStatus::Finished),
            Self::Failed(kind) => return Err(earlier_failure(kind, PASS)),
            Self::Waiting => {}
        }
        let result = pass();
        *self = match &result {
            Ok(()) => Self::Complete,
            Err(error) => Self::Failed(error.kind()),
        };
        result.map(|()| PassStatus::Added { samples: 1 })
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
            film: target.film,
            demand: Demand {
                geometry_bytes: geometry.byte_count(),
                film_bytes: channels.iter().map(|_| layer_bytes).sum(),
            },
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
            thread_bound: PhantomData,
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
        let mut progress = self.progress;
        let status = progress.advance(|| self.run_pass());
        self.progress = progress;
        status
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
        let Self {
            context,
            film,
            camera: _,
            scene: _,
            layers: _,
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

fn gpu_failure(operation: &'static str, error: &slango::Error) -> Error {
    Error::new(ErrorKind::GpuFailure, operation, "the GPU failed").caused_by(error)
}

fn earlier_failure(kind: ErrorKind, operation: &'static str) -> Error {
    Error::new(kind, operation, "an earlier pass of this render failed")
}

#[cfg(test)]
mod tests {
    use super::target::THREAD_GROUP_SIDE;
    use super::{DEBUG, PassStatus, Progress};
    use crate::{Error, ErrorKind};

    #[test]
    fn thread_groups_have_the_side_that_limits_the_image() {
        let attribute = format!("[numthreads({THREAD_GROUP_SIDE}, {THREAD_GROUP_SIDE}, 1)]");
        assert!(DEBUG.body.contains(&attribute), "{attribute}");
    }

    #[test]
    fn advance_repeats_the_kind_of_a_failure_without_another_pass() {
        let mut progress = Progress::Waiting;
        let failed = Error::new(ErrorKind::Shader, "test", "it failed");
        let error = progress.advance(|| Err(failed)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
        let error = progress.advance(|| panic!("a pass ran")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Shader);
    }

    #[test]
    fn advance_adds_one_pass_and_is_finished() {
        let mut progress = Progress::Waiting;
        let status = progress.advance(|| Ok(())).unwrap();
        assert_eq!(status, PassStatus::Added { samples: 1 });
        let status = progress.advance(|| panic!("a pass ran")).unwrap();
        assert_eq!(status, PassStatus::Finished);
    }

    mod gpu {
        use std::num::NonZeroU32;

        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions};
        use crate::math::{Affine3, cross, dot};
        use crate::output::RenderedImage;
        use crate::render::testing::{at, camera, mesh, scene, triangle};
        use crate::render::{Channel, PassStatus, Progress, Render, RenderTarget};
        use crate::scene::{Camera, CameraId, Mesh, Scene, Transform};

        const WIDTH: u32 = 96;
        const HEIGHT: u32 = 64;

        const DEPTH_TOLERANCE: f64 = 2.0e-5;
        const NORMAL_TOLERANCE: f64 = 2.0e-6;
        const EDGE_MARGIN: f64 = 1.0e-3;

        struct Surface {
            depth: f64,
            normal: [f64; 3],
        }

        enum Expected {
            Surface(Surface),
            Nothing,
            Uncertain,
        }

        fn target(camera: CameraId) -> RenderTarget {
            let mut target = RenderTarget::new(camera);
            target.film.resolution = [WIDTH, HEIGHT].map(|side| NonZeroU32::new(side).unwrap());
            target.aovs = vec![Channel::NormalGeometric, Channel::Depth];
            target
        }

        fn render(scene: &Scene, camera: CameraId) -> RenderedImage {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let mut render = Render::new(&context, scene, &target(camera)).unwrap();
            while render.render_pass().unwrap() != PassStatus::Finished {}
            render.read_image().unwrap()
        }

        fn pixels(image: &RenderedImage, channel: Channel) -> Vec<[f32; 3]> {
            let layer = image
                .layers
                .iter()
                .find(|layer| layer.channel == channel)
                .unwrap();
            assert_eq!(layer.pixels.len(), usize::try_from(WIDTH * HEIGHT).unwrap());
            let vector = |&[x, y, z, _]: &[u32; 4]| [x, y, z].map(f32::from_bits);
            layer.pixels.iter().map(vector).collect()
        }

        fn length(vector: [f64; 3]) -> f64 {
            dot(vector, vector).sqrt()
        }

        fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
            [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
        }

        fn film_ray(camera: &Camera, column: u32, row: u32) -> [f64; 3] {
            let [width, height] = [WIDTH, HEIGHT].map(f64::from);
            let film_width = f64::from(camera.aperture[0]);
            let film_height = film_width * height / width;
            let [shift_x, shift_y] = camera.aperture_offset.map(f64::from);
            [
                film_width * ((f64::from(column) + 0.5) / width - 0.5) + shift_x,
                film_height * (0.5 - (f64::from(row) + 0.5) / height) + shift_y,
                -f64::from(camera.focal_length),
            ]
        }

        fn cast(placed: &[(Mesh, Affine3)], camera: &Camera, column: u32, row: u32) -> Expected {
            let view = camera.transform.matrix();
            let local = film_ray(camera, column, row);
            let direction = view.apply_linear(local);
            let axis_length = length(view.z_axis);
            let [near, far] = camera.clipping_range.map(f64::from);

            let mut nearest: Option<Surface> = None;
            for (mesh, matrix) in placed {
                let facing = dot(matrix.x_axis, cross(matrix.y_axis, matrix.z_axis)).signum();
                let to_camera = minus(matrix.translation, view.translation);
                for corners in mesh.triangles().iter() {
                    let [a, b, c] = corners.map(|index| {
                        let point = mesh.points()[usize::try_from(index).unwrap()];
                        let turned =
                            matrix.apply_linear([point.x, point.y, point.z].map(f64::from));
                        [0, 1, 2].map(|axis| turned[axis] + to_camera[axis])
                    });
                    let normal = cross(minus(b, a), minus(c, a));
                    let size = dot(normal, normal);
                    let steepness = dot(normal, direction);
                    if steepness == 0.0 {
                        continue;
                    }
                    let distance = dot(normal, a) / steepness;
                    let point = direction.map(|component| component * distance);
                    let margin = [(a, b), (b, c), (c, a)]
                        .map(|(from, to)| {
                            dot(cross(minus(to, from), minus(point, from)), normal) / size
                        })
                        .into_iter()
                        .fold(f64::INFINITY, f64::min);
                    let along_axis = distance * -local[2] * axis_length;
                    if margin < -EDGE_MARGIN || !(near..=far).contains(&along_axis) {
                        continue;
                    }
                    if margin < EDGE_MARGIN {
                        return Expected::Uncertain;
                    }
                    let depth = distance * length(direction);
                    if nearest.as_ref().is_none_or(|found| depth < found.depth) {
                        let scale = facing / size.sqrt();
                        nearest = Some(Surface {
                            depth,
                            normal: normal.map(|component| component * scale),
                        });
                    }
                }
            }
            nearest.map_or(Expected::Nothing, Expected::Surface)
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
                let counts = compare(&render(&scene, id), |column, row| {
                    let [x, y, z] = film_ray(&camera, column, row);
                    Expected::Surface(Surface {
                        depth: DISTANCE * (x * x + y * y + z * z).sqrt() / -z,
                        normal: [0.0, 0.0, front],
                    })
                });
                assert_eq!(counts, [6144, 0, 0]);
            }
        }

        #[test]
        fn gpu_render_shows_a_triangle_and_nothing_around_it() {
            let placed = [(triangle(), at([-0.4, -0.3, -1.5]))];
            let (scene, id) = scene(&placed, camera());
            let [hits, misses, skipped] = compare(&render(&scene, id), |column, row| {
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
            let [hits, misses, skipped] = compare(&render(&scene, id), |column, row| {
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
            let [hits, misses, _] = compare(&render(&scene, id), |column, row| {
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
            let [hits, ..] = compare(&render(&scene, id), |column, row| {
                cast(&placed, &camera, column, row)
            });
            assert!(hits > 5000);
        }

        #[test]
        fn gpu_render_of_an_empty_scene_has_no_surface() {
            let (scene, id) = scene(&[], camera());
            let counts = compare(&render(&scene, id), |_, _| Expected::Nothing);
            assert_eq!(counts, [0, 6144, 0]);
        }

        #[test]
        fn gpu_read_image_needs_a_complete_pass() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[(triangle(), Affine3::IDENTITY)], camera());
            let mut render = Render::new(&context, &scene, &target(id)).unwrap();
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
            let mut render = Render::new(&context, &scene, &target(id)).unwrap();
            render.progress = Progress::Failed(ErrorKind::Shader);
            assert_eq!(render.render_pass().unwrap_err().kind(), ErrorKind::Shader);
            assert_eq!(render.read_image().unwrap_err().kind(), ErrorKind::Shader);
        }

        #[test]
        fn gpu_render_has_no_surface_for_a_ray_without_a_direction() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let (scene, id) = scene(&[(square(100.0), at([0.0, 0.0, -1.0]))], camera());
            for corner in [0.0, f32::NAN, f32::INFINITY] {
                let mut render = Render::new(&context, &scene, &target(id)).unwrap();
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
