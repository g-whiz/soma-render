use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::rc::Rc;

use openusd::sdf::{Path, Specifier};
use openusd::tf::Token;
use openusd::usd::{Attribute, Prim, SchemaBase as _};
use openusd::vt;
use openusd_schemas::geom::{
    self, GprimSchema as _, MeshSchema as _, PointBasedExt as _, PointBasedSchema as _,
    PrimvarsAPI, SubsetSchema as _,
};
use soma_render::math::{Affine3, Vec2, Vec3};
use soma_render::scene::{
    Interpolation, MaterialId, Mesh, Object, ObjectId, SceneEdit, Sidedness, Winding,
};

use crate::convert::{flag, integers, optional, present, token, value, vec2_array, vec3_array};
use crate::diagnostic::DiagnosticKind;
use crate::limits::{LimitExceeded, count};
use crate::problem::{Attempt, Failure};
use crate::text::Short;
use crate::time::ReadTime;
use crate::walk::{Placement, Reader, Target, path_in_prototype, prototype_predicate};

#[derive(Default)]
pub(crate) struct Meshes {
    controls: HashMap<Path, Option<Rc<ControlMesh>>>,
    drawables: Vec<Drawable>,
    indices: HashMap<(Path, Vec<Option<MaterialId>>), usize>,
}

struct Drawable {
    object: Object,
    id: Option<ObjectId>,
}

struct ControlMesh {
    mesh: Mesh,
    subset_names: Vec<Token>,
    has_rest: bool,
}

struct Topology {
    points: Vec<Vec3>,
    counts: Vec<u32>,
    indices: Vec<u32>,
}

struct FaceSlots {
    slots: Vec<u32>,
    subset_names: Vec<Token>,
    has_rest: bool,
}

type VertexValues<T> = Option<(Interpolation, Vec<T>)>;

const UNASSIGNED: u32 = u32::MAX;

impl Meshes {
    pub(crate) fn is_left_out(&self, key: &Path) -> bool {
        matches!(self.controls.get(key), Some(None))
    }

    pub(crate) fn object(
        &mut self,
        drawable: usize,
        edit: &mut SceneEdit<'_>,
    ) -> Attempt<ObjectId> {
        let drawable = &mut self.drawables[drawable];
        Ok(match drawable.id {
            Some(id) => id,
            None => *drawable
                .id
                .insert(edit.add_object(drawable.object.clone())?),
        })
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
        let control = if let Some(control) = self.meshes.controls.get(&key) {
            control.clone()
        } else {
            let control = self.control_mesh(prim);
            let control = self.settle(prim, control)?.map(Rc::new);
            self.meshes.controls.insert(key.clone(), control.clone());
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
        let index = match self.meshes.indices.entry((key, materials)) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let index = self.meshes.drawables.len();
                self.meshes.drawables.push(Drawable {
                    object: Object {
                        name: prim.path().as_str().into(),
                        mesh: control.mesh.clone(),
                        materials: entry.key().1.clone(),
                    },
                    id: None,
                });
                *entry.insert(index)
            }
        };
        Ok(Some(index))
    }

    fn control_mesh(&mut self, prim: &Prim) -> Attempt<ControlMesh> {
        let schema = geom::Mesh::from_prim_unchecked(prim.clone());
        let topology = self.topology(&schema)?;
        let winding = match token(&schema.orientation_attr(), &self.time)?.as_str() {
            "rightHanded" => Winding::CounterClockwise,
            "leftHanded" => Winding::Clockwise,
            other => {
                return Err(Failure::invalid(format!(
                    "{:?} is not a valid orientation",
                    Short(other)
                )));
            }
        };
        let sidedness = if flag(&schema.double_sided_attr(), &self.time)? {
            Sidedness::Double
        } else {
            Sidedness::Single
        };
        let normals = self.normals(&schema)?;
        let uvs = self.uvs(prim)?;
        let slots = self.face_slots(prim, topology.counts.len())?;

        let mut builder = Mesh::builder(topology.points, topology.counts, topology.indices)
            .winding(winding)
            .sidedness(sidedness);
        if let Some((interpolation, values)) = normals {
            builder = builder.normals(interpolation, values);
        }
        if let Some((interpolation, values)) = uvs {
            builder = builder.uvs(interpolation, values);
        }
        let mut subset_names = Vec::new();
        let mut has_rest = true;
        if let Some(faces) = slots {
            builder = builder.face_materials(faces.slot_count()?, faces.slots);
            subset_names = faces.subset_names;
            has_rest = faces.has_rest;
        }
        let bytes = builder.mesh_bytes();
        self.scene_bytes.check(bytes)?;
        let mesh = builder.build()?;
        self.scene_bytes.add(bytes)?;
        self.warn_about_mesh(&schema, &mesh)?;
        Ok(ControlMesh {
            mesh,
            subset_names,
            has_rest,
        })
    }

    fn topology(&self, schema: &geom::Mesh) -> Attempt<Topology> {
        let points = schema.points_attr();
        let points = present(&points, vec3_array(&points, &self.time)?)?;
        let counts = unsigned(&schema.face_vertex_counts_attr(), &self.time)?;
        let indices = unsigned(&schema.face_vertex_indices_attr(), &self.time)?;
        let corner_count: u64 = counts.iter().map(|&count| u64::from(count)).sum();
        if corner_count != count(indices.len()) {
            return Err(Failure::invalid(format!(
                "the faces have {corner_count} vertices, but there are {} indices",
                indices.len()
            )));
        }
        Ok(Topology {
            points,
            counts,
            indices,
        })
    }

    fn normals(&self, schema: &geom::Mesh) -> Attempt<VertexValues<Vec3>> {
        let primvar = PrimvarsAPI::from_prim_unchecked(schema.prim().clone()).primvar("normals")?;
        if primvar.attribute().has_authored_value()? {
            let interpolation = to_interpolation(primvar.interpolation()?);
            let Some(values) = vec3_array(primvar.attribute(), &self.time)? else {
                return Ok(None);
            };
            let indices = self.primvar_indices(&primvar)?;
            let values = flatten("primvars:normals", values, indices)?;
            return Ok(Some((interpolation, values)));
        }
        let attribute = schema.normals_attr();
        let Some(values) = vec3_array(&attribute, &self.time)? else {
            return Ok(None);
        };
        let interpolation = to_interpolation(schema.normals_interpolation()?);
        Ok(Some((interpolation, values)))
    }

    fn uvs(&mut self, prim: &Prim) -> Attempt<VertexValues<Vec2>> {
        let primvar = PrimvarsAPI::from_prim_unchecked(prim.clone()).primvar("st")?;
        if !primvar.attribute().has_authored_value()? {
            return Ok(None);
        }
        let Some(authored) = value(primvar.attribute(), &self.time)? else {
            return Ok(None);
        };
        let Some(values) = vec2_array(authored) else {
            let message = "primvars:st is ignored, because it does not hold pairs of numbers";
            self.report(prim.path(), DiagnosticKind::Unsupported, message);
            return Ok(None);
        };
        let interpolation = to_interpolation(primvar.interpolation()?);
        let indices = self.primvar_indices(&primvar)?;
        let values = flatten("primvars:st", values, indices)?;
        Ok(Some((interpolation, values)))
    }

    fn primvar_indices(&self, primvar: &geom::Primvar) -> Attempt<Option<Vec<i32>>> {
        if primvar.is_indexed()? {
            integers(&primvar.indices_attr(), &self.time)
        } else {
            Ok(None)
        }
    }

    fn face_slots(&mut self, prim: &Prim, face_count: usize) -> Attempt<Option<FaceSlots>> {
        let mut faces: Option<FaceSlots> = None;
        for subset in prim.filtered_children(prototype_predicate())? {
            if subset.specifier()? != Some(Specifier::Def) || !subset.is_a("GeomSubset")? {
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
            let added = faces.add(subset.path(), &members);
            self.settle(&subset, added)?;
        }
        if let Some(faces) = &mut faces {
            faces.finish()?;
        }
        Ok(faces)
    }

    fn material_faces(&self, subset: &Prim, face_count: usize) -> Attempt<Option<Vec<usize>>> {
        let schema = geom::Subset::from_prim_unchecked(subset.clone());
        let family = optional(
            &schema.family_name_attr(),
            &self.time,
            vt::Value::try_as_token,
        )?;
        if family.as_deref() != Some("materialBind") {
            return Ok(None);
        }
        let element_type = token(&schema.element_type_attr(), &self.time)?;
        if element_type != "face" {
            return Err(Failure::unsupported(format!(
                "the subset is ignored, because it selects elements of the type {:?} and not faces",
                Short(&element_type)
            )));
        }
        let indices = schema.indices_attr();
        let indices = present(&indices, integers(&indices, &self.time)?)?;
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

    fn warn_about_mesh(&mut self, schema: &geom::Mesh, mesh: &Mesh) -> Result<(), LimitExceeded> {
        let prim = schema.prim();
        let subdivision = token(&schema.subdivision_scheme_attr(), &self.time);
        if let Some(subdivision) = self.settle(prim, subdivision)?
            && subdivision != "none"
        {
            let message = format!(
                "the mesh is read as polygons, because the subdivision scheme {:?} is not supported",
                Short(&subdivision)
            );
            self.report(prim.path(), DiagnosticKind::Unsupported, message);
        }
        let concave = mesh.concave_face_count();
        if concave > 0 {
            let message = format!("{concave} concave faces can be split into the wrong triangles");
            self.report(prim.path(), DiagnosticKind::Unsupported, message);
        }
        let holes = integers(&schema.hole_indices_attr(), &self.time);
        if let Some(Some(holes)) = self.settle(prim, holes)?
            && !holes.is_empty()
        {
            let message = "the holes of the mesh are filled, because holeIndices is not supported";
            self.report(prim.path(), DiagnosticKind::Unsupported, message);
        }
        Ok(())
    }
}

impl FaceSlots {
    fn next_slot(&self) -> Attempt<u32> {
        u32::try_from(self.subset_names.len())
            .map_err(|_error| Failure::invalid("the mesh has too many face subsets"))
    }

    fn slot_count(&self) -> Attempt<u32> {
        Ok(self.next_slot()?.saturating_add(u32::from(self.has_rest)))
    }

    #[expect(
        clippy::expect_used,
        reason = "the path of a child always ends in the name of the child"
    )]
    fn add(&mut self, subset: &Path, members: &[usize]) -> Attempt<()> {
        if let Some(face) = members.iter().find(|&&face| self.slots[face] != UNASSIGNED) {
            return Err(Failure::invalid(format!(
                "the subset names face {face}, which belongs to another subset"
            )));
        }
        let slot = self.next_slot()?;
        for &face in members {
            self.slots[face] = slot;
        }
        let name = subset.name().expect("internal error: a subset has a name");
        self.subset_names.push(name.into());
        Ok(())
    }

    fn finish(&mut self) -> Attempt<()> {
        let rest = self.next_slot()?;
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

fn flatten<T: Copy>(name: &str, values: Vec<T>, indices: Option<Vec<i32>>) -> Attempt<Vec<T>> {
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

fn to_interpolation(interpolation: geom::Interpolation) -> Interpolation {
    match interpolation {
        geom::Interpolation::Constant => Interpolation::Constant,
        geom::Interpolation::Uniform => Interpolation::PerFace,
        geom::Interpolation::Varying | geom::Interpolation::Vertex => Interpolation::PerPoint,
        geom::Interpolation::FaceVarying => Interpolation::PerCorner,
    }
}

fn unsigned(attribute: &Attribute, time: &ReadTime) -> Attempt<Vec<u32>> {
    present(attribute, integers(attribute, time)?)?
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
