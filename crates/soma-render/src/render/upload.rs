use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::error::Error as StdError;

use slango::{Blas, BlasGeometry, BlasOptions, Buffer, Call, Device, Element, Tlas, TlasOptions};

use super::grid::round;
use super::material::MaterialTable;
use super::target::{FilmSettings, MaterialOverride};
use crate::math::{Affine3, dot};
use crate::scene::check::to_index;
use crate::scene::{
    Instance, InstanceId, MaterialId, MaterialSlots, Mesh, Object, ObjectId, Scene, VertexData,
    Visibility,
};
use crate::{Error, ErrorKind, Result};

const UPLOAD: &str = "upload the scene to the GPU";
const ALLOCATE: &str = "allocate GPU memory";

const INSTANCE_LIMIT: usize = 1 << 24;

const UV_LAYOUT_SHIFT: u32 = 2;

const PLACEHOLDER: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[derive(Clone, Copy, Debug)]
pub(super) struct Memory<'a> {
    pub(super) device: &'a Device,
    pub(super) film: FilmSettings,
    pub(super) demand: Demand,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Demand {
    pub(super) geometry: u64,
    pub(super) domes: u64,
    pub(super) film: u64,
}

impl Memory<'_> {
    pub(super) fn film<T: Element>(&self, count: u32) -> Result<Buffer<T>> {
        self.film_of(count, 1)
    }

    pub(super) fn film_of<T: Element>(&self, count: u32, elements: u32) -> Result<Buffer<T>> {
        let length = to_index(count).saturating_mul(to_index(elements));
        Buffer::zeroed(self.device, length).map_err(|error| {
            let mut detail = self.film.oversized();
            if elements > 1 {
                detail.push_str(" with this number of wavelengths");
            }
            let oversized = (ErrorKind::InvalidRenderTarget, detail);
            self.failure(&error, oversized)
        })
    }

    pub(super) fn geometry<T: Element + Default>(&self, elements: &[T]) -> Result<Buffer<T>> {
        self.geometry_from(elements, |elements| {
            Buffer::from_slice(self.device, elements)
        })
    }

    fn geometry_from<T: Element + Default>(
        &self,
        elements: &[T],
        allocate: impl FnOnce(&[T]) -> slango::Result<Buffer<T>>,
    ) -> Result<Buffer<T>> {
        let placeholder = [T::default()];
        let elements = if elements.is_empty() {
            &placeholder
        } else {
            elements
        };
        allocate(elements).map_err(|error| self.geometry_failure(&error))
    }

    fn geometry_failure(&self, error: &slango::Error) -> Error {
        let detail = "a buffer is larger than the GPU allows".to_owned();
        self.failure(error, (ErrorKind::SceneTooLarge, detail))
    }

    fn failure(&self, error: &slango::Error, oversized: (ErrorKind, String)) -> Error {
        let cause = error
            .source()
            .and_then(|cause| cause.downcast_ref::<slang_rhi::Error>());
        let refusal = cause.map(|cause| (cause.kind(), cause.operation()));
        let (kind, detail) = classify(refusal, error.kind(), oversized, self.demand);
        Error::new(kind, ALLOCATE, detail).caused_by(error)
    }
}

fn classify(
    refusal: Option<(slang_rhi::ErrorKind, slang_rhi::Operation)>,
    kind: slango::ErrorKind,
    oversized: (ErrorKind, String),
    demand: Demand,
) -> (ErrorKind, String) {
    let Demand {
        geometry,
        domes,
        film,
    } = demand;
    if refusal.is_some_and(|(kind, operation)| is_lack_of_memory(kind, operation)) {
        let detail = format!(
            "the geometry needs {geometry} bytes and its acceleration structures, the images of the dome lights need {domes} bytes, and the film needs {film} bytes"
        );
        (ErrorKind::OutOfGpuMemory, detail)
    } else if kind == slango::ErrorKind::InvalidArgument {
        oversized
    } else {
        (ErrorKind::GpuFailure, "the GPU failed".to_owned())
    }
}

fn is_lack_of_memory(kind: slang_rhi::ErrorKind, operation: slang_rhi::Operation) -> bool {
    use slang_rhi::{ErrorKind, Operation};

    match kind {
        ErrorKind::OutOfMemory => true,
        ErrorKind::Failed => matches!(
            operation,
            Operation::CreateBuffer | Operation::CreateAccelerationStructure
        ),
        _ => false,
    }
}

#[derive(Debug, Default)]
pub(super) struct Geometry<'scene> {
    meshes: Vec<&'scene Mesh>,
    points: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    triangles: Vec<[u32; 4]>,
    triangle_slots: Vec<u32>,
    mesh_of_instance: Vec<usize>,
    instances: Vec<[[u32; 4]; 2]>,
    instance_transforms: Vec<[[f32; 4]; 3]>,
    normal_transforms: Vec<[[f32; 4]; 3]>,
    instance_materials: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
enum VertexLayout {
    Absent,
    PerPoint,
    PerCorner,
}

impl VertexLayout {
    fn shader_value(self) -> u32 {
        match self {
            Self::Absent => 0,
            Self::PerPoint => 1,
            Self::PerCorner => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct MeshRecord {
    first_point: u32,
    first_triangle: u32,
    first_normal: u32,
    first_uv: u32,
    normal_layout: VertexLayout,
    uv_layout: VertexLayout,
}

#[derive(Clone, Copy, Debug)]
struct InstanceRecord {
    mesh: MeshRecord,
    first_material: u32,
    object: ObjectId,
    instance: InstanceId,
}

impl InstanceRecord {
    fn to_words(self) -> [[u32; 4]; 2] {
        let Self {
            mesh:
                MeshRecord {
                    first_point,
                    first_triangle,
                    first_normal,
                    first_uv,
                    normal_layout,
                    uv_layout,
                },
            first_material,
            object,
            instance,
        } = self;
        let layouts = normal_layout.shader_value() | (uv_layout.shader_value() << UV_LAYOUT_SHIFT);
        [
            [first_point, first_triangle, first_normal, first_uv],
            [
                first_material,
                object.get().get(),
                instance.get().get(),
                layouts,
            ],
        ]
    }
}

#[derive(Clone, Copy, Debug)]
struct VisibleInstance<'scene> {
    id: InstanceId,
    instance: &'scene Instance,
    object: &'scene Object,
}

impl<'scene> Geometry<'scene> {
    pub(super) fn new(
        scene: &'scene Scene,
        origin: [f64; 3],
        material_override: MaterialOverride,
    ) -> Result<Self> {
        let visible = visible_instances(scene);
        check_instance_count(visible.len())?;
        let (meshes, mesh_of_instance) = distinct_meshes(&visible);
        let objects = distinct_objects(&visible);
        let mut geometry = Self::with_capacity(&meshes, &objects, visible.len())?;

        let records: Vec<MeshRecord> = meshes.iter().map(|mesh| geometry.add_mesh(mesh)).collect();
        let first_materials: HashMap<ObjectId, u32> = objects
            .into_iter()
            .map(|(id, object)| (id, geometry.add_materials(object, material_override)))
            .collect();
        for (visible, &mesh) in visible.iter().zip(&mesh_of_instance) {
            let object = visible.instance.object;
            let record = InstanceRecord {
                mesh: records[mesh],
                first_material: first_materials[&object],
                object,
                instance: visible.id,
            };
            geometry.add_instance(visible.instance, record, origin)?;
        }
        geometry.meshes = meshes;
        geometry.mesh_of_instance = mesh_of_instance;
        Ok(geometry)
    }

    fn with_capacity(
        meshes: &[&Mesh],
        objects: &[(ObjectId, &Object)],
        instance_count: usize,
    ) -> Result<Self> {
        let sum = |count: fn(&Mesh) -> usize| meshes.iter().map(|mesh| count(mesh)).sum();
        let point_count = sum(|mesh| mesh.points().len());
        let normal_count = sum(|mesh| mesh.normals().map_or(0, |data| values_of(data).len()));
        let uv_count = sum(|mesh| mesh.uvs().map_or(0, |data| values_of(data).len()));
        let triangle_count = sum(|mesh| mesh.triangles().len());
        let material_count = objects.iter().map(|(_, it)| it.materials.len()).sum();
        check_size("points", point_count, size_of::<[f32; 3]>())?;
        check_size("normals", normal_count, size_of::<[f32; 3]>())?;
        check_size("UV coordinates", uv_count, size_of::<[f32; 2]>())?;
        check_size("triangles", triangle_count, size_of::<[u32; 4]>())?;
        check_size("materials of objects", material_count, size_of::<u32>())?;
        Ok(Self {
            points: Vec::with_capacity(point_count),
            normals: Vec::with_capacity(normal_count),
            uvs: Vec::with_capacity(uv_count),
            triangles: Vec::with_capacity(triangle_count),
            triangle_slots: Vec::with_capacity(triangle_count),
            instances: Vec::with_capacity(instance_count),
            instance_transforms: Vec::with_capacity(instance_count),
            normal_transforms: Vec::with_capacity(instance_count),
            instance_materials: Vec::with_capacity(material_count),
            ..Self::default()
        })
    }

    fn add_mesh(&mut self, mesh: &Mesh) -> MeshRecord {
        let first_point = checked_u32(self.points.len());
        let first_triangle = checked_u32(self.triangles.len());
        let first_normal = checked_u32(self.normals.len());
        let first_uv = checked_u32(self.uvs.len());

        let points = mesh.points().iter();
        self.points
            .extend(points.map(|point| [point.x, point.y, point.z]));
        let faces = mesh.triangles().iter().zip(mesh.source_faces().iter());
        self.triangles
            .extend(faces.map(|(&[a, b, c], &face)| [a, b, c, face]));
        match mesh.material_slots() {
            MaterialSlots::Single => self.triangle_slots.resize(self.triangles.len(), 0),
            MaterialSlots::PerTriangle { count: _, slots } => {
                self.triangle_slots.extend_from_slice(slots);
            }
        }

        MeshRecord {
            first_point,
            first_triangle,
            first_normal,
            first_uv,
            normal_layout: append(&mut self.normals, mesh.normals(), |it| [it.x, it.y, it.z]),
            uv_layout: append(&mut self.uvs, mesh.uvs(), |it| [it.x, it.y]),
        }
    }

    fn add_materials(&mut self, object: &Object, material_override: MaterialOverride) -> u32 {
        let first = checked_u32(self.instance_materials.len());
        self.instance_materials
            .extend(object.materials.iter().map(|id| match material_override {
                MaterialOverride::None => identifier(*id),
                MaterialOverride::Default => 0,
            }));
        first
    }

    fn add_instance(
        &mut self,
        instance: &Instance,
        record: InstanceRecord,
        origin: [f64; 3],
    ) -> Result<()> {
        let matrix = relative_transform(instance, origin)?;
        self.instance_transforms.push(rows(&matrix));
        self.normal_transforms.push(normal_transform(&matrix));
        self.instances.push(record.to_words());
        Ok(())
    }

    pub(super) fn instance_materials(&self) -> &[u32] {
        &self.instance_materials
    }

    pub(super) fn diagonal(&self) -> f64 {
        let boxes: Vec<[[f64; 3]; 2]> = self.meshes.iter().map(|mesh| bounds(mesh)).collect();
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for (&mesh, rows) in self.mesh_of_instance.iter().zip(&self.instance_transforms) {
            for (axis, row) in rows.iter().enumerate() {
                let [x, y, z, offset] = row.map(f64::from);
                let ends = |pick: fn(f64, f64) -> f64| {
                    let [first, last] = boxes[mesh];
                    let factors = [x, y, z].into_iter().zip(first.into_iter().zip(last));
                    let terms = factors.map(|(factor, (a, b))| pick(factor * a, factor * b));
                    offset + terms.sum::<f64>()
                };
                low[axis] = low[axis].min(ends(f64::min));
                high[axis] = high[axis].max(ends(f64::max));
            }
        }
        if self.mesh_of_instance.is_empty() {
            return 0.0;
        }
        let size = [0, 1, 2].map(|axis| high[axis] - low[axis]);
        dot(size, size).sqrt()
    }

    pub(super) fn byte_count(&self, materials: &MaterialTable) -> u64 {
        [
            size_of_val(self.points.as_slice()),
            size_of_val(self.normals.as_slice()),
            size_of_val(self.uvs.as_slice()),
            size_of_val(self.triangles.as_slice()),
            size_of_val(self.triangle_slots.as_slice()),
            size_of_val(self.instances.as_slice()),
            size_of_val(self.instance_transforms.as_slice()),
            size_of_val(self.normal_transforms.as_slice()),
            size_of_val(self.instance_materials.as_slice()),
            size_of_val(materials.indices.as_slice()),
            size_of_val(materials.records.as_slice()),
        ]
        .into_iter()
        .map(|bytes| u64::from(checked_u32(bytes)))
        .sum()
    }

    pub(super) fn upload(
        &self,
        materials: &MaterialTable,
        memory: &Memory<'_>,
    ) -> Result<SceneBuffers> {
        Ok(SceneBuffers {
            points: memory.geometry(self.points.as_flattened())?,
            normals: memory.geometry(self.normals.as_flattened())?,
            uvs: memory.geometry(self.uvs.as_flattened())?,
            triangles: memory.geometry(&self.triangles)?,
            triangle_slots: memory.geometry(&self.triangle_slots)?,
            instances: memory.geometry(self.instances.as_flattened())?,
            instance_transforms: memory.geometry(self.instance_transforms.as_flattened())?,
            normal_transforms: memory.geometry(self.normal_transforms.as_flattened())?,
            instance_materials: memory.geometry(&self.instance_materials)?,
            material_indices: memory.geometry(&materials.indices)?,
            materials: memory.geometry(materials.records.as_flattened())?,
            surfaces: self.build_surfaces(memory)?,
        })
    }

    fn build_surfaces(&self, memory: &Memory<'_>) -> Result<Tlas> {
        let build = |points: &[[f32; 3]], indices: &[u32]| {
            let geometry = BlasGeometry::triangles(points).with_indices(indices);
            Blas::new(memory.device, &[geometry], &BlasOptions::default())
                .map_err(|error| memory.geometry_failure(&error))
        };
        let mut meshes = Vec::with_capacity(self.meshes.len());
        let mut points = self.points.as_slice();
        for mesh in &self.meshes {
            let (own, rest) = points.split_at(mesh.points().len());
            meshes.push(build(own, mesh.triangles().as_flattened())?);
            points = rest;
        }

        let placeholder;
        let instances: Vec<slango::Instance<'_>> = if self.mesh_of_instance.is_empty() {
            placeholder = build(&PLACEHOLDER, &[0, 1, 2])?;
            vec![slango::Instance::new(&placeholder).with_mask(0)]
        } else {
            let placed = |(&mesh, &transform): (&usize, &[[f32; 4]; 3])| {
                slango::Instance::new(&meshes[mesh]).with_transform(transform)
            };
            let transforms = self.instance_transforms.iter();
            let placements = self.mesh_of_instance.iter().zip(transforms);
            placements.map(placed).collect()
        };
        Tlas::new(memory.device, &instances, &TlasOptions::default())
            .map_err(|error| memory.geometry_failure(&error))
    }
}

pub(super) struct SceneBuffers {
    surfaces: Tlas,
    points: Buffer<f32>,
    normals: Buffer<f32>,
    uvs: Buffer<f32>,
    triangles: Buffer<[u32; 4]>,
    triangle_slots: Buffer<u32>,
    instances: Buffer<[u32; 4]>,
    instance_transforms: Buffer<[f32; 4]>,
    normal_transforms: Buffer<[f32; 4]>,
    instance_materials: Buffer<u32>,
    material_indices: Buffer<u32>,
    materials: Buffer<[f32; 4]>,
}

impl SceneBuffers {
    pub(super) fn bind<'a>(&'a self, call: &mut Call<'a>) {
        call.tlas("inputs.scene.surfaces", &self.surfaces)
            .bind("inputs.scene.points", &self.points)
            .bind("inputs.scene.normals", &self.normals)
            .bind("inputs.scene.uvs", &self.uvs)
            .bind("inputs.scene.triangles", &self.triangles)
            .bind("inputs.scene.triangleSlots", &self.triangle_slots)
            .bind("inputs.scene.instances", &self.instances)
            .bind("inputs.scene.instanceTransforms", &self.instance_transforms)
            .bind("inputs.scene.normalTransforms", &self.normal_transforms)
            .bind("inputs.scene.instanceMaterials", &self.instance_materials)
            .bind("inputs.scene.materialIndices", &self.material_indices)
            .bind("inputs.scene.materials", &self.materials);
    }
}

fn append<T, const N: usize>(
    target: &mut Vec<[f32; N]>,
    data: Option<&VertexData<T>>,
    components: impl Fn(&T) -> [f32; N],
) -> VertexLayout {
    let Some(data) = data else {
        return VertexLayout::Absent;
    };
    target.extend(values_of(data).iter().map(components));
    match data {
        VertexData::PerPoint(_) => VertexLayout::PerPoint,
        VertexData::PerCorner(_) => VertexLayout::PerCorner,
    }
}

fn values_of<T>(data: &VertexData<T>) -> &[T] {
    match data {
        VertexData::PerPoint(values) | VertexData::PerCorner(values) => values,
    }
}

pub(super) fn visible_materials(scene: &Scene) -> Vec<u32> {
    let visible = visible_instances(scene);
    let materials = visible.iter().flat_map(|it| &it.object.materials);
    materials.map(|&id| identifier(id)).collect()
}

fn identifier(id: Option<MaterialId>) -> u32 {
    id.map_or(0, |id| id.get().get())
}

fn visible_instances(scene: &Scene) -> Vec<VisibleInstance<'_>> {
    scene
        .instances()
        .filter(|(_, instance)| instance.visibility == Visibility::Visible)
        .map(|(id, instance)| VisibleInstance {
            id,
            instance,
            object: object_of(scene, instance),
        })
        .filter(|visible| !visible.object.mesh.triangles().is_empty())
        .collect()
}

#[expect(
    clippy::expect_used,
    reason = "a scene never holds an instance whose object it does not hold"
)]
fn object_of<'scene>(scene: &'scene Scene, instance: &Instance) -> &'scene Object {
    scene
        .object(instance.object)
        .expect("internal error: every instance names an object of its scene")
}

fn distinct_meshes<'scene>(visible: &[VisibleInstance<'scene>]) -> (Vec<&'scene Mesh>, Vec<usize>) {
    let mut meshes = Vec::new();
    let mut known = HashMap::new();
    let indices = visible
        .iter()
        .map(|visible| {
            let mesh = &visible.object.mesh;
            let arrays = (mesh.points().as_ptr(), mesh.triangles().as_ptr());
            match known.entry(arrays) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    meshes.push(mesh);
                    *entry.insert(meshes.len() - 1)
                }
            }
        })
        .collect();
    (meshes, indices)
}

fn distinct_objects<'scene>(
    visible: &[VisibleInstance<'scene>],
) -> Vec<(ObjectId, &'scene Object)> {
    let mut known = HashSet::new();
    let objects = visible.iter().map(|it| (it.instance.object, it.object));
    objects.filter(|&(id, _)| known.insert(id)).collect()
}

fn bounds(mesh: &Mesh) -> [[f64; 3]; 2] {
    let points = mesh.points().iter().map(|point| point.to_f64());
    let nothing = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    points.fold(nothing, |[low, high], point| {
        [
            [0, 1, 2].map(|axis| low[axis].min(point[axis])),
            [0, 1, 2].map(|axis| high[axis].max(point[axis])),
        ]
    })
}

fn relative_transform(instance: &Instance, origin: [f64; 3]) -> Result<Affine3> {
    let mut relative = *instance.transform.matrix();
    for (component, origin) in relative.translation.iter_mut().zip(origin) {
        *component -= origin;
    }
    let rounded = {
        let column = |column: [f64; 3]| column.map(|component| f64::from(round(component)));
        Affine3 {
            x_axis: column(relative.x_axis),
            y_axis: column(relative.y_axis),
            z_axis: column(relative.z_axis),
            translation: column(relative.translation),
        }
    };
    if !(rounded.fits_f32() && rounded.has_inverse()) {
        return Err(Error::new(
            ErrorKind::InvalidValue,
            UPLOAD,
            format!(
                "the transform of the instance {:?} is flat or too far from the camera in single precision",
                instance.name
            ),
        ));
    }
    Ok(relative)
}

fn rows(matrix: &Affine3) -> [[f32; 4]; 3] {
    [0, 1, 2].map(|row| {
        [
            matrix.x_axis[row],
            matrix.y_axis[row],
            matrix.z_axis[row],
            matrix.translation[row],
        ]
        .map(round)
    })
}

fn normal_transform(matrix: &Affine3) -> [[f32; 4]; 3] {
    let inverse = matrix.inverse();
    let rows = [inverse.x_axis, inverse.y_axis, inverse.z_axis];
    let largest = rows
        .as_flattened()
        .iter()
        .fold(0.0_f64, |largest, component| largest.max(component.abs()));
    rows.map(|[x, y, z]| [x / largest, y / largest, z / largest, 0.0].map(round))
}

fn check_instance_count(count: usize) -> Result<()> {
    if count < INSTANCE_LIMIT {
        return Ok(());
    }
    Err(too_large(format!(
        "it has {count} visible instances, and a GPU takes fewer than {INSTANCE_LIMIT}"
    )))
}

pub(super) fn check_size(name: &str, count: usize, stride: usize) -> Result<()> {
    let is_bindable = count
        .checked_mul(stride)
        .is_some_and(|bytes| u32::try_from(bytes).is_ok());
    if is_bindable {
        return Ok(());
    }
    Err(too_large(format!(
        "a GPU buffer cannot hold its {count} {name}"
    )))
}

#[expect(
    clippy::expect_used,
    reason = "the scene is rejected before this when an array has more bytes than a u32 can count"
)]
pub(super) fn checked_u32(count: usize) -> u32 {
    u32::try_from(count).expect("internal error: no array has more than u32::MAX bytes")
}

fn too_large(problem: String) -> Error {
    Error::new(ErrorKind::SceneTooLarge, UPLOAD, problem)
}

#[cfg(test)]
mod tests {
    use slang_rhi::{ErrorKind as Rhi, Operation};

    use super::{
        Demand, Geometry, INSTANCE_LIMIT, check_instance_count, check_size, classify,
        is_lack_of_memory,
    };
    use crate::math::{Affine3, Vec2, Vec3};
    use crate::render::MaterialOverride;
    use crate::render::material::MaterialTable;
    use crate::render::testing::{at, camera, material, mesh, node, scene, triangle};
    use crate::scene::{Instance, Interpolation, Mesh, Object, Scene, Transform, Visibility};
    use crate::{ErrorKind, Result};

    const ORIGIN: [f64; 3] = [0.0; 3];

    fn geometry(scene: &Scene, origin: [f64; 3]) -> Result<Geometry<'_>> {
        Geometry::new(scene, origin, MaterialOverride::None)
    }

    #[test]
    fn new_uploads_shared_arrays_once_and_leaves_out_what_is_not_seen() {
        let shared = triangle();
        let other = mesh(
            &[[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]],
            &[[0, 1, 2], [0, 2, 3]],
        );
        let empty = Mesh::builder(Vec::new(), Vec::new(), Vec::new())
            .build()
            .unwrap();
        let (mut scene, _) = scene(
            &[
                (shared.clone(), at(ORIGIN)),
                (empty, at(ORIGIN)),
                (other, at([1.0, 0.0, 0.0])),
                (triangle(), at(ORIGIN)),
                (shared, at([2.0, 0.0, 0.0])),
            ],
            camera(),
        );
        let hidden = scene.instances().nth(3).unwrap().0;
        let mut edit = scene.edit();
        edit.set_instance_visibility(hidden, Visibility::Hidden)
            .unwrap();
        edit.commit().unwrap();

        let geometry = geometry(&scene, ORIGIN).unwrap();

        assert_eq!(geometry.points.len(), 3 + 4);
        assert_eq!(
            geometry.triangles,
            [[0, 1, 2, 0], [0, 1, 2, 0], [0, 2, 3, 1]]
        );
        assert_eq!(
            geometry.instances,
            [
                [[0, 0, 0, 0], [0, 1, 1, 0]],
                [[3, 1, 0, 0], [1, 3, 3, 0]],
                [[0, 0, 0, 0], [2, 5, 5, 0]]
            ]
        );
        let transforms = geometry.instance_transforms.iter();
        let offsets: Vec<f32> = transforms.map(|rows| rows[0][3]).collect();
        assert_eq!(offsets, [0.0, 1.0, 2.0]);
        assert_eq!(
            geometry.byte_count(&MaterialTable::default()),
            7 * 12 + 3 * (16 + 4) + 3 * (32 + 48 + 48 + 4)
        );
    }

    #[test]
    fn new_records_where_the_vertex_data_and_the_materials_of_each_mesh_start() {
        let points = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]
            .map(|[x, y, z]| Vec3 { x, y, z });
        let square = || Mesh::builder(points.to_vec(), vec![3, 3], vec![0, 1, 2, 0, 2, 3]);
        let normals = |values: &[f32]| values.iter().map(|&x| Vec3 { x, y: 0.0, z: 1.0 }).collect();
        let uvs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(|x| Vec2 { x, y: -x });
        let smooth = square()
            .normals(Interpolation::PerPoint, normals(&[1.0, 2.0, 3.0, 4.0]))
            .uvs(Interpolation::PerCorner, uvs.to_vec())
            .build()
            .unwrap();
        let creased = square()
            .normals(Interpolation::PerFace, normals(&[5.0, 6.0]))
            .uvs(Interpolation::PerPoint, uvs[..4].to_vec())
            .face_materials(2, vec![1, 0])
            .build()
            .unwrap();
        let (mut scene, _) = scene(&[(smooth, at(ORIGIN))], camera());
        let mut edit = scene.edit();
        let object = edit
            .add_object(Object {
                name: "creased".into(),
                mesh: creased,
                materials: vec![None, None],
            })
            .unwrap();
        for _ in 0..2 {
            edit.add_instance(Instance {
                name: "creased".into(),
                element: None,
                object,
                transform: Transform::new(Affine3::IDENTITY).unwrap(),
                visibility: Visibility::Visible,
            })
            .unwrap();
        }
        edit.commit().unwrap();

        let geometry = geometry(&scene, ORIGIN).unwrap();

        let first = geometry.normals.iter().map(|normal| normal[0]);
        assert_eq!(
            first.collect::<Vec<_>>(),
            [1.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0, 6.0, 6.0, 6.0]
        );
        let expected = uvs.iter().chain(&uvs[..4]).map(|uv| [uv.x, uv.y]);
        assert_eq!(geometry.uvs, expected.collect::<Vec<_>>());
        assert_eq!(geometry.triangle_slots, [0, 0, 1, 0]);
        assert_eq!(geometry.instance_materials, [0; 3]);
        assert_eq!(
            geometry.instances,
            [
                [[0, 0, 0, 0], [0, 1, 1, 0b10_01]],
                [[4, 2, 4, 6], [1, 2, 2, 0b01_10]],
                [[4, 2, 4, 6], [1, 2, 3, 0b01_10]]
            ]
        );
        let meshes = 8 * 12 + 10 * 12 + 10 * 8 + 4 * (16 + 4);
        let instances = 3 * (32 + 48 + 48) + 3 * 4;
        assert_eq!(
            geometry.byte_count(&MaterialTable::default()),
            meshes + instances
        );
    }

    #[test]
    fn new_keeps_the_identifiers_of_materials_unless_they_are_overridden() {
        let (mut scene, _) = scene(&[(triangle(), at(ORIGIN))], camera());
        let object = scene.objects().next().unwrap().0;
        let mut edit = scene.edit();
        let nodes = || vec![node("surface", "ND_unknown", &[])];
        let _unused = edit.add_material(material("one", nodes(), "out")).unwrap();
        let used = edit.add_material(material("two", nodes(), "out")).unwrap();
        edit.set_object_materials(object, vec![Some(used)]).unwrap();
        edit.commit().unwrap();

        for (material_override, expected) in
            [(MaterialOverride::None, 2), (MaterialOverride::Default, 0)]
        {
            let geometry = Geometry::new(&scene, ORIGIN, material_override).unwrap();
            assert_eq!(geometry.instance_materials(), [expected]);
        }
    }

    #[test]
    fn diagonal_measures_a_box_around_the_boxes_of_the_visible_instances() {
        let shape = mesh(
            &[[1.0, 0.0, 0.0], [3.0, 0.0, 0.0], [1.0, 2.0, 1.0]],
            &[[0, 1, 2]],
        );
        let quarter_turn = Affine3 {
            x_axis: [0.0, 1.0, 0.0],
            y_axis: [-1.0, 0.0, 0.0],
            translation: [10.0, 0.0, 0.0],
            ..Affine3::IDENTITY
        };
        let diagonal = |placed: &[(Mesh, Affine3)]| {
            let (scene, _) = scene(placed, camera());
            geometry(&scene, [5.0, 6.0, 7.0]).unwrap().diagonal()
        };
        assert!((diagonal(&[(shape.clone(), at([4.0; 3]))]) - 3.0).abs() < 1.0e-6);
        let both = diagonal(&[(shape.clone(), at(ORIGIN)), (shape, quarter_turn)]);
        let expected = (9.0_f64 * 9.0 + 3.0 * 3.0 + 1.0).sqrt();
        assert!((both - expected).abs() < 1.0e-6, "{both}");
        assert_eq!(diagonal(&[]).to_bits(), 0.0_f64.to_bits());
    }

    #[test]
    fn new_subtracts_the_origin_before_it_rounds() {
        let far = 1.0e9;
        let (scene, _) = scene(&[(triangle(), at([far + 0.25, -far, 0.0]))], camera());
        let geometry = geometry(&scene, [far, -far - 0.5, 1.0]).unwrap();
        let translation = geometry.instance_transforms[0].map(|row| row[3]);
        assert_eq!(translation, [0.25, 0.5, -1.0]);
    }

    #[test]
    fn new_keeps_the_normal_on_the_front_of_a_mirrored_instance() {
        let mirror = Affine3 {
            x_axis: [-2.0, 0.0, 0.0],
            y_axis: [0.0, 4.0, 0.0],
            ..Affine3::IDENTITY
        };
        let (scene, _) = scene(&[(triangle(), mirror)], camera());
        let geometry = geometry(&scene, ORIGIN).unwrap();
        assert_eq!(
            geometry.normal_transforms[0],
            [
                [-0.5, 0.0, 0.0, 0.0],
                [0.0, 0.25, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0]
            ]
        );
    }

    #[test]
    fn new_rejects_a_transform_that_single_precision_cannot_hold() {
        let flat = Affine3 {
            x_axis: [1.0, 1.0, 0.0],
            y_axis: [1.0, 1.0 + 1.0e-12, 0.0],
            ..Affine3::IDENTITY
        };
        let far = f64::from(f32::MAX);
        for (matrix, origin) in [(flat, ORIGIN), (at([far, 0.0, 0.0]), [-far, 0.0, 0.0])] {
            let (scene, _) = scene(&[(triangle(), matrix)], camera());
            let error = geometry(&scene, origin).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue, "{matrix:?}");
        }
    }

    #[test]
    fn limits_reject_the_first_scene_that_a_gpu_cannot_hold() {
        check_instance_count(INSTANCE_LIMIT - 1).unwrap();
        let error = check_instance_count(INSTANCE_LIMIT).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::SceneTooLarge);

        check_size("points", 357_913_941, 12).unwrap();
        for count in [357_913_942, usize::MAX] {
            let error = check_size("points", count, 12).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::SceneTooLarge);
        }
    }

    #[test]
    fn is_lack_of_memory_accepts_a_refused_allocation_only() {
        for (kind, operation, expected) in [
            (Rhi::OutOfMemory, Operation::Submit, true),
            (Rhi::Failed, Operation::CreateBuffer, true),
            (Rhi::Failed, Operation::CreateAccelerationStructure, true),
            (Rhi::Failed, Operation::Submit, false),
            (Rhi::InvalidArgument, Operation::CreateBuffer, false),
        ] {
            assert_eq!(
                is_lack_of_memory(kind, operation),
                expected,
                "{kind:?} {operation:?}"
            );
        }
    }
    #[test]
    fn classify_names_what_the_scene_needs_only_when_memory_is_lacking() {
        const DEMAND: Demand = Demand {
            geometry: 12,
            domes: 56,
            film: 34,
        };
        const LACKING: &str = "the geometry needs 12 bytes and its acceleration structures, the images of the dome lights need 56 bytes, and the film needs 34 bytes";
        const OVERSIZED: &str = "the image is too large";

        let refused = Some((Rhi::Failed, Operation::CreateBuffer));
        let submitted = Some((Rhi::Failed, Operation::Submit));
        let [backend, invalid] = [
            slango::ErrorKind::Backend,
            slango::ErrorKind::InvalidArgument,
        ];
        for (refusal, kind, expected, detail) in [
            (refused, backend, ErrorKind::OutOfGpuMemory, LACKING),
            (None, invalid, ErrorKind::InvalidRenderTarget, OVERSIZED),
            (submitted, backend, ErrorKind::GpuFailure, "the GPU failed"),
            (None, backend, ErrorKind::GpuFailure, "the GPU failed"),
        ] {
            let oversized = (ErrorKind::InvalidRenderTarget, OVERSIZED.to_owned());
            assert_eq!(
                classify(refusal, kind, oversized, DEMAND),
                (expected, detail.to_owned()),
                "{refusal:?} {kind:?}"
            );
        }
    }

    mod gpu {
        use slango::Buffer;

        use crate::ErrorKind;
        use crate::render::testing::{context, memory};

        #[test]
        fn gpu_memory_tells_an_oversized_film_from_an_oversized_scene() {
            let context = context();
            let memory = memory(&context);
            let film = memory.film::<[u32; 4]>(u32::MAX).unwrap_err();
            assert_eq!(film.kind(), ErrorKind::InvalidRenderTarget);
            assert_eq!(
                film.to_string(),
                "cannot allocate GPU memory: the GPU cannot hold an image of 1280 by 720 pixels"
            );
            let colors = memory.film_of::<[f32; 4]>(u32::MAX, 2).unwrap_err();
            assert_eq!(colors.kind(), ErrorKind::InvalidRenderTarget);
            assert!(
                colors
                    .to_string()
                    .ends_with("1280 by 720 pixels with this number of wavelengths")
            );

            let oversized = |_: &[u32]| Buffer::zeroed(context.device(), usize::MAX);
            let geometry = memory.geometry_from(&[0], oversized).unwrap_err();
            assert_eq!(geometry.kind(), ErrorKind::SceneTooLarge);
        }
    }
}
