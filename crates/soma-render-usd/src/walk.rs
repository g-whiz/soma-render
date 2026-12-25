use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use openusd::sdf::{Path, Specifier};
use openusd::tf::Token;
use openusd::usd::{ComposedStatus, Prim, PrimPredicate, PrimStatus, Stage, TimeCode};
use openusd_schemas::geom::{
    Imageable, ImageableExt as _, ImageableSchema as _, Purpose, PurposeInfo, XformQuery,
};
use openusd_schemas::shade::BindingCache;
use soma_render::math::Affine3;
use soma_render::scene::{Instance, MaterialId, Mesh, ObjectId, SceneEdit, UpAxis, Visibility};

use crate::convert::{affine, placement};
use crate::diagnostic::{Diagnostic, DiagnosticKind, Diagnostics};
use crate::draw_mode::{ReplacedModels, is_replaced};
use crate::geometry::ControlMesh;
use crate::instancer::Expansion;
use crate::limits::{Counter, LimitExceeded, Limits};
use crate::material::UnconvertedImages;
use crate::problem::{Attempt, Failure};
use crate::resolver::Assets;

pub(crate) struct Reader<'a> {
    pub(crate) stage: Stage,
    pub(crate) time: Option<TimeCode>,
    pub(crate) assets: Assets,
    pub(crate) diagnostics: Diagnostics,
    pub(crate) edit: SceneEdit<'a>,
    pub(crate) up_axis: UpAxis,
    pub(crate) max_depth: u32,
    pub(crate) prims: Counter,
    pub(crate) instances: Counter,
    pub(crate) prepared_instances: Counter,
    pub(crate) scene_bytes: Counter,
    pub(crate) meshes: HashMap<Path, Option<Rc<ControlMesh>>>,
    pub(crate) skinned: HashSet<Path>,
    pub(crate) replaced_models: ReplacedModels,
    pub(crate) drawables: Vec<Drawable>,
    pub(crate) drawable_index: HashMap<(Path, Vec<Option<MaterialId>>), usize>,
    pub(crate) bindings: BindingCache,
    pub(crate) materials: HashMap<Path, Option<MaterialId>>,
    pub(crate) missing_materials: BTreeMap<Path, Path>,
    pub(crate) images: HashMap<String, Arc<[u8]>>,
    pub(crate) unconverted_images: UnconvertedImages,
    pub(crate) prototypes: HashMap<Path, Rc<[Placement]>>,
    pub(crate) expanding: Vec<Path>,
    classes: HashMap<Token, PrimClass>,
}

pub(crate) struct Drawable {
    pub(crate) name: Arc<str>,
    pub(crate) mesh: Mesh,
    pub(crate) materials: Vec<Option<MaterialId>>,
    pub(crate) object: Option<ObjectId>,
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
    is_in_skel_root: bool,
    is_in_replaced_model: bool,
}

impl Default for Inherited {
    fn default() -> Self {
        Self {
            to_space: Affine3::IDENTITY,
            purpose: PurposeInfo::default(),
            is_in_skel_root: false,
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
}

impl<'a> Reader<'a> {
    pub(crate) fn new(
        stage: Stage,
        time: Option<TimeCode>,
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
            meshes: HashMap::new(),
            skinned: HashSet::new(),
            replaced_models: ReplacedModels::default(),
            drawables: Vec::new(),
            drawable_index: HashMap::new(),
            bindings: BindingCache::default(),
            materials: HashMap::new(),
            missing_materials: BTreeMap::new(),
            images: HashMap::new(),
            unconverted_images: UnconvertedImages::default(),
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

    pub(crate) fn prototype_walk(prim: Prim) -> Attempt<Walk> {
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
        for ancestor in prim.ancestors().skip(1) {
            inherited.is_in_skel_root |= ancestor.is_a("SkelRoot")?;
            inherited.is_in_replaced_model |= is_replaced(&ancestor)?;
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
        inherited.is_in_skel_root |= class.is_skel_root;
        if class.is_imageable {
            let imageable = Imageable::from_prim_unchecked(prim.clone());
            let visibility = imageable.visibility_attr().get_at::<Token>(self.time)?;
            if visibility.is_some_and(|visibility| visibility == "invisible") {
                return Ok(Vec::new());
            }
            inherited.purpose = imageable.purpose_info_from(inherited.purpose)?;
        }
        let query = XformQuery::for_prim(prim)?;
        let local = affine(&query.local_transform(self.time)?)?;
        inherited.to_space = if query.resets_xform_stack() {
            local
        } else {
            frame.parent.to_space * local
        };

        if matches!(
            inherited.purpose.purpose,
            Purpose::Default | Purpose::Render
        ) {
            if !inherited.is_in_replaced_model
                && self.settle(prim, is_replaced(prim))? == Some(true)
            {
                self.replaced_models.add(prim);
                inherited.is_in_replaced_model = true;
            }
            let content = self.read_content(prim, class.kind, &inherited.to_space, walk);
            if self.settle(prim, content)?.is_some() && inherited.is_in_skel_root {
                let skinning = self.warn_about_skinning(prim);
                self.settle(prim, skinning)?;
            }
        }
        if class.kind == PrimKind::PointInstancer {
            return Ok(Vec::new());
        }
        Self::children(frame, inherited, &walk.target)
    }

    fn children(frame: &Frame, parent: Inherited, target: &Target) -> Attempt<Vec<Frame>> {
        let (predicate, only_definitions) = match target {
            Target::World => (PrimPredicate::DEFAULT_PROXIES, false),
            Target::Prototype { .. } => {
                let required = PrimStatus::ACTIVE | PrimStatus::LOADED;
                let predicate = PrimPredicate::new(required, PrimStatus::empty());
                (predicate.with_instance_proxies(true), true)
            }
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
                    self.report(prim, DiagnosticKind::Unsupported, message);
                }
                self.read_mesh(prim, to_space, &mut walk.target)
            }
            PrimKind::PointInstancer => {
                walk.expansion = Some(self.read_point_instancer(prim, *to_space)?);
                Ok(())
            }
            PrimKind::OtherShape => Err(Failure::unsupported(format!(
                "shapes of the type {} are not supported",
                type_name(prim)?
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
                type_name(prim)?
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
        let Some(drawable) = self.drawables.get_mut(drawable) else {
            return Ok(());
        };
        let object = match drawable.object {
            Some(object) => object,
            None => *drawable
                .object
                .insert(self.edit.add_object(drawable.to_object())?),
        };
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

    pub(crate) fn report(&mut self, prim: &Prim, kind: DiagnosticKind, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::new(kind, message).at_prim(prim.path().as_str()));
    }

    pub(crate) fn report_ignored(&mut self, prim: &Prim, owner: &str, settings: &[String]) {
        if !settings.is_empty() {
            let message = format!(
                "these settings of the {owner} are not supported and are ignored: {}",
                settings.join(", ")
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
                self.report(prim, problem.kind, problem.message);
                Ok(None)
            }
        }
    }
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
