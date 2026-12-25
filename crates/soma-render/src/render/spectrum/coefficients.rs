use std::sync::LazyLock;

use super::emission::EmissionSpectrum;
use super::sigmoid::SigmoidSpectrum;
use crate::Result;
use crate::math::Rgb;
use crate::render::grid::{axis, cell, count, mix, round};

const ENTRIES: u16 = 33;

pub(in crate::render) struct CoefficientTable {
    faces: [Vec<[f32; 3]>; 3],
}

impl CoefficientTable {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer converts no dome image, so only the tests read the table"
        )
    )]
    pub(in crate::render) fn shared() -> &'static Self {
        static TABLE: LazyLock<CoefficientTable> = LazyLock::new(CoefficientTable::new);
        &TABLE
    }

    fn new() -> Self {
        Self {
            faces: [0, 1, 2].map(|largest| {
                (0..ENTRIES)
                    .flat_map(|second| (0..ENTRIES).map(move |first| [first, second]))
                    .map(|[first, second]| {
                        let mut color = [0.5; 3];
                        color[(largest + 1) % 3] *= axis(first, ENTRIES);
                        color[(largest + 2) % 3] *= axis(second, ENTRIES);
                        SigmoidSpectrum::fit(color).coefficients
                    })
                    .collect()
            }),
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer converts no dome image, so only the tests read the table"
        )
    )]
    pub(in crate::render) fn emission(&self, color: Rgb) -> Result<EmissionSpectrum> {
        EmissionSpectrum::with_shape(color, |ratios| self.interpolate(ratios))
    }

    fn interpolate(&self, ratios: [f64; 3]) -> SigmoidSpectrum {
        let largest = ratios
            .iter()
            .position(|&ratio| ratio >= 1.0)
            .unwrap_or_default();
        let face = &self.faces[largest];
        let (first, along_first) = cell(ratios[(largest + 1) % 3], ENTRIES);
        let (second, along_second) = cell(ratios[(largest + 2) % 3], ENTRIES);
        let start = second * count(ENTRIES) + first;
        let entry = |index: usize| face[index].map(f64::from);
        let low = [entry(start), entry(start + 1)];
        let high = [
            entry(start + count(ENTRIES)),
            entry(start + count(ENTRIES) + 1),
        ];
        SigmoidSpectrum {
            coefficients: [0, 1, 2].map(|term| {
                round(mix(
                    mix(low[0][term], low[1][term], along_first),
                    mix(high[0][term], high[1][term], along_first),
                    along_second,
                ))
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CoefficientTable;
    use crate::math::Rgb;
    use crate::render::spectrum::emission::EmissionSpectrum;
    use crate::render::spectrum::reference;

    #[test]
    fn emission_stays_within_the_interpolation_error() {
        const TOLERANCE: f64 = 0.01;
        let table = CoefficientTable::shared();
        let mut largest = (0.0, None);
        for face in 0..3 {
            for first in 0..32_u8 {
                for second in 0..32_u8 {
                    let mut color = [3.0_f32; 3];
                    color[(face + 1) % 3] *= (f32::from(first) + 0.5) / 32.0;
                    color[(face + 2) % 3] *= (f32::from(second) + 0.5) / 32.0;
                    let [r, g, b] = color;
                    let spectrum = table.emission(Rgb { r, g, b }).unwrap();
                    let result = reference::rgb_under_daylight(|nm| spectrum.at(nm), 2);
                    for (actual, expected) in result.into_iter().zip(color) {
                        let error = (actual - f64::from(expected)).abs() / 3.0;
                        if error > largest.0 {
                            largest = (error, Some(color));
                        }
                    }
                }
            }
        }
        println!(
            "largest error {:.5} of the largest component, for {:?}",
            largest.0, largest.1
        );
        assert!(largest.0 <= TOLERANCE, "{largest:?}");
    }

    #[test]
    fn emission_equals_the_fit_at_the_entries() {
        let table = CoefficientTable::shared();
        for [r, g, b] in [
            [2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 2.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 2.0],
            [2.0, 0.0, 2.0],
            [2.0, 2.0, 2.0],
            [2.0, 0.5, 1.25],
            [0.5, 2.0, 1.25],
            [0.5, 1.25, 2.0],
            [0.0, 0.0, 0.0],
        ] {
            let color = Rgb { r, g, b };
            let fitted = EmissionSpectrum::from_color(color).unwrap();
            assert_eq!(table.emission(color).unwrap(), fitted, "{color:?}");
        }
    }
}
