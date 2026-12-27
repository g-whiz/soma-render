use std::f64::consts::PI;

use crate::math::{cross, dot, scaled, unit};

const ACROSS: usize = 16;
const BINS: usize = ACROSS * ACROSS;
const POINTS_ACROSS: usize = 32;
const COUNT: usize = BINS * POINTS_ACROSS * POINTS_ACROSS;
const FEWEST_PER_BIN: f64 = 10.0;

struct Cone {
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
    fn new(axis: [f64; 3], haversine: f64) -> Self {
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

    fn directions(&self) -> Vec<[f32; 4]> {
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

    fn bin(&self, direction: [f64; 3]) -> Option<usize> {
        let [x, y, z] = self.frame;
        let chord = between(z, direction);
        let height = 0.25 * dot(chord, chord) / self.haversine;
        let angle = dot(direction, y).atan2(dot(direction, x)) / (2.0 * PI);
        (height < 1.0).then(|| ACROSS * cell(height) + cell(angle.rem_euclid(1.0)))
    }

    fn chances(&self, densities: &[f32]) -> Vec<f64> {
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

fn count(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap())
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the place is from 0 to 1, so the cell is a small number"
)]
fn cell(place: f64) -> usize {
    ((place * count(ACROSS)) as usize).min(ACROSS - 1)
}

fn largest_chi_squared(degrees_of_freedom: f64) -> f64 {
    const ONE_IN_A_MILLION: f64 = 4.753;
    let spread = 2.0 / (9.0 * degrees_of_freedom);
    degrees_of_freedom * (1.0 - spread + ONE_IN_A_MILLION * spread.sqrt()).powi(3)
}

fn check_counts(name: &str, counts: &[u32], chances: &[f64]) {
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

fn check_density(name: &str, cone: &Cone, directions: &[[f64; 3]], densities: &[f32]) {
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

    use super::{COUNT, Cone, between, check_counts, check_density, count, scaled, sum};
    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Affine3, Rgb, dot};
    use crate::render::light::{LightBuffers, LightTable};
    use crate::render::spectrum::SpectrumRecord;
    use crate::render::testing::{camera, context, memory, scene};
    use crate::render::{ColorMode, WavelengthCount};
    use crate::scene::{Emission, Light, LightShape, Normalization, Transform};

    const LIGHTS: KernelSource = KernelSource {
        file: "light.slang",
        body: r#"
import soma.random;

struct ProbeInputs
{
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

ParameterBlock<LightTable> lights;
ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void sampleLight(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float3 position = inputs.position;
    UniformLights<SceneColor> sampler = { lights };
    uint4 random = randomBits(index, 0, 1, 1);
    uint4 others = randomBits(index, 0, 0, 1);
    SceneColor.Domain domain = SceneColor.sampleDomain(unitNumbers(others).x);

    LightSample<SceneColor> sample = sampler.sample(inputs.light, position, random, domain);
    LightHit hit = sampler.intersect(inputs.light, position, sample.incoming);
    outputs.samples[index] = float4(sample.incoming, sample.pdf);
    outputs.checks[index] = float4(
        sample.distance,
        hit.isFound ? hit.distance : -1.0,
        sampler.pdf(inputs.light, position, sample.incoming),
        sample.isDelta ? 1.0 : 0.0);
    float3 value = SceneColor.toWorkingRgb(sample.value, domain);
    outputs.values[index] = float4(value, float(sampler.choose(position, others.y)));
    outputs.densities[index] =
        sampler.pdf(inputs.light, position, inputs.directions[index].xyz);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void chooseEnds(uint3 thread : SV_DispatchThreadID)
{
    UniformLights<SceneColor> sampler = { lights };
    outputs.values[0] = float4(
        float(sampler.choose(inputs.position, 0)),
        float(sampler.choose(inputs.position, 0xffffffff)),
        sampler.choicePdf(0, inputs.position),
        0.0);
}
"#,
        color: None,
    };

    const ROUNDING: f64 = 1.0 / 16_777_216.0;
    const BSDFS: KernelSource = KernelSource {
        file: "bsdf.slang",
        body: r#"
import soma.random;

struct ProbeInputs
{
    SpectrumRecord albedo;
    SpectrumRecord white;
    float3 outgoing;
    StructuredBuffer<float4> directions;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> samples;
    RWStructuredBuffer<float4> weights;
    RWStructuredBuffer<float4> values;
    RWStructuredBuffer<float4> differences;
    RWStructuredBuffer<float> densities;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void sampleBsdf(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float4 random = randomNumbers(index, 0, RandomDimension.Direction, 1);
    float4 others = randomNumbers(index, 0, RandomDimension.Camera, 1);
    SceneColor.Domain domain = SceneColor.sampleDomain(others.x);
    SceneColor white = SceneColor.evaluate(inputs.white, domain);
    Diffuse<SceneColor> bsdf = { SceneColor.evaluate(inputs.albedo, domain) };

    BsdfSample<SceneColor> sample = bsdf.sample(inputs.outgoing, random);
    SceneColor weight = sample.value.dividedBy(sample.pdf);
    SceneColor value = bsdf.evaluate(inputs.outgoing, sample.incoming);
    SceneColor density = bsdf.pdf(inputs.outgoing, sample.incoming);
    outputs.samples[index] = float4(sample.incoming, sample.pdf.hero());
    bool isSpecial = sample.isDelta || sample.isDispersive;
    outputs.weights[index] =
        float4(SceneColor.toWorkingRgb(weight.times(white), domain), isSpecial ? 1.0 : 0.0);
    outputs.differences[index] = float4(
        value.plus(sample.value.scaled(-1.0)).largest(),
                sample.value.plus(value.scaled(-1.0)).largest(),
        density.plus(sample.pdf.scaled(-1.0)).largest(),
        sample.pdf.plus(density.scaled(-1.0)).largest());

    float3 direction = inputs.directions[index].xyz;
    value = bsdf.evaluate(inputs.outgoing, direction);
    outputs.values[index] =
        float4(SceneColor.toWorkingRgb(value.times(white), domain), 0.0);
    outputs.densities[index] = bsdf.pdf(inputs.outgoing, direction).hero();
}
"#,
        color: None,
    };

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

    fn upload(context: &GpuContext, shapes: &[LightShape]) -> LightBuffers {
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for shape in shapes {
            edit.add_light(light(shape.clone())).unwrap();
        }
        edit.commit().unwrap();
        let table = LightTable::new(&scene, [0.0; 3]).unwrap();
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
                let lights = upload(&context, std::slice::from_ref(shape));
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
                let lights = upload(&context, std::slice::from_ref(shape));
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
        let lights = upload(&context, &[LightShape::Distant { angle_degrees: 0.0 }]);
        let directions = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        for color in colors() {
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
            let lights = upload(&context, &vec![RECT; size]);
            let probe = (0, at(0.0, 0.0, -1.0));
            let found = run(
                &context,
                &module,
                "sampleLight",
                &lights,
                probe,
                &directions,
            );
            let mut counts = vec![0; size];
            for value in &found.values {
                let chosen =
                    (0..size).find(|&light| (count(light) - f64::from(value[3])).abs() < 0.5);
                counts[chosen.unwrap()] += 1;
            }
            check_counts(
                &format!("{size} lights"),
                &counts,
                &vec![1.0 / count(size); size],
            );

            let found = run(&context, &module, "chooseEnds", &lights, probe, &directions);
            let [first, last, chance, _] = found.values[0].map(f64::from);
            assert_eq!((first, last), (0.0, count(size) - 1.0));
            assert!((chance * count(size) - 1.0).abs() < 1.0e-6);
        }
    }

    #[test]
    fn gpu_diffuse_samples_follow_their_density() {
        let context = context();
        let device = context.device();
        let cone = Cone::new([0.0, 0.0, 1.0], 1.0);
        let directions = Buffer::from_slice(device, &cone.directions()).unwrap();
        let albedo = SpectrumRecord::reflectance(COLOR).unwrap();
        let one = Rgb {
            r: 1.0,
            g: 1.0,
            b: 1.0,
        };
        let white = SpectrumRecord::emission(one, None).unwrap();
        for color in colors() {
            let module = context.load_kernel(&in_color(&BSDFS, color), None).unwrap();
            for outgoing in [[0.0_f32, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, -0.96, 0.28]] {
                let zeroed = || Buffer::<[f32; 4]>::zeroed(device, COUNT).unwrap();
                let [samples, weights, values, differences] =
                    [zeroed(), zeroed(), zeroed(), zeroed()];
                let densities = Buffer::<f32>::zeroed(device, COUNT).unwrap();
                module
                    .kernel("sampleBsdf")
                    .unwrap()
                    .call()
                    .set("inputs.albedo.coefficients", albedo.coefficients)
                    .set("inputs.albedo.rgb", albedo.rgb)
                    .set("inputs.white.coefficients", white.coefficients)
                    .set("inputs.white.rgb", white.rgb)
                    .set("inputs.outgoing", outgoing)
                    .bind("inputs.directions", &directions)
                    .bind("outputs.samples", &samples)
                    .bind("outputs.weights", &weights)
                    .bind("outputs.values", &values)
                    .bind("outputs.differences", &differences)
                    .bind("outputs.densities", &densities)
                    .dispatch([u32::try_from(COUNT).unwrap(), 1, 1])
                    .unwrap();

                let name = format!("diffuse from {outgoing:?}, {color:?}");
                let densities = densities.read().unwrap();
                let samples = samples.read().unwrap();
                let incoming: Vec<_> = samples.iter().map(direction).collect();
                check_density(&name, &cone, &incoming, &densities);
                assert!(
                    samples.iter().all(|it| it[2] >= 0.0 && it[3] >= 0.0),
                    "{name}"
                );
                let differences = differences.read().unwrap();
                let differences = differences.as_flattened().iter().copied();
                let largest = differences.fold(0.0_f32, |largest, it| largest.max(it.abs()));
                println!("{name}: sample differs by at most {largest:e}");
                assert!(f64::from(largest) <= ROUNDING, "{name}: {largest:e}");

                let integral = mean(&values.read().unwrap(), 4.0 * PI);
                let weights = weights.read().unwrap();
                assert!(weights.iter().all(|it| it[3] == 0.0), "{name}");
                let weight = mean(&weights, 1.0);
                println!("{name}: albedo {integral:?} and {weight:?}");
                for axis in 0..3 {
                    let expected = f64::from([COLOR.r, COLOR.g, COLOR.b][axis]);
                    assert!((integral[axis] - expected).abs() < 0.01, "{name}");
                    assert!((weight[axis] - expected).abs() < 0.01, "{name}");
                }
            }
        }
    }
}
