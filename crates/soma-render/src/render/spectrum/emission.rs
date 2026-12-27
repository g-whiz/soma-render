use super::sigmoid::SigmoidSpectrum;
use crate::Result;
use crate::error::require;
use crate::math::Rgb;
use crate::render::grid::round;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::render) struct EmissionSpectrum {
    pub(super) shape: SigmoidSpectrum,
    pub(super) scale: f32,
}

impl EmissionSpectrum {
    pub(in crate::render) fn from_color(color: Rgb) -> Result<Self> {
        Self::with_shape(color, |components| {
            SigmoidSpectrum::fit(components.map(|component| 0.5 * component))
        })
    }

    pub(super) fn with_shape(
        color: Rgb,
        shape: impl FnOnce([f64; 3]) -> SigmoidSpectrum,
    ) -> Result<Self> {
        let components = [color.r, color.g, color.b].map(f64::from);
        let largest = components.into_iter().fold(0.0, f64::max);
        let scale = round(2.0 * largest);
        let is_valid = components.iter().all(|&component| component >= 0.0) && scale.is_finite();
        require(
            is_valid,
            "convert a colour to an emission spectrum",
            "the colour is not three numbers of zero or more whose doubles are finite",
        )?;
        let shape = if largest > 0.0 {
            shape(components.map(|component| component / largest))
        } else {
            SigmoidSpectrum::HALF
        };
        Ok(Self { shape, scale })
    }

    pub(in crate::render) fn elements(self) -> [f32; 4] {
        let [square, linear, constant] = self.shape.coefficients;
        [square, linear, constant, self.scale]
    }

    #[cfg(test)]
    pub(super) fn at(self, wavelength: f64) -> f32 {
        self.scale * self.shape.at(wavelength)
    }
}

#[cfg(test)]
mod tests {
    use super::EmissionSpectrum;
    use crate::ErrorKind;
    use crate::math::Rgb;
    use crate::render::spectrum::reference;

    #[test]
    fn from_color_returns_the_colour_at_any_brightness() {
        const TOLERANCE: f64 = 2.0e-5;
        let mut largest = 0.0_f64;
        for scale in [1.0e-30, 1.0, 1000.0, 1.0e30_f32] {
            for [r, g, b] in [
                [1.0, 0.7, 0.4],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ] {
                let color = Rgb {
                    r: r * scale,
                    g: g * scale,
                    b: b * scale,
                };
                let spectrum = EmissionSpectrum::from_color(color).unwrap();
                let result = reference::rgb_under_daylight(|nm| spectrum.at(nm), 10);
                for (actual, expected) in result.into_iter().zip([color.r, color.g, color.b]) {
                    let error = (actual - f64::from(expected)).abs() / f64::from(scale);
                    largest = largest.max(error);
                }
            }
        }
        println!(
            "largest relative error {largest:e}, margin {}",
            TOLERANCE / largest
        );
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
    }

    #[test]
    fn from_color_keeps_black_black() {
        let spectrum = EmissionSpectrum::from_color(Rgb::default()).unwrap();
        assert_eq!(spectrum.scale, 0.0);
        assert_eq!(spectrum.at(555.0), 0.0);
    }

    #[test]
    fn from_color_rejects_a_negative_or_unbounded_component() {
        for value in [-0.1, f32::NAN, f32::INFINITY, f32::MAX] {
            for [r, g, b] in [[value, 0.5, 0.5], [0.5, value, 0.5], [0.5, 0.5, value]] {
                let error = EmissionSpectrum::from_color(Rgb { r, g, b }).unwrap_err();
                assert_eq!(error.kind(), ErrorKind::InvalidValue, "{value}");
            }
        }
    }
}
