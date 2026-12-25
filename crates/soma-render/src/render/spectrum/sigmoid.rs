use super::film::{Film, from_columns, position};
use crate::Result;
use crate::math::{Rgb, dot};
use crate::render::grid::round;
use crate::scene::check::require;

const LARGEST_FITTED: f64 = 500.0;
const LARGEST_CONSTANT: f64 = 1.0e6;
const ITERATIONS: u8 = 60;
const SQUARED_ERROR_GOAL: f64 = 1.0e-20;
const FIRST_DAMPING: f64 = 1.0e-6;
const SMALLEST_DAMPING: f64 = 1.0e-14;
const LARGEST_DAMPING: f64 = 1.0e8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::render) struct SigmoidSpectrum {
    pub(super) coefficients: [f32; 3],
}

impl SigmoidSpectrum {
    pub(super) const HALF: Self = Self {
        coefficients: [0.0; 3],
    };

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer converts no material, so only the tests fit a reflectance"
        )
    )]
    pub(in crate::render) fn from_reflectance(color: Rgb) -> Result<Self> {
        let target = [color.r, color.g, color.b].map(f64::from);
        require(
            target.iter().all(|value| (0.0..=1.0).contains(value)),
            "fit a reflectance spectrum",
            "the colour is not three numbers from zero to one",
        )?;
        Ok(Self::fit(target))
    }

    pub(super) fn fit(target: [f64; 3]) -> Self {
        let smallest = target.into_iter().fold(1.0, f64::min);
        let largest = target.into_iter().fold(0.0, f64::max);
        let coefficients = if smallest >= largest {
            [0.0, 0.0, constant_coefficient(largest)]
        } else {
            let grey = target.iter().sum::<f64>() / 3.0;
            Fit::new([0.0, 0.0, constant_coefficient(grey)], target)
                .refine(target)
                .coefficients
        };
        Self {
            coefficients: coefficients.map(round),
        }
    }

    #[cfg(test)]
    pub(super) fn at(self, wavelength: f64) -> f32 {
        let [a, b, c] = self.coefficients;
        let position = round(position(wavelength));
        let x = (a * position + b) * position + c;
        0.5 + x / (2.0 * (1.0 + x * x).sqrt())
    }
}

fn constant_coefficient(reflectance: f64) -> f64 {
    let spread = (reflectance * (1.0 - reflectance)).sqrt().abs();
    let coefficient = (reflectance - 0.5) / spread;
    coefficient.clamp(-LARGEST_CONSTANT, LARGEST_CONSTANT)
}

struct Fit {
    coefficients: [f64; 3],
    residual: [f64; 3],
    derivatives: [[f64; 3]; 3],
    squared_error: f64,
}

impl Fit {
    fn new(coefficients: [f64; 3], goal: [f64; 3]) -> Self {
        let [square, linear, constant] = coefficients;
        let mut residual = goal.map(|component| -component);
        let mut derivatives = [[0.0; 3]; 3];
        for node in Film::shared().nodes() {
            let t = position(node.wavelength);
            let x = (square * t + linear) * t + constant;
            let inverse_root = (1.0 + x * x).sqrt().recip();
            let value = 0.5 + 0.5 * x * inverse_root;
            let slope = 0.5 * inverse_root * inverse_root * inverse_root;
            for (row, weight) in node.rgb_weight.into_iter().enumerate() {
                let response = weight * node.daylight;
                residual[row] += response * value;
                derivatives[0][row] += response * slope * t * t;
                derivatives[1][row] += response * slope * t;
                derivatives[2][row] += response * slope;
            }
        }
        Self {
            coefficients,
            residual,
            derivatives,
            squared_error: dot(residual, residual),
        }
    }

    fn refine(self, goal: [f64; 3]) -> Self {
        let mut best = self;
        let mut damping = FIRST_DAMPING;
        for _ in 0..ITERATIONS {
            if best.squared_error <= SQUARED_ERROR_GOAL || damping > LARGEST_DAMPING {
                break;
            }
            let next = Self::new(best.step(damping), goal);
            let is_bounded = next
                .coefficients
                .iter()
                .all(|coefficient| coefficient.abs() <= LARGEST_FITTED);
            if is_bounded && next.squared_error < best.squared_error {
                best = next;
                damping = (damping * 0.1).max(SMALLEST_DAMPING);
            } else {
                damping *= 10.0;
            }
        }
        best
    }

    fn step(&self, damping: f64) -> [f64; 3] {
        let mut normal = self
            .derivatives
            .map(|column| self.derivatives.map(|other| dot(column, other)));
        for (index, column) in normal.iter_mut().enumerate() {
            column[index] *= 1.0 + damping;
        }
        let gradient = self.derivatives.map(|column| dot(column, self.residual));
        let change = from_columns(normal).inverse().apply_linear(gradient);
        [0, 1, 2].map(|index| self.coefficients[index] - change[index])
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::{ProptestConfig, proptest};

    use super::SigmoidSpectrum;
    use crate::ErrorKind;
    use crate::math::Rgb;
    use crate::render::spectrum::reference;

    fn round_trip_error(color: [f32; 3]) -> f64 {
        let [r, g, b] = color;
        let spectrum = SigmoidSpectrum::from_reflectance(Rgb { r, g, b }).unwrap();
        reference::rgb_under_daylight(|nm| spectrum.at(nm), 5)
            .into_iter()
            .zip(color)
            .map(|(actual, expected)| (actual - f64::from(expected)).abs())
            .fold(0.0, f64::max)
    }

    fn assert_round_trip(colors: impl IntoIterator<Item = [f32; 3]>, tolerance: f64) -> f64 {
        let mut largest = (0.0, None);
        for color in colors {
            let error = round_trip_error(color);
            assert!(error.is_finite(), "{color:?}");
            if error >= largest.0 {
                largest = (error, Some(color));
            }
        }
        println!(
            "largest error {:e} for {:?}, tolerance {tolerance:e}",
            largest.0, largest.1
        );
        assert!(largest.0 <= tolerance, "{largest:?}");
        largest.0
    }

    fn combinations(values: &[f32]) -> impl Iterator<Item = [f32; 3]> {
        values.iter().flat_map(move |&r| {
            values
                .iter()
                .flat_map(move |&g| values.iter().map(move |&b| [r, g, b]))
        })
    }

    #[test]
    fn fit_returns_every_colour_of_a_grid() {
        const TOLERANCE: f64 = 2.0e-5;
        let steps: Vec<f32> = (0..=10_u8).map(|step| f32::from(step) / 10.0).collect();
        let largest = assert_round_trip(combinations(&steps), TOLERANCE);
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
    }

    #[test]
    fn fit_comes_close_to_colours_next_to_black_and_white() {
        const TOLERANCE: f64 = 0.001;
        let dark = [0.0, 1.0e-30, 0.001, 0.004, 0.008, 0.02];
        assert_round_trip(combinations(&dark), TOLERANCE);
        assert_round_trip(combinations(&dark.map(|value| 1.0 - value)), TOLERANCE);
    }

    #[test]
    fn fit_comes_close_to_colours_next_to_the_faces_of_the_cube() {
        const TOLERANCE: f64 = 0.001;
        let near = [
            0.0,
            f32::MIN_POSITIVE,
            1.0e-6,
            1.0e-3,
            0.5,
            0.999,
            1.0 - f32::EPSILON,
            1.0,
        ];
        assert_round_trip(combinations(&near), TOLERANCE);
    }

    #[test]
    fn grey_is_a_constant_that_reaches_zero_and_one() {
        for value in [-0.0, 0.0, 0.18, 0.5, 1.0] {
            let grey = Rgb {
                r: value,
                g: value,
                b: value,
            };
            let spectrum = SigmoidSpectrum::from_reflectance(grey).unwrap();
            assert_eq!(spectrum.coefficients[..2], [0.0, 0.0]);
            for nm in [360.0, 555.0, 830.0] {
                assert!(
                    (spectrum.at(nm) - value).abs() <= 8.0 * f32::EPSILON,
                    "{value}"
                );
            }
        }
        let mixed = SigmoidSpectrum::from_reflectance(Rgb {
            r: -0.0,
            g: 0.0,
            b: 0.0,
        })
        .unwrap();
        assert_eq!(mixed.coefficients, [0.0, 0.0, -1.0e6]);
        let ends = [0.0, 1.0].map(|value| {
            SigmoidSpectrum::from_reflectance(Rgb {
                r: value,
                g: value,
                b: value,
            })
            .unwrap()
        });
        assert_eq!(ends.map(|spectrum| spectrum.at(555.0)), [0.0, 1.0]);
        assert_eq!(
            ends.map(|spectrum| spectrum.coefficients[2]),
            [-1.0e6, 1.0e6]
        );
    }

    #[test]
    fn from_reflectance_rejects_a_colour_outside_the_range() {
        for value in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            for color in [[value, 0.5, 0.5], [0.5, value, 0.5], [0.5, 0.5, value]] {
                let [r, g, b] = color;
                let error = SigmoidSpectrum::from_reflectance(Rgb { r, g, b }).unwrap_err();
                assert_eq!(error.kind(), ErrorKind::InvalidValue, "{color:?}");
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

        #[test]
        fn fit_returns_any_colour(r in 0.0..=1.0_f32, g in 0.0..=1.0_f32, b in 0.0..=1.0_f32) {
            let error = round_trip_error([r, g, b]);
            assert!(error <= 0.001, "{error}");
        }
    }
}
