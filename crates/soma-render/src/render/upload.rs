use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::error::Error as StdError;

use slango::{Blas, BlasGeometry, BlasOptions, Buffer, Call, Device, Element, Tlas, TlasOptions};

use super::grid::round;
use super::target::FilmSettings;
use crate::math::Affine3;
use crate::scene::check::to_index;
use crate::scene::{Instance, Mesh, Scene, Visibility};
use crate::{Error, ErrorKind, Result};

const UPLOAD: &str = "upload the scene to the GPU";
const ALLOCATE: &str = "allocate GPU memory";

const INSTANCE_LIMIT: usize = 1 << 24;

const PLACEHOLDER: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[derive(Clone, Copy, Debug)]
pub(super) struct Memory<'a> {
    pub(super) device: &'a Device,
    pub(super) film: FilmSettings,
    pub(super) demand: Demand,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Demand {
    pub(super) geometry_bytes: u64,
    pub(super) film_bytes: u64,
}

impl Memory<'_> {
    pub(super) fn film<T: Element>(&self, count: u32) -> Result<Buffer<T>> {
        Buffer::zeroed(self.device, to_index(count)).map_err(|error| {
            let oversized = (ErrorKind::InvalidRenderTarget, self.film.oversized());
            self.failure(&error, oversized)
        })
    }

    fn geometry<T: Element + Default>(&self, elements: &[T]) -> Result<Buffer<T>> {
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
        geometry_bytes,
        film_bytes,
    } = demand;
    if refusal.is_some_and(|(kind, operation)| is_lack_of_memory(kind, operation)) {
        let detail = format!(
            "the geometry needs {geometry_bytes} bytes and its acceleration structures, and the film needs {film_bytes} bytes"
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

#[derive(Debug)]
pub(super) struct Geometry<'scene> {
    meshes: Vec<&'scene Mesh>,
    points: Vec<[f32; 3]>,
    triangles: Vec<[u32; 4]>,
    placements: Vec<Placement>,
    instances: Vec<[u32; 4]>,
    normal_transforms: Vec<[f32; 4]>,
}

#[derive(Debug)]
struct Placement {
    mesh: usize,
    transform: [[f32; 4]; 3],
}

impl<'scene> Geometry<'scene> {
    pub(super) fn new(scene: &'scene Scene, origin: [f64; 3]) -> Result<Self> {
        let visible = visible_instances(scene);
        check_instance_count(visible.len())?;
        let (meshes, mesh_of_instance) = distinct_meshes(&visible);
        let point_count = meshes.iter().map(|mesh| mesh.points().len()).sum();
        let triangle_count = meshes.iter().map(|mesh| mesh.triangles().len()).sum();
        check_size("points", point_count, size_of::<[f32; 3]>())?;
        check_size("triangles", triangle_count, size_of::<[u32; 4]>())?;

        let mut points = Vec::with_capacity(point_count);
        let mut triangles = Vec::with_capacity(triangle_count);
        let mut starts = Vec::with_capacity(meshes.len());
        for mesh in &meshes {
            starts.push([checked_u32(points.len()), checked_u32(triangles.len())]);
            points.extend(
                mesh.points()
                    .iter()
                    .map(|point| [point.x, point.y, point.z]),
            );
            let faces = mesh.triangles().iter().zip(mesh.source_faces().iter());
            triangles.extend(faces.map(|(&[a, b, c], &face)| [a, b, c, face]));
        }

        let mut placements = Vec::with_capacity(visible.len());
        let mut instances = Vec::with_capacity(visible.len());
        let mut normal_transforms = Vec::with_capacity(3 * visible.len());
        for ((instance, _), mesh) in visible.into_iter().zip(mesh_of_instance) {
            let matrix = relative_transform(instance, origin)?;
            placements.push(Placement {
                mesh,
                transform: rows(&matrix),
            });
            let [first_point, first_triangle] = starts[mesh];
            instances.push([first_point, first_triangle, 0, 0]);
            normal_transforms.extend(normal_transform(&matrix));
        }
        Ok(Self {
            meshes,
            points,
            triangles,
            placements,
            instances,
            normal_transforms,
        })
    }

    pub(super) fn byte_count(&self) -> u64 {
        [
            size_of_val(self.points.as_slice()),
            size_of_val(self.triangles.as_slice()),
            size_of_val(self.instances.as_slice()),
            size_of_val(self.normal_transforms.as_slice()),
        ]
        .into_iter()
        .map(|bytes| u64::from(checked_u32(bytes)))
        .sum()
    }

    pub(super) fn upload(&self, memory: &Memory<'_>) -> Result<SceneBuffers> {
        let triangles = memory.geometry(&self.triangles)?;
        let points = memory.geometry(self.points.as_flattened())?;
        let instances = memory.geometry(&self.instances)?;
        let normal_transforms = memory.geometry(&self.normal_transforms)?;
        Ok(SceneBuffers {
            surfaces: self.build_surfaces(memory)?,
            points,
            triangles,
            instances,
            normal_transforms,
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
        let instances: Vec<slango::Instance<'_>> = if self.placements.is_empty() {
            placeholder = build(&PLACEHOLDER, &[0, 1, 2])?;
            vec![slango::Instance::new(&placeholder).with_mask(0)]
        } else {
            let placed = |it: &Placement| {
                slango::Instance::new(&meshes[it.mesh]).with_transform(it.transform)
            };
            self.placements.iter().map(placed).collect()
        };
        Tlas::new(memory.device, &instances, &TlasOptions::default())
            .map_err(|error| memory.geometry_failure(&error))
    }
}

pub(super) struct SceneBuffers {
    surfaces: Tlas,
    points: Buffer<f32>,
    triangles: Buffer<[u32; 4]>,
    instances: Buffer<[u32; 4]>,
    normal_transforms: Buffer<[f32; 4]>,
}

impl SceneBuffers {
    pub(super) fn bind<'a>(&'a self, call: &mut Call<'a>) {
        call.tlas("scene.surfaces", &self.surfaces)
            .bind("scene.points", &self.points)
            .bind("scene.triangles", &self.triangles)
            .bind("scene.instances", &self.instances)
            .bind("scene.normalTransforms", &self.normal_transforms);
    }
}

fn visible_instances(scene: &Scene) -> Vec<(&Instance, &Mesh)> {
    scene
        .instances()
        .filter(|(_, instance)| instance.visibility == Visibility::Visible)
        .map(|(_, instance)| (instance, mesh_of(scene, instance)))
        .filter(|(_, mesh)| !mesh.triangles().is_empty())
        .collect()
}

#[expect(
    clippy::expect_used,
    reason = "a scene never holds an instance whose object it does not hold"
)]
fn mesh_of<'scene>(scene: &'scene Scene, instance: &Instance) -> &'scene Mesh {
    let object = scene.object(instance.object);
    &object
        .expect("internal error: every instance names an object of its scene")
        .mesh
}

fn distinct_meshes<'scene>(
    visible: &[(&'scene Instance, &'scene Mesh)],
) -> (Vec<&'scene Mesh>, Vec<usize>) {
    let mut meshes = Vec::new();
    let mut known = HashMap::new();
    let indices = visible
        .iter()
        .map(|&(_, mesh)| {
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

fn check_size(name: &str, count: usize, stride: usize) -> Result<()> {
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
fn checked_u32(count: usize) -> u32 {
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
    use crate::ErrorKind;
    use crate::math::Affine3;
    use crate::render::testing::{at, camera, mesh, scene, triangle};
    use crate::scene::{Mesh, Visibility};

    const ORIGIN: [f64; 3] = [0.0; 3];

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

        let geometry = Geometry::new(&scene, ORIGIN).unwrap();

        assert_eq!(geometry.points.len(), 3 + 4);
        assert_eq!(
            geometry.triangles,
            [[0, 1, 2, 0], [0, 1, 2, 0], [0, 2, 3, 1]]
        );
        assert_eq!(
            geometry.instances,
            [[0, 0, 0, 0], [3, 1, 0, 0], [0, 0, 0, 0]]
        );
        let offsets: Vec<f32> = geometry
            .placements
            .iter()
            .map(|placement| placement.transform[0][3])
            .collect();
        assert_eq!(offsets, [0.0, 1.0, 2.0]);
        assert_eq!(geometry.byte_count(), 7 * 12 + 3 * 16 + 3 * 16 + 9 * 16);
    }

    #[test]
    fn new_subtracts_the_origin_before_it_rounds() {
        let far = 1.0e9;
        let (scene, _) = scene(&[(triangle(), at([far + 0.25, -far, 0.0]))], camera());
        let geometry = Geometry::new(&scene, [far, -far - 0.5, 1.0]).unwrap();
        let translation = geometry.placements[0].transform.map(|row| row[3]);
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
        let geometry = Geometry::new(&scene, ORIGIN).unwrap();
        assert_eq!(
            geometry.normal_transforms,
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
            let error = Geometry::new(&scene, origin).unwrap_err();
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
            geometry_bytes: 12,
            film_bytes: 34,
        };
        const LACKING: &str = "the geometry needs 12 bytes and its acceleration structures, and the film needs 34 bytes";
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

        use super::super::{Demand, Memory};
        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions};
        use crate::render::FilmSettings;

        #[test]
        fn gpu_memory_tells_an_oversized_film_from_an_oversized_scene() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let memory = Memory {
                device: context.device(),
                film: FilmSettings::default(),
                demand: Demand {
                    geometry_bytes: 0,
                    film_bytes: 0,
                },
            };
            let film = memory.film::<[u32; 4]>(u32::MAX).unwrap_err();
            assert_eq!(film.kind(), ErrorKind::InvalidRenderTarget);
            assert_eq!(
                film.to_string(),
                "cannot allocate GPU memory: the GPU cannot hold an image of 1280 by 720 pixels"
            );

            let oversized = |_: &[u32]| Buffer::zeroed(context.device(), usize::MAX);
            let geometry = memory.geometry_from(&[0], oversized).unwrap_err();
            assert_eq!(geometry.kind(), ErrorKind::SceneTooLarge);
        }
    }
}
