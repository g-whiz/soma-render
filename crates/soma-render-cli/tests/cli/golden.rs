use std::fmt::Write as _;
use std::num::NonZeroU32;
use std::path::Path;

use exr::prelude::{
    AnyChannel, AnyChannels, FlatSamples, Image, Layer, read_first_flat_layer_from_file,
};
use soma_render::gpu::GpuContext;
use soma_render::node::{NodeFile, NodeLibrary};
use soma_render::output::write_exr;
use soma_render::render::{
    CancelToken, Channel, ColorMode, Kernel, PassStatus, PathTracingSettings, Region, Render,
    RenderTarget, View, WavelengthCount,
};
use soma_render::scene::{CameraId, Scene};
use soma_render_usd::{ReadOptions, read_scene};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/golden");
const STRIPES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../soma-render/src/gpu/testdata/stripes.slang"
);
const FAILURES: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/golden-images");

const RESOLUTION: [u32; 2] = [72, 48];
const SAMPLES: u32 = 16;

const DIFFERENT_PIXELS: usize = 4;

#[derive(Clone, Copy)]
struct Tolerance {
    largest_difference: f32,
    smallest_scale: f32,
}

const TOLERANCE: Tolerance = Tolerance {
    largest_difference: 1.0e-3,
    smallest_scale: 1.0e-3,
};
const TOLERANCE_OF_VARIANCE: Tolerance = Tolerance {
    largest_difference: 5.0e-3,
    smallest_scale: 1.0e-8,
};

#[derive(Clone, Copy, Debug)]
enum Golden {
    Rgb,
    Spectral,
    UserNode,
    Channels,
}

impl Golden {
    fn name(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Spectral => "spectral",
            Self::UserNode => "user-node",
            Self::Channels => "channels",
        }
    }

    fn target(self, camera: CameraId) -> RenderTarget {
        let count = |value| NonZeroU32::new(value).unwrap();
        let path = |color| {
            let mut settings = PathTracingSettings::default();
            settings.color = color;
            Kernel::from(settings)
        };
        let wavelengths = WavelengthCount::new(4).unwrap();
        let mut target = RenderTarget::new(camera);
        target.film.resolution = RESOLUTION.map(count);
        target.sampling.samples = count(SAMPLES);
        target.sampling.seed = 1;
        target.kernel = match self {
            Self::Rgb | Self::UserNode => path(ColorMode::Rgb),
            Self::Spectral => path(ColorMode::Spectral { wavelengths }),
            Self::Channels => View::default().into(),
        };
        let channels = Channel::ALL.iter().copied();
        match self {
            Self::Rgb => target.aovs = channels.filter(|it| it.needs_path_tracer()).collect(),
            Self::Spectral => {}
            Self::UserNode => {
                target.film.region = Some(Region {
                    offset: [0, 24],
                    size: [72, 24].map(count),
                });
            }
            Self::Channels => {
                target.aovs = channels.filter(|it| !it.needs_path_tracer()).collect();
            }
        }
        target
    }

    fn render(self, context: &GpuContext, scene: &Scene, file: &Path) {
        let mut nodes = NodeLibrary::new();
        if matches!(self, Self::UserNode) {
            let stripes = NodeFile::new(STRIPES, "Stripes").unwrap();
            nodes.replace("ND_checkerboard_color3", stripes).unwrap();
        }
        let (camera, _) = scene.cameras().next().unwrap();
        let mut render = Render::new(context, scene, &self.target(camera), &nodes).unwrap();
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
        assert_eq!(render.warnings(), []);
        write_exr(file, &render.read_image().unwrap()).unwrap();
    }
}

fn read_golden_scene() -> Scene {
    let path = Path::new(DATA).join("scene.usda");
    let outcome = read_scene(path, &ReadOptions::default()).unwrap();
    assert_eq!(outcome.diagnostics, []);
    outcome.scene
}

struct LayerDifference {
    name: String,
    largest_allowed: f32,
    pixels: Vec<f32>,
}

impl LayerDifference {
    fn is_different(&self, pixel: usize) -> bool {
        self.pixels[pixel] > self.largest_allowed
    }
}

struct Difference {
    size: [usize; 2],
    layers: Vec<LayerDifference>,
}

impl Difference {
    fn between(expected: &FlatImage, actual: &FlatImage) -> Result<Self, String> {
        let [ours, theirs] = [expected, actual].map(layout);
        if ours != theirs {
            return Err(format!("  expected: {ours}\n  rendered: {theirs}\n"));
        }
        let size = expected.layer_data.size;
        let [ours, theirs] = [expected, actual].map(|it| &it.layer_data.channel_data.list);
        let pairs: Vec<_> = ours.iter().zip(theirs).collect();
        let layers = pairs
            .chunk_by(|(one, _), (other, _)| layer_name(one) == layer_name(other))
            .map(|pairs| {
                let name = layer_name(pairs[0].0);
                let tolerance = tolerance(&name);
                let pixels = 0..size.area();
                LayerDifference {
                    pixels: pixels
                        .map(|pixel| pixel_difference(pairs, pixel, tolerance.smallest_scale))
                        .collect(),
                    name,
                    largest_allowed: tolerance.largest_difference,
                }
            })
            .collect();
        Ok(Self {
            size: [size.0, size.1],
            layers,
        })
    }

    fn is_different(&self, pixel: usize) -> bool {
        self.layers.iter().any(|layer| layer.is_different(pixel))
    }

    fn different_pixels(&self) -> usize {
        let pixels = 0..self.size[0] * self.size[1];
        pixels.filter(|&pixel| self.is_different(pixel)).count()
    }

    fn table(&self) -> String {
        let mut table = String::new();
        for layer in &self.layers {
            let pixels = 0..layer.pixels.len();
            let count = pixels.filter(|&pixel| layer.is_different(pixel)).count();
            let largest = layer.pixels.iter().copied().fold(0.0, f32::max);
            writeln!(
                table,
                "  {}: {count} pixels, largest difference {largest:.1e} of at most {:.1e}",
                layer.name, layer.largest_allowed
            )
            .unwrap();
        }
        table
    }

    fn write_png(&self, path: &Path) {
        let [width, height] = self.size.map(|size| u32::try_from(size).unwrap());
        let shades = (0..self.size[0] * self.size[1])
            .map(|pixel| if self.is_different(pixel) { 255 } else { 0 });
        let image = image::GrayImage::from_raw(width, height, shades.collect()).unwrap();
        image.save(path).unwrap();
    }
}

type FlatImage = Image<Layer<AnyChannels<FlatSamples>>>;

fn read(path: &Path) -> FlatImage {
    read_first_flat_layer_from_file(path).unwrap()
}

fn layout(image: &FlatImage) -> String {
    let window = image.attributes.display_window;
    let layer = &image.layer_data;
    let channels = &layer.channel_data.list;
    let names: Vec<_> = channels.iter().map(|it| it.name.to_string()).collect();
    format!(
        "an image of {:?} at {:?}, with the region {:?} at {:?} and the channels {}",
        window.size,
        window.position,
        layer.size,
        layer.attributes.layer_position,
        names.join(", ")
    )
}

fn tolerance(layer: &str) -> Tolerance {
    if layer == Channel::Variance.name() {
        TOLERANCE_OF_VARIANCE
    } else {
        TOLERANCE
    }
}

fn layer_name(channel: &AnyChannel<FlatSamples>) -> String {
    let name = channel.name.to_string();
    match name.split_once('.') {
        Some((layer, _)) => layer.to_owned(),
        None => "image".to_owned(),
    }
}

type Pair<'image> = (
    &'image AnyChannel<FlatSamples>,
    &'image AnyChannel<FlatSamples>,
);

fn pixel_difference(pairs: &[Pair<'_>], pixel: usize, smallest_scale: f32) -> f32 {
    let mut difference = 0.0_f32;
    let mut scale = smallest_scale;
    for (expected, actual) in pairs {
        match (&expected.sample_data, &actual.sample_data) {
            (FlatSamples::U32(expected), FlatSamples::U32(actual)) => {
                if expected[pixel] != actual[pixel] {
                    return f32::INFINITY;
                }
            }
            (FlatSamples::F32(expected), FlatSamples::F32(actual)) => {
                let [expected, actual] = [expected[pixel], actual[pixel]];
                if expected.is_finite() && actual.is_finite() {
                    difference = difference.max((expected - actual).abs());
                    scale = scale.max(expected.abs()).max(actual.abs());
                } else if expected.to_bits() != actual.to_bits() {
                    return f32::INFINITY;
                }
            }
            _ => return f32::INFINITY,
        }
    }
    difference / scale
}

#[test]
fn difference_between_sees_a_change_of_the_smallest_variances() {
    let golden = read(&Path::new(DATA).join("rgb.exr"));
    let difference = Difference::between(&golden, &golden).unwrap();
    assert_eq!(difference.different_pixels(), 0);
    for factor in [0.0, 2.0] {
        let mut changed = golden.clone();
        let mut count = 0;
        for channel in &mut changed.layer_data.channel_data.list {
            if layer_name(channel) != "variance" {
                continue;
            }
            let FlatSamples::F32(values) = &mut channel.sample_data else {
                panic!("the variance does not hold 32-bit numbers");
            };
            for value in values
                .iter_mut()
                .filter(|value| (1.0e-10..1.0e-6).contains(*value))
            {
                *value *= factor;
                count += 1;
            }
        }
        assert!(count > 1000, "{count}");
        let difference = Difference::between(&golden, &changed).unwrap();
        assert_eq!(difference.different_pixels(), count, "{factor}");
    }
}

#[test]
fn difference_between_names_the_layouts_that_do_not_match() {
    let [whole, region] =
        ["rgb.exr", "user-node.exr"].map(|name| read(&Path::new(DATA).join(name)));
    let Err(problem) = Difference::between(&whole, &region) else {
        panic!("the images have the same layout");
    };
    assert!(problem.contains("variance.Y"), "{problem}");
    assert!(problem.contains("(0, 24)"), "{problem}");
}

mod gpu {
    use std::path::{Path, PathBuf};

    use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};
    use soma_render::math::Affine3;
    use soma_render::scene::{Scene, Transform};

    use super::{DATA, DIFFERENT_PIXELS, Difference, FAILURES, Golden, read, read_golden_scene};

    const ROUNDING: f64 = 1.0e-6;

    fn move_camera(scene: &mut Scene, by: [f64; 3]) {
        let (id, camera) = scene.cameras().next().unwrap();
        let mut camera = camera.clone();
        let matrix = *camera.transform.matrix();
        let [x, y, z] = matrix.translation;
        let translation = [x + by[0], y + by[1], z + by[2]];
        camera.transform = Transform::new(Affine3 {
            translation,
            ..matrix
        })
        .unwrap();
        let mut edit = scene.edit();
        edit.replace_camera(id, camera).unwrap();
        edit.commit().unwrap();
    }

    fn failure_file(name: &str) -> PathBuf {
        std::fs::create_dir_all(FAILURES).unwrap();
        Path::new(FAILURES).join(name)
    }

    fn check(golden: Golden) {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let actual = directory.path().join("actual.exr");
        let name = golden.name();
        golden.render(&context, &read_golden_scene(), &actual);

        let expected = Path::new(DATA).join(name).with_extension("exr");
        let rendered = read(&actual);
        let failure = match Difference::between(&read(&expected), &rendered) {
            Ok(difference) => {
                let count = difference.different_pixels();
                let table = difference.table();
                println!("{name}: {count} pixels differ from the golden image\n{table}");
                (count > DIFFERENT_PIXELS).then(|| {
                    let shown = failure_file(&format!("{name}-difference.png"));
                    difference.write_png(&shown);
                    format!(
                        "{count} pixels differ by more than their limits, and {DIFFERENT_PIXELS} are allowed\n\
                         {table}\
                         the differences, with the pixels that differ in white: {}",
                        shown.display()
                    )
                })
            }
            Err(problem) => Some(format!(
                "the size, the position, or the channels are not the same\n\
                 {problem}\
                 there is no image of the differences, because the pixels cannot be compared"
            )),
        };
        if let Some(failure) = failure {
            let kept = failure_file(&format!("{name}-actual.exr"));
            std::fs::copy(&actual, &kept).unwrap();
            panic!(
                "the image is not {}: {failure}\n\
                 the new image: {}\n\
                 when the change is intended, run `just update-golden-images`",
                expected.display(),
                kept.display(),
            );
        }

        let moved = directory.path().join("moved.exr");
        for direction in [
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, -1.0],
            [1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
        ] {
            let mut scene = read_golden_scene();
            move_camera(&mut scene, direction.map(|it: f64| it * ROUNDING));
            golden.render(&context, &scene, &moved);
            let difference = Difference::between(&rendered, &read(&moved)).unwrap();
            let count = difference.different_pixels();
            let table = difference.table();
            println!("{name}: {count} pixels differ after a move along {direction:?}\n{table}");
            assert!(count <= DIFFERENT_PIXELS, "{count} pixels\n{table}");
        }
    }

    #[test]
    #[ignore = "this writes the images to the source tree, and the recipe update-golden-images runs it"]
    fn gpu_write_images() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let adapter = context.adapter_name();
        assert_ne!(context.adapter_kind(), AdapterKind::Software, "{adapter}");
        let scene = read_golden_scene();
        for golden in [
            Golden::Rgb,
            Golden::Spectral,
            Golden::UserNode,
            Golden::Channels,
        ] {
            let file = Path::new(DATA).join(golden.name()).with_extension("exr");
            golden.render(&context, &scene, &file);
            println!("wrote {} on {adapter}", file.display());
        }
    }

    #[test]
    fn gpu_rgb_image_is_the_golden_one() {
        check(Golden::Rgb);
    }

    #[test]
    fn gpu_spectral_image_is_the_golden_one() {
        check(Golden::Spectral);
    }

    #[test]
    fn gpu_image_with_a_node_of_the_user_is_the_golden_one() {
        check(Golden::UserNode);
    }

    #[test]
    fn gpu_debug_channels_are_the_golden_ones() {
        check(Golden::Channels);
    }

    #[test]
    fn gpu_golden_image_shows_each_light_that_is_two_percent_brighter() {
        let context = GpuContext::new(&GpuOptions::default()).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let brighter = directory.path().join("brighter.exr");
        let expected = read(&Path::new(DATA).join("rgb.exr"));
        let lights: Vec<_> = read_golden_scene()
            .lights()
            .map(|(id, light)| (id, light.clone()))
            .collect();
        assert_eq!(lights.len(), 4);
        for (id, mut light) in lights {
            let name = light.name.clone();
            light.emission.scale *= 1.02;
            let mut scene = read_golden_scene();
            let mut edit = scene.edit();
            edit.replace_light(id, light).unwrap();
            edit.commit().unwrap();
            Golden::Rgb.render(&context, &scene, &brighter);
            let difference = Difference::between(&expected, &read(&brighter)).unwrap();
            let count = difference.different_pixels();
            println!("{name}: {count} pixels differ");
            assert!(count > DIFFERENT_PIXELS, "{name}: {count} pixels");
        }
    }
}
