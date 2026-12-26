# Scene Model and USD Reader Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-26 |
| Applies to | The scene model of the renderer library, and the USD reader crate, for `M1` |

## 1. Scope

This document specifies the types that describe a scene in the renderer library, how a caller edits them, and how the USD reader builds them from a file. It refines PRP-4, PRP-5, and PRP-27 of `docs/design/architecture.md`, which owns the labels `DEC-n`, `PRP-n`, `RSK-n`, and `OPQ-n`.

These subjects belong to `docs/design/rendering-core.md`: uploading a scene to the GPU, the kernels, the material definitions that render, and the options of the command-line tool.

A paragraph labelled `SCN-n` is a proposal that the owner has not decided. The code blocks and tables of Sections 3 to 6 are part of these proposals. The labels do not follow the order of the text.

The Rust blocks show the API in outline. They omit derives, documentation, and lint exceptions, which the coding standard governs. A type shown without fields has private fields.

## 2. Terminology

This document adds these terms to those of Section 2 of `docs/design/architecture.md`:

- scene model: The Rust types in the renderer library that describe what is rendered, without any GPU resource.
- reader: The crate that turns a USD file into a scene.
- object: A mesh with its materials, in its own coordinate space. It is the prototype that instances place.
- instance: One placement of an object in the world.
- source face: A polygon of the mesh as authored, before triangulation.
- corner: One vertex of one face or triangle. Two faces that share a point have separate corners there.
- material slot: A position in the list of materials of an object. Each triangle of the mesh belongs to one slot.
- layer: One USD file that contributes to a scene.
- stage: The result of composing the layers of a USD scene.
- prim: A node in the hierarchy of a stage, named by a path such as `/World/Chair`.
- primvar: A USD attribute whose values are interpolated over a surface, such as UV coordinates.
- draw mode: A USD setting that can replace the geometry of a model with a simpler shape, such as its bounds.
- asset: A file that a layer names, such as another layer or an image.
- asset root: A directory below which the reader may open files.
- diagnostic: A record of a problem that the reader found in a file.

## 3. Crates and Modules

SCN-1. The three crates of `DEC-19` are named `soma-render`, `soma-render-usd`, and `soma-render-cli`. The binary of the command-line tool is `soma`. `soma-render-usd` depends on `soma-render`, and `soma-render` does not depend on it.

SCN-2. The public modules of `soma-render` that this document owns are `math` and `scene`. `soma-render-usd` exports its items from the crate root, and its modules are private:

| Crate | Module | Contents |
| --- | --- | --- |
| `soma-render` | `math` | `Vec2`, `Vec3`, `Vec4`, `Affine3`, `Rgb` |
| `soma-render` | `scene` | Every other type of Section 4 except the error types of Section 4.10, in private submodules |
| `soma-render-usd` | `read` | `read_scene`, `ReadOptions`, `Strictness`, and `ReadOutcome`, and the code that opens the stage and reads its metadata |
| `soma-render-usd` | `error`, `diagnostic`, `limits` | The public types of Sections 5.6 and 5.7 |
| `soma-render-usd` | `resolver` | The asset resolver of Section 5.5 |
| `soma-render-usd` | `walk` | Walking the prims and placing the instances |
| `soma-render-usd` | `geometry`, `material`, `light`, `camera` | Reading the prims of one kind |
| `soma-render-usd` | `instancer` | Expanding point instancers |
| `soma-render-usd` | `skinning` | The warning about skinning (SCN-97) |
| `soma-render-usd` | `draw_mode` | The warning about draw modes (SCN-98) |
| `soma-render-usd` | `time` | The time of the read, and the warning about attributes with only time samples (SCN-99) |
| `soma-render-usd` | `composition` | Diagnostics for composition problems and missing materials |
| `soma-render-usd` | `convert` | Reading attribute values, and converting them to the types of `soma-render` |
| `soma-render-usd` | `problem` | The internal error type, which holds a diagnostic or an exceeded limit |
| `soma-render-usd` | `text` | Escaping and shortening text for messages |

SCN-3. No public item of `soma-render-usd` names a type of `openusd`, not even as the source of an error. A new release of `openusd` then changes private code only. The reader has no trait, because the design has only one reader and SIMP-1 of `docs/rust-coding-standards.md` asks for two implementations first. The interface of PRP-4 is the function of Section 5.1 and the types of Section 4.

## 4. Scene Model

### 4.1. General Rules

SCN-4. Every type of the scene model is owned data and is `Send` and `Sync`. The arrays of meshes and the bytes of images are `Arc<[T]>`. A clone of a scene shares them, and copies the lists of items and the material graphs.

SCN-5. A type with private fields checks its values in its constructor. The scene checks the values of a type with public fields when the caller adds it, and checks the references between items at the commit (Section 4.8). Code that receives a `&Scene` can therefore rely on every invariant in this document without checking it again.

### 4.2. Math Types and Conventions

```rust
pub struct Vec2 { pub x: f32, pub y: f32 }
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }
pub struct Vec4 { pub x: f32, pub y: f32, pub z: f32, pub w: f32 }
pub struct Rgb { pub r: f32, pub g: f32, pub b: f32 }

pub struct Affine3 {
    pub x_axis: [f64; 3],
    pub y_axis: [f64; 3],
    pub z_axis: [f64; 3],
    pub translation: [f64; 3],
}

impl Affine3 {
    pub const IDENTITY: Self;
    pub fn fits_f32(&self) -> bool;
}

impl Mul for Affine3 {
    type Output = Self;
    fn mul(self, right: Self) -> Self;
}
```

SCN-6. Coordinates are right-handed, and a transform acts on column vectors, so $p' = M p + t$, where the axes of `Affine3` are the columns of $M$. USD stores matrices in row-major order and multiplies row vectors, so the first three rows of a USD matrix are the three axes, and its fourth row is the translation.

SCN-78. The product `a * b` of two `Affine3` values applies `b` first and then `a`.

SCN-7. Transforms are `f64` and vertex data is `f32`. The renderer can then subtract the camera position before it rounds to `f32`, so an object far from the origin keeps its precision.

SCN-8. The scene model keeps the units and the up axis of its source, and `SceneMetadata` states them. The reader converts neither, so a debug channel such as position shows the authored values.

SCN-9. An `Rgb` is linear with the Rec. 709 primaries and the white point D65. The reader passes authored colours through unchanged and reports an authored colour space that differs as unsupported.

### 4.3. Identifiers

```rust
pub struct ObjectId(NonZeroU32);
pub struct InstanceId(NonZeroU32);
pub struct MaterialId(NonZeroU32);
pub struct LightId(NonZeroU32);
pub struct CameraId(NonZeroU32);

impl ObjectId {
    pub fn get(self) -> NonZeroU32;
}
```

SCN-10. Every identifier type has `get`, like `ObjectId`. The scene assigns identifiers, separately for each type, counting up from 1. It never reuses one, not even after its item is removed, its edit is dropped, or its commit fails, so a stale identifier finds nothing instead of finding another item. The value 0 is free to mean "no item" in a debug channel.

SCN-11. An identifier is stable for the lifetime of its scene. It is valid only in the scene that assigned it, and in a clone of that scene if its item existed at the time of the clone. Reading the same file twice with the same options gives the same identifiers, because the reader visits prims in a fixed order. After a file changes, only names connect the items of the old scene to those of the new one.

SCN-47. Every item with an identifier has a name of the type `Arc<str>`. The reader uses the prim path. These names are for people and need not be unique, unlike the names of nodes (SCN-23).

### 4.4. Meshes and Objects

SCN-12. The scene model, not the reader, triangulates polygons. Every source of a scene, including a later Blender integration, supplies polygons, so one implementation and its tests serve them all.

```rust
pub struct Mesh { /* private */ }
pub struct MeshBuilder { /* private */ }

impl Mesh {
    pub fn builder(
        points: Vec<Vec3>,
        face_vertex_counts: Vec<u32>,
        face_vertex_indices: Vec<u32>,
    ) -> MeshBuilder;
    pub fn points(&self) -> &Arc<[Vec3]>;
    pub fn triangles(&self) -> &Arc<[[u32; 3]]>;
    pub fn source_faces(&self) -> &Arc<[u32]>;
    pub fn normals(&self) -> Option<&VertexData<Vec3>>;
    pub fn uvs(&self) -> Option<&VertexData<Vec2>>;
    pub fn material_slots(&self) -> &MaterialSlots;
    pub fn sidedness(&self) -> Sidedness;
    pub fn concave_face_count(&self) -> usize;
}

impl MeshBuilder {
    pub fn normals(self, interpolation: Interpolation, values: Vec<Vec3>) -> Self;
    pub fn uvs(self, interpolation: Interpolation, values: Vec<Vec2>) -> Self;
    pub fn face_materials(self, slot_count: u32, slots: Vec<u32>) -> Self;
    pub fn winding(self, winding: Winding) -> Self;
    pub fn sidedness(self, sidedness: Sidedness) -> Self;
    pub fn mesh_bytes(&self) -> u64;
    pub fn build(self) -> Result<Mesh>;
}

pub enum Interpolation { Constant, PerFace, PerPoint, PerCorner }
pub enum VertexData<T> { PerPoint(Arc<[T]>), PerCorner(Arc<[T]>) }
pub enum MaterialSlots { Single, PerTriangle { count: u32, slots: Arc<[u32]> } }
pub enum Winding { CounterClockwise, Clockwise }
pub enum Sidedness { Single, Double }
```

SCN-13. `MeshBuilder::build` splits a face of $n$ corners into $n - 2$ triangles that all start at its first corner. The result is wrong for some concave faces, so the mesh counts the faces with a concave corner (SCN-76), and the reader reports a count above zero. Faces with fewer than three corners produce no triangle.

SCN-76. The face normal is the Newell normal of the polygon. A corner is concave when the cross product of its two edges points against that normal by more than a tolerance (SCN-79). The count includes faces that the split handles correctly, and it misses a face that crosses itself while all its corners turn the same way.

SCN-79. The tolerance of SCN-76 allows for the `f32` rounding of the points. It scales with the largest absolute coordinate of the face, because the rounding of a point grows with its distance from the origin, so a shallow dent in a small face far from the origin can count as straight. Consecutive points of the face that are equal up to this rounding count as one corner, so a repeated point does not hide a concave corner.

SCN-77. A face whose normal is zero is degenerate and has no concave corner. `build` keeps its triangles, so the mapping from triangles to source faces stays complete.

SCN-14. `MeshBuilder::build` establishes these invariants, and returns an error for input that cannot meet them:

- Every index in `triangles` is below the number of points.
- `source_faces` has one entry for each triangle, which is the index of its source face.
- `VertexData::PerPoint` has one value for each point, and `VertexData::PerCorner` has three for each triangle. `build` expands `Constant` to `PerPoint`, and `PerFace` to `PerCorner`.
- Every number is finite.
- Every triangle is counterclockwise when seen from the front in object space. `build` reverses clockwise input, together with its corner data.
- Every material slot in `MaterialSlots::PerTriangle` is below its `count`.

SCN-82. `build` allocates each array of the mesh once, at its exact size, because growing the arrays while filling them took more time and memory in a measurement on a large mesh. `mesh_bytes` returns the total size of these arrays before `build` allocates them, so a caller can check a memory limit without knowing the layout of a mesh.

SCN-48. The defaults of the builder are counterclockwise winding, single-sided, one material slot, and no normals or UV coordinates. A mesh without normals is shaded with the geometric normal of each triangle. `build` keeps authored normals at their authored length.

SCN-49. A transform with a negative determinant mirrors an object. The front of a triangle stays the side that is the front in object space, so the renderer accounts for the sign of the determinant.

```rust
pub struct Object {
    pub name: Arc<str>,
    pub mesh: Mesh,
    pub materials: Vec<Option<MaterialId>>,
}
```

SCN-15. `Object::materials` has one entry for each material slot of the mesh, which `commit` checks (SCN-26). `None` selects the default material of the renderer. Two objects can share the arrays of one mesh and have different materials.

### 4.5. Instances and Transforms

```rust
pub struct Transform { /* private */ }

impl Transform {
    pub fn new(matrix: Affine3) -> Result<Self>;
    pub fn matrix(&self) -> &Affine3;
    pub fn inverse(&self) -> Affine3;
}

pub struct Instance {
    pub name: Arc<str>,
    pub element: Option<u32>,
    pub object: ObjectId,
    pub transform: Transform,
    pub visibility: Visibility,
}

pub enum Visibility { Visible, Hidden }
```

SCN-16. Instances are flat: each one places one object with one transform from object space to world space. This matches the two levels of a GPU acceleration structure. A prototype with several meshes becomes one object for each mesh, and each of its placements becomes one instance for each object.

SCN-50. The copies that one USD point instancer makes share its name, and `element` holds the index of the copy. A scene with many copies then stores the name once.

SCN-17. `Transform::new` computes the inverse, and returns an error when the matrix has none, or when a component of the matrix or of its inverse is not finite as an `f32`. `Transform::inverse` therefore cannot fail. Both cases have the kind `InvalidValue`, so a caller that has to tell them apart first calls `Affine3::fits_f32` on the matrix.

SCN-80. `Transform::new` also rejects a matrix whose determinant is so small that the rounding of `f64` hides its sign. The tolerance scales with the sum of the absolute values of the terms of the determinant, so a small uniform scale is accepted. Some matrices that have an inverse are rejected.

SCN-18. The field of `Transform` is private so that the type can later hold several motion samples (`DEC-18`), with `matrix` as the sample at the time of the frame. `M1` stores one matrix and has no API for motion.

### 4.6. Cameras and Lights

```rust
pub struct Camera {
    pub name: Arc<str>,
    pub transform: Transform,
    pub focal_length: f32,
    pub aperture: [f32; 2],
    pub aperture_offset: [f32; 2],
    pub clipping_range: [f32; 2],
    pub lens: Option<Lens>,
}

pub struct Lens { pub f_stop: f32, pub focus_distance: f32 }
```

SCN-19. A camera looks along its local -Z axis, with +Y up. Every length, including the focal length and the aperture, is in scene units. `aperture` holds the width and the height of the film.

SCN-51. `lens` is reserved for depth of field. The reader fills it when the f-stop is above zero, and the kernels of `M1` render every camera as a pinhole camera.

```rust
pub struct Light {
    pub name: Arc<str>,
    pub transform: Transform,
    pub shape: LightShape,
    pub emission: Emission,
}

#[non_exhaustive]
pub enum LightShape {
    Sphere { radius: f32 },
    Rect { width: f32, height: f32 },
    Distant { angle_degrees: f32 },
    Dome { image: Option<Image> },
}

pub struct Emission {
    pub color: Rgb,
    pub scale: f32,
    pub temperature_kelvin: Option<f32>,
    pub normalization: Normalization,
}

pub enum Normalization { None, BySize }
```

SCN-20. `M1` has four light shapes: sphere, rectangle, distant, and dome. A rectangle lies in its local XY plane and emits along -Z, and a distant light shines along -Z.

SCN-66. A dome light surrounds the scene at infinity. `DEC-24` makes it part of `M1`, and the details here are a proposal.

SCN-73. The image of a dome is in the latitude-longitude layout, and its values multiply the emission. Without an image, the dome emits one colour in every direction. In the local space of the light, the top row of the image is +Y, the centre column is +Z, and the column a quarter of the width from the left edge is +X. This is the convention that UsdLux takes from OpenEXR [USDLUX]. Only the linear part of the transform matters, because the dome has no position.

SCN-21. `scale` is the USD intensity multiplied by $2^e$, where $e$ is the exposure. The colour temperature stays a number, because the spectral build (`DEC-7`) needs the spectrum and not its RGB approximation.

SCN-52. `Normalization::BySize` divides the emission by the size factor that the documentation of the attribute `inputs:normalize` in UsdLux defines [USDLUX]. That factor is the area in world space for a sphere or a rectangle, so the renderer computes it from the transform. For a dome it is 1.

### 4.7. Materials

```rust
pub struct Material { pub name: Arc<str>, pub graph: MaterialGraph }

pub struct MaterialGraph { /* private */ }

impl MaterialGraph {
    pub fn new(nodes: Vec<Node>, surface: OutputRef) -> Result<Self>;
    pub fn nodes(&self) -> &[Node];
    pub fn surface(&self) -> &OutputRef;
}

pub struct Node {
    pub name: Arc<str>,
    pub definition: Arc<str>,
    pub inputs: BTreeMap<Arc<str>, Input>,
}

pub enum Input { Value(Value), Connection(OutputRef) }
pub struct OutputRef { pub node: usize, pub output: Arc<str> }

#[non_exhaustive]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    Vec2(Vec2),
    Vec3(Vec3),
    Vec4(Vec4),
    Color(Rgb),
    Text(Arc<str>),
    Image(Image),
}

pub struct Image { pub name: Arc<str>, pub bytes: Arc<[u8]> }
```

SCN-22. A material is a graph of nodes. `Node::definition` is the authored text that identifies what the node computes, such as `ND_open_pbr_surface_surfaceshader`. The scene model does not know the definitions, so it keeps an unknown one, and the renderer returns an error that names it (PRP-19).

SCN-23. `MaterialGraph::new` returns an error when an `OutputRef` names a node that does not exist, when two nodes have one name, or when the connections form a cycle. A number that is not finite is also an error, of the kind `InvalidValue`. The function cannot check the names and types of inputs and outputs, because only the renderer knows the definitions.

SCN-24. An `Image`, in a material or a dome light, holds the encoded bytes of the image file, and the renderer decodes them. `Image::name` is a label for messages, such as the asset path. The scene stays complete after the reader has closed its files, whether the image was a loose file or part of a `.usdz` package. Items that name the same file share its bytes.

### 4.8. Scenes and Edits

```rust
pub struct Scene { /* private */ }
pub struct Revision { /* private */ }
pub struct Objects<'a> { /* private */ }

impl Scene {
    pub fn new(metadata: SceneMetadata) -> Result<Self>;
    pub fn metadata(&self) -> &SceneMetadata;
    pub fn revision(&self) -> Revision;
    pub fn object(&self, id: ObjectId) -> Option<&Object>;
    pub fn objects(&self) -> Objects<'_>;
    pub fn edit(&mut self) -> SceneEdit<'_>;
}

pub struct SceneMetadata {
    pub up_axis: UpAxis,
    pub metres_per_unit: f64,
    pub time_codes_per_second: f64,
    pub time_range: Option<[f64; 2]>,
}

pub enum UpAxis { Y, Z }
```

SCN-54. Instances, materials, lights, and cameras have the same pair of accessors as objects, and their iterators are `Instances`, `Materials`, `Lights`, and `Cameras`. The item of `Objects<'a>` is `(ObjectId, &'a Object)`, and the others follow the same form. Each iterator runs in ascending order of the identifier.

SCN-83. The scene stores the items of each type in vectors sorted by identifier. Identifiers count up (SCN-10), so a new item goes at the end of the vectors. In a measurement with millions of instances, a `BTreeMap` took longer to load, iterate over, and search, and it needed more memory.

SCN-84. A commit that removes an object scans all instances for references to it. The design accepts the cost of the scan, because a reference count for each object would be more state to keep correct.

```rust
pub struct SceneEdit<'a> { /* private */ }

impl SceneEdit<'_> {
    pub fn add_object(&mut self, object: Object) -> Result<ObjectId>;
    pub fn set_object_mesh(&mut self, id: ObjectId, mesh: Mesh) -> Result<()>;
    pub fn set_object_materials(
        &mut self,
        id: ObjectId,
        materials: Vec<Option<MaterialId>>,
    ) -> Result<()>;
    pub fn remove_object(&mut self, id: ObjectId) -> Result<()>;

    pub fn add_instance(&mut self, instance: Instance) -> Result<InstanceId>;
    pub fn set_instance_transform(&mut self, id: InstanceId, transform: Transform) -> Result<()>;
    pub fn set_instance_visibility(&mut self, id: InstanceId, visibility: Visibility) -> Result<()>;
    pub fn remove_instance(&mut self, id: InstanceId) -> Result<()>;

    pub fn add_material(&mut self, material: Material) -> Result<MaterialId>;
    pub fn replace_material(&mut self, id: MaterialId, material: Material) -> Result<()>;
    pub fn remove_material(&mut self, id: MaterialId) -> Result<()>;

    pub fn set_metadata(&mut self, metadata: SceneMetadata) -> Result<()>;
    pub fn commit(self) -> Result<Changes>;
}
```

SCN-71. Lights and cameras have the same `add`, `replace`, and `remove` methods as materials.

SCN-25. Every change goes through a `SceneEdit`, and `commit` applies all of it or none of it. A dropped edit or a failed commit leaves the scene as it was, except that the identifiers it assigned stay used (SCN-10). The edit borrows the scene, so two edits cannot overlap.

SCN-75. An `add` method fails when the identifiers of its type are exhausted (`TooLarge`) or a value is invalid. A `set`, `replace`, or `remove` method fails at once with `UnknownIdentifier` when its identifier names no item in the edited state. Every check that depends on the final state happens at the commit.

SCN-26. `commit` checks the scene that would result, and returns these errors. No removal cascades:

- `StillReferenced`, when an item names an identifier that this edit removed.
- `UnknownIdentifier`, when an item names any other identifier that does not exist in the edited state.
- `MaterialCountMismatch`, when the number of materials of an object differs from the number of material slots of its mesh.

SCN-53. `Scene::new` and the methods that take a camera, a light, or metadata check the numbers in it at once. When such a method returns an error, the edit stays usable without that item, so the reader can skip a bad light and keep the rest. These conditions are checked:

- Every number is finite.
- The focal length, both apertures, the radius, width, and height of a light, `metres_per_unit`, `time_codes_per_second`, and the f-stop are above zero.
- The near clipping distance is zero or more, and less than the far one.
- The focus distance, and the scale and each colour component of an emission, are zero or more.
- The angle of a distant light is from 0 to 360 degrees, with both ends included.
- A colour temperature is above zero.
- The start of a time range is before its end or equal to it.

```rust
pub struct Changes { /* private */ }
pub struct Iter<'a> { /* private */ }

impl Changes {
    pub fn from(&self) -> Revision;
    pub fn to(&self) -> Revision;
    pub fn iter(&self) -> Iter<'_>;
}

#[non_exhaustive]
pub enum Change {
    MetadataReplaced,
    ObjectAdded(ObjectId),
    ObjectMeshReplaced(ObjectId),
    ObjectMaterialsReplaced(ObjectId),
    ObjectRemoved(ObjectId),
    InstanceAdded(InstanceId),
    InstanceMoved(InstanceId),
    InstanceVisibilityChanged(InstanceId),
    InstanceRemoved(InstanceId),
    MaterialAdded(MaterialId),
    MaterialReplaced(MaterialId),
    MaterialRemoved(MaterialId),
    LightAdded(LightId),
    LightReplaced(LightId),
    LightRemoved(LightId),
    CameraAdded(CameraId),
    CameraReplaced(CameraId),
    CameraRemoved(CameraId),
}
```

SCN-27. `Changes` holds the net effect of one commit, without duplicates, and the item of its `Iter` is `Change`. A value that the edit sets back to one equal to the committed value is no change. An item that the edit both added and removed does not appear, and an added item appears only as added.

SCN-81. The metadata comes first in `Changes`, and then materials, objects, instances, lights, and cameras, each in ascending order of the identifier. The variants of `Change` separate what costs different work on the GPU. For example, `InstanceMoved` needs a new top-level acceleration structure, and `ObjectMeshReplaced` also needs a new bottom-level one.

SCN-28. A `Revision` holds a number and the identity of its scene, and two revisions are equal only when both match. Each commit that changes something increases the number by one. `Clone` on `Scene` gives the clone a new identity, so revisions of two scenes never compare equal.

SCN-72. The identity is a shared `Arc<()>`. `PartialEq` on `Revision` compares its address and then the number, so neither this implementation nor `Clone` on `Scene` can be derived. A `Revision` keeps the `Arc` alive, so no later scene can get the same address, and the library needs no global counter.

SCN-65. A consumer whose revision differs from `Changes::from` has missed a commit or followed another scene, and it rebuilds its data from the whole scene.

### 4.9. Time

```rust
pub enum SceneTime { Default, At(TimeCode) }

pub struct TimeCode(f64);

impl TimeCode {
    pub fn new(value: f64) -> Result<Self>;
    pub fn value(self) -> f64;
}
```

SCN-29. A scene is a snapshot at one `SceneTime`. `Default` selects the values that a file gives outside any animation, and `At` selects a time code, which `TimeCode::new` requires to be finite. The two are separate because USD can store both for one attribute, and they can differ. The default is `SceneTime::Default`.

### 4.10. Errors

SCN-30. The scene model uses the one error type of its crate, `soma_render::Error`, as ERR-1 of `docs/rust-coding-standards.md` requires. The scene model contributes these kinds, and `docs/design/rendering-core.md` adds those of the renderer:

| `ErrorKind` | Condition |
| --- | --- |
| `InvalidValue` | A number is not finite or is outside its range, in a mesh or a material graph too, or a transform cannot be inverted |
| `InvalidTopology` | The counts, the indices, which include material slots, or the array lengths of a mesh do not fit together |
| `InvalidGraph` | The structure of a material graph breaks SCN-23 |
| `MaterialCountMismatch` | SCN-26 |
| `UnknownIdentifier` | SCN-26 and SCN-75 |
| `StillReferenced` | SCN-26 |
| `TooLarge` | A count or a new identifier does not fit in a `u32` |

## 5. USD Reader

### 5.1. Interface

```rust
pub fn read_scene(path: impl AsRef<Path>, options: &ReadOptions) -> Result<ReadOutcome>;

#[non_exhaustive]
pub struct ReadOptions {
    pub time: SceneTime,
    pub strictness: Strictness,
    pub asset_roots: Vec<PathBuf>,
    pub limits: Limits,
}

pub enum Strictness { Strict, Lenient }

#[non_exhaustive]
pub struct ReadOutcome {
    pub scene: Scene,
    pub diagnostics: Vec<Diagnostic>,
    pub dropped: Option<DroppedDiagnostics>,
}
```

SCN-31. `read_scene` opens the stage, builds the scene, and closes the stage before it returns. The `Stage` of `openusd` holds an `Rc` and is neither `Send` nor `Sync`, so it never leaves the function. The function starts no thread, and a caller can run it on a thread of its own and send the result back.

### 5.2. The `openusd` Dependency

SCN-32. The reader uses `openusd` with its companion crate `openusd-schemas`, both at version 0.9 [OPENUSD-RS]. Two reasons favour it over the crate `layerstack`, which reads the same scenes correctly. In a comparison on mutated files, `layerstack` panicked and `openusd` did not. `openusd` also gives the line and the column of a syntax error, while `layerstack` gives a range of bytes.

These limits of `openusd` shape the design:

- It has no reader for MaterialX files (`.mtlx`). For `M2`, the choice between a loader in this project and the OpenUSD plugin UsdMtlx, through the bindings of `DEC-25`, is open.
- Its releases contain breaking changes, so an upgrade is a change of its own that passes the tests of Section 6.
- The error for a damaged `.usdz` package does not name the file, so the reader adds the name.
- For a malformed layer that another layer names, it gives the reason only as text. The structured line and column exist only for the root layer.

SCN-33. The reader does not enable the Cargo feature `mmap` of `openusd`, and `soma-render-cli` does not enable it either, because Cargo unifies the features of a build. A file that changes while it is mapped into memory causes undefined behaviour, and the reader cannot prevent that.

SCN-67. A release that contains the reader carries `LICENSE` and `NOTICE.txt` from `crates/soma-render-usd/third-party/`, because the parts of `openusd` and `openusd-schemas` that come from OpenUSD are under the permissive Tomorrow Open Source Technology License 1.0 (TOST-1.0). Both crates ship the same two texts, so the reader has one copy. The manifests of both crates declare only MIT, so `cargo deny` does not reveal this, and the Software Package Data Exchange (SPDX) licence list has no identifier for the licence.

### 5.3. Reading the Stage

SCN-34. The reader walks the prims with its own loop, through `Prim::filtered_children_from`, and stops at a limit of Section 5.7. It does not use `Stage::traverse`, because the callback of that function cannot stop the walk, and a small file can compose to a large number of prims.

SCN-55. Outside the prototypes of point instancers (SCN-90), the walk visits active, loaded, defined, and non-abstract prims, with every payload loaded. It reads the meshes of a USD prototype once. It resolves materials and visibility for each placement, because a binding or a visibility above an instance also applies inside it. Placements with the same materials share an object, and other placements get an object of their own that shares the arrays of the mesh.

SCN-90. The reader reads the prims below a point instancer only as its prototypes. A prototype can be a `class` or lie below one, so the walk of a prototype starts at the prim that the instancer names, whatever its specifier. Below that prim, it visits active and loaded prims with the specifier `def`. The subsets of a mesh follow the same rule, so a mesh in a `class` keeps them. An inactive prototype has no copies.

SCN-56. The reader expands each prototype once, into a list of placements, and keeps nested point instancers on an explicit stack instead of the call stack. It reports a point instancer that contains itself with the kind `InstancerCycle`, and leaves out the inner copy.

SCN-91. A transform that is invalid or has no inverse leaves out only the affected copy of a point instancer, or only the affected meshes of that copy. An instancer can have millions of copies, so the reader gives at most one such diagnostic of each kind for an instancer. The diagnostic holds the number of affected copies and the first cause.

SCN-57. The reader collects the composition diagnostics after the walk, because `openusd` composes each prim, and adds its diagnostics, only when the walk reads it.

SCN-35. The reader resolves these USD rules, so that the scene model holds only results:

| Subject | Rule |
| --- | --- |
| Transform | The transform to world space at the requested time. A matrix is invalid when a component of its last column differs from that of an affine matrix by more than 1e-9. The tolerance allows for rounding in matrices from other tools. A prim whose own transform is invalid is left out with everything below it. Section 5.4 covers a matrix without an inverse |
| Winding and sidedness | `orientation` maps to `winding`: `rightHanded` is `CounterClockwise`, and `leftHanded` is `Clockwise`. `doubleSided` maps to `sidedness` |
| Visibility | Invisible prims are left out |
| Purpose | The purposes `default` and `render` are read. `proxy` and `guide` are left out |
| Normals | `primvars:normals` is used before `normals` |
| UV | The primvar `st` of the mesh itself, with its indices applied |
| Interpolation | `constant`, `uniform`, `vertex`, and `faceVarying` map to the four variants of `Interpolation` in that order, and `varying` maps to `PerPoint` |
| Material subsets | Each face subset of the family `materialBind` becomes a material slot. Faces in no subset use the binding of the mesh |
| Material binding | The material for the purpose `full`, which falls back to the one for all purposes |
| Material output | The surface output of the render context `mtlx`, then the universal one |
| Lights and cameras | Schema defaults fill attributes that the file does not set |
| Camera lengths | The focal length, the apertures, and their offsets are multiplied by 0.1, because USD stores them in tenths of a scene unit |

SCN-69. The reader reads the schemas `DomeLight` and `DomeLight_1`, with the texture formats `latlong` and `automatic`, and treats both formats as the latitude-longitude layout. A dome whose image cannot be read is left out instead of becoming a dome of one colour.

SCN-74. The pole of a `DomeLight` is its local +Y axis, whatever the up axis of the stage is. A `DomeLight_1` names its pole in `poleAxis`, where `scene` means the up axis of the stage. For a pole along Z, the reader first applies a rotation of +90 degrees about X to the dome, in the right-handed sense that takes +Y to +Z, and then the transform of the prim. The scene model therefore has only the convention of SCN-73.

SCN-36. The reader flattens the networks of UsdShade into one `MaterialGraph`. A connection through a node graph or a material interface becomes a direct connection or a value. The texts of `info:id` stay as authored, so a UsdPreviewSurface network and an OpenPBR network both reach the renderer.

SCN-92. A material is invalid as a whole when an attribute has only dangling connections, when its connections form a cycle, when a shader has no `info:id` or one that SCN-99 makes invalid, or when a number is not finite. Its meshes then use the default material. A shader without `info:id` is unsupported instead of invalid when its `info:implementationSource` is `sourceAsset` or `sourceCode` (SCN-37). When the image of an input cannot be read, or SCN-99 makes its value invalid, the reader leaves out only that input.

SCN-93. When meshes are bound to a material that does not exist, the reader gives one diagnostic of the kind `InvalidData` for that material, and the meshes use the default material. The reader omits this diagnostic when the material could come from a `.mtlx` file that the scene names, because the warning about that file covers it (Section 5.4).

SCN-94. The reader reports invalid stage metadata, including a value of the wrong type, with the kind `InvalidData`. When a file does not author `timeCodesPerSecond`, USD uses `framesPerSecond`, and the reader checks that value instead. A `Lenient` read then replaces each invalid value: the up axis with Y, the metres per unit with 0.01, the time codes per second with 24, and the time range with none.

SCN-99. When `time` is `Default` and an attribute that the reader uses has only time samples, the reader keeps the value that USD computes, as if the attribute were not set. For example, a light gets the default of its schema, and a transform operation moves nothing. If USD computes no value or an empty array, the attribute is invalid instead (SCN-63), and the message names the option `time`.

The reader reports the other attributes in one warning of the kind `NoDefaultValue` for each prim, which native instances of one prototype share. The warning lists the attributes and names the option `time`. Of the transform operations, it lists only those in `xformOpOrder`. It lists `model:drawMode` only on a prim of the model hierarchy.

A blocked default counts as no default. Value clips count as time samples, even when a weaker layer blocks the default. A sample map that is empty or holds only blocked samples counts as no samples, so the attribute is not set, and this rule gives neither a warning nor an error. SCN-37 covers an ignored setting with only time samples.

When a mesh array or a transform operation in a `.usdc` file has a default, a read at the default time does not decode its time samples, because they can be large and the read does not use them.

### 5.4. What M1 Leaves Out

SCN-95. The reader gives a diagnostic whenever it ignores content that changes the image, except the content that SCN-58 names, so a user can tell from the diagnostics what the image lacks.

SCN-37. This content is valid USD that `M1` does not support. The reader reports it with a warning of the kind `Unsupported`. One warning names all the ignored settings of a light or a camera, all the ignored outputs of a material, or all the attributes of one prim that have several connections. An authored setting without a default in the schema counts as different from its default, unless it holds an empty asset path. When `time` is `Default`, an ignored setting with only time samples, as SCN-99 defines them, also counts as different, even if the samples equal the default. The reader then continues as the table says:

| Content | What the reader does |
| --- | --- |
| Subdivision surfaces | Reads the control mesh as polygons. Subdivision is the USD default, so a mesh needs `subdivisionScheme = "none"` to avoid the warning |
| Shapes such as `Cube` and `Sphere`, curves, points, volumes, generative procedurals, and prims of an unknown type | Skips the prim, and reads the prims below it |
| Faces that SCN-13 counts as concave | Keeps the triangles |
| Faces that `holeIndices` names | Fills the holes |
| A primvar `st` that does not hold pairs of numbers | Reads the mesh without UV coordinates |
| Subsets of the family `materialBind` that select elements other than faces | Ignores the subset |
| A transform without an inverse, such as a scale of zero | Skips the instance, the light, or the camera |
| Lights and cameras inside a prototype of a point instancer | Skips the light or the camera |
| Disk, cylinder, and mesh lights | Skips the light. A mesh with a light stays as a mesh |
| A sphere light with radius 0, or a rectangle light with a side of 0 | Skips the light |
| Dome lights with another texture format | Skips the light |
| Textures of rectangle lights, portals of dome lights, light filters, light linking, shaping, shadow settings, `treatAsPoint`, and the diffuse and specular multipliers | Ignores the setting, and warns only when it differs from its default |
| Connected inputs of a light | Ignores the connection |
| A material without a usable surface shader, such as one whose shader holds its own source code | Uses the default material |
| A material input of a type that `Value` lacks | Leaves out the input |
| Several connections on one attribute of a material | Follows the first valid one |
| Connected displacement and volume outputs of a material, universal or for the render context `mtlx` | Ignores the output |
| An authored colour space other than linear Rec. 709, unless it marks values that are not colours | Keeps the value. All images of a scene, including those of dome lights, share one warning, which holds the number of files and the path of the first |
| Orthographic cameras | Skips the camera |
| `clippingPlanes`, `exposure`, `exposure:iso`, `exposure:time`, `exposure:fStop`, and `exposure:responsivity` of a camera | Ignores the setting, and warns only when it differs from its default |
| Skinning and blend shapes (SCN-97) | Reads the prim in its authored pose |
| Models that `model:drawMode` replaces with a simpler shape (SCN-98) | Reads the full geometry. All replaced models of a scene share one warning, which holds the number of models and the path of the first |
| `.mtlx` files | Leaves out the materials of the file |
| UDIM textures | Leaves out the input, or the dome light |

SCN-96. The reader enables the features `media`, `physics`, `proc`, `render`, and `ui` of `openusd-schemas` only to recognize the types of their prims. A prim of a known type that draws nothing, such as a physics joint, gives no warning.

SCN-97. The reader warns about skinning only where UsdSkel would deform or move the prim, which can be a mesh, a light, or a point instancer. UsdSkel does so when all these conditions hold:

- The prim lies below a `SkelRoot`.
- The prim is bound to a valid skeleton.
- The prim has joint indices and joint weights, or it is a mesh with blend shapes and their targets. On a prim other than a mesh, the joint indices have the interpolation `constant`.

A prim inherits the skeleton, the joint indices, and the joint weights only from ancestors that apply `SkelBindingAPI`, up to the outermost `SkelRoot`. It never inherits blend shapes. An ancestor that is not imageable, or that UsdSkel could itself deform or move, stops the inheritance. A mesh, light, or point instancer that native instances share gives one warning.

SCN-98. The draw mode of a prim is the `model:drawMode` of the nearest prim, itself or an ancestor, that belongs to the model hierarchy and authors a value other than `inherited`. Without such a prim, it is `default`.

Any other draw mode replaces a model when `model:applyDrawMode` is true. When that attribute is not authored, it replaces only a model of the kind `component`. The attribute counts only on a prim that applies `GeomModelAPI`, but `model:drawMode` counts without it.

The reader reads `model:applyDrawMode` at the time that the option `time` gives, but `model:drawMode` always at the default time. When `time` selects another time, the reader ignores the samples of `model:drawMode` without a warning.

OpenUSD has two implementations that differ when `model:applyDrawMode` is false. The reader follows the documentation of the schema, in which false keeps the full geometry.

The reader does not count a model inside a replaced one, an invisible model, or a model with the purpose `guide` or `proxy`. One limit remains: when a point instancer lies in a replaced model but its prototypes lie outside it, the reader still counts the replaced models among those prototypes.

SCN-58. Primvars other than `st` and the normals are dropped without a diagnostic, because a file usually has many that no renderer needs. This includes `displayColor` on a mesh without a material. Motion samples and the shutter times are also dropped without one until motion blur exists.

### 5.5. Assets

SCN-38. The reader opens files only below an asset root. The directory of the root file is always an asset root, and `asset_roots`, which is empty by default, adds others. A scene that keeps shared files elsewhere, such as in `../assets`, needs that directory in `asset_roots`.

SCN-59. A resolver in the reader wraps the `DefaultResolver` of `openusd` and applies these rules to every layer and image:

1. It resolves symbolic links first, and then compares the result with the asset roots, which are resolved in the same way.
2. For a file inside a `.usdz` package, it applies the rules to the outermost package.
3. It opens regular files only, so a path to a device or a pipe is refused.
4. It checks the size of a file against the limits when it opens the file. It checks the size of a package earlier, when it resolves a path into the package. A size above a limit ends the read with `LimitExceeded`.

Before these rules, the resolver refuses a path with more than 32 packages nested in the outermost one, as a limit on untrusted input. This limit is fixed, unlike the limits of SCN-43.

SCN-60. `openusd` does not say why it could not open a layer, so the reader applies the rules of SCN-59 again to the path that `openusd` would open. The reader never opens a file that rule 1 or 3 refuses, not even to find the reason.

When a layer in a package names another layer, a relative path that starts with `.` stays inside the package. Any other relative path is tried beside the naming layer in the package, then beside the root layer of the package, and then beside the package on disk. If the check of the resulting path finds no failure, the message says that the file does not exist, or, for a malformed layer, gives the parse error.

The reader reports a refused path with the kind `AssetRefused` and the reason, and a file that cannot be read with the kind `MissingAsset` and the error of the operating system. A file in a directory that the user has no permission to enter, and a loop of symbolic links, also count as files that cannot be read. Only the message for a path outside the asset roots names the option `asset_roots`, and the message for a path with too many nested packages names the limit.

For a path inside a package, the resolver first opens the package itself, to get the error of the operating system. When a package, nested or not, is not an archive, the diagnostic for a layer in it has the kind `MalformedLayer`.

### 5.6. Errors and Diagnostics

```rust
pub struct Diagnostic { /* private */ }

impl Diagnostic {
    pub fn severity(&self) -> Severity;
    pub fn kind(&self) -> DiagnosticKind;
    pub fn message(&self) -> &str;
    pub fn file(&self) -> Option<&Path>;
    pub fn position(&self) -> Option<TextPosition>;
    pub fn prim(&self) -> Option<&str>;
}

pub struct DroppedDiagnostics { pub count: NonZeroU64, pub highest_severity: Severity }

pub enum Severity { Warning, Error }
pub struct TextPosition { pub line: NonZeroU32, pub column: NonZeroU32 }

#[non_exhaustive]
pub enum DiagnosticKind {
    MissingAsset,
    AssetRefused,
    MalformedLayer,
    Composition,
    InstancerCycle,
    InvalidData,
    Unsupported,
    NoDefaultValue,
}

impl Error {
    pub fn kind(&self) -> ErrorKind;
    pub fn diagnostics(&self) -> &[Diagnostic];
    pub fn dropped(&self) -> Option<DroppedDiagnostics>;
}
```

SCN-39. The severity `Error` means that content the scene names is broken, missing, or invalid. The severity `Warning` means that the content is valid USD, but the reader does not support it yet, such as a curve or a disk light, or it has no value at the default time (SCN-99). Diagnostics of the kinds `Unsupported` and `NoDefaultValue` are warnings, and those of every other kind are errors.

SCN-40. `Strict` fails on errors only. It finishes the walk and then returns an `Error` that holds the diagnostics, so a user sees the problems of the whole scene in one run. `Lenient` leaves out the content with errors. Whenever a scene is returned, in either mode, the caller gets the diagnostics with it, which include the warnings.

SCN-68. Diagnostics beyond the limit `max_diagnostics` are dropped. `dropped` gives their number and the highest severity among them, and is `None` when none was dropped. `Strict` also fails when only a dropped diagnostic is an error.

SCN-61. The default is `Strict`, in the library and in the command-line tool. C++ OpenUSD opens a stage with a missing reference and reports it. A renderer that did the same would write a plausible image that lacks an object, and a researcher could use that image without noticing.

SCN-41. `read_scene` returns an `Error` for these failures, in both modes except where the table names `Strict`:

| `ErrorKind` | Condition |
| --- | --- |
| `Io` | The root file cannot be read |
| `InvalidPath` | The path of the root file is not valid UTF-8, which `openusd` requires |
| `Syntax` | The root file is malformed |
| `UnsupportedFormat` | The root file is not a USD file |
| `InvalidOptions` | An entry of `asset_roots` cannot be opened or is not a directory |
| `LimitExceeded` | A limit of Section 5.7 other than `max_diagnostics` was exceeded |
| `InvalidScene` | `Strict` found at least one diagnostic of severity `Error` |

SCN-62. The text of an `Error` about the root file names the file. Such an `Error` holds a diagnostic only when there is one, such as the diagnostic with the line and the column of a syntax error in a `.usda` file. The source of an `Error` holds the text of the underlying error, such as that of `openusd`, in a private type (SCN-3).

The `Display` text of errors and diagnostics escapes control characters, because names and paths from a file could otherwise send commands to the terminal. It also escapes the characters that change the direction of text, because a terminal could otherwise show a name in an order that differs from the file.

The reader cuts the message, the file, and the prim of a diagnostic at a fixed length each, because many diagnostics with long text from a scene could otherwise fill the memory. When the reader quotes a path, a value, or an attribute name from the scene in a message of its own, it cuts the quoted text after 1 KiB and adds three dots and the full length, so the reason stays readable. It cuts each name of a list on its own.

SCN-42. The reader does not catch a panic of `openusd` with `catch_unwind`. An application can be built with `panic = "abort"`, and ERR-5 of `docs/rust-coding-standards.md` forbids relying on unwinding. A panic is a defect that the mutation tests look for. An application that has to survive one, such as an editor, runs the reader in a separate process.

### 5.7. Limits

```rust
#[non_exhaustive]
pub struct Limits {
    pub max_file_bytes: u64,
    pub max_total_file_bytes: u64,
    pub max_scene_bytes: u64,
    pub max_prims: u32,
    pub max_instances: u32,
    pub max_depth: u32,
    pub max_diagnostics: u32,
}
```

SCN-43. The limits have these defaults, and a value equal to its limit is allowed. A caller can raise each one, and none can be switched off:

| Limit | Default | Counts |
| --- | --- | --- |
| `max_file_bytes` | 4 GiB | The size of one file |
| `max_total_file_bytes` | 16 GiB | The size of all files that the reader opens, with each file counted once. A file inside a `.usdz` package counts in addition to the package, because the reader copies it |
| `max_scene_bytes` | 8 GiB | The arrays of the resulting scene, the bytes of each image file once, the name of an image at each use, including on a dome light, and the texts in the materials: the names of materials, nodes, inputs, and outputs, the definitions, and the text values |
| `max_prims` | 10,000,000 | The prims that the walk visits |
| `max_instances` | 10,000,000 | The instances of the resulting scene and, as a separate count, the copies that the reader prepares inside prototypes. When the reader checks a point instancer against the limit, each copy that is not masked counts at least once, even if its prototype is empty |
| `max_depth` | 256 | Nested prims, nested point instancers, and the connections in a chain between material interfaces, each as a separate count |
| `max_diagnostics` | 1,000 | The diagnostics kept (SCN-68). This limit does not end the read |

SCN-63. The reader checks each count before it allocates memory for it, with checked arithmetic. These cases produce a diagnostic of the kind `InvalidData` and leave out the prim, with the exceptions below the list:

- A required array without a value, such as the points of a mesh or the `protoIndices` of a point instancer. An authored empty array is valid.
- An attribute that SCN-99 makes invalid.
- A value of the wrong type, unless Section 5.4 covers it.
- A negative count or index, or an index that is out of range.
- Counts whose sum differs from the number of indices, or overflows.
- A primvar whose length does not fit its interpolation.
- A number that is not finite, or that is outside the ranges of SCN-53 and not covered by Section 5.4.

The prim stays when the invalid attribute is `visibility` or one that the reader reads only for a warning, such as `subdivisionScheme` or `holeIndices`. An invalid subset of a mesh is left out alone, and the mesh stays. SCN-91 covers the copies of a point instancer, SCN-92 covers materials, and SCN-94 covers stage metadata.

The reader leaves the check of array lengths against their interpolation to `MeshBuilder::build`. It checks the sum of the face counts itself, although `build` does so too, because the result of `mesh_bytes` has no meaning when the sum is wrong. It checks the length of the `ids` of a point instancer only when a copy is masked, because the reader uses `ids` only for the mask.

SCN-64. `openusd` reports a cycle of references as a composition diagnostic and drops the reference that closes it. It also stops at 100 levels of composition arcs and reports that as a cycle. The reader maps both to the kind `Composition`, and its message names both causes.

## 6. Tests

The tests of the scene model and the reader need no GPU, so hosted CI runs them.

SCN-44. The tests have these layers:

| Layer | Oracle | What it catches |
| --- | --- | --- |
| Unit tests of the scene model | The invariants of Section 4 | Wrong triangulation, and invalid input that a constructor accepts |
| Property tests of edits | A simple model of the materials, objects, instances, lights, cameras, and metadata | A change that `Changes` omits, repeats, or puts in the wrong order, and a failed commit that alters the scene |
| Conformance tests of the reader | Stored summaries made with C++ OpenUSD | A wrong transform, default, binding, or composition result |
| Malformed files | The documented error kind, file, and position | A panic, a wrong kind, and a missing location |
| Mutation tests | The reader returns a value or an error, within limits on time and memory | A panic, an endless loop, and an allocation without a bound |
| Compile-time assertions | `Send` and `Sync` | A field that removes one of them |

SCN-45. A Python script reads each conformance scene with the package `usd-core` and writes the expected scene as JSON, which is committed. The script triangulates and flattens primvars itself, so it shares no code with the reader. The tests compare numbers within a tolerance.

SCN-70. The recipe `just update-usd-scenes` writes the JSON files and the binary forms of the scenes again, and it pins the version of `usd-core`. CI only compares, so it does not need Python bindings of USD.

SCN-46. Each conformance scene exists as `.usda`, `.usdc`, and `.usdz`, and is read at the default time and at a time code between two samples. The mutation tests use a fixed seed, so a failure repeats. A mutated file that caused a defect joins the malformed files.

## 7. Security Considerations

These risks remain after the measures of Sections 5.5 and 5.7:

- The limits of the reader do not cover the memory that parsing one file uses. An application that reads untrusted files has to limit the memory of its process.
- No limit of the reader can interrupt the composition of one prim.
- Another process can replace a file between the check of its path and its opening. The asset roots protect against a hostile scene file, but not against a hostile process that can write to them.

## 8. References

- [OPENUSD-RS] The crates `openusd` and `openusd-schemas`, version 0.9.0, <https://github.com/mxpv/openusd>.
- [USDLUX] OpenUSD, the schema UsdLux, classes `LightAPI`, `DomeLight`, and `DomeLight_1`, in the file `schemas/usdLux/schema.usda` of `openusd-schemas` 0.9.0, <https://github.com/mxpv/openusd>.
