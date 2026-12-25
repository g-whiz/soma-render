use openusd::usd::Prim;
use soma_render::math::Affine3;
use soma_render::scene::{Emission, Light, LightShape, Normalization, UpAxis};

use crate::convert::{asset, color, differs_from_default, flag, narrow, number, placement, token};
use crate::problem::{Attempt, Failure};
use crate::text::Short;
use crate::walk::{Reader, type_name};

const Z_POLE: Affine3 = Affine3 {
    x_axis: [1.0, 0.0, 0.0],
    y_axis: [0.0, 0.0, 1.0],
    z_axis: [0.0, -1.0, 0.0],
    translation: [0.0; 3],
};

const IGNORED_PREFIXES: [&str; 4] = [
    "inputs:shaping:",
    "inputs:shadow:",
    "collection:lightLink:",
    "collection:shadowLink:",
];

const IGNORED_SETTINGS: [&str; 3] = ["inputs:diffuse", "inputs:specular", "treatAsPoint"];

const IGNORED_RELATIONSHIPS: [&str; 4] = [
    "portals",
    "light:filters",
    "collection:lightLink:excludes",
    "collection:shadowLink:excludes",
];

impl Reader<'_> {
    pub(crate) fn read_light(&mut self, prim: &Prim, to_world: Affine3) -> Attempt<()> {
        let type_name = type_name(prim)?;
        let number = |name: &str| number(&prim.attribute(name), &self.time);
        let mut to_world = to_world;
        let mut ignored_texture = None;
        let shape = match type_name.as_str() {
            "SphereLight" => LightShape::Sphere {
                radius: size("inputs:radius", number("inputs:radius")?)?,
            },
            "RectLight" => {
                ignored_texture = Some("inputs:texture:file");
                LightShape::Rect {
                    width: size("inputs:width", number("inputs:width")?)?,
                    height: size("inputs:height", number("inputs:height")?)?,
                }
            }
            "DistantLight" => LightShape::Distant {
                angle_degrees: number("inputs:angle")?,
            },
            "DomeLight" => self.dome(prim)?,
            "DomeLight_1" => {
                if self.has_z_pole(prim)? {
                    to_world = to_world * Z_POLE;
                }
                self.dome(prim)?
            }
            other => {
                return Err(Failure::unsupported(format!(
                    "lights of the type {} are not supported",
                    Short(other)
                )));
            }
        };
        let light = Light {
            name: prim.path().as_str().into(),
            transform: placement(to_world)?,
            shape,
            emission: self.emission(prim)?,
        };
        self.edit.add_light(light)?;
        self.warn_about_light(prim, ignored_texture)
    }

    fn emission(&mut self, prim: &Prim) -> Attempt<Emission> {
        let input = |name: &str| prim.attribute(name);
        let intensity = f64::from(number(&input("inputs:intensity"), &self.time)?);
        let exposure = f64::from(number(&input("inputs:exposure"), &self.time)?);
        let temperature_kelvin = if flag(&input("inputs:enableColorTemperature"), &self.time)? {
            Some(number(&input("inputs:colorTemperature"), &self.time)?)
        } else {
            None
        };
        let normalization = if flag(&input("inputs:normalize"), &self.time)? {
            Normalization::BySize
        } else {
            Normalization::None
        };
        let color_input = input("inputs:color");
        self.warn_about_color_space(prim, &color_input, "color")?;
        Ok(Emission {
            color: color(&color_input, &self.time)?,
            scale: narrow(intensity * exposure.exp2()),
            temperature_kelvin,
            normalization,
        })
    }

    fn dome(&mut self, prim: &Prim) -> Attempt<LightShape> {
        let format = token(&prim.attribute("inputs:texture:format"), &self.time)?;
        if !["automatic", "latlong"].contains(&format.as_str()) {
            return Err(Failure::unsupported(format!(
                "dome lights with the texture format {:?} are not supported",
                Short(&format)
            )));
        }
        let file = prim.attribute("inputs:texture:file");
        Ok(LightShape::Dome {
            image: self.image(&file)?,
        })
    }

    fn has_z_pole(&self, prim: &Prim) -> Attempt<bool> {
        match token(&prim.attribute("poleAxis"), &self.time)?.as_str() {
            "scene" => Ok(self.up_axis == UpAxis::Z),
            "Y" => Ok(false),
            "Z" => Ok(true),
            other => Err(Failure::invalid(format!(
                "{:?} is not a valid pole axis",
                Short(other)
            ))),
        }
    }

    fn warn_about_light(&mut self, prim: &Prim, texture: Option<&str>) -> Attempt<()> {
        let mut ignored = Vec::new();
        for name in prim.authored_property_names()? {
            let name = name.as_str();
            let attribute = prim.attribute(name);
            if name.starts_with("inputs:") && attribute.has_authored_connections()? {
                ignored.push(format!("the connection of {name}"));
            }
            let is_ignored = IGNORED_SETTINGS.contains(&name)
                || IGNORED_PREFIXES
                    .iter()
                    .any(|prefix| name.starts_with(prefix));
            if is_ignored && differs_from_default(&attribute, &self.time)? {
                ignored.push(name.to_owned());
            }
            if Some(name) == texture
                && asset(&attribute, &self.time)?.is_some_and(|file| !file.asset_path().is_empty())
            {
                ignored.push(name.to_owned());
            }
            if IGNORED_RELATIONSHIPS.contains(&name)
                && !prim.relationship(name).targets()?.is_empty()
            {
                ignored.push(name.to_owned());
            }
        }
        self.report_ignored(prim.path(), "light", &ignored);
        Ok(())
    }
}

fn size(name: &str, size: f32) -> Attempt<f32> {
    if size == 0.0 {
        return Err(Failure::unsupported(format!(
            "lights whose {name} is 0 are not supported"
        )));
    }
    Ok(size)
}
