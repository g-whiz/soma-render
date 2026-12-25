use std::sync::Arc;

use super::Transform;
use super::check::{is_positive, is_zero_or_more};
use crate::Result;
use crate::error::require;

/// A camera, which looks along its local -Z axis with +Y up.
///
/// Every length is in scene units, including the focal length and the
/// aperture, which other programs often give in millimetres.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Camera {
    /// The name, which is for people and need not be unique.
    pub name: Arc<str>,
    /// The transform from the space of the camera to the space of the world.
    pub transform: Transform,
    /// The distance from the lens to the film, which is above zero.
    pub focal_length: f32,
    /// The width and the height of the film, which are above zero.
    pub aperture: [f32; 2],
    /// The horizontal and the vertical offset of the film from the axis of the
    /// lens.
    pub aperture_offset: [f32; 2],
    /// The distances before and beyond which the camera sees nothing. The first
    /// is zero or more and less than the second.
    pub clipping_range: [f32; 2],
    /// The lens for depth of field, or [`None`] for a pinhole camera, in which
    /// everything is sharp.
    pub lens: Option<Lens>,
}

/// The lens of a [`Camera`] with depth of field.
///
/// Depth of field is the blur of things nearer or farther than the focus
/// distance.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Lens {
    /// The focal length divided by the diameter of the opening, which is above
    /// zero. A smaller number blurs more.
    pub f_stop: f32,
    /// The distance at which things are sharp, which is zero or more.
    pub focus_distance: f32,
}

impl Camera {
    pub(super) fn check(&self) -> Result<()> {
        const OPERATION: &str = "accept camera";
        let [near, far] = self.clipping_range;
        require(
            is_positive(self.focal_length),
            OPERATION,
            "the focal length is not a finite number above zero",
        )?;
        require(
            self.aperture.into_iter().all(is_positive),
            OPERATION,
            "the aperture is not two finite numbers above zero",
        )?;
        require(
            self.aperture_offset.into_iter().all(f32::is_finite),
            OPERATION,
            "the aperture offset is not finite",
        )?;
        require(
            is_zero_or_more(near) && far.is_finite() && near < far,
            OPERATION,
            "the clipping range is not two finite numbers with 0 <= near < far",
        )?;
        if let Some(lens) = self.lens {
            require(
                is_positive(lens.f_stop),
                OPERATION,
                "the f-stop is not a finite number above zero",
            )?;
            require(
                is_zero_or_more(lens.focus_distance),
                OPERATION,
                "the focus distance is not a finite number of zero or more",
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, Lens};
    use crate::ErrorKind;
    use crate::math::Affine3;
    use crate::scene::Transform;

    fn valid() -> Camera {
        Camera {
            name: "camera".into(),
            transform: Transform::new(Affine3::IDENTITY).unwrap(),
            focal_length: 0.5,
            aperture: [0.36, 0.24],
            aperture_offset: [0.0, -0.1],
            clipping_range: [0.0, 1000.0],
            lens: Some(Lens {
                f_stop: 2.8,
                focus_distance: 0.0,
            }),
        }
    }

    fn assert_invalid(change: impl Fn(&mut Camera)) {
        let mut camera = valid();
        change(&mut camera);
        let error = camera.check().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{camera:?}");
    }

    fn assert_invalid_lens(f_stop: f32, focus_distance: f32) {
        assert_invalid(|camera| {
            camera.lens = Some(Lens {
                f_stop,
                focus_distance,
            });
        });
    }

    #[test]
    fn check_rejects_each_invalid_number() {
        assert!(valid().check().is_ok());
        for value in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_invalid(|camera| camera.focal_length = value);
            assert_invalid(|camera| camera.aperture[0] = value);
            assert_invalid(|camera| camera.aperture[1] = value);
            assert_invalid_lens(value, 1.0);
        }
        for value in [f32::NAN, f32::INFINITY] {
            assert_invalid(|camera| camera.aperture_offset[0] = value);
            assert_invalid(|camera| camera.aperture_offset[1] = value);
        }
        for value in [-1.0, f32::NAN, f32::INFINITY] {
            assert_invalid_lens(1.0, value);
        }
        for range in [
            [-1.0, 1.0],
            [1.0, 1.0],
            [2.0, 1.0],
            [f32::NAN, 1.0],
            [0.0, f32::NAN],
            [0.0, f32::INFINITY],
        ] {
            assert_invalid(|camera| camera.clipping_range = range);
        }
    }
}
