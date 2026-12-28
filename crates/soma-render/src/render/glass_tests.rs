use std::f64::consts::PI;

use super::albedo::reference::Lobe;
use super::albedo::{Side, SpecularAlbedo};
use super::lobe_tests::{Surface, WHITE};
use crate::math::{dot, scaled, unit};

pub(super) const GLASS: Surface = Surface {
    transmission: 1.0,
    ..WHITE
};

pub(super) fn cauchy_index(index: f64, dispersion: f64, wavelength: f64) -> f64 {
    let inverse_square = |wavelength: f64| wavelength.powi(-2);
    let slope = (index - 1.0) * dispersion / (inverse_square(486.1) - inverse_square(656.3));
    (index + slope * (inverse_square(wavelength) - inverse_square(587.6))).max(1.0)
}

fn reflection_term(index: f64, weight: f64) -> f64 {
    let facing = ((index - 1.0) / (index + 1.0)).powi(2);
    (weight * facing).sqrt().min(1.0)
}

fn index_of(term: f64) -> f64 {
    (1.0 + term) / (1.0 - term)
}

pub(super) fn refracted(outgoing: [f64; 3], normal: [f64; 3], ratio: f64) -> Option<[f64; 3]> {
    let cosine = dot(outgoing, normal);
    let along = [0, 1, 2].map(|axis| cosine * normal[axis] - outgoing[axis]);
    let sine = dot(along, along).sqrt();
    let behind = sine / ratio;
    if behind >= 1.0 {
        return None;
    }
    let inwards = scaled(normal, -behind.asin().cos());
    if sine <= 0.0 {
        return Some(inwards);
    }
    Some([0, 1, 2].map(|axis| along[axis] * behind / sine + inwards[axis]))
}

#[derive(Clone, Copy, Debug)]
struct Wavelength {
    term: f64,
    tint: f64,
    passed: f64,
}

#[derive(Clone, Debug)]
struct Glass {
    roughness: f64,
    is_front: bool,
    middle_term: f64,
    wavelengths: Vec<Wavelength>,
}

struct Split {
    same: f64,
    other: f64,
}

impl Glass {
    fn new(
        surface: Surface,
        is_front: bool,
        indices: &[f64],
        tints: &[f64],
        passed: &[f64],
    ) -> Self {
        let roughness = f64::from(surface.roughness);
        let width = roughness.powi(2).max(1.0e-3);
        let smallest = reflection_term(1.0 + 2.0_f64.powi(-15) / width, 1.0);
        let weight = f64::from(surface.weight);
        let wavelengths = indices.iter().zip(tints).zip(passed);
        Self {
            roughness,
            is_front,
            middle_term: reflection_term(surface.ior.into(), weight),
            wavelengths: wavelengths
                .map(|((&index, &tint), &passed)| Wavelength {
                    term: reflection_term(index, weight).max(smallest),
                    tint: if is_front { tint } else { 1.0 },
                    passed,
                })
                .collect(),
        }
    }

    fn ratio(&self, term: f64) -> f64 {
        if self.is_front {
            index_of(term)
        } else {
            1.0 / index_of(term)
        }
    }

    fn sides(&self) -> [Side; 2] {
        if self.is_front {
            [Side::Outside, Side::Inside]
        } else {
            [Side::Inside, Side::Outside]
        }
    }

    fn split(&self, table: &SpecularAlbedo, term: f64) -> Split {
        if term >= 1.0 {
            return Split {
                same: 1.0,
                other: 0.0,
            };
        }
        let [outside, inside] = [Side::Outside, Side::Inside]
            .map(|side| table.lost_integral(side, self.roughness, term));
        let transmitted = table.diffuse_integral(self.roughness, term);
        let squared = index_of(term).powi(2);
        let share = ((transmitted - outside) / (1.0 - outside))
            .max(0.0)
            .min(squared * inside / outside);
        let other = if self.is_front {
            share
        } else {
            share * outside / (squared * inside)
        };
        Split {
            same: 1.0 - other,
            other,
        }
    }

    fn smooth_event(&self, place: usize, ratio: f64, cosine: f64, is_reflected: bool) -> [f64; 2] {
        let fresnel = Lobe::new(0.0, ratio).fresnel(cosine);
        let chance = self.chance_of_reflection(fresnel);
        let wavelength = self.wavelengths[place];
        if is_reflected {
            [wavelength.tint * fresnel, chance]
        } else {
            [
                wavelength.passed * (1.0 - fresnel) / (ratio * ratio),
                1.0 - chance,
            ]
        }
    }

    fn chance_of_reflection(&self, fresnel: f64) -> f64 {
        let mean = |values: &dyn Fn(&Wavelength) -> f64| {
            let sum: f64 = self.wavelengths.iter().map(values).sum();
            sum / f64::from(u32::try_from(self.wavelengths.len()).unwrap())
        };
        let reflected = mean(&|it| it.tint) * fresnel;
        let refracted = mean(&|it| it.passed) * (1.0 - fresnel);
        reflected / (reflected + refracted)
    }

    fn describe(
        &self,
        table: &SpecularAlbedo,
        outgoing: [f64; 3],
        incoming: [f64; 3],
    ) -> Vec<[f64; 2]> {
        let [own, other] = self.sides();
        let lost_in_the_middle = table.lost(own, outgoing[2], self.roughness, self.middle_term);
        let chance_of_other = self.split(table, self.middle_term).other.clamp(0.01, 0.99);
        self.wavelengths
            .iter()
            .map(|&Wavelength { term, tint, passed }| {
                let ratio = self.ratio(term);
                let lobe = Lobe::new(self.roughness, ratio);
                let split = self.split(table, term);
                let height = incoming[2].abs();
                let lost = table.lost(own, outgoing[2], self.roughness, term);
                let spread = (2.0 * lobe.width()).powi(2);
                let near_horizon =
                    height / (PI * (height * height + spread) * (1.0 + 1.0 / spread).ln());
                let returned = |side: Side, share: f64| {
                    let mean = table.lost_integral(side, self.roughness, term);
                    share * lost * table.lost(side, height, self.roughness, term) * height
                        / (PI * mean)
                };
                let masking = lobe.single_masking(outgoing[2]);
                let [value, density, chance] = if incoming[2] > 0.0 {
                    let normal = unit([0, 1, 2].map(|axis| outgoing[axis] + incoming[axis]));
                    let fresnel = lobe.fresnel(dot(outgoing, normal).min(1.0));
                    let normals = lobe.density_of_normals(normal[2]) / (4.0 * outgoing[2]);
                    let reflected =
                        fresnel * normals * lobe.joint_masking(outgoing[2], incoming[2]);
                    [
                        tint * reflected + returned(own, split.same),
                        self.chance_of_reflection(fresnel) * normals * masking,
                        1.0 - chance_of_other,
                    ]
                } else {
                    let [single, density] = if term >= 1.0 {
                        [0.0; 2]
                    } else {
                        self.refraction(lobe, ratio, outgoing, incoming)
                    };
                    let across = if term >= 1.0 {
                        0.0
                    } else {
                        returned(other, split.other) / (ratio * ratio)
                    };
                    [passed * (single + across), density, chance_of_other]
                };
                [
                    value,
                    (1.0 - lost_in_the_middle) * density
                        + lost_in_the_middle * chance * near_horizon,
                ]
            })
            .collect()
    }

    fn refraction(
        &self,
        lobe: Lobe,
        ratio: f64,
        outgoing: [f64; 3],
        incoming: [f64; 3],
    ) -> [f64; 2] {
        let sum = unit([0, 1, 2].map(|axis| outgoing[axis] + ratio * incoming[axis]));
        let normal = scaled(sum, sum[2].signum());
        let [facing, behind] = [dot(outgoing, normal), -dot(incoming, normal)];
        if facing <= 0.0 || behind <= 0.0 {
            return [0.0; 2];
        }
        let fresnel = lobe.fresnel(facing.min(1.0));
        let visible =
            lobe.density_of_normals(normal[2]) * lobe.single_masking(outgoing[2]) * facing
                / outgoing[2];
        let turned = visible * behind / (ratio * behind - facing).powi(2);
        [
            (1.0 - fresnel) * turned * lobe.single_masking(-incoming[2]),
            (1.0 - self.chance_of_reflection(fresnel)) * turned * ratio * ratio,
        ]
    }
}

mod gpu {
    use std::f64::consts::PI;

    use slango::{Buffer, Module};

    use super::{GLASS, Glass, SpecularAlbedo, cauchy_index, index_of, reflection_term, refracted};
    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::{Rgb, dot, unit};
    use crate::render::ColorMode;
    use crate::render::albedo::AlbedoBuffers;
    use crate::render::grid::round;
    use crate::render::lobe_tests::{GOLD, PLASTIC, Surface};
    use crate::render::sampling_tests::{COUNT, Cone, check_counts, count};
    use crate::render::spectrum::SpectrumRecord;
    use crate::render::testing::{color_modes, context, memory, spectral};

    const GLASS_PROBE: KernelSource = KernelSource {
        file: "open_pbr.slang",
        body: r#"
import soma.random;

static const SampleId SAMPLE = { 0, 1, 0 };

struct ProbeInputs
{
    ConstantBuffer<SpecularAlbedo> albedo;
    SpectrumRecord base;
    SpectrumRecord tint;
    SpectrumRecord passed;
    float metalness;
    float weight;
    float roughness;
    float ior;
    float transmission;
    float dispersion;
    uint isFront;
    StructuredBuffer<float4> outgoing;
    StructuredBuffer<float4> incoming;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> values;
    RWStructuredBuffer<float4> densities;
    RWStructuredBuffer<float4> swapped;
    RWStructuredBuffer<float4> tints;
    RWStructuredBuffer<float4> passed;
    RWStructuredBuffer<float4> samples;
    RWStructuredBuffer<float4> checks;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

OpenPbrBsdf<SceneColor> probed(SceneColor.Domain domain, float3 outgoing, bool isFront)
{
    SurfaceInputs<SceneColor> surface;
    surface.baseColor = SceneColor.evaluate(inputs.base, domain);
    surface.specularColor = SceneColor.evaluate(inputs.tint, domain);
    surface.transmissionTint = SceneColor.evaluate(inputs.passed, domain);
    surface.interiorIndices =
        SceneColor.refractiveIndices(inputs.ior, inputs.dispersion, domain);
    surface.transmissionWeight = inputs.transmission;
    surface.metalness = inputs.metalness;
    surface.specularWeight = inputs.weight;
    surface.roughness = inputs.roughness;
    surface.ior = inputs.ior;
    surface.isFront = isFront;
    return OpenPbrBsdf<SceneColor>.fromSurface(surface, inputs.albedo, outgoing);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void evaluatePairs(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.outgoing[index].w);
    float3 outgoing = inputs.outgoing[index].xyz;
    float3 incoming = inputs.incoming[index].xyz;
    bool isFront = inputs.isFront != 0;
    OpenPbrBsdf<SceneColor> bsdf = probed(domain, outgoing, isFront);
    bsdf.evaluate(incoming).store(outputs.values, index);
    bsdf.pdf(incoming).store(outputs.densities, index);
    SceneColor.evaluate(inputs.tint, domain).store(outputs.tints, index);
    SceneColor.evaluate(inputs.passed, domain).store(outputs.passed, index);
    bool isReflected = incoming.z > 0.0;
    float3 turn = float3(1.0, 1.0, isReflected ? 1.0 : -1.0);
    probed(domain, turn * incoming, isFront == isReflected)
        .evaluate(turn * outgoing)
        .store(outputs.swapped, index);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void drawSamples(uint3 thread : SV_DispatchThreadID)
{
    uint index = thread.x;
    float4 random = randomNumbers(index, SAMPLE, RandomSet.Direction, 0);
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.outgoing[0].w);
    OpenPbrBsdf<SceneColor> bsdf = probed(domain, inputs.outgoing[0].xyz, inputs.isFront != 0);
    BsdfSample<SceneColor> sample = bsdf.sample(random);
    float density = sample.pdf.hero();
    outputs.samples[index] = float4(sample.incoming, density);
    (density > 0.0 ? sample.value.scaled(1.0 / density) : SceneColor.constant(0.0))
        .store(outputs.values, index);
    sample.pdf.store(outputs.swapped, index);
    bsdf.pdf(inputs.incoming[index].xyz).store(outputs.densities, index);
    outputs.checks[index] = float4(
        bsdf.pdf(sample.incoming).hero() - density,
        bsdf.evaluate(sample.incoming).hero() - sample.value.hero(),
        sample.isDelta ? 1.0 : 0.0,
        sample.isDispersive ? 1.0 : 0.0);
}
"#,
        color: None,
    };

    struct Probe {
        context: GpuContext,
        table: SpecularAlbedo,
        buffers: AlbedoBuffers,
    }

    struct Colors {
        elements: Vec<[f32; 4]>,
        stride: usize,
        components: usize,
    }

    impl Colors {
        fn at(&self, index: usize) -> impl Iterator<Item = f64> {
            let elements = &self.elements[index * self.stride..][..self.stride];
            let components = elements.as_flattened()[..self.components].iter();
            components.copied().map(f64::from)
        }

        fn component(&self, place: u16) -> impl Iterator<Item = f32> {
            let numbers = self.elements.as_flattened().iter();
            let place = usize::from(place);
            numbers.skip(place).step_by(4 * self.stride).copied()
        }

        fn is_black(&self) -> bool {
            self.elements.iter().flatten().all(|&it| it == 0.0)
        }
    }

    struct Found {
        values: Colors,
        densities: Colors,
        swapped: Colors,
        tints: Colors,
        passed: Colors,
        samples: Vec<[f32; 4]>,
        checks: Vec<[f32; 4]>,
    }

    fn components(color: ColorMode) -> usize {
        match color {
            ColorMode::Rgb => 3,
            ColorMode::Spectral { wavelengths } => usize::try_from(wavelengths.get()).unwrap(),
        }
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
                ..GLASS_PROBE
            };
            self.context.load_kernel(&kernel, None).unwrap()
        }

        fn run(
            &self,
            (module, color): (&Module, ColorMode),
            entry_point: &str,
            (surface, is_front): (Surface, bool),
            outgoing: &[[f32; 4]],
            incoming: &[[f32; 4]],
        ) -> Found {
            let device = self.context.device();
            let elements = components(color).div_ceil(4);
            let vectors =
                |elements| Buffer::<[f32; 4]>::zeroed(device, elements * incoming.len()).unwrap();
            let colors: [_; 5] = std::array::from_fn(|_| vectors(elements));
            let [samples, checks] = [vectors(1), vectors(1)];
            let [outgoing, directions] =
                [outgoing, incoming].map(|it| Buffer::from_slice(device, it).unwrap());
            let mut call = module.kernel(entry_point).unwrap().call();
            self.buffers.bind(&mut call);
            for (name, [r, g, b]) in [
                ("base", surface.base),
                ("tint", surface.tint),
                ("passed", surface.passed),
            ] {
                let record = SpectrumRecord::reflectance(Rgb { r, g, b }).unwrap();
                call.set(format!("inputs.{name}.coefficients"), record.coefficients)
                    .set(format!("inputs.{name}.rgb"), record.rgb);
            }
            for (name, buffer) in ["values", "densities", "swapped", "tints", "passed"]
                .iter()
                .zip(&colors)
            {
                call.bind(format!("outputs.{name}"), buffer);
            }
            call.set("inputs.metalness", surface.metalness)
                .set("inputs.weight", surface.weight)
                .set("inputs.roughness", surface.roughness)
                .set("inputs.ior", surface.ior)
                .set("inputs.transmission", surface.transmission)
                .set("inputs.dispersion", surface.dispersion)
                .set("inputs.isFront", u32::from(is_front))
                .bind("inputs.outgoing", &outgoing)
                .bind("inputs.incoming", &directions)
                .bind("outputs.samples", &samples)
                .bind("outputs.checks", &checks)
                .dispatch([u32::try_from(incoming.len()).unwrap(), 1, 1])
                .unwrap();
            let [values, densities, swapped, tints, passed] = colors.map(|buffer| Colors {
                elements: buffer.read().unwrap(),
                stride: elements,
                components: components(color),
            });
            Found {
                values,
                densities,
                swapped,
                tints,
                passed,
                samples: samples.read().unwrap(),
                checks: checks.read().unwrap(),
            }
        }
    }

    fn indices(color: ColorMode, surface: Surface, number: f64) -> Vec<f64> {
        let [ior, dispersion] = [surface.ior, surface.dispersion].map(f64::from);
        let ColorMode::Spectral { wavelengths } = color else {
            return vec![ior; 3];
        };
        let count = f64::from(wavelengths.get());
        (0..wavelengths.get())
            .map(|index| {
                let place = (number + f64::from(index) / count).fract();
                cauchy_index(ior, dispersion, 360.0 + 470.0 * place)
            })
            .collect()
    }

    fn rounded([x, y, z]: [f64; 3], number: f64) -> [f32; 4] {
        [round(x), round(y), round(z), round(number)]
    }

    fn wide([x, y, z, _]: [f32; 4]) -> [f64; 3] {
        [x, y, z].map(f64::from)
    }

    fn outgoing_at(cosine: f64) -> [f64; 3] {
        let sine = (1.0 - cosine * cosine).sqrt();
        [0.8 * sine, -0.6 * sine, cosine]
    }

    fn pairs(width: f64, ratio: f64) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
        let place = |index: u32, step: f64| (0.37 + f64::from(index) * step).fract();
        (0..4096)
            .map(|index| {
                let turn = |step| 2.0 * PI * place(index, step);
                let cosine = 0.02 + 0.98 * place(index, 0.754_877_666_2);
                let sine = (1.0 - cosine * cosine).sqrt();
                let (y, x) = turn(0.569_840_290_9).sin_cos();
                let outgoing = [sine * x, sine * y, cosine];
                let (y, x) = turn(0.382_170_561_3).sin_cos();
                let share = place(index, 0.219_743_807_1);
                let slope = if index % 4 < 2 {
                    width * (share / (1.0 - 0.95 * share)).sqrt()
                } else {
                    2.0 * share
                };
                let normal = unit([slope * x, slope * y, 1.0]);
                let incoming = if index % 2 == 0 {
                    let along = 2.0 * dot(outgoing, normal);
                    Some([0, 1, 2].map(|axis| along * normal[axis] - outgoing[axis]))
                } else {
                    refracted(outgoing, normal, ratio)
                };
                let is_reflected = index % 2 == 0;
                (
                    outgoing,
                    incoming,
                    is_reflected,
                    place(index, 0.291_314_728_4),
                )
            })
            .filter_map(|(outgoing, incoming, is_reflected, number)| {
                let incoming = incoming?;
                let is_kept = incoming[2].abs() > 0.02
                    && (incoming[2] > 0.0) == is_reflected
                    && dot(outgoing, incoming).abs() < 0.999_999;
                is_kept.then(|| (rounded(outgoing, number), rounded(incoming, 0.0)))
            })
            .unzip()
    }

    const TINTED: Surface = Surface {
        tint: [0.9, 1.0, 0.7],
        passed: [0.3, 0.8, 0.6],
        ..GLASS
    };

    const CRYSTAL: Surface = Surface {
        ior: 1.8,
        dispersion: 0.05,
        ..TINTED
    };

    #[derive(Default)]
    struct Largest {
        error: f64,
        case: String,
    }

    impl Largest {
        fn record(&mut self, error: f64, case: impl FnOnce() -> String) {
            if error.is_nan() || error > self.error {
                *self = Self {
                    error,
                    case: case(),
                };
            }
        }

        fn assert_margin(&self, name: &str, tolerance: f64) {
            let Self { error, case } = self;
            let margin = tolerance / error;
            println!("{name}: largest error {error} for {case}, margin {margin}");
            assert!(margin >= 8.0, "{name}: {error} for {case}, margin {margin}");
        }
    }

    #[test]
    fn gpu_glass_matches_the_formulas_and_is_reciprocal_on_both_sides() {
        const TOLERANCE: f64 = 1.2e-3;
        const ROUNDING: f64 = 1.0 / 16_777_216.0;
        const SMALLEST_VALUE: f64 = 0.05;

        let probe = Probe::new();
        let weak = Surface {
            weight: 0.3,
            ..CRYSTAL
        };
        let mirror = Surface {
            weight: 100.0,
            ..CRYSTAL
        };
        for color in color_modes() {
            let module = probe.module(color);
            for (name, surface) in [
                ("tinted", TINTED),
                ("crystal", CRYSTAL),
                ("weak", weak),
                ("mirror", mirror),
            ] {
                for roughness in [0.0, 0.1, 0.3, 0.5, 0.7, 1.0] {
                    for is_front in [true, false] {
                        let surface = Surface {
                            roughness,
                            ..surface
                        };
                        let width = surface.lobe().width();
                        let term =
                            reflection_term(surface.ior.into(), f64::from(surface.weight)).min(0.9);
                        let ratio = if is_front {
                            index_of(term)
                        } else {
                            1.0 / index_of(term)
                        };
                        let (outgoing, incoming) = pairs(width, ratio);
                        let found = probe.run(
                            (&module, color),
                            "evaluatePairs",
                            (surface, is_front),
                            &outgoing,
                            &incoming,
                        );
                        let mut largest = [(); 3].map(|()| Largest::default());
                        for (index, (&out, &into)) in outgoing.iter().zip(&incoming).enumerate() {
                            let [out3, into3] = [out, into].map(wide);
                            let indices = indices(color, surface, out[3].into());
                            let [values, densities, swapped, tints, passed] = [
                                &found.values,
                                &found.densities,
                                &found.swapped,
                                &found.tints,
                                &found.passed,
                            ]
                            .map(|colors| colors.at(index).collect::<Vec<_>>());
                            let glass = Glass::new(surface, is_front, &indices, &tints, &passed);
                            let expected = glass.describe(&probe.table, out3, into3);
                            for (place, [value, density]) in expected.into_iter().enumerate() {
                                let found_value = values[place];
                                let mut add = |kind: usize, found: f64, expected: f64| {
                                    let error =
                                        (found - expected).abs() / expected.max(SMALLEST_VALUE);
                                    largest[kind]
                                        .record(error, || format!("pair {index}, {expected}"));
                                };
                                add(0, found_value, value);
                                let is_wide = color != ColorMode::Rgb || place == 0;
                                if is_wide {
                                    add(1, densities[place], density);
                                }
                                let term = glass.wavelengths[place].term;
                                let ratio = if into3[2] > 0.0 || term >= 1.0 {
                                    1.0
                                } else {
                                    glass.ratio(term)
                                };
                                let squared = ratio * ratio;
                                let back = swapped[place] * into3[2].abs() / out3[2];
                                let normal =
                                    unit([0, 1, 2].map(|axis| out3[axis] + ratio * into3[axis]));
                                let is_steep = into3[2] > 0.0
                                    || [out3, into3].iter().all(|&it| dot(it, normal).abs() > 0.1);
                                if is_steep {
                                    add(2, back, found_value * squared);
                                }
                            }
                        }
                        let tolerance = TOLERANCE + 96.0 * ROUNDING / width;
                        for (kind, largest) in
                            ["value", "density", "reciprocity"].iter().zip(largest)
                        {
                            let name = format!("{kind}, {name}, {roughness}, {is_front}, {color}");
                            largest.assert_margin(&name, tolerance);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn gpu_mixture_has_the_shares_of_its_lobes_on_both_sides() {
        const TOLERANCE: f64 = 1.0e-4;

        let probe = Probe::new();
        let module = probe.module(ColorMode::Rgb);
        let mixed = Surface {
            metalness: 0.3,
            transmission: 0.6,
            passed: [0.3, 0.8, 0.6],
            roughness: 0.5,
            ..PLASTIC
        };
        let alone = |metalness, transmission| Surface {
            metalness,
            transmission,
            ..mixed
        };
        for is_front in [true, false] {
            let ratio: f64 = if is_front { 1.5 } else { 1.0 / 1.5 };
            let (outgoing, incoming) = pairs(0.25, ratio);
            let run = |surface| {
                probe.run(
                    (&module, ColorMode::Rgb),
                    "evaluatePairs",
                    (surface, is_front),
                    &outgoing,
                    &incoming,
                )
            };
            let found = run(mixed);
            let parts = [
                (0.3, run(alone(1.0, 0.0))),
                (0.7 * 0.4, run(alone(0.0, 0.0))),
                (0.7 * 0.6, run(alone(0.0, 1.0))),
            ];
            let mut largest = 0.0_f64;
            for index in 0..incoming.len() {
                let parts = parts
                    .each_ref()
                    .map(|(share, part)| (share, part.values.at(index).collect::<Vec<_>>()));
                for (axis, value) in found.values.at(index).enumerate() {
                    let expected: f64 = parts.iter().map(|(share, part)| *share * part[axis]).sum();
                    largest = largest.max((value - expected).abs() / expected.max(0.01));
                }
            }
            println!("front {is_front}: largest error {largest}");
            assert!(largest * 8.0 <= TOLERANCE, "{largest}");
        }
    }

    #[test]
    fn gpu_glass_samples_follow_their_density_over_the_whole_sphere() {
        let probe = Probe::new();
        let mixed = Surface {
            metalness: 0.3,
            transmission: 0.6,
            base: GOLD.base,
            ..CRYSTAL
        };
        let strong = Surface {
            dispersion: 0.5,
            ..CRYSTAL
        };
        for color in [ColorMode::Rgb, spectral(4)] {
            let module = probe.module(color);
            let mut cases = 0;
            for (name, surface, roughness) in [
                ("crystal", CRYSTAL, 0.4),
                ("crystal", CRYSTAL, 1.0),
                ("strong", strong, 0.6),
                ("mixed", mixed, 0.5),
            ] {
                for is_front in [true, false] {
                    for (cosine, number) in [(0.6, 0.45), (0.3, 0.8)] {
                        let turned_place = if color == ColorMode::Rgb {
                            0
                        } else {
                            (cases + cases / 4) % 4
                        };
                        cases += 1;
                        let surface = Surface {
                            roughness,
                            ..surface
                        };
                        let outgoing = outgoing_at(cosine);
                        let ratio = indices(color, surface, number)[0];
                        let ratio = if is_front { ratio } else { 1.0 / ratio };
                        for (part, cone) in cones(outgoing, surface.lobe().width(), ratio) {
                            let directions = cone.directions();
                            let run = |number| {
                                probe.run(
                                    (&module, color),
                                    "drawSamples",
                                    (surface, is_front),
                                    &[rounded(outgoing, number)],
                                    &directions,
                                )
                            };
                            let found = run(number);
                            let name = format!(
                                "{name}, {roughness}, front {is_front}, cosine {cosine}, {color}, {part}"
                            );
                            let check = |place, turned: &Found| {
                                let densities: Vec<f32> =
                                    turned.densities.component(place).collect();
                                let name = format!("{name}, place {place}");
                                check_samples(&name, &cone, &densities, &found);
                            };
                            check(0, &found);
                            if turned_place > 0 {
                                let turned = number - f64::from(turned_place) / 4.0;
                                check(turned_place, &run(turned.rem_euclid(1.0)));
                            }
                        }
                    }
                }
            }
        }
    }

    fn cones(
        outgoing @ [x, y, z]: [f64; 3],
        width: f64,
        ratio: f64,
    ) -> impl Iterator<Item = (&'static str, Cone)> {
        let up = [0.0, 0.0, 1.0];
        let down = [0.0, 0.0, -1.0];
        let around = |axis: [f64; 3], haversine: f64, pole| {
            let is_on_one_side =
                2.0 * haversine.min(1.0).sqrt().asin() < axis[2].abs().min(1.0).asin();
            if is_on_one_side {
                Cone::new(axis, haversine)
            } else {
                Cone::new(pole, 0.5)
            }
        };
        let behind = refracted(outgoing, up, ratio);
        let spread = width * width;
        [
            ("reflected", Some(around([-x, -y, z], 25.0 * spread, up))),
            (
                "refracted",
                behind.map(|axis| around(axis, 6.0 * spread, down)),
            ),
        ]
        .into_iter()
        .filter_map(|(name, cone)| Some((name, cone?)))
    }

    fn check_samples(name: &str, cone: &Cone, densities: &[f32], found: &Found) {
        let mut chances = cone.chances(densities);
        let outside = 1.0 - chances.iter().sum::<f64>();
        println!("{name}: {outside} outside the cone or rejected");
        assert!(outside > -2.0e-3, "{name}: {outside}");
        chances.push(outside.max(0.0));
        let mut counts = vec![0; chances.len()];
        for (sample, check) in found.samples.iter().zip(&found.checks) {
            let bin = cone.bin(wide(*sample)).filter(|_| sample[3] > 0.0);
            counts[bin.unwrap_or(chances.len() - 1)] += 1;
            assert_eq!(check[2..], [0.0; 2], "{name}");
            if sample[3] > 0.0 {
                let error = check[0].abs().max(check[1].abs());
                assert!(error <= 1.0e-5 * sample[3].max(1.0), "{name}: {error}");
            }
        }
        check_counts(name, &counts, &chances);
    }

    fn mean_and_error(values: &[f64]) -> [f64; 2] {
        let mean = values.iter().sum::<f64>() / count(values.len());
        let squares: f64 = values.iter().map(|value| (value - mean).powi(2)).sum();
        [mean, squares.sqrt() / count(values.len())]
    }

    #[test]
    fn gpu_glass_neither_loses_nor_adds_light_on_either_side() {
        const TOLERANCE: f64 = 0.005;

        let probe = Probe::new();
        let unused = vec![[0.0, 0.0, 1.0, 0.0]; COUNT / 4];
        for (color, media) in [
            (ColorMode::Rgb, [(1.15, 0.0), (3.0, 0.0)]),
            (spectral(4), [(1.5, 0.05), (2.3, 0.02)]),
        ] {
            let module = probe.module(color);
            for (ior, dispersion) in media {
                for roughness in [0.0, 0.1, 0.3, 0.6, 1.0] {
                    let surface = Surface {
                        roughness,
                        ior,
                        dispersion,
                        ..GLASS
                    };
                    for is_front in [true, false] {
                        for (cosine, number) in [(1.0, 0.05), (0.3, 0.9), (0.02, 0.3)] {
                            let outgoing = [rounded(outgoing_at(cosine), number)];
                            let found = probe.run(
                                (&module, color),
                                "drawSamples",
                                (surface, is_front),
                                &outgoing,
                                &unused,
                            );
                            let places = if roughness < 0.3 { 1 } else { 4 };
                            for (place, index) in (0..places).zip(indices(color, surface, number)) {
                                let squared = if is_front {
                                    index * index
                                } else {
                                    1.0 / (index * index)
                                };
                                let powers: Vec<f64> = found
                                    .values
                                    .component(place)
                                    .zip(&found.samples)
                                    .map(|(value, sample)| {
                                        f64::from(value)
                                            * if sample[2] > 0.0 { 1.0 } else { squared }
                                    })
                                    .collect();
                                let [mean, error] = mean_and_error(&powers);
                                let name = format!(
                                    "index {index}, {roughness}, front {is_front}, cosine {cosine}, {color}, place {place}"
                                );
                                println!("{name}: {mean} +- {error}");
                                assert!(error < 4.0e-3, "{name}: too much noise");
                                assert!(
                                    (mean - 1.0).abs() <= TOLERANCE + 5.0 * error,
                                    "{name}: {mean} +- {error}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn gpu_smooth_glass_takes_its_share_beside_an_opaque_base() {
        const SHARE: f32 = 0.6;
        const TOLERANCE: f64 = 2.0e-6;

        let probe = Probe::new();
        let module = probe.module(ColorMode::Rgb);
        let mut largest = Largest::default();
        for is_front in [true, false] {
            let run = |transmission| {
                let surface = Surface {
                    base: [1.0; 3],
                    tint: [1.0; 3],
                    ior: 1.02,
                    roughness: 0.0,
                    dispersion: 0.0,
                    transmission,
                    ..TINTED
                };
                probe.run(
                    (&module, ColorMode::Rgb),
                    "drawSamples",
                    (surface, is_front),
                    &[rounded(outgoing_at(0.25), 0.0)],
                    &vec![[0.0, 0.0, 1.0, 0.0]; 4096],
                )
            };
            let event = |found: &Found, index: usize| {
                let density = f64::from(found.samples[index][3]);
                let value = found.values.at(index).map(|value| value * density);
                value.chain([density]).collect::<Vec<_>>()
            };
            let deltas = |found: &Found| -> Vec<usize> {
                (0..4096).filter(|&it| found.checks[it][2] > 0.0).collect()
            };
            let [alone, mixed] = [1.0, SHARE].map(run);
            assert_eq!(deltas(&alone).len(), 4096);
            let picked = deltas(&mixed);
            let share = count(picked.len()) / 4096.0;
            assert!((share - f64::from(SHARE)).abs() < 0.03, "{share}");
            for is_reflected in [true, false] {
                let is_same =
                    |found: &Found, index: usize| (found.samples[index][2] > 0.0) == is_reflected;
                let whole = (0..4096).find(|&it| is_same(&alone, it)).unwrap();
                let part = picked.iter().copied().find(|&it| is_same(&mixed, it));
                let expected = event(&alone, whole);
                for (found, expected) in event(&mixed, part.unwrap()).iter().zip(expected) {
                    largest.record((found - f64::from(SHARE) * expected).abs(), || {
                        format!("{is_front}, {is_reflected}, {expected}")
                    });
                }
            }
        }
        largest.assert_margin("shares", TOLERANCE);
    }

    #[test]
    fn gpu_smooth_glass_reflects_and_refracts_in_one_direction_each() {
        const TOLERANCE: f64 = 2.0e-5;
        const DIRECTION_TOLERANCE: f64 = 4.0e-6;

        let probe = Probe::new();
        let mut largest = Largest::default();
        let mut largest_turn = Largest::default();
        let unused = vec![[0.3, 0.1, -0.8, 0.0]; 4096];
        for color in [ColorMode::Rgb, spectral(4)] {
            let module = probe.module(color);
            for (ior, dispersion) in [(1.0, 0.05), (1.01, 0.0), (1.02, 0.05)] {
                for (is_front, cosine) in [(true, 0.7), (false, 0.9), (true, 0.05), (false, 0.1)] {
                    let surface = Surface {
                        ior,
                        dispersion,
                        roughness: 0.0,
                        ..TINTED
                    };
                    let number = 0.35;
                    let outgoing = rounded(outgoing_at(cosine), number);
                    let found = probe.run(
                        (&module, color),
                        "drawSamples",
                        (surface, is_front),
                        &[outgoing],
                        &unused,
                    );
                    let pair = probe.run(
                        (&module, color),
                        "evaluatePairs",
                        (surface, is_front),
                        &[outgoing],
                        &unused[..1],
                    );
                    assert!(found.densities.is_black());
                    assert!(pair.values.is_black());
                    let [x, y, z] = wide(outgoing);
                    let indices = indices(color, surface, number);
                    let [tints, passed] =
                        [&pair.tints, &pair.passed].map(|colors| colors.at(0).collect::<Vec<_>>());
                    let glass = Glass::new(surface, is_front, &indices, &tints, &passed);
                    let up = [0.0, 0.0, 1.0];
                    let ratios: Vec<f64> = indices
                        .iter()
                        .map(|&index| if is_front { index } else { 1.0 / index })
                        .collect();
                    let is_dispersed = color != ColorMode::Rgb && ior > 1.0 && dispersion > 0.0;
                    let mut reflections = 0;
                    for (index, (sample, check)) in
                        found.samples.iter().zip(&found.checks).enumerate()
                    {
                        let [values, densities] = [&found.values, &found.swapped]
                            .map(|colors| colors.at(index).collect::<Vec<_>>());
                        let is_reflected = sample[2] > 0.0;
                        reflections += u32::from(is_reflected);
                        assert_eq!(check[2].to_bits(), 1.0_f32.to_bits());
                        assert_eq!(check[3] > 0.0, is_dispersed && !is_reflected);
                        let expected = if is_reflected {
                            [-x, -y, z]
                        } else {
                            refracted([x, y, z], up, ratios[0]).unwrap()
                        };
                        for (found, expected) in wide(*sample).into_iter().zip(expected) {
                            largest_turn.record((found - expected).abs(), || format!("{sample:?}"));
                        }
                        for (place, &ratio) in ratios.iter().enumerate() {
                            let [value, density] =
                                glass.smooth_event(place, ratio, z, is_reflected);
                            let hero = f64::from(sample[3]);
                            for (found, expected) in
                                [(values[place] * hero, value), (densities[place], density)]
                            {
                                largest.record((found - expected).abs(), || {
                                    format!("{ior}, {is_front}, {cosine}, {color}, {expected}")
                                });
                            }
                        }
                    }
                    let chance =
                        glass.chance_of_reflection(super::Lobe::new(0.0, ratios[0]).fresnel(z));
                    let share = f64::from(reflections) / 4096.0;
                    assert!((share - chance).abs() < 0.03, "{share} for {chance}");
                }
            }
        }
        largest.assert_margin("values and densities", TOLERANCE);
        largest_turn.assert_margin("directions", DIRECTION_TOLERANCE);
    }
}
