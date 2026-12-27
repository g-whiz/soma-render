use std::f64::consts::PI;

use crate::math::{cross, dot, scaled, unit};

const ACROSS: usize = 16;
const BINS: usize = ACROSS * ACROSS;
const POINTS_ACROSS: usize = 32;
pub(super) const COUNT: usize = BINS * POINTS_ACROSS * POINTS_ACROSS;
const FEWEST_PER_BIN: f64 = 10.0;

pub(super) struct Cone {
    frame: [[f64; 3]; 3],
    haversine: f64,
}

fn sum(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|axis| a[axis] + b[axis])
}

fn between(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    sum(to, scaled(from, -1.0))
}

impl Cone {
    pub(super) fn new(axis: [f64; 3], haversine: f64) -> Self {
        let axis = unit(axis);
        let beside = if axis[0].abs() < 0.5 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let x = unit(cross(beside, axis));
        Self {
            frame: [x, cross(axis, x), axis],
            haversine,
        }
    }

    pub(super) fn directions(&self) -> Vec<[f32; 4]> {
        let across = ACROSS * POINTS_ACROSS;
        let place = |index: usize| (count(index) + 0.5) / count(across);
        let direction = |index: usize| {
            let height = self.haversine * place(index / across);
            let radius = 2.0 * (height * (1.0 - height)).sqrt();
            let (sine, cosine) = (2.0 * PI * place(index % across)).sin_cos();
            let [x, y, z] = self.frame;
            let flat = sum(scaled(x, radius * cosine), scaled(y, radius * sine));
            let [x, y, z] = sum(flat, scaled(z, 1.0 - 2.0 * height)).map(super::grid::round);
            [x, y, z, 0.0]
        };
        (0..COUNT).map(direction).collect()
    }

    pub(super) fn bin(&self, direction: [f64; 3]) -> Option<usize> {
        let [x, y, z] = self.frame;
        let chord = between(z, direction);
        let height = 0.25 * dot(chord, chord) / self.haversine;
        let angle = dot(direction, y).atan2(dot(direction, x)) / (2.0 * PI);
        (height < 1.0).then(|| ACROSS * cell(height) + cell(angle.rem_euclid(1.0)))
    }

    pub(super) fn chances(&self, densities: &[f32]) -> Vec<f64> {
        let solid_angle = 4.0 * PI * self.haversine / count(COUNT);
        let mut chances = vec![0.0; BINS];
        for (index, &density) in densities.iter().enumerate() {
            let row = index / (ACROSS * POINTS_ACROSS) / POINTS_ACROSS;
            let column = index % (ACROSS * POINTS_ACROSS) / POINTS_ACROSS;
            chances[ACROSS * row + column] += f64::from(density) * solid_angle;
        }
        chances
    }
}

pub(super) fn count(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "every value is positive and at most a few thousand"
)]
fn whole(value: f64) -> usize {
    value as usize
}

fn cell(place: f64) -> usize {
    whole(place * count(ACROSS)).min(ACROSS - 1)
}

fn largest_chi_squared(degrees_of_freedom: f64) -> f64 {
    const ONE_IN_A_MILLION: f64 = 4.753;
    let spread = 2.0 / (9.0 * degrees_of_freedom);
    degrees_of_freedom * (1.0 - spread + ONE_IN_A_MILLION * spread.sqrt()).powi(3)
}

pub(super) fn check_counts(name: &str, counts: &[u32], chances: &[f64]) {
    let total: f64 = counts.iter().copied().map(f64::from).sum();
    let mut chi_squared = 0.0;
    let mut kept = 0;
    let mut rest = (0.0, 0.0);
    for (&found, &chance) in counts.iter().zip(chances) {
        let expected = chance * total;
        if expected < FEWEST_PER_BIN {
            rest = (rest.0 + f64::from(found), rest.1 + expected);
        } else {
            chi_squared += (f64::from(found) - expected).powi(2) / expected;
            kept += 1;
        }
    }
    let limit = largest_chi_squared(count(kept - 1).max(1.0));
    println!(
        "{name}: chi squared {chi_squared:.1} of at most {limit:.1} in {kept} bins, {} beside {:.1}",
        rest.0, rest.1
    );
    assert!(chi_squared < limit, "{name}");
    assert!(
        (rest.0 - rest.1).abs() <= FEWEST_PER_BIN + 5.0 * rest.1.sqrt(),
        "{name}: {rest:?}"
    );
}

pub(super) fn check_density(name: &str, cone: &Cone, directions: &[[f64; 3]], densities: &[f32]) {
    let chances = cone.chances(densities);
    let integral: f64 = chances.iter().sum();
    println!("{name}: the density integrates to {integral}");
    assert!((integral - 1.0).abs() < 2.0e-3, "{name}: {integral}");
    let mut counts = vec![0; BINS];
    for &direction in directions {
        let bin = cone.bin(direction);
        counts[bin.unwrap_or_else(|| panic!("{name}: {direction:?} is not in the cone"))] += 1;
    }
    check_counts(name, &counts, &chances);
}

#[test]
fn check_counts_rejects_a_small_difference_of_two_distributions() {
    let even = vec![1.0 / count(BINS); BINS];
    let counts = |change: u32| -> Vec<u32> {
        let bins = u32::try_from(BINS).unwrap();
        (0..bins)
            .map(|bin| {
                if bin % 2 == 0 {
                    1000 + change
                } else {
                    1000 - change
                }
            })
            .collect()
    };
    check_counts("equal", &counts(10), &even);
    let result = std::panic::catch_unwind(|| check_counts("different", &counts(50), &even));
    assert!(result.is_err());
}

mod gpu {
    use std::f64::consts::PI;

    use slango::{Buffer, Module};

    use super::{COUNT, Cone, between, check_counts, check_density, count, scaled, sum, whole};
    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Affine3, Rgb, dot};
    use crate::render::light::{LightBuffers, LightTable};
    use crate::render::material::grey;
    use crate::render::testing::{SkyReference, camera, context, memory, scene, sky_image};
    use crate::render::{ColorMode, WavelengthCount};
    use crate::scene::{Emission, Light, LightShape, Normalization, Transform};

    const LIGHTS: KernelSource = KernelSource {
        file: "light.slang",
        body: r#"
import soma.random;

static const SampleId SAMPLE = { 0, 1, 0 };

struct ProbeInputs
{
    ConstantBuffer<LightTable> lights;
    float3 position;
    uint light;
    StructuredBuffer<float4> directions;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> samples;
    RWStructuredBuffer<float4> checks;
    RWStructuredBuffer<float4> values;
    RWStructuredBuffer<float> densities;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void sampleLight(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float3 position = inputs.position;
    UniformLights<SceneColor> sampler = { inputs.lights };
    uint4 random = randomBits(index, SAMPLE, RandomSet.Light, 0);
    uint4 others = randomBits(index, SAMPLE, RandomSet.Camera, 0);
    SceneColor.Domain domain = SceneColor.sampleDomain(unitNumbers(others).x);

    LightSample sample = sampler.sample(inputs.light, position, random);
    LightHit hit = sampler.intersect(inputs.light, position, sample.incoming);
    outputs.samples[index] = float4(sample.incoming, sample.pdf);
    outputs.checks[index] = float4(
        sample.distance,
        hit.isFound ? hit.distance : -1.0,
        sampler.pdf(inputs.light, position, sample.incoming),
        sample.isDelta ? 1.0 : 0.0);
    SceneColor emission = sampler.emission(inputs.light, sample.incoming, domain);
    float3 value = sample.pdf > 0.0 ? SceneColor.toWorkingRgb(emission, domain) : 0.0;
    uint light = sampler.choose(position, others.y);
    outputs.values[index] = float4(value, float(light) + float(others.y >> 20) / 4096.0);
    outputs.densities[index] =
        sampler.pdf(inputs.light, position, inputs.directions[index].xyz);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void chooseEnds(uint3 thread : SV_DispatchThreadID)
{
    UniformLights<SceneColor> sampler = { inputs.lights };
    uint lowest = 0;
    uint highest = 0xffffffff;
    outputs.values[0] = float4(
        float(sampler.choose(inputs.position, lowest)),
        float(sampler.choose(inputs.position, highest)),
        sampler.choicePdf(0, inputs.position),
        0.0);
    outputs.values[1] = unitNumbers(uint4(lowest, highest, 0, 0));
}
"#,
        color: None,
    };

    const ROUNDING: f64 = 1.0 / 16_777_216.0;

    const COLOR: Rgb = Rgb {
        r: 0.75,
        g: 0.5,
        b: 0.125,
    };
    const RADIANCE: [f64; 3] = [6.0, 4.0, 1.0];

    const MATRIX: Affine3 = Affine3 {
        x_axis: [0.0, 0.6, 0.8],
        y_axis: [0.0, -0.8, 0.6],
        z_axis: [1.0, 0.0, 0.0],
        translation: [3.0, -2.0, 5.0],
    };

    fn light(shape: LightShape) -> Light {
        Light {
            name: "light".into(),
            transform: Transform::new(MATRIX).unwrap(),
            shape,
            emission: Emission {
                color: COLOR,
                scale: 8.0,
                temperature_kelvin: None,
                normalization: Normalization::None,
            },
        }
    }

    fn upload(context: &GpuContext, shapes: &[LightShape], color: ColorMode) -> LightBuffers {
        upload_lights(context, shapes.iter().cloned().map(light), color)
    }

    fn upload_lights(
        context: &GpuContext,
        lights: impl IntoIterator<Item = Light>,
        color: ColorMode,
    ) -> LightBuffers {
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for light in lights {
            edit.add_light(light).unwrap();
        }
        edit.commit().unwrap();
        let table = LightTable::new(&scene, [0.0; 3], color).unwrap();
        table.upload(&memory(context)).unwrap()
    }

    fn at(x: f64, y: f64, z: f64) -> [f64; 3] {
        let axes = [(MATRIX.x_axis, x), (MATRIX.y_axis, y), (MATRIX.z_axis, z)];
        axes.into_iter()
            .fold(MATRIX.translation, |place, (axis, length)| {
                sum(place, scaled(axis, length))
            })
    }

    struct Found {
        samples: Vec<[f32; 4]>,
        checks: Vec<[f32; 4]>,
        values: Vec<[f32; 4]>,
        densities: Vec<f32>,
    }

    fn direction(sample: &[f32; 4]) -> [f64; 3] {
        [sample[0], sample[1], sample[2]].map(f64::from)
    }

    fn run(
        context: &GpuContext,
        module: &Module,
        entry_point: &str,
        lights: &LightBuffers,
        (light, position): (u32, [f64; 3]),
        directions: &[[f32; 4]],
    ) -> Found {
        let device = context.device();
        let zeroed = || Buffer::<[f32; 4]>::zeroed(device, COUNT).unwrap();
        let [samples, checks, values] = [zeroed(), zeroed(), zeroed()];
        let densities = Buffer::<f32>::zeroed(device, COUNT).unwrap();
        let directions = Buffer::from_slice(device, directions).unwrap();
        let groups = if entry_point == "sampleLight" {
            COUNT
        } else {
            1
        };
        let mut call = module.kernel(entry_point).unwrap().call();
        lights.bind(&mut call);
        call.set("inputs.position", position.map(crate::render::grid::round))
            .set("inputs.light", light)
            .bind("inputs.directions", &directions)
            .bind("outputs.samples", &samples)
            .bind("outputs.checks", &checks)
            .bind("outputs.values", &values)
            .bind("outputs.densities", &densities)
            .dispatch([u32::try_from(groups).unwrap(), 1, 1])
            .unwrap();
        Found {
            samples: samples.read().unwrap(),
            checks: checks.read().unwrap(),
            values: values.read().unwrap(),
            densities: densities.read().unwrap(),
        }
    }

    fn in_color(kernel: &KernelSource, color: ColorMode) -> KernelSource {
        KernelSource {
            color: Some(color),
            ..*kernel
        }
    }

    fn colors() -> [ColorMode; 2] {
        let wavelengths = WavelengthCount::new(4).unwrap();
        [ColorMode::Rgb, ColorMode::Spectral { wavelengths }]
    }

    fn mean(values: &[[f32; 4]], factor: f64) -> [f64; 3] {
        [0, 1, 2].map(|axis| {
            let sum: f64 = values.iter().map(|it| f64::from(it[axis])).sum();
            factor * sum / count(COUNT)
        })
    }

    fn assert_radiance(name: &str, found: &Found, tolerance: f64) {
        for (found, expected) in mean(&found.values, 1.0).into_iter().zip(RADIANCE) {
            let error = (found - expected).abs();
            assert!(
                error < tolerance * RADIANCE[0],
                "{name}: {found} for {expected}"
            );
        }
    }

    const SMALL: LightShape = LightShape::Sphere { radius: 0.02 };
    const BALL: LightShape = LightShape::Sphere { radius: 1.5 };
    const RECT: LightShape = LightShape::Rect {
        width: 2.0,
        height: 0.5,
    };

    fn assert_on_light(
        name: &str,
        shape: &LightShape,
        position: [f64; 3],
        (sample, check): (&[f32; 4], &[f32; 4]),
    ) {
        if matches!(shape, LightShape::Distant { .. }) {
            assert_eq!(check[0], f32::MAX);
            return;
        }
        let distance = f64::from(check[0]);
        let from_center = between(MATRIX.translation, position);
        let place = sum(from_center, scaled(direction(sample), distance));
        let [x, y, z] = [MATRIX.x_axis, MATRIX.y_axis, MATRIX.z_axis].map(|axis| dot(place, axis));
        let largest_error = 1.0e-6 * (dot(from_center, from_center).sqrt() + 1.0);
        let error = match shape {
            LightShape::Rect { width, height } => {
                let beside = |place: f64, size: f32| (place.abs() - 0.5 * f64::from(size)).max(0.0);
                z.abs().max(beside(x, *width)).max(beside(y, *height))
            }
            LightShape::Sphere { radius } => {
                assert!(
                    dot(direction(sample), place) <= largest_error,
                    "{name}: the far side"
                );
                (dot(place, place).sqrt() - f64::from(*radius)).abs()
            }
            _ => 0.0,
        };

        assert!(
            error < largest_error,
            "{name}: {place:?} is not on the light"
        );
    }

    #[test]
    fn gpu_light_samples_follow_their_density() {
        let context = context();
        let towards_light = |from: [f64; 3]| between(from, MATRIX.translation);
        let from =
            |place: [f64; 3], haversine: f64| (place, Cone::new(towards_light(place), haversine));
        let distant = |angle_degrees: f32| {
            let half = 0.5 * f64::from(angle_degrees).to_radians();
            let haversine = (0.5 * half).sin().powi(2);
            let cone = Cone::new(MATRIX.z_axis, (1.3 * haversine).min(1.0));
            (
                LightShape::Distant { angle_degrees },
                (at(4.0, 5.0, 6.0), cone),
            )
        };
        let cases = [
            ("sphere", (BALL, from(at(1.0, -2.0, 2.0), 0.08))),
            ("touching sphere", (BALL, from(at(0.0, 0.0, 1.5001), 0.6))),
            ("small sphere", (SMALL, from(at(30.0, 40.0, 0.0), 6.0e-8))),
            ("rectangle", (RECT, from(at(0.5, 0.0, -1.5), 0.2))),
            (
                "rectangle from the side",
                (RECT, from(at(2.0, 0.4, -1.0), 0.08)),
            ),
            ("close rectangle", (RECT, from(at(0.0, 0.0, -0.3), 0.4))),
            ("sun", distant(0.53)),
            ("wide sun", distant(120.0)),
            ("three quarters of the sky", distant(270.0)),
            ("whole sky", distant(360.0)),
        ];
        for color in colors() {
            let module = context
                .load_kernel(&in_color(&LIGHTS, color), None)
                .unwrap();
            for (name, (shape, (position, cone))) in &cases {
                let lights = upload(&context, std::slice::from_ref(shape), color);
                let directions = cone.directions();
                let probe = (0, *position);
                let found = run(
                    &context,
                    &module,
                    "sampleLight",
                    &lights,
                    probe,
                    &directions,
                );
                let name = format!("{name}, {color:?}");

                let mut missed = 0;
                let mut largest = [0.0_f32; 2];
                for (sample, check) in found.samples.iter().zip(&found.checks) {
                    let [distance, met_distance, density, is_delta] = *check;
                    assert_eq!(is_delta, 0.0);
                    if met_distance < 0.0 {
                        missed += 1;
                        continue;
                    }
                    largest[0] = largest[0].max((distance / met_distance - 1.0).abs());
                    largest[1] = largest[1].max((density / sample[3] - 1.0).abs());
                }
                println!("{name}: {missed} missed, errors {largest:?}");
                let share_at_the_rim = 8.0 * ROUNDING / cone.haversine.sqrt();
                assert!(
                    f64::from(missed) <= share_at_the_rim * count(COUNT),
                    "{name}"
                );
                assert!(largest.iter().all(|&it| it < 1.0e-5), "{name}: {largest:?}");
                for sample in found.samples.iter().zip(&found.checks) {
                    assert_on_light(&name, shape, *position, sample);
                }

                let sampled: Vec<_> = found.samples.iter().map(direction).collect();
                check_density(&name, cone, &sampled, &found.densities);
                assert_radiance(&name, &found, 0.01);
            }
        }
    }

    fn local(direction: [f64; 3]) -> [f64; 3] {
        [MATRIX.x_axis, MATRIX.y_axis, MATRIX.z_axis].map(|axis| dot(direction, axis))
    }

    type Sky = Box<dyn Fn(usize, usize) -> Rgb + Sync>;

    fn skies() -> [(&'static str, [usize; 2], Sky); 9] {
        let bright = |places: &'static [[usize; 2]], sky: f32| -> Sky {
            Box::new(move |column, row| {
                grey(if places.contains(&[column, row]) {
                    1000.0
                } else {
                    sky
                })
            })
        };
        [
            ("one bright texel", [16, 8], bright(&[[5, 2]], 0.0)),
            ("a bright texel in a sky", [16, 8], bright(&[[5, 2]], 1.0)),
            ("the top", [16, 8], bright(&[[3, 0]], 0.0)),
            ("the bottom", [16, 8], bright(&[[12, 7]], 0.0)),
            ("the left edge", [16, 8], bright(&[[0, 4]], 0.0)),
            ("the right edge", [16, 8], bright(&[[15, 3]], 0.0)),
            (
                "odd sizes",
                [7, 5],
                Box::new(|column, row| grey(crate::render::grid::round(count(3 + column + row)))),
            ),
            ("one texel", [1, 1], bright(&[], 1.0)),
            (
                "colours",
                [32, 16],
                Box::new(|column, row| Rgb {
                    r: crate::render::grid::round(count(column)),
                    g: crate::render::grid::round(count(row)),
                    b: crate::render::grid::round(count(column * row % 7)),
                }),
            ),
        ]
    }

    #[test]
    fn gpu_dome_samples_follow_the_image() {
        let context = context();
        let two_rows = (PI / 8.0).sin().powi(2);
        for color in colors() {
            let module = context
                .load_kernel(&in_color(&LIGHTS, color), None)
                .unwrap();
            for (name, size, texel) in &skies() {
                let cone = match *name {
                    "the top" => Cone::new(MATRIX.y_axis, two_rows),
                    "the bottom" => Cone::new(scaled(MATRIX.y_axis, -1.0), two_rows),
                    _ => Cone::new(MATRIX.y_axis, 1.0),
                };
                let directions = cone.directions();
                let sky = SkyReference {
                    size: *size,
                    color: texel,
                };
                let image = Some(sky.image());
                let other = Some(sky_image([3, 7], |column, _| {
                    grey(if column == 1 { 5.0 } else { 0.0 })
                }));
                let shapes = [other, image].map(|image| LightShape::Dome { image });
                let lights = upload(&context, &shapes, color);
                let probe = (1, at(1.0, 2.0, 3.0));
                let found = run(
                    &context,
                    &module,
                    "sampleLight",
                    &lights,
                    probe,
                    &directions,
                );
                let name = format!("{name}, {color:?}");

                let mut beside_an_edge = 0;
                let mut radiance = [0.0; 3];
                for ((sample, check), value) in
                    found.samples.iter().zip(&found.checks).zip(&found.values)
                {
                    let [distance, met_distance, density, is_delta] = *check;
                    assert_eq!(
                        [distance, met_distance, is_delta],
                        [f32::MAX, f32::MAX, 0.0]
                    );
                    assert!(sample[3] > 0.0);
                    if (density / sample[3] - 1.0).abs() > 1.0e-6 {
                        beside_an_edge += 1;
                    }
                    let towards = local(direction(sample));
                    let expected = sky.at(towards);
                    let across = towards[0].hypot(towards[2]);
                    let azimuth_error = 4.0 * ROUNDING / across.max(ROUNDING);
                    for axis in [0, 1, 2] {
                        let value = f64::from(value[axis]);
                        radiance[axis] += value / f64::from(sample[3]) / count(COUNT);
                        let expected = RADIANCE[axis] * expected[axis];
                        assert!(
                            color != ColorMode::Rgb
                                || (value - expected).abs()
                                    < (1.0e-5 + count(size[0]) * azimuth_error)
                                        * (expected + 6000.0),
                            "{name}: {value} for {expected}"
                        );
                    }
                }
                println!("{name}: {beside_an_edge} samples beside an edge");
                assert!(beside_an_edge < 50, "{name}");

                let sampled: Vec<_> = found.samples.iter().map(direction).collect();
                check_density(&name, &cone, &sampled, &found.densities);
                let is_grey = !name.starts_with("colours");
                if color == ColorMode::Rgb || is_grey {
                    let expected = sky.integral(|_| 1.0);
                    for axis in [0, 1, 2] {
                        let expected = RADIANCE[axis] * expected[axis];
                        let error = (radiance[axis] - expected).abs();
                        println!("{name}: {} for {expected}", radiance[axis]);
                        assert!(error < 0.01 * expected.max(1.0), "{name}");
                    }
                }
            }
        }
    }

    #[test]
    fn gpu_dome_samples_reach_the_poles_of_a_tall_image() {
        const ROWS: usize = 8192;
        let context = context();
        let module = context
            .load_kernel(&in_color(&LIGHTS, ColorMode::Rgb), None)
            .unwrap();
        let towards = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        for (bright, pole) in [(0, 1.0), (ROWS - 1, -1.0)] {
            let image = sky_image([1, ROWS], |_, row| {
                grey(if row == bright { 1.0 } else { 0.0 })
            });
            let dome = LightShape::Dome { image: Some(image) };
            let lights = upload(&context, &[dome], ColorMode::Rgb);
            let probe = (0, [0.0; 3]);
            let found = run(&context, &module, "sampleLight", &lights, probe, &towards);
            let height = PI / count(ROWS);
            let mut inner = 0;
            let mut beside_an_edge = 0;
            for (sample, check) in found.samples.iter().zip(&found.checks) {
                let direction = local(direction(sample));
                let across = direction[0].hypot(direction[2]);
                let angle = across.atan2(pole * direction[1]) / height;
                assert!(angle < 2.0 + 2.0e-3, "{pole}: {angle} rows from the pole");
                if angle < 1.0 {
                    inner += 1;
                }
                if (check[2] / sample[3] - 1.0).abs() > 1.0e-6 {
                    beside_an_edge += 1;
                }
            }
            let [near, far] = [7.0 / 8.0, 3.0 / 8.0];
            let expected = near / (near + far) * count(COUNT);
            println!("{pole}: {inner} near the pole for {expected}, {beside_an_edge} at an edge");
            assert!((f64::from(inner) - expected).abs() < 0.01 * expected);
            assert!(beside_an_edge < COUNT / 500);
        }
    }

    #[test]
    fn gpu_dome_has_a_density_exactly_at_its_poles() {
        const TOLERANCE: f64 = 1.0e-6;
        let context = context();
        let module = context
            .load_kernel(&in_color(&LIGHTS, ColorMode::Rgb), None)
            .unwrap();
        let image = sky_image([4, 2], |column, _| {
            grey(if column == 2 { 1.0 } else { 0.0 })
        });
        let dome = Light {
            transform: Transform::new(Affine3::IDENTITY).unwrap(),
            ..light(LightShape::Dome { image: Some(image) })
        };
        let lights = upload_lights(&context, [dome], ColorMode::Rgb);
        let mut directions = vec![[0.0, 1.0, 0.0, 0.0]; COUNT];
        directions[COUNT / 2..].fill([0.0, -1.0, 0.0, 0.0]);
        let probe = (0, [0.0; 3]);
        let found = run(
            &context,
            &module,
            "sampleLight",
            &lights,
            probe,
            &directions,
        );
        let [share_of_row, share_of_column] = [0.5, 0.75];
        let solid_angle = 2.0 * PI / 4.0;
        let expected = share_of_row * share_of_column / solid_angle;
        for density in found.densities {
            let error = (f64::from(density) / expected - 1.0).abs();
            assert!(error < TOLERANCE, "{density} for {expected}");
        }
    }

    #[test]
    fn gpu_light_that_does_not_reach_a_point_has_the_density_zero() {
        let context = context();
        let cases = [
            ("inside a sphere", BALL, at(0.3, 0.2, 1.4)),
            ("the centre of a sphere", BALL, MATRIX.translation),
            ("behind a rectangle", RECT, at(0.1, 0.1, 0.5)),
            ("in the plane of a rectangle", RECT, at(3.0, 0.0, 0.0)),
            ("on a rectangle", RECT, MATRIX.translation),
        ];
        let directions = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        for color in colors() {
            let module = context
                .load_kernel(&in_color(&LIGHTS, color), None)
                .unwrap();
            for (name, shape, position) in &cases {
                let lights = upload(&context, std::slice::from_ref(shape), color);
                let probe = (0, *position);
                let found = run(
                    &context,
                    &module,
                    "sampleLight",
                    &lights,
                    probe,
                    &directions,
                );
                for (sample, value) in found.samples.iter().zip(&found.values) {
                    assert_eq!((sample[3], &value[..3]), (0.0, &[0.0; 3][..]), "{name}");
                }
                assert!(found.densities.iter().all(|&it| it == 0.0), "{name}");
            }
        }
    }

    #[test]
    fn gpu_light_of_one_direction_gives_its_irradiance() {
        let context = context();
        let directions = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        for color in colors() {
            let lights = upload(
                &context,
                &[LightShape::Distant { angle_degrees: 0.0 }],
                color,
            );
            let module = context
                .load_kernel(&in_color(&LIGHTS, color), None)
                .unwrap();
            let probe = (0, at(1.0, 2.0, 3.0));
            let found = run(
                &context,
                &module,
                "sampleLight",
                &lights,
                probe,
                &directions,
            );
            for (sample, check) in found.samples.iter().zip(&found.checks) {
                assert_eq!(sample, &[1.0, 0.0, 0.0, 1.0]);
                assert_eq!(check, &[f32::MAX, -1.0, 0.0, 1.0]);
            }
            assert!(found.densities.iter().all(|&it| it == 0.0));
            assert_radiance("one direction", &found, 0.01);
        }
    }

    #[test]
    fn gpu_every_light_is_chosen_with_its_probability() {
        let context = context();
        let module = context
            .load_kernel(&in_color(&LIGHTS, ColorMode::Rgb), None)
            .unwrap();
        let directions = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        for size in [1, 3, 256, 1024] {
            let lights = upload(&context, &vec![RECT; size], ColorMode::Rgb);
            let probe = (0, at(0.0, 0.0, -1.0));
            let found = run(
                &context,
                &module,
                "sampleLight",
                &lights,
                probe,
                &directions,
            );
            let parts = 1024 / size.next_power_of_two();
            let mut counts = vec![0; size * parts];
            for value in &found.values {
                counts[whole(f64::from(value[3]) * count(parts))] += 1;
            }
            check_counts(
                &format!("{parts} parts of each of {size} lights"),
                &counts,
                &vec![1.0 / count(size * parts); size * parts],
            );

            let found = run(&context, &module, "chooseEnds", &lights, probe, &directions);
            let [first, last, chance, _] = found.values[0].map(f64::from);
            assert_eq!((first, last), (0.0, count(size) - 1.0));
            assert!((chance * count(size) - 1.0).abs() < 1.0e-6);
            let [lowest, highest, ..] = found.values[1].map(f64::from);
            assert_eq!(lowest, 0.0);
            assert!((1.0 - 1.0e-6..1.0).contains(&highest), "{highest}");
        }
    }
}
