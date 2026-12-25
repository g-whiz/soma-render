use std::num::NonZeroU32;

use super::grid::round;
use super::target::invalid;
use crate::Result;
use crate::math::dot;
use crate::scene::Camera;

const LARGEST_COMPONENT: f64 = 1.0e18;

#[derive(Debug)]
pub(super) struct CameraFrame {
    pub(super) corner: [f32; 3],
    pub(super) right: [f32; 3],
    pub(super) down: [f32; 3],
    pub(super) clipping_range: [f32; 2],
}

impl CameraFrame {
    pub(super) fn new(camera: &Camera, resolution: [NonZeroU32; 2]) -> Result<Self> {
        let [columns, rows] = resolution.map(|side| f64::from(side.get()));
        let matrix = camera.transform.matrix();
        let film_width = f64::from(camera.aperture[0]);
        let film_height = film_width * rows / columns;
        let [offset_x, offset_y] = camera.aperture_offset.map(f64::from);

        let film_distance = f64::from(camera.focal_length);
        let scale = 1.0 / (film_distance * dot(matrix.z_axis, matrix.z_axis).sqrt());
        let in_world = |x: f64, y: f64, z: f64| {
            matrix
                .apply_linear([x, y, z])
                .map(|component| component * scale)
        };
        let corner = in_world(
            offset_x - film_width / 2.0,
            offset_y + film_height / 2.0,
            -film_distance,
        );
        let across = in_world(film_width, 0.0, 0.0);
        let along = in_world(0.0, -film_height, 0.0);
        let is_usable = [corner, across, along]
            .as_flattened()
            .iter()
            .all(|component| component.abs() <= LARGEST_COMPONENT);
        if !is_usable {
            return Err(invalid("the field of view of the camera is too wide"));
        }
        Ok(Self {
            corner: corner.map(round),
            right: across.map(|component| round(component / columns)),
            down: along.map(|component| round(component / rows)),
            clipping_range: camera.clipping_range,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::CameraFrame;
    use crate::ErrorKind;
    use crate::math::Affine3;
    use crate::render::testing::camera;
    use crate::scene::{Camera, Transform};

    fn frame(camera: &Camera) -> CameraFrame {
        let resolution = [4, 2].map(|side| NonZeroU32::new(side).unwrap());
        CameraFrame::new(camera, resolution).unwrap()
    }

    #[test]
    fn new_puts_the_first_pixel_at_the_top_left_and_ignores_the_vertical_aperture() {
        let camera = Camera {
            focal_length: 2.0,
            aperture: [4.0, 100.0],
            ..camera()
        };
        let frame = frame(&camera);
        assert_eq!(frame.corner, [-1.0, 0.5, -1.0]);
        assert_eq!(frame.right, [0.5, 0.0, 0.0]);
        assert_eq!(frame.down, [0.0, -0.5, 0.0]);
    }

    #[test]
    fn new_shifts_the_film_by_both_offsets() {
        let camera = Camera {
            focal_length: 2.0,
            aperture: [4.0, 2.0],
            aperture_offset: [1.0, -0.5],
            ..camera()
        };
        assert_eq!(frame(&camera).corner, [-0.5, 0.25, -1.0]);
    }

    #[test]
    fn new_does_not_depend_on_the_scale_of_the_camera() {
        let turned = |scale: f64| Camera {
            transform: Transform::new(Affine3 {
                x_axis: [0.0, 0.0, -scale],
                y_axis: [0.0, scale, 0.0],
                z_axis: [scale, 0.0, 0.0],
                translation: [1.0, 2.0, 3.0],
            })
            .unwrap(),
            focal_length: 2.0,
            aperture: [4.0, 2.0],
            ..camera()
        };
        for scale in [1.0, 0.25] {
            let frame = frame(&turned(scale));
            assert_eq!(frame.corner, [-1.0, 0.5, 1.0]);
            assert_eq!(frame.right, [0.0, 0.0, -0.5]);
            assert_eq!(frame.down, [0.0, -0.5, 0.0]);
        }
    }

    #[test]
    fn new_rejects_a_field_of_view_that_overflows() {
        let camera = Camera {
            focal_length: 1.0e-30,
            ..camera()
        };
        let error = CameraFrame::new(&camera, [NonZeroU32::MIN; 2]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);
    }
}
