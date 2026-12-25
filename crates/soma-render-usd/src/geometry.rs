use std::collections::hash_map::Entry;
use std::rc::Rc;
use std::sync::Arc;

use openusd::tf::Token;
use openusd::usd::{Attribute, Prim, PrimPredicate, SchemaBase as _, TimeCode};
use openusd::vt;
use openusd_schemas::geom::{
    self, GprimSchema as _, MeshSchema as _, PointBasedExt as _, PointBasedSchema as _,
    PrimvarsAPI, SubsetSchema as _,
};
use soma_render::math::{Affine3, Vec2, Vec3};
use soma_render::scene::{Interpolation, Mesh, Object, Sidedness, Winding};

use crate::convert::{flag, integers, token, value, vec2_array, vec3_array};
use crate::diagnostic::DiagnosticKind;
use crate::limits::count;
use crate::problem::{Attempt, Failure};
use crate::walk::{Drawable, Placement, Reader, Target, path_in_prototype};

pub(crate) struct ControlMesh {
    mesh: Mesh,
    subset_names: Vec<Token>,
    has_rest: bool,
}

struct Topology {
    points: Vec<Vec3>,
    counts: Vec<u32>,
    indices: Vec<u32>,
    triangle_count: u64,
}

struct FaceSlots {
    slots: Vec<u32>,
    subset_names: Vec<Token>,
    has_rest: bool,
}

type VertexValues<T> = Option<(Interpolation, Vec<T>)>;

const UNASSIGNED: u32 = u32::MAX;

impl Drawable {
    pub(crate) fn to_object(&self) -> Object {
        Object {
            name: Arc::clone(&self.name),
            mesh: self.mesh.clone(),
            materials: self.materials.clone(),
        }
    }
}

impl Reader<'_> {
    pub(crate) fn read_mesh(
        &mut self,
        prim: &Prim,
        to_space: &Affine3,
        target: &mut Target,
    ) -> Attempt<()> {
        let Some(drawable) = self.drawable(prim)? else {
            return Ok(());
        };
        match target {
            Target::World => self.emit(drawable, *to_space, &prim.path().as_str().into(), None),
            Target::Prototype { placements, .. } => {
                self.prepared_instances.add(1)?;
                placements.push(Placement {
                    drawable,
                    to_space: *to_space,
                });
                Ok(())
            }
        }
    }

    fn drawable(&mut self, prim: &Prim) -> Attempt<Option<usize>> {
        let key = path_in_prototype(prim)?;
        let control = if let Some(control) = self.meshes.get(&key) {
            control.clone()
        } else {
            let control = self.control_mesh(prim);
            let control = self.settle(prim, control)?.map(Rc::new);
            self.meshes.insert(key.clone(), control.clone());
            control
        };
        let Some(control) = control else {
            return Ok(None);
        };

        let mut materials = Vec::with_capacity(control.subset_names.len() + 1);
        for name in &control.subset_names {
            let subset = self.stage.prim(prim.path().append_child(name)?)?;
            materials.push(self.bound_material(&subset)?);
        }
        if control.has_rest {
            materials.push(self.bound_material(prim)?);
        }
        let index = match self.drawable_index.entry((key, materials)) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let index = self.drawables.len();
                self.drawables.push(Drawable {
                    name: prim.path().as_str().into(),
                    mesh: control.mesh.clone(),
                    materials: entry.key().1.clone(),
                    object: None,
                });
                *entry.insert(index)
            }
        };
        Ok(Some(index))
    }

    fn control_mesh(&mut self, prim: &Prim) -> Attempt<ControlMesh> {
        let schema = geom::Mesh::from_prim_unchecked(prim.clone());
        let topology = self.topology(&schema)?;
        let winding = match token(&schema.orientation_attr(), self.time)?.as_str() {
            "rightHanded" => Winding::CounterClockwise,
            "leftHanded" => Winding::Clockwise,
            other => {
                return Err(Failure::invalid(format!(
                    "{other:?} is not a valid orientation"
                )));
            }
        };
        let sidedness = if flag(&schema.double_sided_attr(), self.time)? {
            Sidedness::Double
        } else {
            Sidedness::Single
        };
        let normals = self.normals(&schema, &topology)?;
        let uvs = self.uvs(prim, &topology)?;
        let slots = self.face_slots(prim, topology.counts.len())?;

        let bytes = scene_bytes(&topology, normals.as_ref(), uvs.as_ref(), slots.as_ref());
        self.scene_bytes.check(bytes)?;
        let mut builder = Mesh::builder(topology.points, topology.counts, topology.indices)
            .winding(winding)
            .sidedness(sidedness);
        if let Some((interpolation, values)) = normals {
            builder = builder.normals(interpolation, values);
        }
        if let Some((interpolation, values)) = uvs {
            builder = builder.uvs(interpolation, values);
        }
        let mut control = ControlMesh {
            mesh: Mesh::builder(Vec::new(), Vec::new(), Vec::new()).build()?,
            subset_names: Vec::new(),
            has_rest: true,
        };
        if let Some(slots) = slots {
            let slot_count = slots.subset_names.len() + usize::from(slots.has_rest);
            let slot_count = u32::try_from(slot_count)
                .map_err(|_error| Failure::invalid("the mesh has too many face subsets"))?;
            builder = builder.face_materials(slot_count, slots.slots);
            control.subset_names = slots.subset_names;
            control.has_rest = slots.has_rest;
        }
        control.mesh = builder.build()?;
        self.scene_bytes.add(bytes)?;
        self.warn_about_mesh(&schema, &control.mesh)?;
        Ok(control)
    }

    fn topology(&self, schema: &geom::Mesh) -> Attempt<Topology> {
        let points = vec3_array(&schema.points_attr(), self.time)?.unwrap_or_default();
        let counts = unsigned(&schema.face_vertex_counts_attr(), self.time)?;
        let indices = unsigned(&schema.face_vertex_indices_attr(), self.time)?;
        let corner_count: u64 = counts.iter().map(|&count| u64::from(count)).sum();
        if corner_count != count(indices.len()) {
            return Err(Failure::invalid(format!(
                "the faces have {corner_count} vertices, but there are {} indices",
                indices.len()
            )));
        }
        let triangle_count = counts
            .iter()
            .map(|&count| u64::from(count.saturating_sub(2)))
            .sum();
        Ok(Topology {
            points,
            counts,
            indices,
            triangle_count,
        })
    }

    fn normals(&self, schema: &geom::Mesh, topology: &Topology) -> Attempt<VertexValues<Vec3>> {
        let primvar = PrimvarsAPI::from_prim_unchecked(schema.prim().clone()).primvar("normals")?;
        if primvar.attribute().has_authored_value()? {
            let interpolation = to_interpolation(primvar.interpolation()?);
            let Some(values) = vec3_array(primvar.attribute(), self.time)? else {
                return Ok(None);
            };
            let indices = self.primvar_indices(&primvar)?;
            let values = topology.flatten("primvars:normals", interpolation, values, indices)?;
            return Ok(Some((interpolation, values)));
        }
        let attribute = schema.normals_attr();
        let Some(values) = vec3_array(&attribute, self.time)? else {
            return Ok(None);
        };
        let interpolation = to_interpolation(schema.normals_interpolation()?);
        let values = topology.flatten("normals", interpolation, values, None)?;
        Ok(Some((interpolation, values)))
    }

    fn uvs(&mut self, prim: &Prim, topology: &Topology) -> Attempt<VertexValues<Vec2>> {
        let primvar = PrimvarsAPI::from_prim_unchecked(prim.clone()).primvar("st")?;
        if !primvar.attribute().has_authored_value()? {
            return Ok(None);
        }
        let Some(authored) = value(primvar.attribute(), self.time)? else {
            return Ok(None);
        };
        let Some(values) = vec2_array(authored) else {
            let message = "primvars:st is ignored, because it does not hold pairs of numbers";
            self.report(prim, DiagnosticKind::Unsupported, message);
            return Ok(None);
        };
        let interpolation = to_interpolation(primvar.interpolation()?);
        let indices = self.primvar_indices(&primvar)?;
        let values = topology.flatten("primvars:st", interpolation, values, indices)?;
        Ok(Some((interpolation, values)))
    }

    fn primvar_indices(&self, primvar: &geom::Primvar) -> Attempt<Option<Vec<i32>>> {
        if primvar.is_indexed()? {
            integers(&primvar.indices_attr(), self.time)
        } else {
            Ok(None)
        }
    }

    fn face_slots(&mut self, prim: &Prim, face_count: usize) -> Attempt<Option<FaceSlots>> {
        let mut faces: Option<FaceSlots> = None;
        for subset in prim.filtered_children(PrimPredicate::DEFAULT_PROXIES)? {
            if !subset.is_a("GeomSubset")? {
                continue;
            }
            let members = self.material_faces(&subset, face_count);
            let Some(Some(members)) = self.settle(&subset, members)? else {
                continue;
            };
            let faces = faces.get_or_insert_with(|| FaceSlots {
                slots: vec![UNASSIGNED; face_count],
                subset_names: Vec::new(),
                has_rest: true,
            });
            let added = faces.add(&subset, &members);
            self.settle(&subset, added)?;
        }
        if let Some(faces) = &mut faces {
            faces.finish()?;
        }
        Ok(faces)
    }

    fn material_faces(&self, subset: &Prim, face_count: usize) -> Attempt<Option<Vec<usize>>> {
        let schema = geom::Subset::from_prim_unchecked(subset.clone());
        let family = value(&schema.family_name_attr(), None)?;
        if family.and_then(vt::Value::try_as_token).as_deref() != Some("materialBind") {
            return Ok(None);
        }
        let element_type = token(&schema.element_type_attr(), None)?;
        if element_type != "face" {
            return Err(Failure::unsupported(format!(
                "the subset is ignored, because it selects elements of the type {element_type:?} and not faces"
            )));
        }
        let indices = integers(&schema.indices_attr(), self.time)?.unwrap_or_default();
        indices
            .into_iter()
            .map(|index| {
                usize::try_from(index)
                    .ok()
                    .filter(|&index| index < face_count)
                    .ok_or_else(|| {
                        Failure::invalid(format!("the subset names face {index} of {face_count}"))
                    })
            })
            .collect::<Attempt<_>>()
            .map(Some)
    }

    fn warn_about_mesh(&mut self, schema: &geom::Mesh, mesh: &Mesh) -> Attempt<()> {
        let prim = schema.prim();
        let subdivision = token(&schema.subdivision_scheme_attr(), None)?;
        if subdivision != "none" {
            let message = format!(
                "the mesh is read as polygons, because the subdivision scheme {subdivision:?} is not supported"
            );
            self.report(prim, DiagnosticKind::Unsupported, message);
        }
        let concave = mesh.concave_face_count();
        if concave > 0 {
            let message = format!("{concave} concave faces can be split into the wrong triangles");
            self.report(prim, DiagnosticKind::Unsupported, message);
        }
        let holes = integers(&schema.hole_indices_attr(), self.time)?;
        if holes.is_some_and(|holes| !holes.is_empty()) {
            let message = "the holes of the mesh are filled, because holeIndices is not supported";
            self.report(prim, DiagnosticKind::Unsupported, message);
        }
        Ok(())
    }
}

impl FaceSlots {
    fn add(&mut self, subset: &Prim, members: &[usize]) -> Attempt<()> {
        let is_taken =
            |&&face: &&usize| self.slots.get(face).is_some_and(|&slot| slot != UNASSIGNED);
        if let Some(face) = members.iter().find(is_taken) {
            return Err(Failure::invalid(format!(
                "the subset names face {face}, which belongs to another subset"
            )));
        }
        let Some(name) = subset.path().name() else {
            return Ok(());
        };
        let slot = u32::try_from(self.subset_names.len())
            .map_err(|_error| Failure::invalid("the mesh has too many face subsets"))?;
        for &face in members {
            if let Some(entry) = self.slots.get_mut(face) {
                *entry = slot;
            }
        }
        self.subset_names.push(name.into());
        Ok(())
    }

    fn finish(&mut self) -> Attempt<()> {
        let rest = u32::try_from(self.subset_names.len())
            .map_err(|_error| Failure::invalid("the mesh has too many face subsets"))?;
        self.has_rest = self.subset_names.is_empty();
        for slot in &mut self.slots {
            if *slot == UNASSIGNED {
                *slot = rest;
                self.has_rest = true;
            }
        }
        Ok(())
    }
}

impl Topology {
    fn flatten<T: Copy>(
        &self,
        name: &str,
        interpolation: Interpolation,
        values: Vec<T>,
        indices: Option<Vec<i32>>,
    ) -> Attempt<Vec<T>> {
        let expected = match interpolation {
            Interpolation::Constant => 1,
            Interpolation::PerFace => self.counts.len(),
            Interpolation::PerPoint => self.points.len(),
            Interpolation::PerCorner => self.indices.len(),
        };
        let found = indices.as_ref().map_or(values.len(), Vec::len);
        if found != expected {
            return Err(Failure::invalid(format!(
                "{name} holds {found} values instead of {expected}"
            )));
        }
        let Some(indices) = indices else {
            return Ok(values);
        };
        indices
            .into_iter()
            .map(|index| {
                usize::try_from(index)
                    .ok()
                    .and_then(|index| values.get(index).copied())
                    .ok_or_else(|| {
                        Failure::invalid(format!(
                            "{name} has the index {index} for {} values",
                            values.len()
                        ))
                    })
            })
            .collect()
    }
}

fn to_interpolation(interpolation: geom::Interpolation) -> Interpolation {
    match interpolation {
        geom::Interpolation::Constant => Interpolation::Constant,
        geom::Interpolation::Uniform => Interpolation::PerFace,
        geom::Interpolation::Varying | geom::Interpolation::Vertex => Interpolation::PerPoint,
        geom::Interpolation::FaceVarying => Interpolation::PerCorner,
    }
}

fn unsigned(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<Vec<u32>> {
    integers(attribute, time)?
        .unwrap_or_default()
        .into_iter()
        .map(|number| {
            u32::try_from(number).map_err(|_error| {
                Failure::invalid(format!(
                    "{} holds the negative number {number}",
                    attribute.name()
                ))
            })
        })
        .collect()
}

fn scene_bytes(
    topology: &Topology,
    normals: Option<&(Interpolation, Vec<Vec3>)>,
    uvs: Option<&(Interpolation, Vec<Vec2>)>,
    slots: Option<&FaceSlots>,
) -> u64 {
    let points = count(topology.points.len());
    let corners = topology.triangle_count.saturating_mul(3);
    let vertices = |interpolation| match interpolation {
        Interpolation::Constant | Interpolation::PerPoint => points,
        Interpolation::PerFace | Interpolation::PerCorner => corners,
    };
    let arrays = [
        (points, count(size_of::<Vec3>())),
        (topology.triangle_count, count(size_of::<[u32; 4]>())),
        (
            normals.map_or(0, |(interpolation, _)| vertices(*interpolation)),
            count(size_of::<Vec3>()),
        ),
        (
            uvs.map_or(0, |(interpolation, _)| vertices(*interpolation)),
            count(size_of::<Vec2>()),
        ),
        (
            slots.map_or(0, |_| topology.triangle_count),
            count(size_of::<u32>()),
        ),
    ];
    arrays.into_iter().fold(0, |total, (length, size)| {
        total.saturating_add(length.saturating_mul(size))
    })
}
