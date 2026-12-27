use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem::discriminant;

use super::upload::{check_size, checked_u32, visible_materials};
use crate::math::{Rgb, Vec2, Vec3};
use crate::node::CHECKERBOARD;
use crate::scene::{Input, Material, Node, OutputRef, Scene, Value};
use crate::{Error, ErrorKind, Result};

const TRANSLATE: &str = "translate the materials of the scene";

const OPEN_PBR: &str = "ND_open_pbr_surface_surfaceshader";
const PREVIEW_SURFACE: &str = "UsdPreviewSurface";

const MAX_PROBLEMS: usize = 100;
const MAX_QUOTED_BYTES: usize = 1024;

type Record = [[f32; 4]; 6];

#[derive(Debug, Default)]
pub(super) struct MaterialTable {
    pub(super) indices: Vec<u32>,
    pub(super) records: Vec<Record>,
}

impl MaterialTable {
    pub(super) fn new(scene: &Scene, instance_materials: &[u32]) -> Result<Self> {
        let used: HashSet<u32> = instance_materials.iter().copied().collect();
        check_size("materials", used.len() + 1, size_of::<Record>())?;
        let mut records = vec![OpenPbr::default().to_record()];
        let mut index_of = HashMap::from([(0, 0)]);
        let mut problems = Problems::default();
        for (id, material) in scene.materials() {
            let id = id.get().get();
            if used.contains(&id) {
                index_of.insert(id, checked_u32(records.len()));
                records.push(translate(material, &mut problems).to_record());
            }
        }
        problems.check()?;
        Ok(Self {
            indices: instance_materials.iter().map(|id| index_of[id]).collect(),
            records,
        })
    }
}

/// Checks that the renderer supports the materials of a scene.
///
/// Use it to find every unsupported part of a scene without a GPU.
/// [`Render::new`](super::Render::new) reports the same problems, but only when
/// the image shows a parameter of a material. This function checks every
/// material of a visible instance, whatever an image would show.
///
/// # Examples
///
/// ```
/// use soma_render::render::check_materials;
/// # use soma_render::scene::{Scene, SceneMetadata, UpAxis};
/// # let scene = Scene::new(SceneMetadata {
/// #     up_axis: UpAxis::Y,
/// #     metres_per_unit: 1.0,
/// #     time_codes_per_second: 24.0,
/// #     time_range: None,
/// # })?;
///
/// check_materials(&scene)?;
/// # Ok::<(), soma_render::Error>(())
/// ```
///
/// # Errors
///
/// Returns an [`Error`] of the kind [`ErrorKind::UnsupportedMaterial`] when a
/// material has a part that the renderer does not support. The text of the error
/// lists the first 100 such parts and the number of the others. The kind is
/// [`ErrorKind::SceneTooLarge`] when the materials do not fit in a buffer of a
/// GPU.
pub fn check_materials(scene: &Scene) -> Result<()> {
    MaterialTable::new(scene, &visible_materials(scene)).map(drop)
}

#[derive(Default)]
struct Problems {
    listed: Vec<String>,
    omitted: usize,
}

impl Problems {
    fn add(&mut self, problem: fmt::Arguments<'_>) {
        if self.listed.len() < MAX_PROBLEMS {
            self.listed.push(problem.to_string());
        } else {
            self.omitted += 1;
        }
    }

    fn check(&self) -> Result<()> {
        if self.listed.is_empty() {
            return Ok(());
        }
        let omitted = (self.omitted > 0).then(|| format!("and {} more", self.omitted));
        let lines: Vec<&str> = std::iter::once("the renderer does not support a part of them")
            .chain(self.listed.iter().map(String::as_str))
            .chain(omitted.as_deref())
            .collect();
        Err(Error::new(
            ErrorKind::UnsupportedMaterial,
            TRANSLATE,
            lines.join("\n  "),
        ))
    }
}

struct Short<'a>(&'a str);

impl fmt::Debug for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(text) = self;
        let kept = &text[..text.floor_char_boundary(MAX_QUOTED_BYTES)];
        write!(f, "{kept:?}")?;
        if kept.len() < text.len() {
            write!(f, "... ({} bytes)", text.len())?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct OpenPbr {
    base_weight: f32,
    base_color: BaseColor,
    base_metalness: f32,
    specular_weight: f32,
    specular_color: Rgb,
    specular_roughness: f32,
    specular_ior: f32,
    emission_luminance: f32,
    emission_color: Rgb,
    geometry_opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum BaseColor {
    Constant(Rgb),
    Texture(TextureInputs),
}

#[derive(Clone, Debug, PartialEq)]
struct TextureInputs {
    color1: Rgb,
    color2: Rgb,
    tiling: Vec2,
    offset: Vec2,
}

impl Default for OpenPbr {
    fn default() -> Self {
        Self {
            base_weight: 1.0,
            base_color: BaseColor::Constant(grey(0.8)),
            base_metalness: 0.0,
            specular_weight: 1.0,
            specular_color: grey(1.0),
            specular_roughness: 0.3,
            specular_ior: 1.5,
            emission_luminance: 0.0,
            emission_color: grey(1.0),
            geometry_opacity: 1.0,
        }
    }
}

impl OpenPbr {
    fn preview_surface() -> Self {
        Self {
            base_color: BaseColor::Constant(grey(0.18)),
            specular_roughness: 0.5,
            emission_luminance: 1.0,
            emission_color: grey(0.0),
            ..Self::default()
        }
    }

    fn to_record(&self) -> Record {
        let Self {
            base_weight,
            base_color,
            base_metalness,
            specular_weight,
            specular_color,
            specular_roughness,
            specular_ior,
            emission_luminance,
            emission_color,
            geometry_opacity,
        } = self;
        let (has_texture, texture) = match base_color {
            BaseColor::Constant(color) => (
                0.0,
                &TextureInputs {
                    color1: *color,
                    color2: *color,
                    tiling: Vec2::default(),
                    offset: Vec2::default(),
                },
            ),
            BaseColor::Texture(inputs) => (1.0, inputs),
        };
        let TextureInputs {
            color1,
            color2,
            tiling,
            offset,
        } = texture;
        let with = |color: &Rgb, last: f32| [color.r, color.g, color.b, last];
        [
            with(color1, *base_weight),
            with(color2, *base_metalness),
            with(specular_color, *specular_weight),
            with(emission_color, *emission_luminance),
            [
                *specular_roughness,
                *specular_ior,
                *geometry_opacity,
                has_texture,
            ],
            [tiling.x, tiling.y, offset.x, offset.y],
        ]
    }
}

impl Default for TextureInputs {
    fn default() -> Self {
        Self {
            color1: grey(1.0),
            color2: grey(0.0),
            tiling: Vec2 { x: 8.0, y: 8.0 },
            offset: Vec2::default(),
        }
    }
}

fn grey(value: f32) -> Rgb {
    Rgb {
        r: value,
        g: value,
        b: value,
    }
}

enum Target<'surface> {
    Number(&'surface mut f32),
    Color(&'surface mut Rgb),
    Pair(&'surface mut Vec2),
    BaseColor(&'surface mut BaseColor),
    Fixed(Value),
    Unsupported,
}

fn open_pbr_input<'surface>(surface: &'surface mut OpenPbr, name: &str) -> Target<'surface> {
    let number = |value| Target::Fixed(Value::Float(value));
    let color = |r, g, b| Target::Fixed(Value::Color(Rgb { r, g, b }));
    match name {
        "base_weight" => Target::Number(&mut surface.base_weight),
        "base_color" => Target::BaseColor(&mut surface.base_color),
        "base_metalness" => Target::Number(&mut surface.base_metalness),
        "specular_weight" => Target::Number(&mut surface.specular_weight),
        "specular_color" => Target::Color(&mut surface.specular_color),
        "specular_roughness" => Target::Number(&mut surface.specular_roughness),
        "specular_ior" => Target::Number(&mut surface.specular_ior),
        "emission_luminance" => Target::Number(&mut surface.emission_luminance),
        "emission_color" => Target::Color(&mut surface.emission_color),
        "geometry_opacity" => Target::Number(&mut surface.geometry_opacity),
        "base_diffuse_roughness"
        | "specular_roughness_anisotropy"
        | "transmission_weight"
        | "transmission_depth"
        | "transmission_scatter_anisotropy"
        | "transmission_dispersion_scale"
        | "subsurface_weight"
        | "subsurface_scatter_anisotropy"
        | "fuzz_weight"
        | "coat_weight"
        | "coat_roughness"
        | "coat_roughness_anisotropy"
        | "thin_film_weight" => number(0.0),
        "fuzz_roughness" | "thin_film_thickness" => number(0.5),
        "subsurface_radius" | "coat_darkening" => number(1.0),
        "thin_film_ior" => number(1.4),
        "coat_ior" => number(1.6),
        "transmission_dispersion_abbe_number" => number(20.0),
        "transmission_scatter" => color(0.0, 0.0, 0.0),
        "subsurface_color" => color(0.8, 0.8, 0.8),
        "subsurface_radius_scale" => color(1.0, 0.5, 0.25),
        "transmission_color" | "fuzz_color" | "coat_color" => color(1.0, 1.0, 1.0),
        "geometry_thin_walled" => Target::Fixed(Value::Bool(false)),
        _ => Target::Unsupported,
    }
}

fn preview_surface_input<'surface>(surface: &'surface mut OpenPbr, name: &str) -> Target<'surface> {
    let number = |value| Target::Fixed(Value::Float(value));
    match name {
        "diffuseColor" => Target::BaseColor(&mut surface.base_color),
        "metallic" => Target::Number(&mut surface.base_metalness),
        "roughness" => Target::Number(&mut surface.specular_roughness),
        "ior" => Target::Number(&mut surface.specular_ior),
        "emissiveColor" => Target::Color(&mut surface.emission_color),
        "opacity" => Target::Number(&mut surface.geometry_opacity),
        "useSpecularWorkflow" => Target::Fixed(Value::Int(0)),
        "specularColor" => Target::Fixed(Value::Color(grey(0.0))),
        "clearcoat" | "opacityThreshold" => number(0.0),
        "clearcoatRoughness" => number(0.01),
        "opacityMode" => Target::Fixed(Value::Text("transparent".into())),
        "normal" => Target::Fixed(Value::Vec3(Vec3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        })),
        _ => Target::Unsupported,
    }
}

fn checkerboard_input<'inputs>(inputs: &'inputs mut TextureInputs, name: &str) -> Target<'inputs> {
    match name {
        "color1" => Target::Color(&mut inputs.color1),
        "color2" => Target::Color(&mut inputs.color2),
        "uvtiling" => Target::Pair(&mut inputs.tiling),
        "uvoffset" => Target::Pair(&mut inputs.offset),
        _ => Target::Unsupported,
    }
}

fn has_value(node: &Node, input: &str, default: &Value, value: &Value) -> bool {
    match node.inputs.get(input) {
        None => default == value,
        Some(Input::Value(found)) => found == value || discriminant(found) != discriminant(value),
        Some(Input::Connection(_)) => false,
    }
}

fn is_unused_in_open_pbr(node: &Node, name: &str) -> bool {
    let is = |input, default, value| {
        has_value(node, input, &Value::Float(default), &Value::Float(value))
    };
    let is_metal = || is("base_metalness", 0.0, 1.0);
    let has_no_transmission = || is_metal() || is("transmission_weight", 0.0, 0.0);
    let has_no_subsurface = || is_metal() || is("subsurface_weight", 0.0, 0.0);
    match name {
        "base_color" => is("base_weight", 1.0, 0.0),
        "base_diffuse_roughness" => is_metal() || is("base_weight", 1.0, 0.0),
        "specular_color" => is("specular_weight", 1.0, 0.0),
        "specular_roughness_anisotropy" => is("specular_roughness", 0.3, 0.0),
        "geometry_tangent" => {
            is("specular_roughness_anisotropy", 0.0, 0.0) || is("specular_roughness", 0.3, 0.0)
        }
        "transmission_weight" | "subsurface_weight" => is_metal(),
        "transmission_color"
        | "transmission_depth"
        | "transmission_scatter"
        | "transmission_scatter_anisotropy"
        | "transmission_dispersion_scale"
        | "transmission_dispersion_abbe_number" => has_no_transmission(),
        "subsurface_color"
        | "subsurface_radius"
        | "subsurface_radius_scale"
        | "subsurface_scatter_anisotropy" => has_no_subsurface(),
        "geometry_thin_walled" => has_no_transmission() && has_no_subsurface(),
        "coat_color"
        | "coat_roughness"
        | "coat_roughness_anisotropy"
        | "coat_ior"
        | "coat_darkening"
        | "geometry_coat_normal"
        | "geometry_coat_tangent" => is("coat_weight", 0.0, 0.0),
        "fuzz_color" | "fuzz_roughness" => is("fuzz_weight", 0.0, 0.0),
        "thin_film_thickness" | "thin_film_ior" => is("thin_film_weight", 0.0, 0.0),
        "emission_color" => is("emission_luminance", 0.0, 0.0),
        _ => false,
    }
}

fn is_unused_in_preview_surface(node: &Node, name: &str) -> bool {
    let is = |input, default, value| {
        has_value(node, input, &Value::Float(default), &Value::Float(value))
    };
    match name {
        "clearcoatRoughness" => is("clearcoat", 0.0, 0.0),
        "specularColor" => has_value(node, "useSpecularWorkflow", &Value::Int(0), &Value::Int(0)),
        "opacityMode" | "opacityThreshold" => is("opacity", 1.0, 1.0),
        "displacement" | "occlusion" => true,
        _ => false,
    }
}

fn translate(material: &Material, problems: &mut Problems) -> OpenPbr {
    let mut reader = Reader { material, problems };
    let output = material.graph.surface();
    let node = reader.node(output);
    match &*node.definition {
        OPEN_PBR => {
            reader.check_output(output, "out");
            reader.read(
                node,
                OpenPbr::default(),
                open_pbr_input,
                is_unused_in_open_pbr,
            )
        }
        PREVIEW_SURFACE => {
            reader.check_output(output, "surface");
            reader.read(
                node,
                OpenPbr::preview_surface(),
                preview_surface_input,
                is_unused_in_preview_surface,
            )
        }
        _ => {
            reader.report(node, format_args!("is not supported"));
            OpenPbr::default()
        }
    }
}

struct Reader<'a> {
    material: &'a Material,
    problems: &'a mut Problems,
}

impl<'a> Reader<'a> {
    fn node(&self, output: &OutputRef) -> &'a Node {
        &self.material.graph.nodes()[output.node]
    }

    fn report(&mut self, node: &Node, problem: fmt::Arguments<'_>) {
        let [material, node, definition] =
            [&self.material.name, &node.name, &node.definition].map(|it| Short(it));
        self.problems.add(format_args!(
            "material {material:?}, node {node:?}: the definition {definition:?} {problem}"
        ));
    }

    fn check_output(&mut self, output: &OutputRef, expected: &str) {
        if *output.output != *expected {
            let name = Short(&output.output);
            self.report(
                self.node(output),
                format_args!("has no output {name:?} that is supported"),
            );
        }
    }

    fn read<T>(
        &mut self,
        node: &Node,
        mut result: T,
        find: for<'t> fn(&'t mut T, &str) -> Target<'t>,
        is_unused: fn(&Node, &str) -> bool,
    ) -> T {
        for (name, input) in &node.inputs {
            if is_unused(node, name) {
                continue;
            }
            let target = find(&mut result, name);
            if let Err(problem) = self.read_input(target, input) {
                let name = Short(name);
                self.report(node, format_args!("has the input {name:?}, {problem}"));
            }
        }
        result
    }

    fn read_input(
        &mut self,
        target: Target<'_>,
        input: &Input,
    ) -> std::result::Result<(), &'static str> {
        const WRONG_TYPE: &str = "whose value has the wrong type";

        match (target, input) {
            (Target::Unsupported, _) => return Err("which is not supported"),
            (Target::Number(number), Input::Value(Value::Float(value))) => *number = *value,
            (
                Target::Color(color) | Target::BaseColor(BaseColor::Constant(color)),
                Input::Value(Value::Color(value)),
            ) => *color = *value,
            (Target::Pair(pair), Input::Value(Value::Vec2(value))) => *pair = *value,
            (Target::BaseColor(color), Input::Connection(output)) => {
                *color = BaseColor::Texture(self.read_texture(output));
            }
            (Target::Fixed(default), Input::Value(value)) => {
                if discriminant(value) != discriminant(&default) {
                    return Err(WRONG_TYPE);
                }
                if *value != default {
                    return Err("which is supported only with its default value");
                }
            }
            (
                Target::Number(_) | Target::Color(_) | Target::Pair(_) | Target::Fixed(_),
                Input::Connection(_),
            ) => return Err("which cannot be connected to another node"),
            (
                Target::Number(_) | Target::Color(_) | Target::Pair(_) | Target::BaseColor(_),
                Input::Value(_),
            ) => return Err(WRONG_TYPE),
        }
        Ok(())
    }

    fn read_texture(&mut self, output: &OutputRef) -> TextureInputs {
        let node = self.node(output);
        if *node.definition != *CHECKERBOARD {
            self.report(node, format_args!("is not supported"));
            return TextureInputs::default();
        }
        self.check_output(output, "out");
        self.read(
            node,
            TextureInputs::default(),
            checkerboard_input,
            |_, _| false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BaseColor, MAX_PROBLEMS, MaterialTable, OpenPbr, Problems, TextureInputs, check_materials,
        translate,
    };
    use crate::ErrorKind;
    use crate::math::{Rgb, Vec2, Vec3};
    use crate::render::testing::{at, camera, connection, material, node, scene, triangle};
    use crate::scene::{Input, Material, Value, Visibility};

    const RED: Rgb = Rgb {
        r: 0.75,
        g: 0.25,
        b: 0.125,
    };
    const BLUE: Rgb = Rgb {
        r: 0.0,
        g: 0.5,
        b: 1.0,
    };

    fn number(value: f32) -> Input {
        Input::Value(Value::Float(value))
    }

    fn color(value: Rgb) -> Input {
        Input::Value(Value::Color(value))
    }

    fn open_pbr(inputs: &[(&str, Input)]) -> Material {
        let surface = node("surface", "ND_open_pbr_surface_surfaceshader", inputs);
        material("test", vec![surface], "out")
    }

    fn preview(inputs: &[(&str, Input)]) -> Material {
        let surface = node("surface", "UsdPreviewSurface", inputs);
        material("test", vec![surface], "surface")
    }

    fn translated(material: &Material) -> Result<OpenPbr, Vec<String>> {
        let mut problems = Problems::default();
        let surface = translate(material, &mut problems);
        if problems.listed.is_empty() {
            Ok(surface)
        } else {
            Err(problems.listed)
        }
    }

    #[test]
    fn translate_gives_the_defaults_of_each_definition() {
        let constant = |value| {
            BaseColor::Constant(Rgb {
                r: value,
                g: value,
                b: value,
            })
        };
        let open_pbr = translated(&open_pbr(&[])).unwrap();
        assert_eq!(open_pbr, OpenPbr::default());
        assert_eq!(open_pbr.base_color, constant(0.8));

        let preview = translated(&preview(&[])).unwrap();
        assert_eq!(preview.base_color, constant(0.18));
        assert_eq!(preview.specular_roughness.to_bits(), 0.5_f32.to_bits());
        assert_eq!(preview.specular_ior.to_bits(), 1.5_f32.to_bits());
        let [red, ..] = preview.to_record()[3];
        assert_eq!(red.to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn translate_reads_every_supported_input() {
        let open_pbr = translated(&open_pbr(&[
            ("base_weight", number(0.5)),
            ("base_color", color(RED)),
            ("base_metalness", number(0.25)),
            ("specular_weight", number(0.75)),
            ("specular_color", color(BLUE)),
            ("specular_roughness", number(0.125)),
            ("specular_ior", number(1.25)),
            ("emission_luminance", number(3.0)),
            ("emission_color", color(RED)),
            ("geometry_opacity", number(0.875)),
        ]));
        let expected = OpenPbr {
            base_weight: 0.5,
            base_color: BaseColor::Constant(RED),
            base_metalness: 0.25,
            specular_weight: 0.75,
            specular_color: BLUE,
            specular_roughness: 0.125,
            specular_ior: 1.25,
            emission_luminance: 3.0,
            emission_color: RED,
            geometry_opacity: 0.875,
        };
        assert_eq!(open_pbr.unwrap(), expected);

        let preview = translated(&preview(&[
            ("diffuseColor", color(RED)),
            ("metallic", number(0.25)),
            ("roughness", number(0.125)),
            ("ior", number(1.25)),
            ("emissiveColor", color(BLUE)),
            ("opacity", number(0.875)),
        ]));
        let expected = OpenPbr {
            base_weight: 1.0,
            specular_weight: 1.0,
            specular_color: Rgb {
                r: 1.0,
                g: 1.0,
                b: 1.0,
            },
            emission_luminance: 1.0,
            emission_color: BLUE,
            ..expected
        };
        assert_eq!(preview.unwrap(), expected);
    }

    #[test]
    fn translate_accepts_an_unsupported_input_only_with_its_default() {
        let normal = |z| Input::Value(Value::Vec3(Vec3 { x: 0.0, y: 0.0, z }));
        let workflow = |value| Input::Value(Value::Int(value));
        for (name, default, other) in [
            ("coat_weight", number(0.0), number(0.5)),
            ("fuzz_weight", number(0.0), number(0.5)),
            ("transmission_weight", number(0.0), number(0.5)),
            ("subsurface_weight", number(0.0), number(0.5)),
            ("thin_film_weight", number(0.0), number(0.5)),
            ("base_diffuse_roughness", number(0.0), number(0.5)),
            ("specular_roughness_anisotropy", number(0.0), number(0.5)),
        ] {
            assert!(translated(&open_pbr(&[(name, default)])).is_ok(), "{name}");
            assert!(translated(&open_pbr(&[(name, other)])).is_err(), "{name}");
        }
        for (name, default, other) in [
            ("clearcoat", number(0.0), number(0.5)),
            ("normal", normal(1.0), normal(-1.0)),
            ("useSpecularWorkflow", workflow(0), workflow(1)),
        ] {
            assert!(translated(&preview(&[(name, default)])).is_ok(), "{name}");
            assert!(translated(&preview(&[(name, other)])).is_err(), "{name}");
        }
    }

    #[test]
    fn translate_accepts_only_the_default_opacity_mode_of_a_translucent_surface() {
        let mode = |name: &str| Input::Value(Value::Text(name.into()));
        for (name, default, other) in [
            ("opacityMode", mode("transparent"), mode("presence")),
            ("opacityThreshold", number(0.0), number(0.5)),
        ] {
            let with = |opacity, value: &Input| {
                translated(&preview(&[
                    ("opacity", number(opacity)),
                    (name, value.clone()),
                ]))
            };
            assert!(with(0.5, &default).is_ok(), "{name}");
            assert!(with(0.5, &other).is_err(), "{name}");
            assert!(with(1.0, &other).is_ok(), "{name}");
        }
    }

    #[test]
    fn translate_reports_a_wrong_type_once_and_not_as_another_value() {
        let whole = |value| Input::Value(Value::Int(value));
        for inputs in [
            vec![("coat_weight", whole(0))],
            vec![("coat_weight", whole(0)), ("coat_color", color(RED))],
            vec![
                ("base_metalness", whole(1)),
                ("subsurface_weight", number(0.5)),
            ],
        ] {
            let problems = translated(&open_pbr(&inputs)).unwrap_err();
            let [problem] = problems.as_slice() else {
                panic!("{problems:#?}");
            };
            let expected = format!(
                "has the input {:?}, whose value has the wrong type",
                inputs[0].0
            );
            assert!(problem.ends_with(&expected), "{problem}");
        }
    }

    #[test]
    fn translate_ignores_an_active_layer_that_another_input_hides() {
        let transmission = [
            "transmission_color",
            "transmission_depth",
            "transmission_scatter",
            "transmission_scatter_anisotropy",
            "transmission_dispersion_scale",
            "transmission_dispersion_abbe_number",
            "geometry_thin_walled",
        ];
        let subsurface = [
            "subsurface_color",
            "subsurface_radius",
            "subsurface_radius_scale",
            "subsurface_scatter_anisotropy",
            "geometry_thin_walled",
        ];
        for (names, active, switch, off) in [
            (
                transmission.as_slice(),
                "transmission_weight",
                "base_metalness",
                1.0,
            ),
            (&subsurface, "subsurface_weight", "base_metalness", 1.0),
            (
                &["geometry_tangent"],
                "specular_roughness_anisotropy",
                "specular_roughness",
                0.0,
            ),
        ] {
            for &name in names {
                let is_ignored = |switch_value| {
                    let problems = translated(&open_pbr(&[
                        (active, number(0.5)),
                        (switch, number(switch_value)),
                        (name, Input::Value(Value::Int(9))),
                    ]));
                    let quoted = format!("{name:?}");
                    problems.map_or_else(|it| !it.iter().any(|it| it.contains(&quoted)), |_| true)
                };
                assert!(is_ignored(off) && !is_ignored(0.5), "{name}");
            }
        }
    }

    type Unused = (&'static [&'static str], &'static str, Option<f32>);

    const UNUSED_IN_OPEN_PBR: [Unused; 11] = [
        (
            &[
                "coat_color",
                "coat_roughness",
                "coat_roughness_anisotropy",
                "coat_ior",
                "coat_darkening",
                "geometry_coat_normal",
                "geometry_coat_tangent",
            ],
            "coat_weight",
            None,
        ),
        (&["fuzz_color", "fuzz_roughness"], "fuzz_weight", None),
        (
            &["thin_film_thickness", "thin_film_ior"],
            "thin_film_weight",
            None,
        ),
        (
            &[
                "transmission_color",
                "transmission_depth",
                "transmission_scatter",
                "transmission_scatter_anisotropy",
                "transmission_dispersion_scale",
                "transmission_dispersion_abbe_number",
                "geometry_thin_walled",
            ],
            "transmission_weight",
            None,
        ),
        (
            &[
                "subsurface_color",
                "subsurface_radius",
                "subsurface_radius_scale",
                "subsurface_scatter_anisotropy",
                "geometry_thin_walled",
            ],
            "subsurface_weight",
            None,
        ),
        (
            &[
                "base_diffuse_roughness",
                "transmission_weight",
                "subsurface_weight",
            ],
            "base_metalness",
            Some(1.0),
        ),
        (
            &["base_color", "base_diffuse_roughness"],
            "base_weight",
            Some(0.0),
        ),
        (&["specular_color"], "specular_weight", Some(0.0)),
        (
            &["specular_roughness_anisotropy"],
            "specular_roughness",
            Some(0.0),
        ),
        (&["geometry_tangent"], "specular_roughness_anisotropy", None),
        (&["emission_color"], "emission_luminance", None),
    ];

    const UNUSED_IN_PREVIEW_SURFACE: [Unused; 2] = [
        (&["clearcoatRoughness"], "clearcoat", None),
        (&["opacityMode", "opacityThreshold"], "opacity", None),
    ];

    #[test]
    fn translate_ignores_an_input_that_has_no_effect() {
        for (definition, output, unused) in [
            (
                "ND_open_pbr_surface_surfaceshader",
                "out",
                UNUSED_IN_OPEN_PBR.as_slice(),
            ),
            (
                "UsdPreviewSurface",
                "surface",
                UNUSED_IN_PREVIEW_SURFACE.as_slice(),
            ),
        ] {
            let with = |inputs: &[(&str, Input)]| {
                let nodes = vec![
                    node("surface", definition, inputs),
                    node("texture", "ND_unknown", &[]),
                ];
                translated(&material("test", nodes, output))
            };
            for &(names, switch, off) in unused {
                let off: Vec<(&str, Input)> =
                    off.into_iter().map(|off| (switch, number(off))).collect();
                for &name in names {
                    let connected = (name, connection(1, "out"));
                    let ignored =
                        with(&[off.as_slice(), std::slice::from_ref(&connected)].concat());
                    assert!(ignored.is_ok(), "{name}: {ignored:?}");
                    assert_eq!(ignored, with(&off), "{name}");
                    let problems = with(&[(switch, number(0.5)), connected]).unwrap_err();
                    let is_reported = |it: &String| {
                        it.contains(&format!("{name:?}")) || it.contains("ND_unknown")
                    };
                    assert!(problems.iter().any(is_reported), "{name}: {problems:?}");
                }
            }
        }
    }

    #[test]
    fn translate_ignores_the_inputs_of_a_preview_surface_that_a_path_tracer_does_not_use() {
        for name in ["displacement", "occlusion", "specularColor"] {
            let material = preview(&[(name, color(RED))]);
            assert_eq!(translated(&material), translated(&preview(&[])), "{name}");
        }
        let workflow = ("useSpecularWorkflow", Input::Value(Value::Int(1)));
        let problems = translated(&preview(&[workflow, ("specularColor", color(RED))]));
        assert_eq!(problems.unwrap_err().len(), 2);
    }

    #[test]
    fn translate_reads_a_checkerboard_behind_a_base_color() {
        let pair = |x, y| Input::Value(Value::Vec2(Vec2 { x, y }));
        let inputs = [
            ("color1", color(RED)),
            ("color2", color(BLUE)),
            ("uvtiling", pair(2.0, 3.0)),
            ("uvoffset", pair(0.25, 0.5)),
        ];
        for (definition, input, output) in [
            ("ND_open_pbr_surface_surfaceshader", "base_color", "out"),
            ("UsdPreviewSurface", "diffuseColor", "surface"),
        ] {
            let with = |inputs: &[(&str, Input)]| {
                let nodes = vec![
                    node("surface", definition, &[(input, connection(1, "out"))]),
                    node("checker", "ND_checkerboard_color3", inputs),
                ];
                translated(&material("test", nodes, output))
                    .unwrap()
                    .base_color
            };
            let expected = TextureInputs {
                color1: RED,
                color2: BLUE,
                tiling: Vec2 { x: 2.0, y: 3.0 },
                offset: Vec2 { x: 0.25, y: 0.5 },
            };
            assert_eq!(with(&inputs), BaseColor::Texture(expected));
            let default = with(&[]);
            assert_eq!(default, BaseColor::Texture(TextureInputs::default()));
        }
    }

    #[test]
    fn new_limits_the_length_of_the_error() {
        const NAME_BYTES: usize = 1 << 20;
        const INPUTS: usize = 5000;

        let long = "\u{e9}".repeat(NAME_BYTES / 2);
        let names: Vec<String> = (0..INPUTS)
            .map(|index| format!("{index}{long}"))
            .take(3)
            .collect();
        let short: Vec<String> = (3..INPUTS).map(|index| index.to_string()).collect();
        let inputs: Vec<(&str, Input)> = names
            .iter()
            .chain(&short)
            .map(|name| (name.as_str(), number(0.0)))
            .collect();
        let nodes = vec![node(&long, "UsdPreviewSurface", &inputs)];
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        edit.add_material(material(&long, nodes, &long)).unwrap();
        edit.commit().unwrap();

        let error = MaterialTable::new(&scene, &[1]).unwrap_err().to_string();
        assert!(error.len() < 400_000, "{}", error.len());
        assert_eq!(error.lines().count(), 1 + MAX_PROBLEMS + 1);
        assert!(error.contains("\u{e9}\"... (1048576 bytes)"));
        let omitted = 1 + INPUTS - MAX_PROBLEMS;
        assert!(error.ends_with(&format!("\n  and {omitted} more")));
    }

    #[test]
    fn new_lists_every_problem_of_every_material_that_is_used() {
        let nodes = vec![
            node(
                "/Looks/A/Surface",
                "UsdPreviewSurface",
                &[
                    ("clearcoat", number(1.0)),
                    ("diffuseColor", connection(1, "rgb")),
                    ("metallic", connection(1, "r")),
                    ("roughness", color(RED)),
                    ("sheen", number(0.0)),
                ],
            ),
            node("/Looks/A/Texture", "UsdUVTexture", &[]),
        ];
        let first = material("/Looks/A", nodes, "displacement");
        let nodes = vec![
            node(
                "surface",
                "ND_open_pbr_surface_surfaceshader",
                &[("base_color", connection(1, "color"))],
            ),
            node(
                "checker",
                "ND_checkerboard_color3",
                &[("texcoord", connection(2, "out"))],
            ),
            node("unused", "ND_anything", &[]),
        ];
        let second = material("B", nodes, "out");
        let third = material("C", vec![node("n", "ND_standard_surface", &[])], "out");

        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for material in [first, open_pbr(&[]), second, third] {
            edit.add_material(material).unwrap();
        }
        edit.commit().unwrap();

        let error = MaterialTable::new(&scene, &[4, 0, 1, 3, 1]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
        assert_eq!(
            error.to_string(),
            r#"cannot translate the materials of the scene: the renderer does not support a part of them
  material "/Looks/A", node "/Looks/A/Surface": the definition "UsdPreviewSurface" has no output "displacement" that is supported
  material "/Looks/A", node "/Looks/A/Surface": the definition "UsdPreviewSurface" has the input "clearcoat", which is supported only with its default value
  material "/Looks/A", node "/Looks/A/Texture": the definition "UsdUVTexture" is not supported
  material "/Looks/A", node "/Looks/A/Surface": the definition "UsdPreviewSurface" has the input "metallic", which cannot be connected to another node
  material "/Looks/A", node "/Looks/A/Surface": the definition "UsdPreviewSurface" has the input "roughness", whose value has the wrong type
  material "/Looks/A", node "/Looks/A/Surface": the definition "UsdPreviewSurface" has the input "sheen", which is not supported
  material "B", node "checker": the definition "ND_checkerboard_color3" has no output "color" that is supported
  material "B", node "checker": the definition "ND_checkerboard_color3" has the input "texcoord", which is not supported
  material "C", node "n": the definition "ND_standard_surface" is not supported"#
        );

        let table = MaterialTable::new(&scene, &[2, 0, 2]).unwrap();
        assert_eq!(table.indices, [1, 0, 1]);
        assert_eq!(table.records, [OpenPbr::default().to_record(); 2]);
    }

    #[test]
    fn check_materials_looks_only_at_the_materials_of_visible_instances() {
        let (mut scene, _) = scene(&[(triangle(), at([0.0; 3]))], camera());
        let (object, _) = scene.objects().next().unwrap();
        let (instance, _) = scene.instances().next().unwrap();
        let mut edit = scene.edit();
        let coated = edit
            .add_material(open_pbr(&[("coat_weight", number(0.5))]))
            .unwrap();
        edit.commit().unwrap();
        check_materials(&scene).unwrap();

        let mut edit = scene.edit();
        edit.set_object_materials(object, vec![Some(coated)])
            .unwrap();
        edit.commit().unwrap();
        let error = check_materials(&scene).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
        assert!(error.to_string().contains("coat_weight"), "{error}");

        let mut edit = scene.edit();
        edit.set_instance_visibility(instance, Visibility::Hidden)
            .unwrap();
        edit.commit().unwrap();
        check_materials(&scene).unwrap();
    }

    #[test]
    fn new_has_the_default_material_when_no_material_is_used() {
        let (scene, _) = scene(&[], camera());
        let table = MaterialTable::new(&scene, &[]).unwrap();
        assert_eq!(table.indices, []);
        assert_eq!(table.records, [OpenPbr::default().to_record()]);
    }
}
