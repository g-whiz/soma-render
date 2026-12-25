use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use openusd::ar::{ResolvedPath, Resolver as _};
use openusd::gf::color_space_names;
use openusd::sdf::{Path, Role};
use openusd::usd::{Attribute, ColorSpaceAPI, Prim, SchemaBase as _};
use openusd::vt;
use openusd_schemas::shade::{
    Connectable as _, Input as ShaderInput, Material as UsdMaterial, MaterialBindingAPI, Shader,
    ShadingAttribute,
};
use soma_render::math::Rgb;
use soma_render::scene::{
    Image, Input, Material, MaterialGraph, MaterialId, Node, OutputRef, Value,
};

use crate::convert::{asset, value, vec2, vec3, vec4};
use crate::diagnostic::{Diagnostic, DiagnosticKind};
use crate::limits::count;
use crate::problem::{Attempt, Failure};
use crate::walk::{Reader, path_in_prototype};

enum Source {
    Output { shader: Prim, name: String },
    Value(Attribute),
    Nothing,
}

#[derive(Default)]
struct Shaders {
    prims: Vec<Prim>,
    indices: HashMap<Path, usize>,
    multiply_connected: BTreeMap<Path, BTreeSet<String>>,
}

#[derive(Default)]
pub(crate) struct UnconvertedImages {
    files: HashSet<String>,
    first: Option<UnconvertedImage>,
}

struct UnconvertedImage {
    file: String,
    color_space: String,
    prim: Path,
}

impl Shaders {
    fn index(&mut self, prim: Prim) -> usize {
        match self.indices.entry(prim.path().clone()) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let index = self.prims.len();
                self.prims.push(prim);
                *entry.insert(index)
            }
        }
    }

    fn connect(&mut self, shader: Prim, output: &str) -> OutputRef {
        OutputRef {
            node: self.index(shader),
            output: output.into(),
        }
    }
}

impl Reader<'_> {
    pub(crate) fn bound_material(&mut self, prim: &Prim) -> Attempt<Option<MaterialId>> {
        let api = MaterialBindingAPI::from_prim_unchecked(prim.clone());
        let binding = api
            .resolve_binding("full", true, &mut self.bindings)
            .map_err(Failure::from);
        let Some(Some(binding)) = self.settle(prim, binding)? else {
            return Ok(None);
        };
        let Some(material) = binding.material()? else {
            self.missing_materials
                .entry(binding.material_path().clone())
                .or_insert_with(|| prim.path().clone());
            return Ok(None);
        };
        let prim = material.prim();
        let key = path_in_prototype(prim)?;
        if let Some(material) = self.materials.get(&key) {
            return Ok(*material);
        }
        let graph = self.material_graph(&material);
        let added = graph.and_then(|graph| {
            let name = prim.path().as_str().into();
            Ok(self.edit.add_material(Material { name, graph })?)
        });
        let added = self.settle(prim, added)?;
        let warned = self.warn_about_outputs(&material);
        self.settle(prim, warned)?;
        self.materials.insert(key, added);
        Ok(added)
    }

    fn material_graph(&mut self, material: &UsdMaterial) -> Attempt<MaterialGraph> {
        let mut shaders = Shaders::default();
        let surface = self.surface(material, &mut shaders)?;
        let mut nodes = Vec::new();
        while let Some(shader) = shaders.prims.get(nodes.len()).cloned() {
            nodes.push(self.shader_node(&shader, &mut shaders)?);
        }
        let graph = MaterialGraph::new(nodes, surface)?;
        for (prim, names) in shaders.multiply_connected {
            let names: Vec<String> = names.into_iter().collect();
            let message = format!(
                "only the first valid connection is used, because several connections of one attribute are not supported: {}",
                names.join(", ")
            );
            self.diagnostics
                .push(Diagnostic::new(DiagnosticKind::Unsupported, message).at_prim(prim.as_str()));
        }
        Ok(graph)
    }

    fn warn_about_outputs(&mut self, material: &UsdMaterial) -> Attempt<()> {
        let mut ignored = Vec::new();
        for output in [
            material.displacement_output_for("mtlx")?,
            material.displacement_output(),
            material.volume_output_for("mtlx")?,
            material.volume_output(),
        ] {
            let attribute = output.attribute();
            if !attribute.connections()?.is_empty() {
                ignored.push(attribute.name().to_string());
            }
        }
        self.report_ignored(material.prim(), "material", &ignored);
        Ok(())
    }

    fn surface(&self, material: &UsdMaterial, shaders: &mut Shaders) -> Attempt<OutputRef> {
        for output in [
            material.surface_output_for("mtlx")?,
            material.surface_output(),
        ] {
            if let Source::Output { shader, name } = self.follow(output.into(), shaders)? {
                return Ok(shaders.connect(shader, &name));
            }
        }
        Err(Failure::unsupported(
            "the material has no shader for the surface output of the context mtlx or of all contexts, so the default material replaces it",
        ))
    }

    fn follow(&self, start: ShadingAttribute, shaders: &mut Shaders) -> Attempt<Source> {
        let mut chain = vec![start];
        while let Some(current) = chain.last() {
            if chain
                .iter()
                .rev()
                .skip(1)
                .any(|link| link.path() == current.path())
            {
                return Err(Failure::invalid(format!(
                    "the connections of <{}> form a cycle",
                    current.path()
                )));
            }
            self.check_depth(count(chain.len()))?;
            let connected = current.connected_sources()?;
            let Some(source) = connected.sources().first() else {
                if let Some(missing) = connected.invalid_paths().first() {
                    return Err(Failure::invalid(format!(
                        "<{}> is connected to <{missing}>, which does not exist",
                        current.path()
                    )));
                }
                break;
            };
            if connected.sources().len() + connected.invalid_paths().len() > 1 {
                shaders
                    .multiply_connected
                    .entry(current.path().prim_path())
                    .or_default()
                    .insert(current.attribute().name().to_string());
            }
            let next = source.attribute();
            if matches!(next, ShadingAttribute::Output(_)) && source.prim().is_a("Shader")? {
                return Ok(Source::Output {
                    shader: source.prim().clone(),
                    name: source.name().to_string(),
                });
            }
            chain.push(next);
        }
        for link in chain.into_iter().rev() {
            if link.attribute().has_authored_value()? {
                return Ok(Source::Value(link.into_attribute()));
            }
        }
        Ok(Source::Nothing)
    }

    fn shader_node(&mut self, prim: &Prim, shaders: &mut Shaders) -> Attempt<Node> {
        let shader = Shader::from_prim_unchecked(prim.clone());
        let definition = match value(&prim.attribute("info:id"), None)? {
            Some(vt::Value::Token(id)) if !id.is_empty() => id,
            _ => return Err(missing_definition(prim)?),
        };
        let mut inputs = BTreeMap::new();
        for input in shader.authored_inputs()? {
            let name: Arc<str> = input.base_name().into();
            let link = match self.follow(input.clone().into(), shaders)? {
                Source::Output { shader, name } => {
                    Some(Input::Connection(shaders.connect(shader, &name)))
                }
                Source::Value(attribute) => {
                    let value = self.input_value(prim, &input, &attribute);
                    let value = value.map_err(|failure| in_input(&name, failure));
                    self.settle(prim, value)?.flatten().map(Input::Value)
                }
                Source::Nothing => None,
            };
            if let Some(link) = link {
                inputs.insert(name, link);
            }
        }
        Ok(Node {
            name: prim.path().as_str().into(),
            definition: definition.as_str().into(),
            inputs,
        })
    }

    fn input_value(
        &mut self,
        shader: &Prim,
        input: &ShaderInput,
        attribute: &Attribute,
    ) -> Attempt<Option<Value>> {
        let Some(value) = value(attribute, self.time)? else {
            return Ok(None);
        };
        let is_color = attribute.role()? == Some(Role::Color);
        if is_color {
            self.warn_about_color_space(shader, attribute, input.base_name())?;
        }
        Ok(Some(match value {
            vt::Value::Bool(value) => Value::Bool(value),
            vt::Value::Int(value) => Value::Int(value),
            vt::Value::Float(value) => Value::Float(value),
            vt::Value::String(value) => Value::Text(value.into()),
            vt::Value::Token(value) => Value::Text(value.as_str().into()),
            vt::Value::AssetPath(_) => return Ok(self.image(attribute)?.map(Value::Image)),
            other => {
                let vector = vec2(&other).map(Value::Vec2).or_else(|| {
                    vec3(&other)
                        .map(|vector| {
                            if is_color {
                                Value::Color(Rgb {
                                    r: vector.x,
                                    g: vector.y,
                                    b: vector.z,
                                })
                            } else {
                                Value::Vec3(vector)
                            }
                        })
                        .or_else(|| vec4(&other).map(Value::Vec4))
                });
                if let Some(vector) = vector {
                    vector
                } else {
                    let type_name = attribute
                        .type_name()?
                        .map_or_else(String::new, |name| name.to_string());
                    return Err(Failure::unsupported(format!(
                        "values of the type {type_name} are not supported"
                    )));
                }
            }
        }))
    }

    pub(crate) fn warn_about_color_space(
        &mut self,
        prim: &Prim,
        attribute: &Attribute,
        name: &str,
    ) -> Attempt<()> {
        if let Some(space) = unsupported_color_space(attribute)? {
            let message = format!(
                "the colour space {space:?} of {name} is ignored, because only linear Rec. 709 is supported"
            );
            self.report(prim, DiagnosticKind::Unsupported, message);
        }
        Ok(())
    }

    pub(crate) fn report_unconverted_images(&mut self) {
        let UnconvertedImages { files, first } = std::mem::take(&mut self.unconverted_images);
        let Some(first) = first else {
            return;
        };
        let message = format!(
            "the colour spaces of images are ignored, because only linear Rec. 709 is supported (number of images: {}, first image: {} in {:?})",
            files.len(),
            first.file,
            first.color_space
        );
        self.diagnostics.push(
            Diagnostic::new(DiagnosticKind::Unsupported, message)
                .in_file(first.file)
                .at_prim(first.prim.as_str()),
        );
    }

    pub(crate) fn image(&mut self, attribute: &Attribute) -> Attempt<Option<Image>> {
        self.assets.clear_last_refusal();
        let Some(asset) = asset(attribute, self.time)? else {
            return Ok(None);
        };
        let authored = asset.asset_path();
        if authored.is_empty() {
            return Ok(None);
        }
        if authored.contains("<UDIM>") {
            return Err(Failure::unsupported(format!(
                "the image {authored} has one file for each tile (UDIM), which is not supported"
            )));
        }
        let Some(resolved) = asset.resolved_path().filter(|path| !path.is_empty()) else {
            self.assets.check_limits()?;
            return Err(match self.assets.last_refusal() {
                Some(refusal) => Failure::new(
                    DiagnosticKind::AssetRefused,
                    format!("the image {authored} is refused: {}", refusal.reason()),
                ),
                None => Failure::new(
                    DiagnosticKind::MissingAsset,
                    format!("the image {authored} does not exist"),
                ),
            });
        };
        let bytes = if let Some(bytes) = self.images.get(resolved) {
            Arc::clone(bytes)
        } else {
            let bytes = self.read_image(authored, resolved)?;
            self.images.insert(resolved.to_owned(), Arc::clone(&bytes));
            bytes
        };
        if let Some(color_space) = unsupported_color_space(attribute)?
            && self.unconverted_images.files.insert(resolved.to_owned())
        {
            self.unconverted_images
                .first
                .get_or_insert_with(|| UnconvertedImage {
                    file: resolved.to_owned(),
                    color_space,
                    prim: attribute.path().prim_path(),
                });
        }
        Ok(Some(Image {
            name: resolved.into(),
            bytes,
        }))
    }

    fn read_image(&mut self, authored: &str, resolved: &str) -> Attempt<Arc<[u8]>> {
        let unreadable = |error: std::io::Error| {
            Failure::new(
                DiagnosticKind::MissingAsset,
                format!("the image {authored} cannot be read: {error}"),
            )
        };
        let opened = self.assets.open_asset(&ResolvedPath::new(resolved));
        self.assets.check_limits()?;
        let mut asset = opened.map_err(unreadable)?;
        self.scene_bytes.check(asset.size().map_err(unreadable)?)?;
        let bytes = asset.read_all().map_err(unreadable)?;
        self.scene_bytes.add(count(bytes.len()))?;
        Ok(bytes.into())
    }
}

fn unsupported_color_space(attribute: &Attribute) -> Attempt<Option<String>> {
    let supported = [
        color_space_names::LINEAR_REC709,
        color_space_names::IDENTITY,
        color_space_names::DATA,
        color_space_names::RAW,
    ];
    Ok(ColorSpaceAPI::compute_attribute_name(attribute, None)?
        .map(|space| space.to_string())
        .filter(|space| !supported.contains(&space.as_str())))
}

fn missing_definition(prim: &Prim) -> Attempt<Failure> {
    let source = value(&prim.attribute("info:implementationSource"), None)?;
    let source = source.and_then(vt::Value::try_as_token);
    Ok(match source.as_deref() {
        Some("sourceAsset" | "sourceCode") => Failure::unsupported(format!(
            "the shader <{}> holds its own source, which is not supported",
            prim.path()
        )),
        _ => Failure::invalid(format!("the shader <{}> has no info:id", prim.path())),
    })
}

fn in_input(name: &str, failure: Failure) -> Failure {
    match failure {
        Failure::Limit(exceeded) => Failure::Limit(exceeded),
        Failure::Problem(problem) => Failure::new(
            problem.kind,
            format!("the input {name} is left out: {}", problem.message),
        ),
    }
}
