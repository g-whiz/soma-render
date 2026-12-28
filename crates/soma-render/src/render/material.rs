use std::collections::{HashMap, HashSet};
use std::fmt;
use std::mem::discriminant;

use super::grid::round;
use super::problems::{ProblemList, Short};
use super::spectrum::SpectrumRecord;
use super::upload::{check_size, checked_u32, visible_materials};
use super::view::Kernel;
use crate::math::{Rgb, Vec2, Vec3};
use crate::node::CHECKERBOARD;
use crate::scene::{Input, Material, Node, OutputRef, Scene, Value};
use crate::{ErrorKind, Result};

const TRANSLATE: &str = "translate the materials of the scene";

const OPEN_PBR: &str = "ND_open_pbr_surface_surfaceshader";
const PREVIEW_SURFACE: &str = "UsdPreviewSurface";

const LARGEST_LIGHT: f32 = f32::MAX / 2.0;
const METRES_PER_CENTIMETRE: f64 = 0.01;

type Record = [[f32; 4]; 13];
type Coefficients = [[f32; 4]; 5];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MaterialUse {
    Show,
    Light,
}

#[derive(Debug, Default)]
pub(super) struct MaterialTable {
    pub(super) indices: Vec<u32>,
    pub(super) records: Vec<Record>,
    pub(super) emits_light: bool,
    pub(super) has_glass: bool,
    pub(super) dispersive_count: usize,
}

impl MaterialTable {
    pub(super) fn new(
        scene: &Scene,
        instance_materials: &[u32],
        purpose: MaterialUse,
    ) -> Result<Self> {
        let used: HashSet<u32> = instance_materials.iter().copied().collect();
        check_size("materials", used.len() + 1, size_of::<Record>())?;
        let mut surfaces = vec![OpenPbr::default()];
        let mut index_of = HashMap::from([(0, 0)]);
        let mut problems = Problems::default();
        let metres_per_unit = scene.metadata().metres_per_unit;
        for (id, material) in scene.materials() {
            let id = id.get().get();
            if used.contains(&id) {
                index_of.insert(id, checked_u32(surfaces.len()));
                let surface = translate(material, &mut problems);
                if !surface.has_finite_emission() {
                    problems.out_of_range.add(format_args!(
                        "material {:?}: the product of the brightness and the colour of its emission is too large for the renderer",
                        Short(&material.name)
                    ));
                }
                if surface.absorption_length(metres_per_unit).is_none() {
                    problems.out_of_range.add(format_args!(
                        "material {:?}: the depth of its transmission is too small or too large for single precision in the units of the scene",
                        Short(&material.name)
                    ));
                }
                if surface.dispersion().is_none() {
                    problems.out_of_range.add(format_args!(
                        "material {:?}: the Abbe number of its transmission is too small for the scale of its dispersion",
                        Short(&material.name)
                    ));
                }
                surfaces.push(surface);
            }
        }
        if purpose == MaterialUse::Light {
            problems.unsupported.append(problems.unsupported_by_light);
        }
        problems.unsupported.check(
            ErrorKind::UnsupportedMaterial,
            TRANSLATE,
            "the renderer does not support a part of them",
        )?;
        if purpose == MaterialUse::Light {
            problems.out_of_range.check(
                ErrorKind::InvalidValue,
                TRANSLATE,
                "the path tracer cannot use a value outside its range",
            )?;
        }
        let to_record = |surface: &OpenPbr| match purpose {
            MaterialUse::Show => Ok(surface.to_record(Coefficients::default(), metres_per_unit)),
            MaterialUse::Light => Ok(surface.to_record(surface.coefficients()?, metres_per_unit)),
        };
        Ok(Self {
            emits_light: surfaces.iter().any(OpenPbr::emits_light),
            has_glass: surfaces.iter().any(OpenPbr::is_glass),
            dispersive_count: surfaces.iter().filter(|it| it.is_dispersive()).count(),
            indices: instance_materials.iter().map(|id| index_of[id]).collect(),
            records: surfaces.iter().map(to_record).collect::<Result<_>>()?,
        })
    }
}

/// Checks that the renderer supports the materials of a scene.
///
/// Use it to find every problem of a scene without a GPU. It checks every
/// material of a visible instance with the rules of `kernel`.
///
/// The path tracer also rejects a value outside its range, but the debug kernel
/// accepts it, so that a view can show the mistake. The settings of `kernel` do
/// not matter, so with the debug kernel this check is stricter than
/// [`Render::new`](super::Render::new), which reads the materials only for a view
/// or a channel that shows them.
///
/// # Examples
///
/// ```
/// use soma_render::render::{PathTracingSettings, check_materials};
/// # use soma_render::scene::{Scene, SceneMetadata, UpAxis};
/// # let scene = Scene::new(SceneMetadata {
/// #     up_axis: UpAxis::Y,
/// #     metres_per_unit: 1.0,
/// #     time_codes_per_second: 24.0,
/// #     time_range: None,
/// # })?;
///
/// check_materials(&scene, PathTracingSettings::default().into())?;
/// # Ok::<(), soma_render::Error>(())
/// ```
///
/// # Errors
///
/// Returns an [`Error`](crate::Error) of the kind [`ErrorKind::UnsupportedMaterial`] when a
/// material has a part that the renderer does not support, which for the path
/// tracer includes an opacity and a refractive index below 1. The text of the
/// error lists the first 100 such parts and the number of the others.
///
/// For the path tracer, the kind is [`ErrorKind::InvalidValue`], with the same
/// kind of list, when a value is outside its range. Examples are a base colour,
/// a metalness, or a roughness above 1, a specular weight below 0, and an
/// emission below 0 or larger than an [`f32`] can hold. Another is an Abbe number
/// of 0 for glass with dispersion, the spreading of white light into its colours.
/// The Abbe number says how little a glass spreads them.
///
/// The kind is [`ErrorKind::SceneTooLarge`] when the materials do not fit in a
/// buffer of a GPU.
pub fn check_materials(scene: &Scene, kernel: Kernel) -> Result<()> {
    let purpose = match kernel {
        Kernel::PathTracing(_) => MaterialUse::Light,
        Kernel::Debug(_) => MaterialUse::Show,
    };
    MaterialTable::new(scene, &visible_materials(scene), purpose).map(drop)
}

#[derive(Default)]
struct Problems {
    unsupported: ProblemList,
    out_of_range: ProblemList,
    unsupported_by_light: ProblemList,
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
    transmission_weight: f32,
    transmission_color: Rgb,
    transmission_depth: f32,
    transmission_dispersion_scale: f32,
    transmission_dispersion_abbe_number: f32,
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
            transmission_weight: 0.0,
            transmission_color: grey(1.0),
            transmission_depth: 0.0,
            transmission_dispersion_scale: 0.0,
            transmission_dispersion_abbe_number: 20.0,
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

    fn emits_light(&self) -> bool {
        let Rgb { r, g, b } = self.emission_color;
        self.emission_luminance > 0.0 && r.max(g).max(b) > 0.0
    }

    fn has_finite_emission(&self) -> bool {
        let Rgb { r, g, b } = self.emission_color;
        let largest = r.max(g).max(b);
        largest > LARGEST_LIGHT || (2.0 * largest * self.emission_luminance).is_finite()
    }

    fn is_glass(&self) -> bool {
        self.transmission_weight > 0.0 && self.base_metalness < 1.0
    }

    fn is_dispersive(&self) -> bool {
        self.is_glass() && self.transmission_dispersion_scale > 0.0
    }

    fn absorption_length(&self, metres_per_unit: f64) -> Option<f32> {
        let centimetres = f64::from(self.transmission_depth);
        let length = round(METRES_PER_CENTIMETRE * centimetres / metres_per_unit);
        let is_usable = length.is_normal() || centimetres <= 0.0;
        is_usable.then_some(length)
    }

    fn dispersion(&self) -> Option<f32> {
        let scale = f64::from(self.transmission_dispersion_scale);
        let abbe_number = f64::from(self.transmission_dispersion_abbe_number);
        if scale <= 0.0 || abbe_number <= 0.0 {
            return Some(0.0);
        }
        Some(round(scale / abbe_number)).filter(|dispersion| dispersion.is_finite())
    }

    fn coefficients(&self) -> Result<Coefficients> {
        let [color1, color2] = match &self.base_color {
            BaseColor::Constant(color) => [SpectrumRecord::reflectance(*color)?; 2],
            BaseColor::Texture(inputs) => [
                SpectrumRecord::reflectance(inputs.color1)?,
                SpectrumRecord::reflectance(inputs.color2)?,
            ],
        };
        let records = [
            color1,
            color2,
            SpectrumRecord::reflectance(self.specular_color)?,
            SpectrumRecord::emission(self.emission_color, None)?,
            SpectrumRecord::reflectance(self.transmission_color)?,
        ];
        Ok(records.map(|record| record.coefficients))
    }

    fn to_record(&self, coefficients: Coefficients, metres_per_unit: f64) -> Record {
        let Self {
            base_weight,
            base_color,
            base_metalness,
            specular_weight,
            specular_color,
            specular_roughness,
            specular_ior,
            transmission_weight,
            transmission_color,
            transmission_depth: _,
            transmission_dispersion_scale: _,
            transmission_dispersion_abbe_number: _,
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
        let [
            spectrum1,
            spectrum2,
            specular_spectrum,
            emission_spectrum,
            transmission_spectrum,
        ] = coefficients;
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
            spectrum1,
            spectrum2,
            specular_spectrum,
            emission_spectrum,
            with(transmission_color, *transmission_weight),
            transmission_spectrum,
            [
                self.absorption_length(metres_per_unit).unwrap_or_default(),
                self.dispersion().unwrap_or_default(),
                0.0,
                0.0,
            ],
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

pub(super) const fn grey(value: f32) -> Rgb {
    Rgb {
        r: value,
        g: value,
        b: value,
    }
}

#[derive(Clone, Copy)]
enum Range {
    Any,
    Fraction,
    AtLeastZero,
    AboveZero,
    Light,
    AtLeastOne,
}

impl Range {
    fn check(self, input: &Input) -> std::result::Result<(), &'static str> {
        let values = match input {
            Input::Value(Value::Float(value)) => [*value; 3],
            Input::Value(Value::Color(Rgb { r, g, b })) => [*r, *g, *b],
            _ => return Ok(()),
        };
        let (range, problem) = match self {
            Self::Any => return Ok(()),
            Self::Fraction => (0.0..=1.0, "whose value is not from 0 to 1"),
            Self::AtLeastZero => (0.0..=f32::MAX, "whose value is below 0"),
            Self::AboveZero => (f32::from_bits(1)..=f32::MAX, "whose value is not above 0"),
            Self::Light => (
                0.0..=LARGEST_LIGHT,
                "whose value is below 0 or too large for the renderer",
            ),
            Self::AtLeastOne => (
                1.0..=f32::MAX,
                "whose value is below 1, which the path tracer does not support",
            ),
        };
        if values.iter().all(|value| range.contains(value)) {
            Ok(())
        } else {
            Err(problem)
        }
    }
}

enum Target<'surface> {
    Number(&'surface mut f32, Range),
    Color(&'surface mut Rgb, Range),
    Pair(&'surface mut Vec2),
    BaseColor(&'surface mut BaseColor),
    Fixed(Value),
    Unsupported,
}

impl Target<'_> {
    fn range(&self) -> Range {
        match self {
            Self::Number(_, range) | Self::Color(_, range) => *range,
            Self::BaseColor(_) => Range::Fraction,
            Self::Pair(_) | Self::Fixed(_) | Self::Unsupported => Range::Any,
        }
    }
}

fn open_pbr_input<'surface>(surface: &'surface mut OpenPbr, name: &str) -> Target<'surface> {
    let number = |value| Target::Fixed(Value::Float(value));
    let color = |r, g, b| Target::Fixed(Value::Color(Rgb { r, g, b }));
    match name {
        "base_weight" => Target::Number(&mut surface.base_weight, Range::Fraction),
        "base_color" => Target::BaseColor(&mut surface.base_color),
        "base_metalness" => Target::Number(&mut surface.base_metalness, Range::Fraction),
        "specular_weight" => Target::Number(&mut surface.specular_weight, Range::AtLeastZero),
        "specular_color" => Target::Color(&mut surface.specular_color, Range::Fraction),
        "specular_roughness" => Target::Number(&mut surface.specular_roughness, Range::Fraction),
        "specular_ior" => Target::Number(&mut surface.specular_ior, Range::AtLeastOne),
        "transmission_weight" => Target::Number(&mut surface.transmission_weight, Range::Fraction),
        "transmission_color" => Target::Color(&mut surface.transmission_color, Range::Fraction),
        "transmission_depth" => Target::Number(&mut surface.transmission_depth, Range::AtLeastZero),
        "transmission_dispersion_scale" => {
            let scale = &mut surface.transmission_dispersion_scale;
            Target::Number(scale, Range::Fraction)
        }
        "transmission_dispersion_abbe_number" => {
            let number = &mut surface.transmission_dispersion_abbe_number;
            Target::Number(number, Range::AboveZero)
        }
        "emission_luminance" => Target::Number(&mut surface.emission_luminance, Range::Light),
        "emission_color" => Target::Color(&mut surface.emission_color, Range::Light),
        "geometry_opacity" => Target::Number(&mut surface.geometry_opacity, Range::AtLeastOne),
        "base_diffuse_roughness"
        | "specular_roughness_anisotropy"
        | "transmission_scatter_anisotropy"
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
        "transmission_scatter" => color(0.0, 0.0, 0.0),
        "subsurface_color" => color(0.8, 0.8, 0.8),
        "subsurface_radius_scale" => color(1.0, 0.5, 0.25),
        "fuzz_color" | "coat_color" => color(1.0, 1.0, 1.0),
        "geometry_thin_walled" => Target::Fixed(Value::Bool(false)),
        _ => Target::Unsupported,
    }
}

fn preview_surface_input<'surface>(surface: &'surface mut OpenPbr, name: &str) -> Target<'surface> {
    let number = |value| Target::Fixed(Value::Float(value));
    match name {
        "diffuseColor" => Target::BaseColor(&mut surface.base_color),
        "metallic" => Target::Number(&mut surface.base_metalness, Range::Fraction),
        "roughness" => Target::Number(&mut surface.specular_roughness, Range::Fraction),
        "ior" => Target::Number(&mut surface.specular_ior, Range::AtLeastOne),
        "emissiveColor" => Target::Color(&mut surface.emission_color, Range::Light),
        "opacity" => Target::Number(&mut surface.geometry_opacity, Range::AtLeastOne),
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
        "color1" => Target::Color(&mut inputs.color1, Range::Fraction),
        "color2" => Target::Color(&mut inputs.color2, Range::Fraction),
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
    let is_not_absorbing = || has_no_transmission() || is("transmission_depth", 0.0, 0.0);
    let is_not_scattering = || {
        let black = Value::Color(grey(0.0));
        is_not_absorbing() || has_value(node, "transmission_scatter", &black, &black)
    };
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
        "transmission_color" | "transmission_depth" | "transmission_dispersion_scale" => {
            has_no_transmission()
        }
        "transmission_scatter" => is_not_absorbing(),
        "transmission_scatter_anisotropy" => is_not_scattering(),
        "transmission_dispersion_abbe_number" => {
            has_no_transmission() || is("transmission_dispersion_scale", 0.0, 0.0)
        }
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

fn add_problem(
    problems: &mut ProblemList,
    material: &Material,
    node: &Node,
    problem: fmt::Arguments<'_>,
) {
    let [material, node, definition] =
        [&material.name, &node.name, &node.definition].map(|it| Short(it));
    problems.add(format_args!(
        "material {material:?}, node {node:?}: the definition {definition:?} {problem}"
    ));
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
        add_problem(&mut self.problems.unsupported, self.material, node, problem);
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
            let range = target.range();
            let name = Short(name);
            if let Err(problem) = self.read_input(target, input) {
                self.report(node, format_args!("has the input {name:?}, {problem}"));
            } else if let Err(problem) = range.check(input) {
                let problem = format_args!("has the input {name:?}, {problem}");
                let problems = match range {
                    Range::AtLeastOne => &mut self.problems.unsupported_by_light,
                    Range::Any
                    | Range::Fraction
                    | Range::AtLeastZero
                    | Range::AboveZero
                    | Range::Light => &mut self.problems.out_of_range,
                };
                add_problem(problems, self.material, node, problem);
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
            (Target::Number(number, _), Input::Value(Value::Float(value))) => *number = *value,
            (
                Target::Color(color, _) | Target::BaseColor(BaseColor::Constant(color)),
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
                Target::Number(..) | Target::Color(..) | Target::Pair(_) | Target::Fixed(_),
                Input::Connection(_),
            ) => return Err("which cannot be connected to another node"),
            (
                Target::Number(..) | Target::Color(..) | Target::Pair(_) | Target::BaseColor(_),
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
    use std::collections::BTreeMap;

    use super::{
        BaseColor, Coefficients, MaterialTable, MaterialUse, OpenPbr, Problems, TextureInputs,
        check_materials, grey, translate,
    };
    use crate::ErrorKind;
    use crate::math::{Rgb, Vec2, Vec3};
    use crate::render::problems::MAX_PROBLEMS;
    use crate::render::testing::{at, camera, connection, material, node, scene, triangle};
    use crate::render::{Kernel, PathTracingSettings, View};
    use crate::scene::{Input, Material, Scene, SceneMetadata, UpAxis, Value, Visibility};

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
        if problems.unsupported.listed.is_empty() {
            Ok(surface)
        } else {
            Err(problems.unsupported.listed)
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
        let [red, ..] = preview.to_record(Coefficients::default(), 1.0)[3];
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
            ("transmission_weight", number(0.625)),
            ("transmission_color", color(BLUE)),
            ("transmission_depth", number(2.5)),
            ("transmission_dispersion_scale", number(0.375)),
            ("transmission_dispersion_abbe_number", number(40.0)),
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
            transmission_weight: 0.625,
            transmission_color: BLUE,
            transmission_depth: 2.5,
            transmission_dispersion_scale: 0.375,
            transmission_dispersion_abbe_number: 40.0,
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
            geometry_opacity: 0.875,
            base_color: BaseColor::Constant(RED),
            base_metalness: 0.25,
            specular_roughness: 0.125,
            specular_ior: 1.25,
            ..OpenPbr::default()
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
            "transmission_dispersion_scale",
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
                "transmission_dispersion_scale",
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
    fn translate_ignores_the_inputs_of_glass_that_another_input_of_glass_hides() {
        let glass = ("transmission_weight", number(0.5));
        let deep = ("transmission_depth", number(1.0));
        let milky = ("transmission_scatter", color(grey(0.5)));
        let clear = ("transmission_scatter", color(grey(0.0)));
        let anisotropy = ("transmission_scatter_anisotropy", number(0.5));
        let abbe_number = ("transmission_dispersion_abbe_number", connection(1, "out"));
        let dispersive = ("transmission_dispersion_scale", number(0.5));
        for (inputs, reported) in [
            (vec![milky.clone(), anisotropy.clone()], None),
            (
                vec![deep.clone(), milky.clone()],
                Some("transmission_scatter"),
            ),
            (vec![deep.clone(), clear, anisotropy.clone()], None),
            (
                vec![deep.clone(), milky.clone(), anisotropy.clone()],
                Some("transmission_scatter_anisotropy"),
            ),
            (vec![abbe_number.clone()], None),
            (
                vec![dispersive.clone(), abbe_number.clone()],
                Some("transmission_dispersion_abbe_number"),
            ),
            (
                vec![("geometry_thin_walled", Input::Value(Value::Bool(true)))],
                Some("geometry_thin_walled"),
            ),
        ] {
            let inputs = [vec![glass.clone()], inputs].concat();
            let nodes = vec![
                node("surface", "ND_open_pbr_surface_surfaceshader", &inputs),
                node("texture", "ND_unknown", &[]),
            ];
            let material = material("test", nodes, "out");
            let problems = translated(&material).err().unwrap_or_default();
            let is_reported = reported.is_some_and(|name| {
                let is_about =
                    |it: &String| it.contains(&format!("{name:?}")) || it.contains("ND_unknown");
                problems.iter().any(is_about)
            });
            assert_eq!(is_reported, reported.is_some(), "{inputs:?}: {problems:?}");
            assert_eq!(problems.is_empty(), reported.is_none(), "{problems:?}");
        }
        for hiding in [
            vec![("transmission_weight", number(0.0))],
            vec![glass, ("base_metalness", number(1.0))],
        ] {
            let hidden = [
                deep.clone(),
                milky.clone(),
                anisotropy.clone(),
                dispersive.clone(),
                abbe_number.clone(),
            ];
            let nodes = vec![
                node(
                    "surface",
                    "ND_open_pbr_surface_surfaceshader",
                    &[hiding.as_slice(), &hidden].concat(),
                ),
                node("texture", "ND_unknown", &[]),
            ];
            let found = translated(&material("test", nodes, "out"));
            assert!(found.is_ok(), "{hiding:?}: {found:?}");
        }
    }

    #[test]
    fn new_reads_the_length_of_the_absorption_in_the_units_of_the_scene() {
        let glass = |inputs: &[(&str, Input)]| {
            let inputs = [&[("transmission_weight", number(1.0))], inputs].concat();
            open_pbr(&inputs)
        };
        let table = |metres_per_unit, material: Material| {
            let mut scene = Scene::new(SceneMetadata {
                up_axis: UpAxis::Y,
                metres_per_unit,
                time_codes_per_second: 24.0,
                time_range: None,
            })
            .unwrap();
            let mut edit = scene.edit();
            edit.add_material(material).unwrap();
            edit.commit().unwrap();
            MaterialTable::new(&scene, &[1], MaterialUse::Light)
        };
        for (depth, metres_per_unit, expected) in [
            (2.5, 1.0, 0.025),
            (2.5, 0.01, 2.5),
            (2.5, 0.001, 25.0),
            (0.0, 1.0e-300, 0.0),
            (1.0e-30, 1.0e-30, 0.01),
        ] {
            let table = table(
                metres_per_unit,
                glass(&[("transmission_depth", number(depth))]),
            );
            let [length, ..] = table.unwrap().records[1][12];
            let error = (f64::from(length) - expected).abs();
            assert!(error <= 1.0e-6 * expected, "{length} for {expected}");
        }
        for (depth, metres_per_unit) in [(1.0, 1.0e-42), (1.0e-40, 1.0e10), (1.0e-37, 1.0)] {
            let table = table(
                metres_per_unit,
                glass(&[("transmission_depth", number(depth))]),
            );
            let error = table.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue);
            assert!(error.to_string().contains("depth"), "{error}");
        }
        let dispersive = |abbe_number| {
            glass(&[
                ("transmission_dispersion_scale", number(0.5)),
                ("transmission_dispersion_abbe_number", number(abbe_number)),
            ])
        };
        let [_, dispersion, ..] = table(1.0, dispersive(40.0)).unwrap().records[1][12];
        assert_eq!(dispersion.to_bits(), 0.0125_f32.to_bits());
        let error = table(1.0, dispersive(1.0e-40)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        assert!(error.to_string().contains("Abbe number"), "{error}");
        assert_eq!(error.to_string().lines().count(), 2, "{error}");
    }

    #[test]
    fn new_finds_glass_and_its_dispersion_unless_metal_covers_it() {
        let glass = |weight, metalness, scale| {
            open_pbr(&[
                ("transmission_weight", number(weight)),
                ("base_metalness", number(metalness)),
                ("transmission_dispersion_scale", number(scale)),
            ])
        };
        let materials = [
            glass(0.0, 0.0, 1.0),
            glass(1.0, 1.0, 1.0),
            glass(0.25, 0.5, 0.0),
            glass(1.0, 0.0, 0.5),
        ];
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for material in materials {
            edit.add_material(material).unwrap();
        }
        edit.commit().unwrap();
        for (used, has_glass, dispersive_count) in [
            (&[0, 1, 2][..], false, 0),
            (&[3], true, 0),
            (&[1, 2, 3, 4, 4], true, 1),
        ] {
            let table = MaterialTable::new(&scene, used, MaterialUse::Light).unwrap();
            assert_eq!(table.has_glass, has_glass, "{used:?}");
            assert_eq!(table.dispersive_count, dispersive_count, "{used:?}");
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

        let error = MaterialTable::new(&scene, &[1], MaterialUse::Show)
            .unwrap_err()
            .to_string();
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

        let error = MaterialTable::new(&scene, &[4, 0, 1, 3, 1], MaterialUse::Show).unwrap_err();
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

        let table = MaterialTable::new(&scene, &[2, 0, 2], MaterialUse::Show).unwrap();
        assert_eq!(table.indices, [1, 0, 1]);
        assert_eq!(
            table.records,
            [OpenPbr::default().to_record(Coefficients::default(), 1.0); 2]
        );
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
        check_materials(&scene, PathTracingSettings::default().into()).unwrap();

        let mut edit = scene.edit();
        edit.set_object_materials(object, vec![Some(coated)])
            .unwrap();
        edit.commit().unwrap();
        let error = check_materials(&scene, PathTracingSettings::default().into()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
        assert!(error.to_string().contains("coat_weight"), "{error}");

        let mut edit = scene.edit();
        edit.set_instance_visibility(instance, Visibility::Hidden)
            .unwrap();
        edit.commit().unwrap();
        check_materials(&scene, PathTracingSettings::default().into()).unwrap();
    }

    #[test]
    fn new_has_the_default_material_when_no_material_is_used() {
        let (scene, _) = scene(&[], camera());
        let table = MaterialTable::new(&scene, &[], MaterialUse::Show).unwrap();
        assert_eq!(table.indices, []);
        assert_eq!(
            table.records,
            [OpenPbr::default().to_record(Coefficients::default(), 1.0)]
        );
    }

    fn tinted(tint: Rgb, specular: Rgb) -> Material {
        let nodes = vec![
            node(
                "surface",
                "ND_open_pbr_surface_surfaceshader",
                &[
                    ("base_color", connection(1, "out")),
                    ("specular_color", color(specular)),
                    ("emission_luminance", number(3.0)),
                    ("emission_color", color(Rgb { r: 2.0, ..tint })),
                    ("transmission_weight", number(0.75)),
                    ("transmission_color", color(tint)),
                    ("transmission_depth", number(250.0)),
                    ("transmission_dispersion_scale", number(0.5)),
                    ("transmission_dispersion_abbe_number", number(40.0)),
                ],
            ),
            node(
                "checker",
                "ND_checkerboard_color3",
                &[("color1", color(tint)), ("color2", color(grey(0.18)))],
            ),
        ];
        material("tinted", nodes, "out")
    }

    #[test]
    fn new_rejects_a_surface_that_adds_light_unless_an_image_only_shows_it() {
        let too_bright = Rgb { r: 1.5, ..RED };
        let materials = [
            tinted(too_bright, too_bright),
            open_pbr(&[
                ("base_weight", number(1.01)),
                ("emission_luminance", number(-1.0)),
                ("emission_color", color(Rgb { g: -0.5, ..RED })),
            ]),
            preview(&[
                ("diffuseColor", color(Rgb { b: -0.1, ..RED })),
                ("emissiveColor", color(grey(1.0e38))),
            ]),
            preview(&[("emissiveColor", color(grey(3.0e38)))]),
            open_pbr(&[
                ("base_weight", number(0.0)),
                ("base_color", color(too_bright)),
                ("emission_color", color(grey(-1.0))),
            ]),
        ];
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for material in materials {
            edit.add_material(material).unwrap();
        }
        edit.commit().unwrap();

        MaterialTable::new(&scene, &[1, 2, 3, 4, 5], MaterialUse::Show).unwrap();
        MaterialTable::new(&scene, &[0, 5], MaterialUse::Light).unwrap();
        let error = MaterialTable::new(&scene, &[1, 2, 3, 4], MaterialUse::Light).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        assert_eq!(
            error.to_string(),
            r#"cannot translate the materials of the scene: the path tracer cannot use a value outside its range
  material "tinted", node "checker": the definition "ND_checkerboard_color3" has the input "color1", whose value is not from 0 to 1
  material "tinted", node "surface": the definition "ND_open_pbr_surface_surfaceshader" has the input "specular_color", whose value is not from 0 to 1
  material "tinted", node "surface": the definition "ND_open_pbr_surface_surfaceshader" has the input "transmission_color", whose value is not from 0 to 1
  material "test", node "surface": the definition "ND_open_pbr_surface_surfaceshader" has the input "base_weight", whose value is not from 0 to 1
  material "test", node "surface": the definition "ND_open_pbr_surface_surfaceshader" has the input "emission_color", whose value is below 0 or too large for the renderer
  material "test", node "surface": the definition "ND_open_pbr_surface_surfaceshader" has the input "emission_luminance", whose value is below 0 or too large for the renderer
  material "test", node "surface": the definition "UsdPreviewSurface" has the input "diffuseColor", whose value is not from 0 to 1
  material "test", node "surface": the definition "UsdPreviewSurface" has the input "emissiveColor", whose value is below 0 or too large for the renderer"#
        );
    }

    fn check(material: Material, kernel: Kernel) -> crate::Result<()> {
        let (mut scene, _) = scene(&[(triangle(), at([0.0; 3]))], camera());
        let (object, _) = scene.objects().next().unwrap();
        let mut edit = scene.edit();
        let id = edit.add_material(material).unwrap();
        edit.set_object_materials(object, vec![Some(id)]).unwrap();
        edit.commit().unwrap();
        check_materials(&scene, kernel)
    }

    #[test]
    fn check_materials_lists_what_no_kernel_and_what_the_path_tracer_does_not_support() {
        let inputs = [
            ("geometry_opacity", number(0.5)),
            ("coat_weight", number(0.5)),
        ];
        let kernel = PathTracingSettings::default().into();
        let error = check(open_pbr(&inputs), kernel).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedMaterial);
        let error = error.to_string();
        assert!(error.contains("coat_weight"), "{error}");
        assert!(error.contains("geometry_opacity"), "{error}");
    }

    #[test]
    fn new_finds_a_material_that_emits_light() {
        let emission = |luminance, value| {
            open_pbr(&[
                ("emission_luminance", number(luminance)),
                ("emission_color", color(value)),
            ])
        };
        let materials = [
            emission(0.0, grey(1.0)),
            emission(1.0, grey(0.0)),
            emission(1.0e-3, Rgb { r: 0.0, ..BLUE }),
        ];
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for material in materials {
            edit.add_material(material).unwrap();
        }
        edit.commit().unwrap();
        for (used, emits_light) in [(&[0, 1, 2][..], false), (&[1, 3], true)] {
            let table = MaterialTable::new(&scene, used, MaterialUse::Light).unwrap();
            assert_eq!(table.emits_light, emits_light, "{used:?}");
        }
    }

    #[test]
    fn check_materials_reports_an_input_of_glass_outside_its_range() {
        for (name, value, problem) in [
            ("transmission_weight", number(1.1), "is not from 0 to 1"),
            ("transmission_color", color(grey(1.2)), "is not from 0 to 1"),
            ("transmission_depth", number(-1.0), "is below 0"),
            (
                "transmission_dispersion_scale",
                number(-0.1),
                "is not from 0 to 1",
            ),
            (
                "transmission_dispersion_abbe_number",
                number(0.0),
                "is not above 0",
            ),
        ] {
            let mut inputs = BTreeMap::from([
                ("transmission_weight", number(1.0)),
                ("transmission_dispersion_scale", number(1.0)),
            ]);
            inputs.insert(name, value);
            let inputs: Vec<_> = inputs.into_iter().collect();
            let material = open_pbr(&inputs);
            check(material.clone(), View::default().into()).unwrap();
            let error = check(material, PathTracingSettings::default().into()).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{error}");
            let part = format!("{name:?}, whose value {problem}");
            assert!(error.to_string().contains(&part), "{error}");
        }
    }

    #[test]
    fn check_materials_has_rules_for_the_path_tracer_only() {
        let emission = |luminance, value| {
            open_pbr(&[
                ("emission_luminance", number(luminance)),
                ("emission_color", color(Rgb { r: value, ..RED })),
            ])
        };
        let unsupported = ErrorKind::UnsupportedMaterial;
        for (material, kind, part) in [
            (
                open_pbr(&[("base_color", color(grey(1.2)))]),
                ErrorKind::InvalidValue,
                "base_color",
            ),
            (
                open_pbr(&[("base_metalness", number(1.5))]),
                ErrorKind::InvalidValue,
                "\"base_metalness\", whose value is not from 0 to 1",
            ),
            (
                open_pbr(&[("specular_roughness", number(-0.1))]),
                ErrorKind::InvalidValue,
                "\"specular_roughness\", whose value is not from 0 to 1",
            ),
            (
                open_pbr(&[("specular_weight", number(-0.1))]),
                ErrorKind::InvalidValue,
                "\"specular_weight\", whose value is below 0",
            ),
            (
                preview(&[("metallic", number(-0.1))]),
                ErrorKind::InvalidValue,
                "\"metallic\", whose value is not from 0 to 1",
            ),
            (
                preview(&[("roughness", number(1.1))]),
                ErrorKind::InvalidValue,
                "\"roughness\", whose value is not from 0 to 1",
            ),
            (
                emission(1.0e20, 1.0e20),
                ErrorKind::InvalidValue,
                "the product of the brightness and the colour",
            ),
            (
                open_pbr(&[("geometry_opacity", number(0.999))]),
                unsupported,
                "geometry_opacity",
            ),
            (
                open_pbr(&[("specular_ior", number(0.5))]),
                unsupported,
                "specular_ior",
            ),
            (preview(&[("opacity", number(0.3))]), unsupported, "opacity"),
            (preview(&[("ior", number(0.0))]), unsupported, "ior"),
        ] {
            check(material.clone(), View::default().into()).unwrap();
            let error = check(material, PathTracingSettings::default().into()).unwrap_err();
            assert_eq!(error.kind(), kind, "{error}");
            assert!(error.to_string().contains(part), "{error}");
        }
        for material in [
            emission(1.0e19, 1.0e19),
            open_pbr(&[
                ("geometry_opacity", number(1.0)),
                ("specular_ior", number(1.0)),
            ]),
            open_pbr(&[
                ("base_metalness", number(1.0)),
                ("specular_roughness", number(0.0)),
                ("specular_weight", number(20.0)),
            ]),
        ] {
            check(material, PathTracingSettings::default().into()).unwrap();
        }
    }

    mod gpu {
        use slango::Buffer;

        use super::super::{MaterialTable, MaterialUse, grey};
        use super::{BLUE, RED, tinted};
        use crate::gpu::kernel::KernelSource;
        use crate::math::Rgb;
        use crate::render::MaterialOverride;
        use crate::render::spectrum::SpectrumRecord;
        use crate::render::testing::{at, camera, context, memory, scene, triangle};
        use crate::render::upload::Geometry;

        const PROBE: KernelSource = KernelSource {
            file: "scene.slang",
            body: r#"
import soma.color;

struct ProbeInputs
{
    ConstantBuffer<SceneData> scene;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> spectra;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

void write(uint index, SpectrumRecord spectrum)
{
    outputs.spectra[2 * index] = spectrum.coefficients;
    outputs.spectra[2 * index + 1] = spectrum.rgb;
}

[shader("compute")]
[numthreads(1, 1, 1)]
void readMaterial(uint3 thread : SV_DispatchThreadID)
{
    Material material = loadMaterial(inputs.scene, 0);
    write(0, material.baseColor);
    write(1, material.secondBaseColor);
    write(2, material.emissionColor);
    write(3, material.specularColor);
    write(4, material.transmissionColor);
    outputs.spectra[10] = float4(
        material.transmissionWeight,
        material.absorptionLength,
        material.dispersion,
        0.0);
}
"#,
            color: None,
        };

        #[test]
        fn gpu_shader_reads_the_spectra_of_a_material() {
            let context = context();
            let (mut scene, _) = scene(&[(triangle(), at([0.0; 3]))], camera());
            let (object, _) = scene.objects().next().unwrap();
            let mut edit = scene.edit();
            let id = edit.add_material(tinted(RED, BLUE)).unwrap();
            edit.set_object_materials(object, vec![Some(id)]).unwrap();
            edit.commit().unwrap();

            let geometry = Geometry::new(&scene, [0.0; 3], MaterialOverride::None).unwrap();
            let ids = geometry.instance_materials();
            let materials = MaterialTable::new(&scene, ids, MaterialUse::Light).unwrap();
            let buffers = geometry.upload(&materials, &memory(&context)).unwrap();
            let spectra = Buffer::<[f32; 4]>::zeroed(context.device(), 11).unwrap();
            let module = context.load_kernel(&PROBE, None).unwrap();
            let mut call = module.kernel("readMaterial").unwrap().call();
            buffers.bind(&mut call);
            call.bind("outputs.spectra", &spectra)
                .dispatch([1, 1, 1])
                .unwrap();

            let expected = [
                SpectrumRecord::reflectance(RED).unwrap(),
                SpectrumRecord::reflectance(grey(0.18)).unwrap(),
                SpectrumRecord::emission(Rgb { r: 2.0, ..RED }, None).unwrap(),
                SpectrumRecord::reflectance(BLUE).unwrap(),
                SpectrumRecord::reflectance(RED).unwrap(),
            ];
            let expected = expected.map(|it| [it.coefficients, it.rgb]);
            let expected = [expected.as_flattened(), &[[0.75, 2.5, 0.0125, 0.0]]].concat();
            assert_eq!(spectra.read().unwrap(), expected);
        }
    }
}
