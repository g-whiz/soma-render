use std::sync::Arc;

use super::check::{is_positive, is_zero_or_more};
use super::{Image, Transform};
use crate::Result;
use crate::error::require;
use crate::math::Rgb;

/// A light source with a position or a direction in the world.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Light {
    /// The name, which is for people and need not be unique.
    pub name: Arc<str>,
    /// The transform from the space of the light to the space of the world.
    pub transform: Transform,
    /// The shape that emits the light.
    pub shape: LightShape,
    /// The colour and the strength of the light.
    pub emission: Emission,
}

/// The shape of a [`Light`], with sizes in scene units.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum LightShape {
    /// A sphere around the local origin.
    Sphere {
        /// The radius, which is above zero.
        radius: f32,
    },
    /// A rectangle around the local origin in the local XY plane, which emits
    /// along the local -Z axis.
    Rect {
        /// The size along the local X axis, which is above zero.
        width: f32,
        /// The size along the local Y axis, which is above zero.
        height: f32,
    },
    /// A light at infinity that shines along the local -Z axis, such as the
    /// sun.
    Distant {
        /// The angle in degrees that the light covers in the sky, from 0 to
        /// 360.
        angle_degrees: f32,
    },
    /// A light at infinity that surrounds the scene, such as the sky.
    ///
    /// Only the linear part of the transform matters, because the dome has no
    /// position.
    Dome {
        /// The image that multiplies the emission, or [`None`] for one colour
        /// in every direction.
        ///
        /// Its columns are longitudes and its rows are latitudes. The top row
        /// is the local +Y axis, the centre column is +Z, and the column a
        /// quarter of the width from the left edge is +X.
        image: Option<Image>,
    },
}

/// The colour and the strength of a [`Light`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Emission {
    /// The colour of the light, whose components are zero or more.
    pub color: Rgb,
    /// The factor on the colour, which is zero or more. For a light with an
    /// intensity and an exposure, it is the intensity times two to the power
    /// of the exposure.
    pub scale: f32,
    /// The colour temperature in kelvin, which is above zero. It is the
    /// temperature of a glowing black body with the tint of the light.
    pub temperature_kelvin: Option<f32>,
    /// Whether the size of the light changes how much light it emits in total.
    pub normalization: Normalization,
}

/// How the size of a [`Light`] affects its emission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "the emission either is divided by the size or is not"
)]
pub enum Normalization {
    /// A larger light emits more light in total.
    None,
    /// The emission is divided by the size of the light in the world, so the
    /// size does not change the total. For a sphere or a rectangle, the size is
    /// its area. A dome has the size 1.
    BySize,
}

impl Light {
    pub(super) fn check(&self) -> Result<()> {
        const OPERATION: &str = "accept light";
        match self.shape {
            LightShape::Sphere { radius } => require(
                is_positive(radius),
                OPERATION,
                "the radius is not a finite number above zero",
            )?,
            LightShape::Rect { width, height } => require(
                is_positive(width) && is_positive(height),
                OPERATION,
                "the width and the height are not finite numbers above zero",
            )?,
            LightShape::Distant { angle_degrees } => require(
                (0.0..=360.0).contains(&angle_degrees),
                OPERATION,
                "the angle is not from 0 to 360 degrees",
            )?,
            LightShape::Dome { image: _ } => {}
        }
        let Rgb { r, g, b } = self.emission.color;
        require(
            [r, g, b].into_iter().all(is_zero_or_more),
            OPERATION,
            "the colour is not three finite numbers of zero or more",
        )?;
        require(
            is_zero_or_more(self.emission.scale),
            OPERATION,
            "the scale of the emission is not a finite number of zero or more",
        )?;
        require(
            self.emission.temperature_kelvin.is_none_or(is_positive),
            OPERATION,
            "the colour temperature is not a finite number above zero",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Emission, Light, LightShape, Normalization};
    use crate::ErrorKind;
    use crate::math::{Affine3, Rgb};
    use crate::scene::Transform;

    fn light(shape: LightShape) -> Light {
        Light {
            name: "light".into(),
            transform: Transform::new(Affine3::IDENTITY).unwrap(),
            shape,
            emission: Emission {
                color: Rgb {
                    r: 1.0,
                    g: 0.5,
                    b: 0.0,
                },
                scale: 0.0,
                temperature_kelvin: Some(6500.0),
                normalization: Normalization::None,
            },
        }
    }

    fn assert_invalid(light: &Light) {
        let error = light.check().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{light:?}");
    }

    fn assert_invalid_emission(change: impl Fn(&mut Emission)) {
        let mut dome = light(LightShape::Dome { image: None });
        change(&mut dome.emission);
        assert_invalid(&dome);
    }

    #[test]
    fn check_accepts_every_shape() {
        for shape in [
            LightShape::Sphere { radius: 1.0 },
            LightShape::Rect {
                width: 1.0,
                height: 2.0,
            },
            LightShape::Distant { angle_degrees: 0.0 },
            LightShape::Distant {
                angle_degrees: 360.0,
            },
            LightShape::Dome { image: None },
        ] {
            assert!(light(shape).check().is_ok());
        }
    }

    #[test]
    fn check_rejects_each_invalid_size() {
        for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_invalid(&light(LightShape::Sphere { radius: value }));
            assert_invalid(&light(LightShape::Rect {
                width: value,
                height: 1.0,
            }));
            assert_invalid(&light(LightShape::Rect {
                width: 1.0,
                height: value,
            }));
        }
        for angle_degrees in [-0.5, 360.5, f32::NAN, f32::INFINITY] {
            assert_invalid(&light(LightShape::Distant { angle_degrees }));
        }
    }

    #[test]
    fn check_rejects_each_invalid_emission() {
        for value in [-1.0, f32::NAN, f32::INFINITY] {
            assert_invalid_emission(|emission| emission.color.r = value);
            assert_invalid_emission(|emission| emission.color.g = value);
            assert_invalid_emission(|emission| emission.color.b = value);
            assert_invalid_emission(|emission| emission.scale = value);
        }
        for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_invalid_emission(|emission| emission.temperature_kelvin = Some(value));
        }
    }
}
