#[cfg(test)]
mod generate;
#[cfg(test)]
pub(super) mod reference;

use slango::{Buffer, Call};

use super::grid::count;
#[cfg(test)]
use super::grid::{cell, mix};
use super::upload::Memory;
use crate::Result;

const COSINE_ENTRIES: u16 = 64;
const ROUGHNESS_ENTRIES: u16 = 64;
const INDEX_ENTRIES: u16 = 32;
const SIDES: u16 = 2;
const MIRROR: usize = PLANE * (count(INDEX_ENTRIES) - 1);
const SMALLEST_WIDTH: f64 = 1.0e-3;

const PLANE: usize = count(COSINE_ENTRIES) * count(ROUGHNESS_ENTRIES);

static DIRECTIONAL: &[u8] = include_bytes!("albedo/directional.bin");
static DIFFUSE_INTEGRAL: &[u8] = include_bytes!("albedo/diffuse_integral.bin");
static LOST: [&[u8]; 2] = [
    include_bytes!("albedo/lost_outside.bin"),
    include_bytes!("albedo/lost_inside.bin"),
];
static LOST_INTEGRAL: &[u8] = include_bytes!("albedo/lost_integral.bin");

#[cfg(not(test))]
const _: () = assert!(
    DIRECTIONAL.len() == size_of::<f32>() * (3 + PLANE * (count(INDEX_ENTRIES) - 1))
        && DIFFUSE_INTEGRAL.len()
            == size_of::<f32>() * (2 + count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES))
        && LOST[0].len() == DIRECTIONAL.len()
        && LOST[1].len() == DIRECTIONAL.len()
        && LOST_INTEGRAL.len()
            == size_of::<f32>()
                * (3 + count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES) * count(SIDES)),
    "the tables of the specular albedo do not have the declared size"
);

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Outside,
    Inside,
}

pub(super) struct SpecularAlbedo {
    directional: Vec<f32>,
    diffuse_integral: Vec<f32>,
    lost: Vec<f32>,
    lost_integral: Vec<f32>,
}

pub(super) struct AlbedoBuffers {
    directional: Buffer<f32>,
    diffuse_integral: Buffer<f32>,
    lost: Buffer<f32>,
    lost_integral: Buffer<f32>,
}

impl AlbedoBuffers {
    pub(super) fn bind<'call>(&'call self, call: &mut Call<'call>) {
        call.bind("inputs.albedo.directional", &self.directional)
            .bind("inputs.albedo.diffuseIntegral", &self.diffuse_integral)
            .bind("inputs.albedo.lost", &self.lost)
            .bind("inputs.albedo.lostIntegral", &self.lost_integral);
    }
}

pub(super) fn shader_constants() -> String {
    let sizes = [
        ("COSINES", COSINE_ENTRIES),
        ("ROUGHNESSES", ROUGHNESS_ENTRIES),
        ("INDICES", INDEX_ENTRIES),
    ]
    .map(|(axis, entries)| format!("public static const uint ALBEDO_{axis} = {entries};\n"))
    .concat();
    format!("{sizes}public static const float ALBEDO_SMALLEST_WIDTH = {SMALLEST_WIDTH:?};\n")
}

impl SpecularAlbedo {
    const TABLE_BYTES: u64 =
        4 * (COSINE_ENTRIES as u64 + 1) * ROUGHNESS_ENTRIES as u64 * INDEX_ENTRIES as u64;

    pub(super) fn byte_count(has_glass: bool) -> u64 {
        let tables = if has_glass { 1 + u64::from(SIDES) } else { 1 };
        tables * Self::TABLE_BYTES
    }

    pub(super) fn upload(&self, memory: &Memory<'_>) -> Result<AlbedoBuffers> {
        Ok(AlbedoBuffers {
            directional: memory.geometry(&self.directional)?,
            diffuse_integral: memory.geometry(&self.diffuse_integral)?,
            lost: memory.geometry(&self.lost)?,
            lost_integral: memory.geometry(&self.lost_integral)?,
        })
    }

    pub(super) fn load(has_glass: bool) -> Self {
        let mut directional = vec![0.0; PLANE];
        directional.extend(floats(DIRECTIONAL, 3));
        let mut lost = Vec::new();
        let mut lost_integral = Vec::new();
        if has_glass {
            for side in LOST {
                lost.extend(floats(side, 3));
                lost.extend(directional[MIRROR..].iter().map(|albedo| 1.0 - albedo));
            }
            lost_integral.extend(floats(LOST_INTEGRAL, 3));
        }
        Self {
            directional,
            diffuse_integral: floats(DIFFUSE_INTEGRAL, 2).collect(),
            lost,
            lost_integral,
        }
    }

    #[cfg(test)]
    pub(super) fn directional(&self, cosine: f64, roughness: f64, index_term: f64) -> f64 {
        let (first, along_cosine) = cell(cosine.sqrt(), COSINE_ENTRIES);
        interpolate(roughness, index_term, |offset| {
            let entry = offset * count(COSINE_ENTRIES) + first;
            mix(
                self.directional[entry].into(),
                self.directional[entry + 1].into(),
                along_cosine,
            )
        })
    }

    #[cfg(test)]
    pub(super) fn diffuse_integral(&self, roughness: f64, index_term: f64) -> f64 {
        interpolate(roughness, index_term, |offset| {
            self.diffuse_integral[offset].into()
        })
    }

    #[cfg(test)]
    pub(super) fn lost(&self, side: Side, cosine: f64, roughness: f64, index_term: f64) -> f64 {
        let (first, along_cosine) = cell(cosine.sqrt(), COSINE_ENTRIES);
        let table = side_of(&self.lost, side);
        interpolate(roughness, index_term, |offset| {
            let entry = offset * count(COSINE_ENTRIES) + first;
            mix(table[entry].into(), table[entry + 1].into(), along_cosine)
        })
    }

    #[cfg(test)]
    pub(super) fn lost_integral(&self, side: Side, roughness: f64, index_term: f64) -> f64 {
        let table = side_of(&self.lost_integral, side);
        interpolate(roughness, index_term, |offset| table[offset].into())
    }
}

#[cfg(test)]
fn side_of(table: &[f32], side: Side) -> &[f32] {
    let (outside, inside) = table.split_at(table.len() / count(SIDES));
    match side {
        Side::Outside => outside,
        Side::Inside => inside,
    }
}

fn floats(bytes: &[u8], axes: usize) -> impl Iterator<Item = f32> {
    let (chunks, _) = bytes.as_chunks();
    chunks
        .iter()
        .skip(axes)
        .map(|&chunk| f32::from_le_bytes(chunk))
}

#[cfg(test)]
fn interpolate(roughness: f64, index_term: f64, value: impl Fn(usize) -> f64) -> f64 {
    let (row, along_roughness) = cell(roughness, ROUGHNESS_ENTRIES);
    let (plane, along_index) = cell(index_term.sqrt().sqrt(), INDEX_ENTRIES);
    let at_plane = |plane: usize| {
        let offset = plane * count(ROUGHNESS_ENTRIES) + row;
        mix(value(offset), value(offset + 1), along_roughness)
    };
    mix(at_plane(plane), at_plane(plane + 1), along_index)
}

#[cfg(test)]
mod tests {
    use super::generate::{Generator, diffuse_integral, lost_integral};
    use super::reference::Lobe;
    use super::{
        COSINE_ENTRIES, DIFFUSE_INTEGRAL, DIRECTIONAL, INDEX_ENTRIES, LOST, LOST_INTEGRAL, PLANE,
        ROUGHNESS_ENTRIES, SIDES, Side, SpecularAlbedo,
    };
    use crate::render::grid::{axis, count};

    fn index_term(index: f64) -> f64 {
        (index - 1.0) / (index + 1.0)
    }

    impl SpecularAlbedo {
        fn white_diffuse_albedo(&self, cosine: f64, roughness: f64, term: f64) -> f64 {
            const STEPS: u16 = 1024;
            let transmitted = |cosine: f64| 1.0 - self.directional(cosine, roughness, term);
            let sum: f64 = (0..STEPS)
                .map(|step| {
                    let root = (f64::from(step) + 0.5) / f64::from(STEPS);
                    4.0 * root.powi(3) * transmitted(root * root)
                })
                .sum();
            transmitted(cosine) * sum / (f64::from(STEPS) * self.diffuse_integral(roughness, term))
        }
    }

    #[test]
    fn load_reads_every_entry() {
        let table = SpecularAlbedo::load(true);
        assert_eq!(table.directional.len(), PLANE * count(INDEX_ENTRIES));
        assert_eq!(
            table.diffuse_integral.len(),
            count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES)
        );
        let sizes = |bytes: &[u8]| -> Vec<u32> {
            let (chunks, rest) = bytes.as_chunks();
            assert_eq!(rest, []);
            let sizes = chunks.iter().map(|&chunk| u32::from_le_bytes(chunk));
            sizes.take(4).collect()
        };
        assert_eq!(sizes(DIRECTIONAL)[..3], [64, 64, 32]);
        assert_eq!(sizes(DIFFUSE_INTEGRAL)[..2], [64, 32]);
        for side in LOST {
            assert_eq!(sizes(side)[..3], [64, 64, 32]);
        }
        assert_eq!(sizes(LOST_INTEGRAL)[..3], [64, 32, 2]);
        assert_eq!(
            table.lost.len(),
            PLANE * count(INDEX_ENTRIES) * count(SIDES)
        );
        assert_eq!(
            table.lost_integral.len(),
            count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES) * count(SIDES)
        );
        let is_share = |value: &f32| (0.0..=1.0).contains(value);
        assert!(table.directional.iter().all(is_share));
        assert!(table.diffuse_integral.iter().all(is_share));
        assert!(table.lost.iter().all(is_share));
        assert!(
            table
                .lost_integral
                .iter()
                .all(|it| is_share(it) && *it > 0.0)
        );
        let without_glass = SpecularAlbedo::load(false);
        assert_eq!(without_glass.directional, table.directional);
        assert_eq!(
            (without_glass.lost, without_glass.lost_integral),
            (vec![], vec![])
        );
        for has_glass in [true, false] {
            let table = SpecularAlbedo::load(has_glass);
            let entries = [
                table.directional,
                table.diffuse_integral,
                table.lost,
                table.lost_integral,
            ]
            .concat();
            assert_eq!(
                SpecularAlbedo::byte_count(has_glass),
                u64::try_from(size_of_val(entries.as_slice())).unwrap()
            );
        }
    }

    #[test]
    fn directional_entries_are_reproducible() {
        let table = SpecularAlbedo::load(true);
        let generator = Generator::new();
        let entries = (0..INDEX_ENTRIES).flat_map(|index| {
            (0..ROUGHNESS_ENTRIES).flat_map(move |roughness| {
                (0..COSINE_ENTRIES).map(move |cosine| (cosine, roughness, index))
            })
        });
        let mut checked = 0;
        for (stored, (cosine, roughness, index)) in
            table.directional.iter().zip(entries).step_by(653)
        {
            let computed = generator.entry(cosine, roughness, index);
            assert_eq!(
                stored.to_bits(),
                computed.to_bits(),
                "cosine {cosine}, roughness {roughness}, index {index}: {stored} and {computed}"
            );
            checked += 1;
        }
        println!("{checked} entries are equal in every bit");
    }

    #[test]
    fn diffuse_integral_entries_are_reproducible() {
        let table = SpecularAlbedo::load(true);
        let rows = table.directional.chunks(count(COSINE_ENTRIES));
        for (entry, (stored, row)) in table.diffuse_integral.iter().zip(rows).enumerate() {
            assert_eq!(stored.to_bits(), diffuse_integral(row).to_bits(), "{entry}");
        }
        let smallest = table.diffuse_integral.iter().copied().fold(1.0, f32::min);
        println!("smallest entry {smallest:e}");
        assert!(smallest > 0.0);
    }

    #[test]
    fn lost_entries_are_reproducible() {
        let table = SpecularAlbedo::load(true);
        let generator = Generator::new();
        let entries = [Side::Outside, Side::Inside].into_iter().flat_map(|side| {
            (0..INDEX_ENTRIES).flat_map(move |index| {
                (0..ROUGHNESS_ENTRIES).flat_map(move |roughness| {
                    (0..COSINE_ENTRIES).map(move |cosine| (side, cosine, roughness, index))
                })
            })
        });
        let mut checked = 0;
        for (stored, (side, cosine, roughness, index)) in
            table.lost.iter().zip(entries).step_by(1301)
        {
            let computed = generator.lost_entry(side, cosine, roughness, index);
            assert_eq!(
                stored.to_bits(),
                computed.to_bits(),
                "{side:?}, cosine {cosine}, roughness {roughness}, index {index}: {stored} and {computed}"
            );
            checked += 1;
        }
        println!("{checked} entries are equal in every bit");
        let rows = table.lost.chunks(count(COSINE_ENTRIES));
        for (entry, (stored, row)) in table.lost_integral.iter().zip(rows).enumerate() {
            assert_eq!(stored.to_bits(), lost_integral(row).to_bits(), "{entry}");
        }
    }

    #[test]
    fn lost_entries_match_a_separate_integration_of_both_lobes() {
        const TOLERANCE: f64 = 0.006;
        const SMALLEST_COSINE: f64 = 1.0e-7;
        let table = SpecularAlbedo::load(true);
        for side in [Side::Outside, Side::Inside] {
            let mut largest = (0.0, None);
            for index in (0..INDEX_ENTRIES).step_by(6) {
                let term = axis(index, INDEX_ENTRIES).powi(4);
                for roughness in (0..ROUGHNESS_ENTRIES).step_by(5) {
                    let position = axis(roughness, ROUGHNESS_ENTRIES);
                    let ratio = (1.0 + term) / (1.0 - term);
                    let lobe = match side {
                        Side::Outside => Lobe::new(position, ratio),
                        Side::Inside => Lobe::new(position, 1.0 / ratio),
                    };
                    for entry in (0..COSINE_ENTRIES).step_by(9) {
                        let cosine = axis(entry, COSINE_ENTRIES).powi(2);
                        let kept = lobe.interface_albedo(cosine.max(SMALLEST_COSINE), 500, 192);
                        let error = (table.lost(side, cosine, position, term) - (1.0 - kept)).abs();
                        if error > largest.0 {
                            largest = (error, Some((entry, roughness, index)));
                        }
                    }
                }
            }
            println!(
                "{side:?}: largest error {:e} for entry (cosine, roughness, index) {:?}, margin {}",
                largest.0,
                largest.1,
                TOLERANCE / largest.0
            );
            assert!(largest.0 * 8.0 <= TOLERANCE, "{side:?}: {largest:?}");
        }
    }

    fn largest_directional_error(
        cosines: &(impl Iterator<Item = u16> + Clone),
        [radial, azimuthal]: [u16; 2],
    ) -> f64 {
        const SMALLEST_COSINE: f64 = 1.0e-6;
        let table = SpecularAlbedo::load(true);
        let mut largest = (0.0, None);
        for index in (1..INDEX_ENTRIES).step_by(6) {
            let term = axis(index, INDEX_ENTRIES).powi(4);
            for roughness in (0..ROUGHNESS_ENTRIES).step_by(3) {
                let position = axis(roughness, ROUGHNESS_ENTRIES);
                let lobe = Lobe::new(position, (1.0 + term) / (1.0 - term));
                for entry in cosines.clone() {
                    let cosine = axis(entry, COSINE_ENTRIES).powi(2);
                    let expected = lobe.albedo(cosine.max(SMALLEST_COSINE), radial, azimuthal);
                    let error = (table.directional(cosine, position, term) - expected).abs();
                    if error > largest.0 {
                        largest = (error, Some((entry, roughness, index)));
                    }
                }
            }
        }
        println!(
            "largest error {:e} for entry (cosine, roughness, index) {:?}",
            largest.0, largest.1
        );
        largest.0
    }

    #[test]
    fn directional_entries_match_a_separate_integration() {
        const TOLERANCE: f64 = 0.005;
        let grazing = largest_directional_error(&(1..6), [500, 64]);
        let others = largest_directional_error(&(6..COSINE_ENTRIES).step_by(3), [250, 32]);
        let error = grazing.max(others);
        println!("margin {}", TOLERANCE / error);
        assert!(error * 8.0 <= TOLERANCE, "{error:e}");
    }

    #[test]
    fn directional_entries_at_a_cosine_of_zero_hold_the_limit() {
        const TOLERANCE: f64 = 0.002;
        let error = largest_directional_error(&(0..1), [500, 64]);
        println!("margin {}", TOLERANCE / error);
        assert!(error * 8.0 <= TOLERANCE, "{error:e}");
    }

    #[test]
    fn white_surface_reflects_all_light() {
        const TOLERANCE: f64 = 0.005;
        let table = SpecularAlbedo::load(true);
        let mut largest = (0.0, None);
        for index in [1.15, 1.33, 1.5, 1.8, 2.3, 3.0] {
            for roughness in [
                0.0, 0.025, 0.035, 0.0385, 0.044, 0.087, 0.15, 0.25, 0.35, 0.5, 0.75, 1.0,
            ] {
                for cosine in [
                    0.01, 0.012, 0.015, 0.02, 0.03, 0.05, 0.1, 0.2, 0.4, 0.7, 1.0,
                ] {
                    let specular = Lobe::new(roughness, index).albedo(cosine, 250, 32);
                    let diffuse = table.white_diffuse_albedo(cosine, roughness, index_term(index));
                    let error: f64 = specular + diffuse - 1.0;
                    if error.abs() > largest.0 {
                        largest = (error.abs(), Some((cosine, roughness, index)));
                    }
                }
            }
        }
        println!(
            "largest error {:.5} for (cosine, roughness, index of refraction) {:?}",
            largest.0, largest.1
        );
        assert!(largest.0 <= TOLERANCE, "{largest:?}");
    }

    mod gpu {
        use slango::Buffer;

        use super::super::{Side, SpecularAlbedo};
        use crate::gpu::kernel::KernelSource;
        use crate::render::grid::round;
        use crate::render::testing::{context, memory};

        const LOOKUP: KernelSource = KernelSource {
            file: "albedo.slang",
            body: r#"
struct ProbeInputs
{
    ConstantBuffer<SpecularAlbedo> albedo;
    StructuredBuffer<float4> places;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> values;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(64, 1, 1)]
void look(uint3 thread : SV_DispatchThreadID)
{
    float4 place = inputs.places[thread.x];
    outputs.values[thread.x] = float4(
        inputs.albedo.directionalAt(place.x, place.y, place.z),
        inputs.albedo.diffuseIntegralAt(place.y, place.z),
        inputs.albedo.lostAt(place.w > 0.0, place.x, place.y, place.z),
        inputs.albedo.lostIntegralAt(place.w > 0.0, place.y, place.z));
}
"#,
            color: None,
        };

        #[test]
        fn gpu_lookup_agrees_with_the_tables_on_the_cpu() {
            const STEPS: u16 = 24;
            const TOLERANCE: f64 = 2.0e-6;

            let step = |index: u16| f64::from(index) / f64::from(STEPS - 1);
            let places: Vec<[f64; 3]> = (0..STEPS)
                .flat_map(|cosine| {
                    (0..STEPS).flat_map(move |roughness| {
                        (0..STEPS).map(move |index| {
                            [step(cosine).powi(2), step(roughness), step(index).powi(4)]
                        })
                    })
                })
                .collect();
            let side = |index: usize| {
                if index.is_multiple_of(2) {
                    Side::Outside
                } else {
                    Side::Inside
                }
            };
            let rounded: Vec<_> = places
                .iter()
                .enumerate()
                .map(|(index, &[x, y, z])| {
                    let is_outside = f32::from(side(index) == Side::Outside);
                    [round(x), round(y), round(z), is_outside]
                })
                .collect();

            let context = context();
            let table = SpecularAlbedo::load(true);
            let buffers = table.upload(&memory(&context)).unwrap();
            let module = context.load_kernel(&LOOKUP, None).unwrap();
            let inputs = Buffer::from_slice(context.device(), &rounded).unwrap();
            let outputs = Buffer::<[f32; 4]>::zeroed(context.device(), places.len()).unwrap();
            let mut call = module.kernel("look").unwrap().call();
            buffers.bind(&mut call);
            call.bind("inputs.places", &inputs)
                .bind("outputs.values", &outputs)
                .dispatch([u32::try_from(places.len()).unwrap(), 1, 1])
                .unwrap();

            let mut largest = [0.0_f64; 4];
            for (place, (&[cosine, roughness, term], found)) in
                places.iter().zip(outputs.read().unwrap()).enumerate()
            {
                let expected = [
                    table.directional(cosine, roughness, term),
                    table.diffuse_integral(roughness, term),
                    table.lost(side(place), cosine, roughness, term),
                    table.lost_integral(side(place), roughness, term),
                ];
                for (index, expected) in expected.into_iter().enumerate() {
                    let error = (f64::from(found[index]) - expected).abs();
                    assert!(
                        error <= TOLERANCE,
                        "{cosine}, {roughness}, {term}: {found:?} for {expected}"
                    );
                    largest[index] = largest[index].max(error);
                }
            }
            println!("largest errors {largest:?}");
        }
    }
}
