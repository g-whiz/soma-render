use std::f64::consts::PI;

use super::albedo::SpecularAlbedo;
use super::albedo::reference::Lobe;
use crate::math::{dot, unit};

#[derive(Clone, Copy, Debug)]
pub(super) struct Surface {
    pub(super) base: [f32; 3],
    pub(super) tint: [f32; 3],
    pub(super) metalness: f32,
    pub(super) weight: f32,
    pub(super) roughness: f32,
    pub(super) ior: f32,
    pub(super) transmission: f32,
    pub(super) passed: [f32; 3],
    pub(super) depth: f32,
    pub(super) dispersion: f32,
}

pub(super) const WHITE: Surface = Surface {
    base: [1.0; 3],
    tint: [1.0; 3],
    metalness: 0.0,
    weight: 1.0,
    roughness: 0.3,
    ior: 1.5,
    transmission: 0.0,
    passed: [1.0; 3],
    depth: 0.0,
    dispersion: 0.0,
};

fn schlick(facing: f64, cosine: f64) -> f64 {
    facing + (1.0 - facing) * (1.0 - cosine).powi(5)
}

fn mean(values: [f64; 3]) -> f64 {
    values.iter().sum::<f64>() / 3.0
}

impl Surface {
    fn index_term(self) -> f64 {
        let [weight, ior] = [self.weight, self.ior].map(f64::from);
        let facing = ((1.0 - ior) / (1.0 + ior)).powi(2);
        (weight * facing).clamp(0.0, 1.0).sqrt()
    }

    pub(super) fn lobe(self) -> Lobe {
        let term = self.index_term();
        Lobe::new(self.roughness.into(), (1.0 + term) / (1.0 - term))
    }

    fn metal_reflectance(self, cosine: f64) -> [f64; 3] {
        const EDGE: f64 = 1.0 / 7.0;
        [0, 1, 2].map(|axis| {
            let [facing, tint] = [self.base[axis], self.tint[axis]].map(f64::from);
            let at_edge = schlick(facing, EDGE);
            let share = cosine * (1.0 - cosine).powi(6) / (EDGE * (1.0 - EDGE).powi(6));
            let whole = schlick(facing, cosine) - share * (at_edge - tint * at_edge);
            f64::from(self.weight) * whole
        })
    }

    fn metal_fresnel(self, cosine: f64) -> [f64; 3] {
        self.metal_reflectance(cosine)
            .map(|value| value.clamp(0.0, 1.0))
    }

    fn scattered_metal(self, missing: f64) -> [f64; 3] {
        const HALVES: u32 = 64;

        let mut mean = [0.0; 3];
        for step in 0..=2 * HALVES {
            let cosine = f64::from(step) / f64::from(2 * HALVES);
            let simpson = match step {
                0 => 1.0,
                step if step == 2 * HALVES => 1.0,
                step if step % 2 == 0 => 2.0,
                _ => 4.0,
            };
            let share = 2.0 * cosine * simpson / f64::from(6 * HALVES);
            let values = self.metal_reflectance(cosine);
            for (mean, value) in mean.iter_mut().zip(values) {
                *mean += share * value;
            }
        }
        mean.map(|mean| {
            let mean = mean.clamp(0.0, 1.0);
            mean * mean * (1.0 - missing) / (1.0 - mean * missing)
        })
    }

    fn metal_missing(self, table: &SpecularAlbedo, cosine: f64) -> f64 {
        1.0 - table.directional(cosine.min(1.0), self.roughness.into(), 1.0)
    }

    fn reflected(self, table: &SpecularAlbedo, cosine: f64) -> f64 {
        table.directional(cosine.min(1.0), self.roughness.into(), self.index_term())
    }

    pub(super) fn evaluate(
        self,
        table: &SpecularAlbedo,
        outgoing: [f64; 3],
        incoming: [f64; 3],
    ) -> [f64; 3] {
        let lobe = self.lobe();
        let normal = unit([0, 1, 2].map(|axis| outgoing[axis] + incoming[axis]));
        let cosine = dot(outgoing, normal);
        let microfacets = lobe.density_of_normals(normal[2])
            * lobe.joint_masking(outgoing[2], incoming[2])
            / (4.0 * outgoing[2]);
        let transmitted = [outgoing, incoming]
            .map(|direction| 1.0 - self.reflected(table, direction[2]))
            .iter()
            .product::<f64>()
            / table.diffuse_integral(self.roughness.into(), self.index_term());
        let metal = self.metal_fresnel(cosine);
        let mean_missing = table.diffuse_integral(self.roughness.into(), 1.0);
        let scattered = self.scattered_metal(mean_missing);
        let missing = self.metal_missing(table, outgoing[2])
            * self.metal_missing(table, incoming[2])
            / mean_missing;
        let metalness = f64::from(self.metalness);
        [0, 1, 2].map(|axis| {
            let [base, tint] = [self.base[axis], self.tint[axis]].map(f64::from);
            let dielectric =
                tint * lobe.fresnel(cosine) * microfacets + base * transmitted * incoming[2] / PI;
            (1.0 - metalness) * dielectric
                + metalness
                    * (metal[axis] * microfacets + scattered[axis] * missing * incoming[2] / PI)
        })
    }

    fn density(self, table: &SpecularAlbedo, outgoing: [f64; 3], incoming: [f64; 3]) -> f64 {
        let lobe = self.lobe();
        let normal = unit([0, 1, 2].map(|axis| outgoing[axis] + incoming[axis]));
        let metalness = f64::from(self.metalness);
        let reflected = self.reflected(table, outgoing[2]);
        let metal = if self.weight > 0.0 {
            mean(self.metal_fresnel(outgoing[2])).max(0.01)
        } else {
            0.0
        };
        let missing = self.metal_missing(table, outgoing[2]);
        let mean_missing = table.diffuse_integral(self.roughness.into(), 1.0);
        let scattered = mean(self.scattered_metal(mean_missing));
        let specular = metalness * metal * (1.0 - missing)
            + (1.0 - metalness) * mean(self.tint.map(f64::from)) * reflected;
        let diffuse = (1.0 - metalness) * mean(self.base.map(f64::from)) * (1.0 - reflected);
        let spread = (2.0 * lobe.width()).powi(2);
        let cosine = incoming[2];
        let near_horizon = cosine / (PI * (cosine * cosine + spread) * (1.0 + 1.0 / spread).ln());
        let scattered = metalness * scattered * missing;
        let visible = lobe.density_of_normals(normal[2]) * lobe.joint_masking(outgoing[2], 1.0)
            / (4.0 * outgoing[2]);
        (specular * visible + diffuse * cosine / PI + scattered * near_horizon)
            / (specular + diffuse + scattered)
    }
}

#[test]
fn metal_fresnel_has_the_colours_of_its_definition_and_needs_both_limits() {
    let metal = Surface {
        base: [1.0, 0.5, 0.0],
        tint: [0.25, 0.5, 0.0],
        ..WHITE
    };
    let facing = metal.metal_fresnel(1.0);
    assert_eq!(facing, [1.0, 0.5, 0.0]);
    let edge = metal.metal_fresnel(1.0 / 7.0);
    let expected = [0.25, 0.5 * schlick(0.5, 1.0 / 7.0), 0.0];
    for (found, expected) in edge.into_iter().zip(expected) {
        assert!((found - expected).abs() < 1.0e-12, "{found} for {expected}");
    }
    assert_eq!(metal.metal_fresnel(0.262)[2], 0.0);
    let strong = Surface {
        weight: 3.0,
        ..metal
    };
    assert_eq!(strong.metal_fresnel(1.0), [1.0, 1.0, 0.0]);
}

pub(super) const GOLD: Surface = Surface {
    base: [0.9, 0.6, 0.2],
    tint: [1.0, 0.9, 0.5],
    metalness: 1.0,
    ..WHITE
};

pub(super) const PLASTIC: Surface = Surface {
    base: [0.1, 0.4, 0.8],
    tint: [0.9, 1.0, 0.7],
    ..WHITE
};

pub(super) const LAMBERT: Surface = Surface {
    weight: 0.0,
    ..WHITE
};

mod gpu {
    use std::f64::consts::PI;

    use slango::{Buffer, Module};

    use super::{GOLD, LAMBERT, Lobe, PLASTIC, SpecularAlbedo, Surface, WHITE};
    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Rgb, dot, unit};
    use crate::render::ColorMode;
    use crate::render::albedo::AlbedoBuffers;
    use crate::render::grid::round;
    use crate::render::sampling_tests::{COUNT, Cone, check_counts, check_density, count};
    use crate::render::spectrum::SpectrumRecord;
    use crate::render::testing::{color_modes, context, memory};

    const LOBES: KernelSource = KernelSource {
        file: "open_pbr.slang",
        body: r#"
import soma.microfacet;
import soma.random;

static const SampleId SAMPLE = { 0, 1, 0 };

struct ProbeInputs
{
    ConstantBuffer<SpecularAlbedo> albedo;
    SpectrumRecord base;
    SpectrumRecord tint;
    float metalness;
    float weight;
    float roughness;
    float ior;
    StructuredBuffer<float4> outgoing;
    StructuredBuffer<float4> incoming;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> values;
    RWStructuredBuffer<float4> swapped;
    RWStructuredBuffer<float4> samples;
    RWStructuredBuffer<float> densities;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

OpenPbrBsdf<SceneColor> probed(SceneColor.Domain domain, float3 outgoing)
{
    SurfaceInputs<SceneColor> surface;
    surface.baseColor = SceneColor.evaluate(inputs.base, domain);
    surface.specularColor = SceneColor.evaluate(inputs.tint, domain);
    surface.metalness = inputs.metalness;
    surface.specularWeight = inputs.weight;
    surface.roughness = inputs.roughness;
    surface.ior = inputs.ior;
    surface.transmissionWeight = 0.0;
    surface.transmissionTint = SceneColor.constant(1.0);
    surface.interiorIndices = SceneColor.Indices.constant(inputs.ior);
    surface.isFront = true;
    return OpenPbrBsdf<SceneColor>.fromSurface(surface, inputs.albedo, outgoing);
}

float4 described(SceneColor color, SceneColor.Domain domain)
{
    return float4(SceneColor.toWorkingRgb(color, domain), color.hero());
}

[shader("compute")]
[numthreads(64, 1, 1)]
void evaluatePairs(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float others = randomNumbers(index, SAMPLE, RandomSet.Camera, 0).x;
    SceneColor.Domain domain = SceneColor.sampleDomain(others);
    float3 outgoing = inputs.outgoing[index].xyz;
    float3 incoming = inputs.incoming[index].xyz;
    OpenPbrBsdf<SceneColor> bsdf = probed(domain, outgoing);
    outputs.values[index] = described(bsdf.evaluate(incoming), domain);
    outputs.swapped[index] = described(probed(domain, incoming).evaluate(outgoing), domain);
    outputs.samples[index] = float4(
        SceneColor.evaluate(inputs.base, domain).hero(),
        SceneColor.evaluate(inputs.tint, domain).hero(),
        0.0,
        0.0);
    outputs.densities[index] = bsdf.pdf(incoming).hero();
}

[shader("compute")]
[numthreads(64, 1, 1)]
void drawSamples(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float4 random = randomNumbers(index, SAMPLE, RandomSet.Direction, 0);
    float others = randomNumbers(index, SAMPLE, RandomSet.Camera, 0).x;
    SceneColor.Domain domain = SceneColor.sampleDomain(others);
    OpenPbrBsdf<SceneColor> bsdf = probed(domain, inputs.outgoing[0].xyz);
    BsdfSample<SceneColor> sample = bsdf.sample(random);
    float density = sample.pdf.hero();
    outputs.samples[index] = float4(sample.incoming, density);
    outputs.values[index] = density > 0.0
        ? described(sample.value.scaled(1.0 / density), domain)
        : float4(0.0);
    SceneColor evaluated = bsdf.evaluate(sample.incoming);
    outputs.swapped[index] = float4(
        sample.pdf.mean() - density,
        bsdf.pdf(sample.incoming).hero() - density,
        evaluated.hero() - sample.value.hero(),
        sample.isDelta || sample.isDispersive ? 1.0 : 0.0);
    outputs.densities[index] = bsdf.pdf(inputs.incoming[index].xyz).hero();
}

[shader("compute")]
[numthreads(64, 1, 1)]
void drawMissing(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float4 random = randomNumbers(index, SAMPLE, RandomSet.Direction, 0);
    Microfacets microfacets = Microfacets.ofRoughness(inputs.roughness);
    float3 incoming = microfacets.sampleMissing(random.xy);
    outputs.samples[index] = float4(incoming, microfacets.missingDensity(incoming.z));
    outputs.densities[index] = microfacets.missingDensity(inputs.incoming[index].z);
}
"#,
        color: None,
    };

    const FIRST_ROUGHNESS_THAT_LOSES_LIGHT: f32 = 0.3;
    const ROUGHNESSES: [f32; 6] = [0.0, 0.1, 0.3, 0.5, 0.7, 1.0];

    const DARK: Surface = Surface {
        base: [1.0e-3; 3],
        metalness: 0.9,
        ..WHITE
    };

    struct Probe {
        context: GpuContext,
        table: SpecularAlbedo,
        buffers: AlbedoBuffers,
    }

    struct Found {
        values: Vec<[f32; 4]>,
        swapped: Vec<[f32; 4]>,
        samples: Vec<[f32; 4]>,
        densities: Vec<f32>,
    }

    impl Probe {
        fn new() -> Self {
            let context = context();
            let table = SpecularAlbedo::load(true);
            let buffers = table.upload(&memory(&context)).unwrap();
            Self {
                context,
                table,
                buffers,
            }
        }

        fn module(&self, color: ColorMode) -> Module {
            let kernel = KernelSource {
                color: Some(color),
                ..LOBES
            };
            self.context.load_kernel(&kernel, None).unwrap()
        }

        fn run(
            &self,
            module: &Module,
            entry_point: &str,
            surface: Surface,
            outgoing: &[[f32; 4]],
            incoming: &[[f32; 4]],
        ) -> Found {
            let device = self.context.device();
            let vectors = || Buffer::<[f32; 4]>::zeroed(device, incoming.len()).unwrap();
            let [values, swapped, samples] = [vectors(), vectors(), vectors()];
            let densities = Buffer::<f32>::zeroed(device, incoming.len()).unwrap();
            let [outgoing, directions] =
                [outgoing, incoming].map(|it| Buffer::from_slice(device, it).unwrap());
            let [base, tint] = [surface.base, surface.tint]
                .map(|[r, g, b]| SpectrumRecord::reflectance(Rgb { r, g, b }).unwrap());
            let mut call = module.kernel(entry_point).unwrap().call();
            self.buffers.bind(&mut call);
            call.set("inputs.base.coefficients", base.coefficients)
                .set("inputs.base.rgb", base.rgb)
                .set("inputs.tint.coefficients", tint.coefficients)
                .set("inputs.tint.rgb", tint.rgb)
                .set("inputs.metalness", surface.metalness)
                .set("inputs.weight", surface.weight)
                .set("inputs.roughness", surface.roughness)
                .set("inputs.ior", surface.ior)
                .bind("inputs.outgoing", &outgoing)
                .bind("inputs.incoming", &directions)
                .bind("outputs.values", &values)
                .bind("outputs.swapped", &swapped)
                .bind("outputs.samples", &samples)
                .bind("outputs.densities", &densities)
                .dispatch([u32::try_from(incoming.len()).unwrap(), 1, 1])
                .unwrap();
            Found {
                values: values.read().unwrap(),
                swapped: swapped.read().unwrap(),
                samples: samples.read().unwrap(),
                densities: densities.read().unwrap(),
            }
        }
    }

    fn roughnesses(color: ColorMode) -> &'static [f32] {
        if color == ColorMode::Rgb {
            &ROUGHNESSES
        } else {
            &[0.3, 1.0]
        }
    }

    fn outgoing_at(cosine: f64) -> [f64; 3] {
        let sine = (1.0 - cosine * cosine).sqrt();
        [0.8 * sine, -0.6 * sine, cosine]
    }

    fn rounded([x, y, z]: [f64; 3]) -> [f32; 4] {
        [round(x), round(y), round(z), 0.0]
    }

    fn wide([x, y, z, _]: [f32; 4]) -> [f64; 3] {
        [x, y, z].map(f64::from)
    }

    fn mirrored(direction: [f64; 3], normal: [f64; 3]) -> [f64; 3] {
        let along = 2.0 * dot(direction, normal);
        [0, 1, 2].map(|axis| along * normal[axis] - direction[axis])
    }

    fn pairs(width: f64) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
        const ACROSS: u32 = 24;
        let place = |index: u32, step: f64| (0.37 + f64::from(index) * step).fract();
        (0..ACROSS * ACROSS * 4)
            .map(|index| {
                let turn = |step| 2.0 * PI * place(index, step);
                let cosine = 0.02 + 0.98 * place(index, 0.754_877_666_2);
                let sine = (1.0 - cosine * cosine).sqrt();
                let (y, x) = turn(0.569_840_290_9).sin_cos();
                let outgoing = [sine * x, sine * y, cosine];
                let (y, x) = turn(0.382_170_561_3).sin_cos();
                let share = place(index, 0.219_743_807_1);
                let slope = if index % 2 == 0 {
                    width * (share / (1.0 - 0.95 * share)).sqrt()
                } else {
                    2.0 * share
                };
                let normal = unit([slope * x, slope * y, 1.0]);
                (outgoing, mirrored(outgoing, normal))
            })
            .filter(|(outgoing, incoming)| incoming[2] > 0.02 && dot(*outgoing, *incoming) > -0.999)
            .map(|(outgoing, incoming)| (rounded(outgoing), rounded(incoming)))
            .unzip()
    }

    #[test]
    fn gpu_lobes_match_the_formulas_and_are_reciprocal() {
        const TOLERANCE: f64 = 3.0e-5;
        const ROUNDING: f64 = 1.0 / 16_777_216.0;
        const SMALLEST_VALUE_BESIDE_FULL_REFLECTION: f64 = 0.5;

        let probe = Probe::new();
        let mixed = Surface {
            metalness: 0.4,
            weight: 0.7,
            ior: 1.8,
            ..GOLD
        };
        let strong = Surface {
            weight: 30.0,
            ..PLASTIC
        };
        let plain = Surface {
            weight: 0.0,
            ..PLASTIC
        };
        let grey = Surface {
            base: [0.5; 3],
            tint: [0.75; 3],
            ..mixed
        };
        for color in color_modes() {
            let module = probe.module(color);
            for (name, surface, smallest) in [
                ("metal", GOLD, SMALLEST_VALUE_BESIDE_FULL_REFLECTION),
                ("plastic", PLASTIC, 0.0),
                ("mixed", mixed, SMALLEST_VALUE_BESIDE_FULL_REFLECTION),
                ("strong", strong, SMALLEST_VALUE_BESIDE_FULL_REFLECTION),
                ("dark", DARK, SMALLEST_VALUE_BESIDE_FULL_REFLECTION),
                ("grey", grey, SMALLEST_VALUE_BESIDE_FULL_REFLECTION),
                ("plain", plain, 0.0),
            ] {
                for roughness in ROUGHNESSES {
                    let surface = Surface {
                        roughness,
                        ..surface
                    };
                    let is_grey = ["dark", "grey"].contains(&name);
                    let (outgoing, incoming) = pairs(surface.lobe().width());
                    let found = probe.run(&module, "evaluatePairs", surface, &outgoing, &incoming);
                    let has_large_loss = roughness >= FIRST_ROUGHNESS_THAT_LOSES_LIGHT;
                    let smallest = if has_large_loss { 0.0 } else { smallest };
                    let mut largest = [0.0_f64; 3];
                    for (index, (&outgoing, &incoming)) in
                        outgoing.iter().zip(&incoming).enumerate()
                    {
                        let [outgoing, incoming] = [outgoing, incoming].map(wide);
                        let seen = if color == ColorMode::Rgb {
                            surface
                        } else {
                            let [base, tint, ..] = found.samples[index];
                            Surface {
                                base: [base; 3],
                                tint: [tint; 3],
                                ..surface
                            }
                        };
                        let expected = seen.evaluate(&probe.table, outgoing, incoming);
                        let density = surface.density(&probe.table, outgoing, incoming);
                        let [red, green, blue, hero] = found.values[index].map(f64::from);
                        let value = if color == ColorMode::Rgb {
                            [red, green, blue]
                        } else {
                            [hero; 3]
                        };
                        let swapped = f64::from(found.swapped[index][3]);
                        for (value, expected) in value.into_iter().zip(expected) {
                            largest[0] =
                                largest[0].max((value - expected).abs() / expected.max(smallest));
                        }
                        let found = f64::from(found.densities[index]);
                        if color == ColorMode::Rgb || is_grey {
                            largest[1] =
                                largest[1].max((found - density).abs() / density.max(smallest));
                        }
                        let back = swapped * incoming[2] / outgoing[2];
                        largest[2] = largest[2].max((back - hero).abs() / hero.max(smallest));
                    }
                    let tolerance = TOLERANCE + ROUNDING / surface.lobe().width();
                    println!(
                        "{name}, roughness {roughness}, {color}: {} pairs, largest errors {largest:?}",
                        outgoing.len()
                    );
                    assert!(
                        largest.iter().all(|&error| error <= tolerance),
                        "{name}, {roughness}, {color}: {largest:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn gpu_metal_reflects_from_nothing_to_all_light() {
        let probe = Probe::new();
        let extreme = Surface {
            base: [1.0, 0.5, 0.0],
            tint: [0.0; 3],
            metalness: 1.0,
            weight: 3.0,
            roughness: 0.6,
            ..WHITE
        };
        let (outgoing, incoming) = pairs(extreme.lobe().width());
        let module = probe.module(ColorMode::Rgb);
        let found = probe.run(&module, "evaluatePairs", extreme, &outgoing, &incoming);
        let mut black = 0;
        for ((outgoing, incoming), value) in outgoing.iter().zip(&incoming).zip(&found.values) {
            let expected = extreme.evaluate(&probe.table, wide(*outgoing), wide(*incoming));
            black += u32::from(expected[2] == 0.0);
            for (value, expected) in value.iter().zip(expected) {
                let error = (f64::from(*value) - expected).abs();
                assert!(error <= 1.0e-5 * (expected + 1.0), "{value} for {expected}");
            }
        }
        println!("{black} pairs without blue light");
        assert!(black > 100, "{black}");
    }

    fn cone_around_the_lobe([x, y, z]: [f64; 3], width: f64) -> Cone {
        let haversine = 25.0 * width * width;
        let is_above_the_surface = 2.0 * haversine.min(1.0).sqrt().asin() < z.asin();
        if is_above_the_surface {
            Cone::new([-x, -y, z], haversine)
        } else {
            Cone::new([0.0, 0.0, 1.0], 0.5)
        }
    }

    #[test]
    fn gpu_lobe_samples_follow_their_density() {
        let probe = Probe::new();
        let mixed = Surface {
            metalness: 0.4,
            ..GOLD
        };
        let plain = Surface {
            weight: 0.0,
            ..PLASTIC
        };
        for color in color_modes() {
            let module = probe.module(color);
            for (name, surface) in [
                ("metal", GOLD),
                ("plastic", PLASTIC),
                ("mixed", mixed),
                ("plain", plain),
                ("dark", DARK),
            ] {
                for &roughness in roughnesses(color) {
                    let surface = Surface {
                        roughness,
                        ..surface
                    };
                    let width = surface.lobe().width();
                    for cosine in [1.0, 0.6, 0.15] {
                        if cosine < 0.5 && roughness < 0.3 {
                            continue;
                        }
                        let outgoing = outgoing_at(cosine);
                        let cone = cone_around_the_lobe(outgoing, width);
                        let directions = cone.directions();
                        let outgoing = [rounded(outgoing)];
                        let found =
                            probe.run(&module, "drawSamples", surface, &outgoing, &directions);
                        let name = format!("{name}, {roughness}, cosine {cosine}, {color}");
                        let mut chances = cone.chances(&found.densities);
                        let outside = 1.0 - chances.iter().sum::<f64>();
                        println!("{name}: {outside} outside the cone or rejected");
                        assert!(outside > -2.0e-3, "{name}: {outside}");
                        chances.push(outside.max(0.0));
                        let mut counts = vec![0; chances.len()];
                        for sample in &found.samples {
                            assert_eq!(sample[2] > 0.0, sample[3] > 0.0, "{name}: {sample:?}");
                            let bin = cone.bin(wide(*sample)).filter(|_| sample[3] > 0.0);
                            counts[bin.unwrap_or(chances.len() - 1)] += 1;
                        }
                        check_counts(&name, &counts, &chances);
                        let largest = found.swapped.iter().zip(&found.samples).fold(
                            0.0_f32,
                            |largest, (difference, sample)| {
                                difference[..3]
                                    .iter()
                                    .map(|difference| (difference / sample[3].max(1.0)).abs())
                                    .fold(largest, f32::max)
                            },
                        );
                        assert!(largest < 1.0e-6, "{name}: a sample differs by {largest}");
                        assert!(found.swapped.iter().all(|it| it[3] == 0.0), "{name}");
                    }
                }
            }
        }
    }

    #[test]
    fn gpu_surface_without_a_lobe_scatters_nothing() {
        const DARKEST_SPECTRUM: f32 = 1.0e-6;

        let probe = Probe::new();
        let metal = Surface {
            weight: 0.0,
            ..GOLD
        };
        let black = Surface {
            base: [0.0; 3],
            ..LAMBERT
        };
        let mixed = Surface {
            metalness: 0.4,
            ..black
        };
        let directions = Cone::new([0.0, 0.0, 1.0], 1.0).directions();
        let outgoing = vec![rounded(outgoing_at(0.6)); COUNT];
        for color in color_modes() {
            let module = probe.module(color);
            for (name, surface) in [("metal", metal), ("black", black), ("mixed", mixed)] {
                let found = probe.run(&module, "evaluatePairs", surface, &outgoing, &directions);
                let values = found.values.as_flattened();
                let brightest = values.iter().fold(0.0_f32, |most, it| most.max(it.abs()));
                println!("{name}, {color}: at most {brightest:e}");
                if name != "metal" && color != ColorMode::Rgb {
                    assert!(values.iter().all(|it| it.is_finite()), "{name}, {color}");
                    assert!(brightest < DARKEST_SPECTRUM, "{name}, {color}");
                    continue;
                }
                assert_eq!(brightest.to_bits(), 0, "{name}, {color}");
                assert!(found.densities.iter().all(|&it| it == 0.0), "{name}");
                let found = probe.run(&module, "drawSamples", surface, &outgoing, &directions);
                assert!(found.samples.iter().all(|it| it[3] == 0.0), "{name}");
                assert!(found.densities.iter().all(|&it| it == 0.0), "{name}");
            }
        }
    }

    #[test]
    fn gpu_samples_of_the_light_that_a_metal_loses_follow_their_density() {
        let probe = Probe::new();
        let module = probe.module(ColorMode::Rgb);
        let cone = Cone::new([0.0, 0.0, 1.0], 0.5);
        let directions = cone.directions();
        let outgoing = [rounded(outgoing_at(1.0))];
        for roughness in [0.2, 0.3, 0.6, 1.0] {
            let surface = Surface { roughness, ..GOLD };
            let found = probe.run(&module, "drawMissing", surface, &outgoing, &directions);
            let incoming: Vec<_> = found.samples.iter().map(|&it| wide(it)).collect();
            check_density(&format!("{roughness}"), &cone, &incoming, &found.densities);
        }
    }

    #[test]
    fn gpu_no_sample_of_a_lobe_has_a_large_weight() {
        const LARGEST_WEIGHT: f32 = 5.0;

        let probe = Probe::new();
        let module = probe.module(ColorMode::Rgb);
        let unused = vec![[0.0, 0.0, 1.0, 0.0]; COUNT];
        let metal = Surface {
            metalness: 1.0,
            ..WHITE
        };
        let mixed = Surface {
            metalness: 0.4,
            ..GOLD
        };
        let mut largest = 0.0_f32;
        for (name, surface) in [
            ("metal", metal),
            ("gold", GOLD),
            ("mixed", mixed),
            ("dark", DARK),
            ("plastic", PLASTIC),
        ] {
            for roughness in [0.0, 0.04, 0.1, 0.19, 0.3, 0.6, 1.0] {
                let surface = Surface {
                    roughness,
                    ..surface
                };
                let mut most = 0.0_f32;
                for cosine in [1.0, 0.3, 0.1, 0.02] {
                    let outgoing = [rounded(outgoing_at(cosine))];
                    let found = probe.run(&module, "drawSamples", surface, &outgoing, &unused);
                    for [red, green, blue, _] in &found.values {
                        most = most.max(*red).max(*green).max(*blue);
                    }
                }
                println!("{name}, {roughness}: weights of at most {most}");
                largest = largest.max(most);
            }
        }
        assert!(largest <= LARGEST_WEIGHT, "{largest}");
    }

    fn mean_weight(found: &Found) -> [f64; 2] {
        let weights = found.values.iter().map(|value| f64::from(value[3]));
        let mean = weights.clone().sum::<f64>() / count(COUNT);
        let squares: f64 = weights.map(|weight| (weight - mean).powi(2)).sum();
        [mean, (squares / count(COUNT)).sqrt() / count(COUNT).sqrt()]
    }

    #[test]
    fn gpu_lobes_reflect_the_light_of_a_white_furnace() {
        const TOLERANCE: f64 = 0.005;

        let probe = Probe::new();
        let unused = vec![[0.0, 0.0, 1.0, 0.0]; COUNT];
        let black = Surface {
            base: [0.0; 3],
            ..WHITE
        };
        let metal = Surface {
            metalness: 1.0,
            ..WHITE
        };
        for color in color_modes() {
            let module = probe.module(color);
            for &roughness in roughnesses(color) {
                for cosine in [1.0, 0.5, 0.1, 0.02] {
                    let outgoing = [rounded(outgoing_at(cosine))];
                    let alone = |index| Lobe::new(roughness.into(), index).albedo(cosine, 400, 64);
                    for (name, surface, expected) in [
                        ("white", WHITE, 1.0),
                        ("dielectric", black, alone(1.5)),
                        ("metal", metal, 1.0),
                    ] {
                        let surface = Surface {
                            roughness,
                            ..surface
                        };
                        let found = probe.run(&module, "drawSamples", surface, &outgoing, &unused);
                        let [mean, error] = mean_weight(&found);
                        let name = format!("{name}, {roughness}, cosine {cosine}, {color}");
                        let largest = found
                            .values
                            .iter()
                            .fold(0.0_f32, |largest, it| largest.max(it[3]));
                        println!(
                            "{name}: {mean} +- {error} for {expected}, weights spread by {:.3}, at most {largest}",
                            error * count(COUNT).sqrt()
                        );
                        assert!(error < 1.0e-3, "{name}: too much noise");
                        assert!(
                            (mean - expected).abs() <= TOLERANCE + 5.0 * error,
                            "{name}: {mean} for {expected}"
                        );
                    }
                }
            }
        }
    }
}
