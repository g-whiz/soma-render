#[cfg(test)]
mod generate;

use super::grid::{cell, count, mix};

const COSINE_ENTRIES: u16 = 64;
const ROUGHNESS_ENTRIES: u16 = 64;
const INDEX_ENTRIES: u16 = 32;

const PLANE: usize = count(COSINE_ENTRIES) * count(ROUGHNESS_ENTRIES);

static DIRECTIONAL: &[u8] = include_bytes!("albedo/directional.bin");
static DIFFUSE_INTEGRAL: &[u8] = include_bytes!("albedo/diffuse_integral.bin");

#[cfg(not(test))]
const _: () = assert!(
    DIRECTIONAL.len() == size_of::<f32>() * (3 + PLANE * (count(INDEX_ENTRIES) - 1))
        && DIFFUSE_INTEGRAL.len()
            == size_of::<f32>() * (2 + count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES)),
    "the tables of the specular albedo do not have the declared size"
);

pub(super) struct SpecularAlbedo {
    directional: Vec<f32>,
    diffuse_integral: Vec<f32>,
}

impl SpecularAlbedo {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel receives the albedo tables, so only the tests read them"
        )
    )]
    pub(super) fn load() -> Self {
        let mut directional = vec![0.0; PLANE];
        directional.extend(floats(DIRECTIONAL, 3));
        Self {
            directional,
            diffuse_integral: floats(DIFFUSE_INTEGRAL, 2).collect(),
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel receives the albedo tables, so only the tests read them"
        )
    )]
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

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel receives the albedo tables, so only the tests read them"
        )
    )]
    pub(super) fn diffuse_integral(&self, roughness: f64, index_term: f64) -> f64 {
        interpolate(roughness, index_term, |offset| {
            self.diffuse_integral[offset].into()
        })
    }
}

fn floats(bytes: &[u8], axes: usize) -> impl Iterator<Item = f32> {
    let (chunks, _) = bytes.as_chunks();
    chunks
        .iter()
        .skip(axes)
        .map(|&chunk| f32::from_le_bytes(chunk))
}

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
    use super::generate::{Generator, diffuse_integral};
    use super::{
        COSINE_ENTRIES, DIFFUSE_INTEGRAL, DIRECTIONAL, INDEX_ENTRIES, PLANE, ROUGHNESS_ENTRIES,
        SpecularAlbedo,
    };
    use crate::render::grid::{axis, count};

    const SMALLEST_WIDTH: f64 = 1.0e-3;

    #[derive(Clone, Copy)]
    struct Lobe {
        width: f64,
        index: f64,
    }

    impl Lobe {
        fn new(roughness: f64, index: f64) -> Self {
            Self {
                width: roughness.powi(2).max(SMALLEST_WIDTH),
                index,
            }
        }

        fn fresnel(self, cosine: f64) -> f64 {
            if self.index.is_infinite() {
                return 1.0;
            }
            let g = (self.index * self.index - 1.0 + cosine * cosine).sqrt();
            let ratio = (g - cosine) / (g + cosine);
            let other = (cosine * (g + cosine) - 1.0) / (cosine * (g - cosine) + 1.0);
            0.5 * ratio * ratio * (1.0 + other * other)
        }

        fn masking(self, cosine: f64) -> f64 {
            let tangent = cosine.acos().tan() * self.width;
            0.5 * (tangent.hypot(1.0) - 1.0)
        }

        fn joint_masking(self, cosine_out: f64, cosine_in: f64) -> f64 {
            1.0 / (1.0 + self.masking(cosine_out) + self.masking(cosine_in))
        }

        fn albedo(self, cosine: f64, radial: u16, azimuthal: u16) -> f64 {
            let sine = cosine.acos().sin();
            let mut sum = 0.0;
            for step in 0..azimuthal {
                let turn = (f64::from(step) + 0.5) / f64::from(azimuthal);
                let along = (std::f64::consts::PI * turn).cos();
                for step in 0..radial {
                    let share = (f64::from(step) + 0.5) / f64::from(radial);
                    let steep = share.powi(4);
                    let slope = self.width * ((1.0 - steep) / steep).sqrt();
                    let upright = slope.hypot(1.0).recip();
                    let facing = upright * (cosine + sine * slope * along);
                    let cosine_in = 2.0 * facing * upright - cosine;
                    if facing > 0.0 && cosine_in > 0.0 {
                        sum += 4.0
                            * share.powi(3)
                            * self.fresnel(facing)
                            * self.joint_masking(cosine, cosine_in)
                            * facing
                            / (cosine * upright);
                    }
                }
            }
            sum / (f64::from(radial) * f64::from(azimuthal))
        }
    }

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
        let table = SpecularAlbedo::load();
        assert_eq!(table.directional.len(), PLANE * count(INDEX_ENTRIES));
        assert_eq!(
            table.diffuse_integral.len(),
            count(ROUGHNESS_ENTRIES) * count(INDEX_ENTRIES)
        );
        let sizes = |bytes: &[u8]| -> Vec<u32> {
            let (chunks, rest) = bytes.as_chunks();
            assert_eq!(rest, []);
            let sizes = chunks.iter().map(|&chunk| u32::from_le_bytes(chunk));
            sizes.take(3).collect()
        };
        assert_eq!(sizes(DIRECTIONAL), [64, 64, 32]);
        assert_eq!(sizes(DIFFUSE_INTEGRAL)[..2], [64, 32]);
        let is_share = |value: &f32| (0.0..=1.0).contains(value);
        assert!(table.directional.iter().all(is_share));
        assert!(table.diffuse_integral.iter().all(is_share));
    }

    #[test]
    fn directional_entries_are_reproducible() {
        let table = SpecularAlbedo::load();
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
        let table = SpecularAlbedo::load();
        let rows = table.directional.chunks(count(COSINE_ENTRIES));
        for (entry, (stored, row)) in table.diffuse_integral.iter().zip(rows).enumerate() {
            assert_eq!(stored.to_bits(), diffuse_integral(row).to_bits(), "{entry}");
        }
        let smallest = table.diffuse_integral.iter().copied().fold(1.0, f32::min);
        println!("smallest entry {smallest:e}");
        assert!(smallest > 0.0);
    }

    fn largest_directional_error(
        cosines: &(impl Iterator<Item = u16> + Clone),
        [radial, azimuthal]: [u16; 2],
    ) -> f64 {
        const SMALLEST_COSINE: f64 = 1.0e-6;
        let table = SpecularAlbedo::load();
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
        let table = SpecularAlbedo::load();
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
}
