use super::blackbody::Blackbody;
use super::emission::EmissionSpectrum;
use super::sigmoid::SigmoidSpectrum;
use crate::Result;
use crate::error::require;
use crate::math::Rgb;

pub(super) const NO_ILLUMINANT: f32 = 0.0;
pub(super) const DAYLIGHT_ILLUMINANT: f32 = -1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::render) struct SpectrumRecord {
    pub(in crate::render) coefficients: [f32; 4],
    pub(in crate::render) rgb: [f32; 4],
}

impl SpectrumRecord {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel of a render has spectral colours, so only the tests convert one"
        )
    )]
    pub(in crate::render) fn reflectance(color: Rgb) -> Result<Self> {
        let shape = SigmoidSpectrum::from_reflectance(color)?;
        Ok(Self::new(shape, 1.0, color, NO_ILLUMINANT))
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no kernel of a render has spectral colours, so only the tests convert one"
        )
    )]
    pub(in crate::render) fn emission(color: Rgb, temperature_kelvin: Option<f32>) -> Result<Self> {
        let EmissionSpectrum { shape, scale } = EmissionSpectrum::from_color(color)?;
        let Some(temperature_kelvin) = temperature_kelvin else {
            return Ok(Self::new(shape, scale, color, DAYLIGHT_ILLUMINANT));
        };
        let body = Blackbody::new(temperature_kelvin)?;
        let tint = body.rgb();
        let color = Rgb {
            r: color.r * tint.r,
            g: color.g * tint.g,
            b: color.b * tint.b,
        };
        let scale = scale * body.scale;
        require(
            [color.r, color.g, color.b, scale]
                .iter()
                .all(|value| value.is_finite()),
            "convert a colour with a colour temperature to an emission spectrum",
            "the light is too bright for single precision",
        )?;
        Ok(Self::new(shape, scale, color, temperature_kelvin))
    }

    fn new(shape: SigmoidSpectrum, scale: f32, color: Rgb, illuminant: f32) -> Self {
        let [square, linear, constant] = shape.coefficients;
        Self {
            coefficients: [square, linear, constant, scale],
            rgb: [color.r, color.g, color.b, illuminant],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SpectrumRecord;
    use crate::ErrorKind;
    use crate::math::Rgb;

    const ORANGE: Rgb = Rgb {
        r: 0.75,
        g: 0.5,
        b: 0.125,
    };

    #[test]
    fn emission_multiplies_the_colour_of_a_temperature_and_removes_negative_light() {
        let plain = SpectrumRecord::emission(ORANGE, None).unwrap();
        assert_eq!(plain.rgb[..3], [0.75, 0.5, 0.125]);

        let warm = SpectrumRecord::emission(ORANGE, Some(1500.0)).unwrap();
        assert!(
            warm.rgb[0] > 2.0 * plain.rgb[0] && warm.rgb[1] < plain.rgb[1],
            "{:?}",
            warm.rgb
        );
        assert_eq!(warm.rgb[2..], [0.0, 1500.0]);
        assert_eq!(warm.coefficients[..3], plain.coefficients[..3]);
    }

    #[test]
    fn emission_keeps_black_black_at_any_temperature() {
        for temperature in [None, Some(1500.0), Some(6500.0)] {
            let record = SpectrumRecord::emission(Rgb::default(), temperature).unwrap();
            assert_eq!(record.coefficients[3], 0.0, "{temperature:?}");
            assert_eq!(record.rgb[..3], [0.0; 3], "{temperature:?}");
        }
    }

    #[test]
    fn a_colour_or_a_temperature_without_a_spectrum_is_an_invalid_value() {
        let grey = |value| Rgb {
            r: value,
            g: value,
            b: value,
        };
        for result in [
            SpectrumRecord::reflectance(grey(1.5)),
            SpectrumRecord::reflectance(grey(-0.5)),
            SpectrumRecord::emission(grey(-0.5), None),
            SpectrumRecord::emission(grey(f32::MAX), None),
            SpectrumRecord::emission(ORANGE, Some(0.0)),
            SpectrumRecord::emission(grey(1.0e38), Some(1000.0)),
        ] {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidValue);
        }
    }
}
