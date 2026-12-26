use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use openusd::sdf::{Path, Specifier};
use openusd::tf::Token;
use openusd::usd::{ComposedStatus, Prim, PrimPredicate, PrimStatus, Stage};
use openusd_schemas::geom::{
    DrawMode, Imageable, ImageableExt as _, ImageableSchema as _, Purpose, PurposeInfo, XformQuery,
    Xformable, XformableExt as _,
};
use openusd_schemas::skel::is_skinnable;
use soma_render::math::Affine3;
use soma_render::scene::{Instance, SceneEdit, UpAxis, Visibility};

use crate::convert::{affine, placement, token};
use crate::diagnostic::{Diagnostic, DiagnosticKind, Diagnostics};
use crate::draw_mode::{ReplacedModels, model_state};
use crate::geometry::Meshes;
use crate::instancer::Expansion;
use crate::limits::{Counter, LimitExceeded, Limits};
use crate::material::Materials;
use crate::problem::{Attempt, Failure};
use crate::resolver::Assets;
use crate::skinning::{SkinBinding, SkinnedPrims};
use crate::text::{Short, name_list};
use crate::time::{ReadTime, ReportedAttributes};

pub(crate) struct Reader<'a> {
    pub(crate) stage: Stage,
    pub(crate) time: ReadTime,
    pub(crate) assets: Assets,
    pub(crate) diagnostics: Diagnostics,
    pub(crate) edit: SceneEdit<'a>,
    pub(crate) up_axis: UpAxis,
    pub(crate) instances: Counter,
    pub(crate) prepared_instances: Counter,
    pub(crate) scene_bytes: Counter,
    pub(crate) meshes: Meshes,
    pub(crate) materials: Materials,
    pub(crate) skinned: SkinnedPrims,
    pub(crate) replaced_models: ReplacedModels,
    pub(crate) reported_attributes: ReportedAttributes,
    pub(crate) prototypes: HashMap<Path, Rc<[Placement]>>,
    pub(crate) expanding: Vec<Path>,
    max_depth: u32,
    prims: Counter,
    classes: HashMap<Token, PrimClass>,
}

#[derive(Clone, Copy)]
pub(crate) struct Placement {
    pub(crate) drawable: usize,
    pub(crate) to_space: Affine3,
}

pub(crate) enum Target {
    World,
    Prototype {
        path: Path,
        placements: Vec<Placement>,
    },
}

pub(crate) struct Walk {
    frames: Vec<Frame>,
    target: Target,
    expansion: Option<Expansion>,
}

impl Walk {
    fn new(mut roots: Vec<Frame>, target: Target) -> Self {
        roots.reverse();
        Self {
            frames: roots,
            target,
            expansion: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Frame {
    prim: Prim,
    status: Option<ComposedStatus>,
    depth: u32,
    parent: Inherited,
}

#[derive(Clone, Copy)]
struct Inherited {
    to_space: Affine3,
    purpose: PurposeInfo,
    skin_binding: Option<SkinBinding>,
    draw_mode: DrawMode,
    is_in_replaced_model: bool,
}

impl Default for Inherited {
    fn default() -> Self {
        Self {
            to_space: Affine3::IDENTITY,
            purpose: PurposeInfo::default(),
            skin_binding: None,
            draw_mode: DrawMode::Default,
            is_in_replaced_model: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrimKind {
    Mesh,
    PointInstancer,
    Camera,
    OtherShape,
    Procedural,
    UnknownType,
    Other,
}

#[derive(Clone, Copy)]
struct PrimClass {
    kind: PrimKind,
    is_imageable: bool,
    is_skel_root: bool,
    is_skinnable: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(
        stage: Stage,
        time: ReadTime,
        assets: Assets,
        limits: &Limits,
        diagnostics: Diagnostics,
        edit: SceneEdit<'a>,
        up_axis: UpAxis,
    ) -> Self {
        Self {
            stage,
            time,
            assets,
            diagnostics,
            edit,
            up_axis,
            max_depth: limits.max_depth,
            prims: Counter::new("max_prims", limits.max_prims),
            instances: Counter::new("max_instances", limits.max_instances),
            prepared_instances: Counter::new("max_instances", limits.max_instances),
            scene_bytes: Counter::new("max_scene_bytes", limits.max_scene_bytes),
            meshes: Meshes::default(),
            materials: Materials::default(),
            skinned: SkinnedPrims::default(),
            replaced_models: ReplacedModels::default(),
            reported_attributes: ReportedAttributes::default(),
            prototypes: HashMap::new(),
            expanding: Vec::new(),
            classes: HashMap::new(),
        }
    }

    pub(crate) fn read_world(&mut self) -> Result<(), LimitExceeded> {
        match self.world_roots() {
            Ok(roots) => self.walk(Walk::new(roots, Target::World)),
            Err(Failure::Limit(exceeded)) => Err(exceeded),
            Err(Failure::Problem(problem)) => {
                self.diagnostics
                    .push(Diagnostic::new(problem.kind, problem.message));
                Ok(())
            }
        }
    }

    fn world_roots(&self) -> Attempt<Vec<Frame>> {
        let root = Frame {
            prim: self.stage.prim(Path::abs_root())?,
            status: None,
            depth: 0,
            parent: Inherited::default(),
        };
        Self::children(&root, root.parent, &Target::World)
    }

    pub(crate) fn prototype_walk(&mut self, prim: Prim) -> Attempt<Walk> {
        let parent = prim.ancestors().nth(1).map(Imageable::from_prim);
        let purpose = match parent.transpose()?.flatten() {
            Some(parent) => parent.purpose_info()?,
            None => PurposeInfo::default(),
        };
        let path = prim.path().clone();
        let mut inherited = Inherited {
            purpose,
            ..Inherited::default()
        };
        let ancestors: Vec<Prim> = prim.ancestors().skip(1).collect();
        for ancestor in ancestors.iter().rev() {
            let class = self.class(ancestor)?;
            let binding = skin_binding(ancestor, class, inherited.skin_binding)?;
            inherited.skin_binding = binding.filter(|_| class.passes_skin_binding());
            let model = model_state(ancestor, inherited.draw_mode, &self.time)?;
            inherited.draw_mode = model.draw_mode;
            inherited.is_in_replaced_model |= model.is_replaced;
        }
        let root = Frame {
            prim,
            status: None,
            depth: 1,
            parent: inherited,
        };
        let placements = Vec::new();
        Ok(Walk::new(
            vec![root],
            Target::Prototype { path, placements },
        ))
    }

    fn walk(&mut self, start: Walk) -> Result<(), LimitExceeded> {
        let mut walks = vec![start];
        while let Some(mut walk) = walks.pop() {
            self.assets.check_limits()?;
            if let Some(mut expansion) = walk.expansion.take() {
                if let Some(prototype) = self.unprepared_prototype(&mut expansion)? {
                    self.expanding.push(expansion.path().clone());
                    walk.expansion = Some(expansion);
                    walks.push(walk);
                    walks.push(prototype);
                } else {
                    self.place_copies(&expansion, &mut walk.target)?;
                    walks.push(walk);
                }
            } else if let Some(frame) = walk.frames.pop() {
                self.prims.add(1)?;
                self.check_depth(u64::from(frame.depth))?;
                let children = self.visit(&frame, &mut walk);
                if let Some(children) = self.settle(&frame.prim, children)? {
                    walk.frames.extend(children.into_iter().rev());
                }
                let reported = self.report_missed_samples();
                self.settle(&frame.prim, reported)?;
                walks.push(walk);
            } else if let Target::Prototype { path, placements } = walk.target {
                self.prototypes.insert(path, placements.into());
                self.expanding.pop();
            }
        }
        self.assets.check_limits()
    }

    pub(crate) fn check_depth(&self, depth: u64) -> Result<(), LimitExceeded> {
        Counter::new("max_depth", self.max_depth).add(depth)
    }

    fn visit(&mut self, frame: &Frame, walk: &mut Walk) -> Attempt<Vec<Frame>> {
        let prim = &frame.prim;
        let class = self.class(prim)?;
        let mut inherited = frame.parent;
        if class.is_imageable {
            let imageable = Imageable::from_prim_unchecked(prim.clone());
            let visibility = token(&imageable.visibility_attr(), &self.time);
            if self.settle(prim, visibility)?.as_deref() == Some("invisible") {
                return Ok(Vec::new());
            }
            inherited.purpose = imageable.purpose_info_from(inherited.purpose)?;
        }
        let query = self.transform(prim)?;
        let local = affine(&query.local_transform(self.time.code())?)?;
        inherited.to_space = if query.resets_xform_stack() {
            local
        } else {
            frame.parent.to_space * local
        };

        let is_rendered = matches!(
            inherited.purpose.purpose,
            Purpose::Default | Purpose::Render
        );
        if !inherited.is_in_replaced_model
            && let Some(model) =
                self.settle(prim, model_state(prim, inherited.draw_mode, &self.time))?
        {
            inherited.draw_mode = model.draw_mode;
            if is_rendered && model.is_replaced {
                self.replaced_models.add(prim);
                inherited.is_in_replaced_model = true;
            }
        }
        let binding = skin_binding(prim, class, inherited.skin_binding);
        let binding = self.settle(prim, binding)?.flatten();
        if is_rendered {
            let content = self.read_content(prim, class.kind, &inherited.to_space, walk);
            if self.settle(prim, content)?.is_some()
                && class.is_skinnable
                && let Some(binding) = binding
            {
                let skinning = self.warn_about_skinning(prim, binding);
                self.settle(prim, skinning)?;
            }
        }
        inherited.skin_binding = binding.filter(|_| class.passes_skin_binding());
        if class.kind == PrimKind::PointInstancer {
            return Ok(Vec::new());
        }
        Self::children(frame, inherited, &walk.target)
    }

    fn transform(&self, prim: &Prim) -> Attempt<XformQuery> {
        let Some(transform) = Xformable::from_prim(prim.clone())? else {
            return Ok(XformQuery::default());
        };
        let (operations, resets_stack) = transform.ordered_xform_ops()?;
        for operation in &operations {
            if self.time.misses_samples(operation.attribute())? {
                self.time.note_missed_samples(operation.attribute());
            }
        }
        Ok(XformQuery::from_ops(operations, resets_stack))
    }

    fn children(frame: &Frame, parent: Inherited, target: &Target) -> Attempt<Vec<Frame>> {
        let (predicate, only_definitions) = match target {
            Target::World => (PrimPredicate::DEFAULT_PROXIES, false),
            Target::Prototype { .. } => (prototype_predicate(), true),
        };
        let mut children = Vec::new();
        for (prim, status) in frame
            .prim
            .filtered_children_from(predicate, frame.status.clone())?
        {
            if only_definitions && prim.specifier()? != Some(Specifier::Def) {
                continue;
            }
            children.push(Frame {
                prim,
                status: Some(status),
                depth: frame.depth.saturating_add(1),
                parent,
            });
        }
        Ok(children)
    }

    fn class(&mut self, prim: &Prim) -> Attempt<PrimClass> {
        let Some(type_name) = prim.type_name()? else {
            return Ok(PrimClass {
                kind: PrimKind::Other,
                is_imageable: false,
                is_skel_root: false,
                is_skinnable: false,
            });
        };
        if let Some(class) = self.classes.get(&type_name) {
            return Ok(*class);
        }
        let kind = if prim.is_a("Mesh")? {
            PrimKind::Mesh
        } else if prim.is_a("PointInstancer")? {
            PrimKind::PointInstancer
        } else if prim.is_a("Camera")? {
            PrimKind::Camera
        } else if prim.is_a("Gprim")? {
            PrimKind::OtherShape
        } else if prim.is_a("GenerativeProcedural")? {
            PrimKind::Procedural
        } else if prim.schema_type()?.is_none() {
            PrimKind::UnknownType
        } else {
            PrimKind::Other
        };
        let class = PrimClass {
            kind,
            is_imageable: prim.is_a("Imageable")?,
            is_skel_root: prim.is_a("SkelRoot")?,
            is_skinnable: is_skinnable(prim)?,
        };
        self.classes.insert(type_name, class);
        Ok(class)
    }

    fn read_content(
        &mut self,
        prim: &Prim,
        kind: PrimKind,
        to_space: &Affine3,
        walk: &mut Walk,
    ) -> Attempt<()> {
        let is_light = prim.has_api_schema("LightAPI")?;
        match kind {
            PrimKind::Mesh => {
                if is_light {
                    let message =
                        "the light of the mesh is ignored, because mesh lights are not supported";
                    self.report(prim.path(), DiagnosticKind::Unsupported, message);
                }
                self.read_mesh(prim, to_space, &mut walk.target)
            }
            PrimKind::PointInstancer => {
                walk.expansion = Some(self.read_point_instancer(prim, *to_space, &walk.target)?);
                Ok(())
            }
            PrimKind::OtherShape => Err(Failure::unsupported(format!(
                "shapes of the type {} are not supported",
                Short(&type_name(prim)?)
            ))),
            _ if kind == PrimKind::Camera || is_light => match walk.target {
                Target::Prototype { .. } => Err(Failure::unsupported(
                    "lights and cameras in a prototype of a point instancer are not supported",
                )),
                Target::World if is_light => self.read_light(prim, *to_space),
                Target::World => self.read_camera(prim, *to_space),
            },
            PrimKind::Procedural => Err(Failure::unsupported(
                "the geometry that a procedural generates is not supported",
            )),
            PrimKind::UnknownType => Err(Failure::unsupported(format!(
                "the type {} is unknown, so anything that the prim itself draws is left out",
                Short(&type_name(prim)?)
            ))),
            PrimKind::Camera | PrimKind::Other => Ok(()),
        }
    }

    pub(crate) fn emit(
        &mut self,
        drawable: usize,
        to_world: Affine3,
        name: &Arc<str>,
        element: Option<u32>,
    ) -> Attempt<()> {
        let transform = placement(to_world)?;
        let object = self.meshes.object(drawable, &mut self.edit)?;
        self.instances.add(1)?;
        self.edit.add_instance(Instance {
            name: Arc::clone(name),
            element,
            object,
            transform,
            visibility: Visibility::Visible,
        })?;
        Ok(())
    }

    pub(crate) fn report(&mut self, prim: &Path, kind: DiagnosticKind, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::new(kind, message).at_prim(prim.as_str()));
    }

    pub(crate) fn report_ignored(&mut self, prim: &Path, owner: &str, settings: &[String]) {
        if !settings.is_empty() {
            let message = format!(
                "these settings of the {owner} are not supported and are ignored: {}",
                name_list(settings)
            );
            self.report(prim, DiagnosticKind::Unsupported, message);
        }
    }

    pub(crate) fn settle<T>(
        &mut self,
        prim: &Prim,
        attempt: Attempt<T>,
    ) -> Result<Option<T>, LimitExceeded> {
        match attempt {
            Ok(value) => Ok(Some(value)),
            Err(Failure::Limit(exceeded)) => Err(exceeded),
            Err(Failure::Problem(problem)) => {
                self.assets.check_limits()?;
                self.report(prim.path(), problem.kind, problem.message);
                Ok(None)
            }
        }
    }
}

impl PrimClass {
    fn passes_skin_binding(self) -> bool {
        self.is_imageable && !self.is_skinnable
    }
}

fn skin_binding(
    prim: &Prim,
    class: PrimClass,
    parent: Option<SkinBinding>,
) -> Attempt<Option<SkinBinding>> {
    let parent = parent.or_else(|| class.is_skel_root.then(SkinBinding::default));
    parent.map(|binding| binding.at(prim)).transpose()
}

pub(crate) fn prototype_predicate() -> PrimPredicate {
    let required = PrimStatus::ACTIVE | PrimStatus::LOADED;
    PrimPredicate::new(required, PrimStatus::empty()).with_instance_proxies(true)
}

pub(crate) fn type_name(prim: &Prim) -> Attempt<String> {
    Ok(prim
        .type_name()?
        .map_or_else(String::new, |name| name.to_string()))
}

pub(crate) fn path_in_prototype(prim: &Prim) -> Attempt<Path> {
    Ok(match prim.prim_in_prototype()? {
        Some(shared) => shared.path().clone(),
        None => prim.path().clone(),
    })
}
