use std::num::NonZeroU32;

use super::lobe_tests::{LAMBERT, Surface};
use super::material::grey;
use super::path::Techniques;
use super::testing::{cube, material, mesh, node, scene_in_units};
use super::{
    CancelToken, ColorMode, PassStatus, PathTracingSettings, Render, RenderTarget, Source,
};
use crate::gpu::GpuContext;
use crate::gpu::kernel::KernelSource;
use crate::math::{Affine3, Rgb};
use crate::node::NodeLibrary;
use crate::scene::{
    Camera, CameraId, Emission, Image, Input, Light, LightShape, Mesh, Normalization, Scene,
    Transform, Value,
};

pub(super) const WIDTH: u32 = 256;
pub(super) const HEIGHT: u32 = 192;

pub(super) const LARGEST_DEVIATION: f64 = 5.0;
pub(super) const UPSAMPLING_ERROR: f64 = 2.0e-3;

pub(super) const WHITE: Rgb = grey(1.0);
pub(super) const LAMP: Rgb = Rgb {
    r: 0.75,
    g: 0.5,
    b: 0.125,
};

pub(super) const TURNED: Affine3 = Affine3 {
    x_axis: [0.36, 0.48, -0.8],
    y_axis: [-0.8, 0.6, 0.0],
    z_axis: [0.48, 0.64, 0.6],
    translation: [0.0; 3],
};

#[derive(Clone, Copy)]
pub(super) struct Paint {
    pub(super) surface: Surface,
    pub(super) emission: Rgb,
}

pub(super) const fn glowing(base: Rgb, emission: Rgb) -> Paint {
    Paint {
        surface: Surface {
            base: [base.r, base.g, base.b],
            ..LAMBERT
        },
        emission,
    }
}

pub(super) const fn matte(base: Rgb) -> Paint {
    glowing(base, grey(0.0))
}

pub(super) const fn paint(surface: Surface) -> Paint {
    Paint {
        surface,
        emission: grey(0.0),
    }
}

pub(super) struct World {
    pub(super) scene: Scene,
    pub(super) camera: CameraId,
}

#[derive(Clone, Copy)]
pub(super) struct Options {
    pub(super) color: ColorMode,
    pub(super) max_depth: u32,
    pub(super) samples: u32,
    pub(super) seed: u32,
    pub(super) techniques: Techniques,
}

pub(super) const RGB: Options = Options {
    color: ColorMode::Rgb,
    max_depth: 1,
    samples: 1,
    seed: 0,
    techniques: Techniques::Both,
};

pub(super) fn count(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

impl World {
    pub(super) fn new(
        surfaces: impl IntoIterator<Item = (Mesh, Affine3, Paint)>,
        lights: impl IntoIterator<Item = Light>,
        camera: Camera,
    ) -> Self {
        Self::in_units(1.0, surfaces, lights, camera)
    }

    pub(super) fn in_units(
        metres_per_unit: f64,
        surfaces: impl IntoIterator<Item = (Mesh, Affine3, Paint)>,
        lights: impl IntoIterator<Item = Light>,
        camera: Camera,
    ) -> Self {
        let (placed, paints): (Vec<_>, Vec<_>) = surfaces
            .into_iter()
            .map(|(mesh, matrix, paint)| ((mesh, matrix), paint))
            .unzip();
        let (mut scene, camera) = scene_in_units(metres_per_unit, &placed, camera);
        let objects: Vec<_> = scene.objects().map(|(id, _)| id).collect();
        let mut edit = scene.edit();
        for (object, Paint { surface, emission }) in objects.into_iter().zip(paints) {
            let color = |color| Input::Value(Value::Color(color));
            let of = |[r, g, b]: [f32; 3]| color(Rgb { r, g, b });
            let number = |number| Input::Value(Value::Float(number));
            let inputs = [
                ("base_color", of(surface.base)),
                ("base_metalness", number(surface.metalness)),
                ("specular_weight", number(surface.weight)),
                ("specular_color", of(surface.tint)),
                ("specular_roughness", number(surface.roughness)),
                ("specular_ior", number(surface.ior)),
                ("transmission_weight", number(surface.transmission)),
                ("transmission_color", of(surface.passed)),
                ("transmission_depth", number(surface.depth)),
                (
                    "transmission_dispersion_scale",
                    number(f32::from(surface.dispersion > 0.0)),
                ),
                (
                    "transmission_dispersion_abbe_number",
                    number(surface.dispersion.max(1.0e-3).recip()),
                ),
                ("emission_luminance", number(1.0)),
                ("emission_color", color(emission)),
            ];
            let definition = "ND_open_pbr_surface_surfaceshader";
            let nodes = vec![node("surface", definition, &inputs)];
            let paint = edit.add_material(material("paint", nodes, "out")).unwrap();
            edit.set_object_materials(object, vec![Some(paint)])
                .unwrap();
        }
        for light in lights {
            edit.add_light(light).unwrap();
        }
        edit.commit().unwrap();
        Self { scene, camera }
    }

    pub(super) fn target(&self, options: Options) -> RenderTarget {
        let mut target = RenderTarget::new(self.camera);
        target.film.resolution = [WIDTH, HEIGHT].map(count);
        target.kernel = PathTracingSettings {
            color: options.color,
            max_depth: options.max_depth,
        }
        .into();
        target.sampling.samples = count(options.samples);
        target.sampling.seed = options.seed;
        target
    }

    pub(super) fn trace(&self, context: &GpuContext, options: Options) -> Vec<[f64; 3]> {
        self.trace_in(context, options, None)
    }

    pub(super) fn trace_with(
        &self,
        context: &GpuContext,
        options: Options,
        kernel: &KernelSource,
    ) -> Vec<[f64; 3]> {
        self.trace_in(context, options, Some(kernel))
    }

    fn trace_in(
        &self,
        context: &GpuContext,
        options: Options,
        kernel: Option<&KernelSource>,
    ) -> Vec<[f64; 3]> {
        let target = self.target(options);
        let mut render = Render::new(context, &self.scene, &target, &NodeLibrary::new()).unwrap();
        match &mut render.accumulation.as_mut().unwrap().source {
            Source::Paths { module, tracer } => {
                if let Some(kernel) = kernel {
                    *module = context.load_kernel(kernel, None).unwrap();
                }
                tracer.techniques = options.techniques;
            }
            Source::View { .. } => panic!("the kernel is the debug kernel"),
        }
        while render.render_pass(&CancelToken::new()).unwrap() != PassStatus::Finished {}
        let colors = render.read_image().unwrap().colors.unwrap();
        assert_eq!(colors.path_tracing.unwrap().color, options.color);
        colors.pixels.iter().map(to_color).collect()
    }
}

pub(super) fn to_color(&[red, green, blue, _]: &[u32; 4]) -> [f64; 3] {
    [red, green, blue].map(|bits| f64::from(f32::from_bits(bits)))
}

pub(super) fn bits(color: [f64; 3]) -> [u64; 3] {
    color.map(f64::to_bits)
}

pub(super) fn light(shape: LightShape, matrix: Affine3, color: Rgb, scale: f32) -> Light {
    Light {
        name: "lamp".into(),
        transform: Transform::new(matrix).unwrap(),
        shape,
        emission: Emission {
            color,
            scale,
            temperature_kelvin: None,
            normalization: Normalization::None,
        },
    }
}

pub(super) fn sky(scale: f32) -> Light {
    let shape = LightShape::Distant {
        angle_degrees: 360.0,
    };
    light(shape, TURNED, WHITE, scale)
}

pub(super) fn dome(image: Option<Image>, matrix: Affine3, color: Rgb) -> Light {
    light(LightShape::Dome { image }, matrix, color, 1.0)
}

pub(super) fn square(size: f32) -> Mesh {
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

#[expect(
    clippy::cast_possible_truncation,
    reason = "the points of a mesh are in single precision"
)]
pub(super) fn skewed_box(size: f64) -> Mesh {
    cube(|[x, y, z]| {
        let skewed = [x + 0.3 * y, y - 0.2 * z, z + 0.1 * x];
        [0, 1, 2].map(|row| {
            let axes = [TURNED.x_axis, TURNED.y_axis, TURNED.z_axis];
            let place: f64 = axes
                .iter()
                .zip(skewed)
                .map(|(axis, by)| axis[row] * by)
                .sum();
            (size * place) as f32
        })
    })
}

pub(super) fn mean_and_error(values: impl ExactSizeIterator<Item = f64> + Clone) -> [f64; 2] {
    let count = f64::from(u32::try_from(values.len()).unwrap());
    let mean = values.clone().sum::<f64>() / count;
    let squares: f64 = values.map(|value| (value - mean).powi(2)).sum();
    [mean, (squares / (count * (count - 1.0))).sqrt()]
}

pub(super) fn assert_mean(name: &str, pixels: &[[f64; 3]], expected: [f64; 3], tolerance: f64) {
    for (axis, expected) in expected.into_iter().enumerate() {
        let [mean, error] = mean_and_error(pixels.iter().map(|pixel| pixel[axis]));
        println!("{name}: {mean} +- {error} for {expected}");
        assert!(
            error < 0.01 * expected,
            "{name}: the image has too much noise"
        );
        assert!(
            (mean - expected).abs() <= LARGEST_DEVIATION * error + tolerance * expected,
            "{name}: {mean} +- {error}, not {expected}"
        );
    }
}

pub(super) fn values(color: Rgb, factor: f64) -> [f64; 3] {
    [color.r, color.g, color.b].map(|value| factor * f64::from(value))
}

pub(super) fn upsampling_error(color: ColorMode) -> f64 {
    match color {
        ColorMode::Rgb => 1.0e-5,
        ColorMode::Spectral { .. } => UPSAMPLING_ERROR,
    }
}

pub(super) fn assert_same_light(
    name: &str,
    both: &[[f64; 3]],
    alone: &[[f64; 3]],
    most_noise: f64,
) {
    for axis in 0..3 {
        let [mean, _] = mean_and_error(both.iter().map(|pixel| pixel[axis]));
        let differences = both.iter().zip(alone);
        let [difference, error] =
            mean_and_error(differences.map(|(both, alone)| both[axis] - alone[axis]));
        println!("{name}: {mean}, {difference} +- {error}");
        assert!(error < most_noise * mean, "{name}: too much noise");
        assert!(
            difference.abs() < LARGEST_DEVIATION * error,
            "{name}: {difference} +- {error} of {mean}"
        );
    }
}
