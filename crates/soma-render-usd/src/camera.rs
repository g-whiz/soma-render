use openusd::usd::Prim;
use openusd_schemas::geom::{self, CameraSchema as _};
use soma_render::math::Affine3;
use soma_render::scene::{Camera, Lens};

use crate::convert::{differs_from_default, number, pair, placement, token};
use crate::problem::{Attempt, Failure};
use crate::text::Short;
use crate::walk::Reader;

const IGNORED_SETTINGS: [&str; 6] = [
    "clippingPlanes",
    "exposure",
    "exposure:iso",
    "exposure:time",
    "exposure:fStop",
    "exposure:responsivity",
];

const SCENE_UNITS_PER_CAMERA_UNIT: f32 = 0.1;

impl Reader<'_> {
    pub(crate) fn read_camera(&mut self, prim: &Prim, to_world: Affine3) -> Attempt<()> {
        let schema = geom::Camera::from_prim_unchecked(prim.clone());
        match token(&schema.projection_attr(), &self.time)?.as_str() {
            "perspective" => {}
            "orthographic" => {
                return Err(Failure::unsupported(
                    "orthographic cameras are not supported",
                ));
            }
            other => {
                return Err(Failure::invalid(format!(
                    "{:?} is not a valid projection",
                    Short(other)
                )));
            }
        }
        let length = |attribute| {
            number(&attribute, &self.time).map(|length| length * SCENE_UNITS_PER_CAMERA_UNIT)
        };
        let f_stop = number(&schema.f_stop_attr(), &self.time)?;
        if !f_stop.is_finite() || f_stop < 0.0 {
            return Err(Failure::invalid(
                "fStop is not a finite number of zero or more",
            ));
        }
        let lens = if f_stop > 0.0 {
            Some(Lens {
                f_stop,
                focus_distance: number(&schema.focus_distance_attr(), &self.time)?,
            })
        } else {
            None
        };
        let camera = Camera {
            name: prim.path().as_str().into(),
            transform: placement(to_world)?,
            focal_length: length(schema.focal_length_attr())?,
            aperture: [
                length(schema.horizontal_aperture_attr())?,
                length(schema.vertical_aperture_attr())?,
            ],
            aperture_offset: [
                length(schema.horizontal_aperture_offset_attr())?,
                length(schema.vertical_aperture_offset_attr())?,
            ],
            clipping_range: pair(&schema.clipping_range_attr(), &self.time)?,
            lens,
        };
        self.edit.add_camera(camera)?;
        let mut ignored = Vec::new();
        for name in IGNORED_SETTINGS {
            if differs_from_default(&prim.attribute(name), &self.time)? {
                ignored.push(name.to_owned());
            }
        }
        self.report_ignored(prim.path(), "camera", &ignored);
        Ok(())
    }
}
