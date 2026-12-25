use super::film::{Film, LONGEST_WAVELENGTH};
use crate::math::Rgb;
use crate::render::grid::round;
use crate::{Error, ErrorKind, Result};

const SECOND_RADIATION_CONSTANT: f64 = 1.438_776_877e7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::render) struct Blackbody {
    temperature_kelvin: f32,
    scale: f32,
}

impl Blackbody {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer converts no light, so only the tests make a blackbody"
        )
    )]
    pub(in crate::render) fn new(temperature_kelvin: f32) -> Result<Self> {
        let luminance: f64 = Film::shared()
            .nodes()
            .iter()
            .map(|node| node.luminance_weight * shape(node.wavelength, temperature_kelvin))
            .sum();
        let scale = round(luminance.recip());
        if temperature_kelvin > 0.0 && scale.is_normal() && scale > 0.0 {
            Ok(Self {
                temperature_kelvin,
                scale,
            })
        } else {
            Err(Error::new(
                ErrorKind::InvalidValue,
                "compute the spectrum of a blackbody",
                format!("a body at {temperature_kelvin} K has no visible light to normalize"),
            ))
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the renderer converts no light, so only the tests make a blackbody"
        )
    )]
    pub(in crate::render) fn rgb(self) -> Rgb {
        let mut sum = [0.0; 3];
        for node in Film::shared().nodes() {
            let radiance = f64::from(self.scale) * shape(node.wavelength, self.temperature_kelvin);
            for (component, weight) in sum.iter_mut().zip(node.rgb_weight) {
                *component += weight * radiance;
            }
        }
        let [r, g, b] = sum.map(|component| round(component.max(0.0)));
        Rgb { r, g, b }
    }
}

fn shape(wavelength: f64, temperature_kelvin: f32) -> f64 {
    let at =
        |wavelength: f64| SECOND_RADIATION_CONSTANT / (wavelength * f64::from(temperature_kelvin));
    let (exponent, longest) = (at(wavelength), at(LONGEST_WAVELENGTH));
    (LONGEST_WAVELENGTH / wavelength).powi(5) * (longest - exponent).exp() * (-longest).exp_m1()
        / (-exponent).exp_m1()
}

#[cfg(test)]
mod tests {
    use super::{Blackbody, shape};
    use crate::ErrorKind;
    use crate::math::Rgb;
    use crate::render::spectrum::reference;

    const TEMPERATURES: [f32; 7] = [1000.0, 1500.0, 1900.0, 2856.0, 4000.0, 6500.0, 10_000.0];

    #[test]
    fn new_gives_the_luminance_of_white() {
        const TOLERANCE: f64 = 1.0e-5;
        let mut largest = 0.0_f64;
        for temperature in [150.0, 500.0, 1.0e6, f32::MAX]
            .into_iter()
            .chain(TEMPERATURES)
        {
            let scale = Blackbody::new(temperature).unwrap().scale;
            let luminance = reference::xyz(|nm| f64::from(scale) * shape(nm, temperature), 100)[1];
            println!("{temperature} K: luminance {luminance}, scale {scale:e}");
            largest = largest.max((luminance - 1.0).abs());
        }
        println!("largest error {largest:e}, margin {}", TOLERANCE / largest);
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
    }

    #[test]
    fn shape_follows_the_law_of_planck() {
        const TOLERANCE: f64 = 1.0e-7;
        let mut largest = 0.0_f64;
        for temperature in TEMPERATURES {
            let planck = |nm: f64| {
                let metres = nm * 1.0e-9;
                let exponent = 6.626_070_15e-34 * 299_792_458.0
                    / (metres * 1.380_649e-23 * f64::from(temperature));
                metres.powi(-5) / (exponent.exp() - 1.0)
            };
            for nm in [360.0, 444.0, 555.0, 700.0, 830.0] {
                let expected = planck(nm) / planck(830.0);
                largest = largest.max((shape(nm, temperature) / expected - 1.0).abs());
            }
        }
        println!(
            "largest relative error {largest:e}, margin {}",
            TOLERANCE / largest
        );
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
    }

    #[test]
    fn rgb_matches_the_reference_without_negative_components() {
        const TOLERANCE: f64 = 5.0e-6;
        let mut largest = 0.0_f64;
        for temperature in TEMPERATURES {
            let body = Blackbody::new(temperature).unwrap();
            let expected = reference::rgb(|nm| f64::from(body.scale) * shape(nm, temperature), 100);
            let Rgb { r, g, b } = body.rgb();
            println!("{temperature} K: {r} {g} {b}, unclamped {expected:?}");
            for (actual, expected) in [r, g, b].into_iter().zip(expected) {
                largest = largest.max((f64::from(actual) - expected.max(0.0)).abs());
            }
        }
        println!("largest error {largest:e}, margin {}", TOLERANCE / largest);
        assert!(largest * 8.0 <= TOLERANCE, "{largest:e}");
        assert_eq!(Blackbody::new(1000.0).unwrap().rgb().b, 0.0);
    }

    #[test]
    fn new_rejects_a_body_without_visible_light() {
        for temperature in [
            0.0,
            f32::MIN_POSITIVE,
            0.01,
            -1.0,
            -100.0,
            -5000.0,
            -1.0e6,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ] {
            let error = Blackbody::new(temperature).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{temperature}");
        }
    }
}
