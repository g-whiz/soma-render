use std::fmt;
use std::sync::Arc;

use super::check::to_index;
use crate::math::{Vec2, Vec3, cross, dot};
use crate::{Error, ErrorKind, Result};

/// A surface made of triangles.
///
/// Create one with [`Mesh::builder`], which takes polygons and splits them.
/// Every index and every array length is valid, and every number is finite, so
/// code that receives a mesh need not check it. A clone shares the arrays.
///
/// Each triangle is counterclockwise when seen from its front.
#[derive(Clone, PartialEq)]
pub struct Mesh {
    points: Arc<[Vec3]>,
    triangles: Arc<[[u32; 3]]>,
    source_faces: Arc<[u32]>,
    normals: Option<VertexData<Vec3>>,
    uvs: Option<VertexData<Vec2>>,
    material_slots: MaterialSlots,
    sidedness: Sidedness,
    concave_face_count: usize,
}

/// The input of a [`Mesh`], from [`Mesh::builder`].
///
/// The methods only store what they get, and [`MeshBuilder::build`] checks it.
/// When a method is called twice, the second call replaces the first.
#[derive(Clone)]
#[must_use = "a builder makes no mesh until `build` is called"]
pub struct MeshBuilder {
    points: Vec<Vec3>,
    face_vertex_counts: Vec<u32>,
    face_vertex_indices: Vec<u32>,
    normals: Option<(Interpolation, Vec<Vec3>)>,
    uvs: Option<(Interpolation, Vec<Vec2>)>,
    face_materials: Option<(u32, Vec<u32>)>,
    winding: Winding,
    sidedness: Sidedness,
}

/// How the values given to a [`MeshBuilder`] spread over the surface.
///
/// A corner is one vertex of one face. Two faces that share a point have
/// separate corners there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a polygon mesh has no other elements that a value can belong to"
)]
pub enum Interpolation {
    /// One value for the whole mesh.
    Constant,
    /// One value for each face.
    PerFace,
    /// One value for each point.
    PerPoint,
    /// One value for each corner, in the order of the face vertex indices.
    PerCorner,
}

/// Values at the vertices of a [`Mesh`], such as normals.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a renderer needs a way to read each layout, and a mesh stores only these two"
)]
pub enum VertexData<T> {
    /// One value for each point.
    PerPoint(Arc<[T]>),
    /// Three values for each triangle, in the order of its vertices.
    PerCorner(Arc<[T]>),
}

/// The material slot of each triangle of a [`Mesh`].
///
/// A material slot is a position in the list of materials of an
/// [`Object`](super::Object).
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a mesh either has one slot or says which slot each triangle uses"
)]
pub enum MaterialSlots {
    /// The mesh has one slot, which every triangle uses.
    Single,
    /// Each triangle has a slot of its own.
    PerTriangle {
        /// The number of slots.
        count: u32,
        /// The slot of each triangle, which is less than `count`.
        slots: Arc<[u32]>,
    },
}

/// The order of the vertices of a face, seen from its front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a face can be traversed in only two directions"
)]
pub enum Winding {
    /// The vertices run counterclockwise.
    CounterClockwise,
    /// The vertices run clockwise.
    Clockwise,
}

/// Whether a surface has only a front or also a back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(clippy::exhaustive_enums, reason = "a surface has at most two sides")]
pub enum Sidedness {
    /// Only the front of each triangle is part of the surface.
    Single,
    /// Both sides of each triangle are part of the surface.
    Double,
}

impl Mesh {
    /// Starts a mesh from its points and its polygons.
    ///
    /// Each entry of `face_vertex_counts` is the number of corners of one face.
    /// `face_vertex_indices` holds the points of all faces, one face after the
    /// other. The mesh is single-sided and has counterclockwise faces, one
    /// material slot, no normals, and no texture coordinates, unless a method
    /// of the builder changes that.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::math::Vec3;
    /// use soma_render::scene::Mesh;
    ///
    /// let points = vec![
    ///     Vec3 { x: 0.0, y: 0.0, z: 0.0 },
    ///     Vec3 { x: 1.0, y: 0.0, z: 0.0 },
    ///     Vec3 { x: 1.0, y: 1.0, z: 0.0 },
    ///     Vec3 { x: 0.0, y: 1.0, z: 0.0 },
    /// ];
    /// let square = Mesh::builder(points, vec![4], vec![0, 1, 2, 3]).build()?;
    /// assert_eq!(square.triangles()[..], [[0, 1, 2], [0, 2, 3]]);
    /// assert_eq!(square.source_faces()[..], [0, 0]);
    /// # Ok::<(), soma_render::Error>(())
    /// ```
    pub fn builder(
        points: Vec<Vec3>,
        face_vertex_counts: Vec<u32>,
        face_vertex_indices: Vec<u32>,
    ) -> MeshBuilder {
        MeshBuilder {
            points,
            face_vertex_counts,
            face_vertex_indices,
            normals: None,
            uvs: None,
            face_materials: None,
            winding: Winding::CounterClockwise,
            sidedness: Sidedness::Single,
        }
    }

    /// Returns the positions of the points.
    #[must_use]
    pub fn points(&self) -> &Arc<[Vec3]> {
        &self.points
    }

    /// Returns the three points of each triangle, as indices into
    /// [`Mesh::points`].
    #[must_use]
    pub fn triangles(&self) -> &Arc<[[u32; 3]]> {
        &self.triangles
    }

    /// Returns the index of the polygon that each triangle comes from.
    #[must_use]
    pub fn source_faces(&self) -> &Arc<[u32]> {
        &self.source_faces
    }

    /// Returns the normals, which are directions that point out of the front of
    /// the surface.
    ///
    /// They have the length that the caller gave them, which need not be 1. A
    /// mesh without normals is shaded with the direction that each triangle
    /// faces.
    #[must_use]
    pub fn normals(&self) -> Option<&VertexData<Vec3>> {
        self.normals.as_ref()
    }

    /// Returns the UV coordinates, which are positions in a texture image.
    #[must_use]
    pub fn uvs(&self) -> Option<&VertexData<Vec2>> {
        self.uvs.as_ref()
    }

    /// Returns the material slot of each triangle.
    #[must_use]
    pub fn material_slots(&self) -> &MaterialSlots {
        &self.material_slots
    }

    /// Returns whether the surface has a back.
    #[must_use]
    pub fn sidedness(&self) -> Sidedness {
        self.sidedness
    }

    /// Returns the number of polygons with a concave corner.
    ///
    /// The triangles of such a polygon can cover the wrong area, so report a
    /// number above zero to the user. A corner is concave when the surface
    /// turns there against the direction that the polygon as a whole faces, by
    /// more than the rounding of the points explains. Points that are equal up to
    /// that rounding count as one corner. A polygon whose area adds up to zero
    /// faces nowhere and does not count.
    #[must_use]
    pub fn concave_face_count(&self) -> usize {
        self.concave_face_count
    }
}

impl fmt::Debug for Mesh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            points,
            triangles,
            source_faces: _,
            normals: _,
            uvs: _,
            material_slots: _,
            sidedness,
            concave_face_count: _,
        } = self;
        f.debug_struct("Mesh")
            .field("point_count", &points.len())
            .field("triangle_count", &triangles.len())
            .field("sidedness", sidedness)
            .finish_non_exhaustive()
    }
}

impl MaterialSlots {
    pub(super) fn count(&self) -> u32 {
        match self {
            Self::Single => 1,
            Self::PerTriangle { count, slots: _ } => *count,
        }
    }
}

impl MeshBuilder {
    /// Sets the normals, whose length is kept.
    ///
    /// Use this for a surface that has to look smooth. Each normal points out of
    /// the front of the surface, whatever the winding is.
    pub fn normals(mut self, interpolation: Interpolation, values: Vec<Vec3>) -> Self {
        self.normals = Some((interpolation, values));
        self
    }

    /// Sets the UV coordinates, which are positions in a texture image.
    pub fn uvs(mut self, interpolation: Interpolation, values: Vec<Vec2>) -> Self {
        self.uvs = Some((interpolation, values));
        self
    }

    /// Sets the number of material slots and the slot of each face.
    ///
    /// Use this for a mesh whose faces have different materials.
    pub fn face_materials(mut self, slot_count: u32, slots: Vec<u32>) -> Self {
        self.face_materials = Some((slot_count, slots));
        self
    }

    /// Sets the order in which the faces list their vertices.
    pub fn winding(mut self, winding: Winding) -> Self {
        self.winding = winding;
        self
    }

    /// Sets whether the surface has a back.
    pub fn sidedness(mut self, sidedness: Sidedness) -> Self {
        self.sidedness = sidedness;
        self
    }

    /// Returns the size in bytes of the arrays of the [`Mesh`] that
    /// [`MeshBuilder::build`] makes from this input.
    ///
    /// Use this to check a limit on memory first, because a small input can
    /// make a large mesh. For input that `build` rejects, the number has no
    /// meaning.
    #[must_use]
    pub fn mesh_bytes(&self) -> u64 {
        let triangles: u64 = self
            .face_vertex_counts
            .iter()
            .map(|&count| u64::from(count.saturating_sub(2)))
            .sum();
        let points = to_u64(self.points.len());
        let vertices = |interpolation| match interpolation {
            Interpolation::Constant | Interpolation::PerPoint => points,
            Interpolation::PerFace | Interpolation::PerCorner => triangles.saturating_mul(3),
        };
        let normals = self.normals.as_ref();
        let uvs = self.uvs.as_ref();
        let slots = self.face_materials.as_ref();
        [
            bytes_of::<Vec3>(points),
            bytes_of::<[u32; 3]>(triangles),
            bytes_of::<u32>(triangles),
            bytes_of::<Vec3>(normals.map_or(0, |&(interpolation, _)| vertices(interpolation))),
            bytes_of::<Vec2>(uvs.map_or(0, |&(interpolation, _)| vertices(interpolation))),
            bytes_of::<u32>(slots.map_or(0, |_| triangles)),
        ]
        .into_iter()
        .fold(0, u64::saturating_add)
    }

    /// Checks the input and splits the faces into triangles.
    ///
    /// A face with `n` corners becomes `n - 2` triangles that all start at its
    /// first corner. A face with fewer than three corners becomes no triangle.
    /// The example of [`Mesh::builder`] shows a call.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidTopology`] in these cases:
    ///
    /// - The face vertex counts do not add up to the number of face vertex
    ///   indices.
    /// - A face vertex index names no point.
    /// - The number of normals, UV coordinates, or material slots does not
    ///   match the interpolation or the number of faces.
    /// - A material slot is not less than the number of slots.
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a point, a normal, or a UV
    /// coordinate is not finite.
    ///
    /// Returns [`ErrorKind::TooLarge`] when the number of points, faces, or
    /// triangles does not fit in a [`u32`].
    pub fn build(self) -> Result<Mesh> {
        let Self {
            points,
            face_vertex_counts,
            face_vertex_indices: indices,
            normals,
            uvs,
            face_materials,
            winding,
            sidedness,
        } = self;
        let faces = Faces::new(points.len(), &face_vertex_counts, indices.len(), winding)?;
        if let Some(position) = indices.iter().position(|&i| i >= faces.point_count) {
            return Err(topology_error(format!(
                "face vertex {position} names point {} of {}",
                indices[position], faces.point_count
            )));
        }
        check_finite("point", &points, Vec3::is_finite)?;

        let material_slots = match face_materials {
            Some((count, slots)) => faces.expand_slots(count, &slots)?,
            None => MaterialSlots::Single,
        };
        let normals = normals
            .map(|(interpolation, values)| {
                check_finite("normal", &values, Vec3::is_finite)?;
                faces.expand("normals", interpolation, values)
            })
            .transpose()?;
        let uvs = uvs
            .map(|(interpolation, values)| {
                check_finite("UV coordinate", &values, Vec2::is_finite)?;
                faces.expand("UV coordinates", interpolation, values)
            })
            .transpose()?;

        Ok(Mesh {
            concave_face_count: faces.count_concave(&points, &indices),
            triangles: faces.map_triangles(|_, corners| corners.map(|corner| indices[corner])),
            source_faces: faces.map_triangles(|face, _| face),
            normals,
            uvs,
            material_slots,
            sidedness,
            points: points.into(),
        })
    }
}

impl fmt::Debug for MeshBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            points,
            face_vertex_counts,
            face_vertex_indices: _,
            normals: _,
            uvs: _,
            face_materials: _,
            winding: _,
            sidedness: _,
        } = self;
        f.debug_struct("MeshBuilder")
            .field("point_count", &points.len())
            .field("face_count", &face_vertex_counts.len())
            .finish_non_exhaustive()
    }
}

struct Faces<'a> {
    counts: &'a [u32],
    point_count: u32,
    face_count: u32,
    corner_count: usize,
    triangle_count: usize,
    winding: Winding,
}

impl<'a> Faces<'a> {
    fn new(
        point_count: usize,
        counts: &'a [u32],
        corner_count: usize,
        winding: Winding,
    ) -> Result<Self> {
        let point_count = to_u32("points", point_count)?;
        let face_count = to_u32("faces", counts.len())?;
        let total: u64 = counts.iter().map(|&count| u64::from(count)).sum();
        if u64::try_from(corner_count) != Ok(total) {
            return Err(topology_error(format!(
                "the faces have {total} vertices, but there are {corner_count} indices"
            )));
        }
        let triangle_count = counts
            .iter()
            .map(|&count| to_index(count.saturating_sub(2)))
            .sum();
        to_u32("triangles", triangle_count)?;
        Ok(Self {
            counts,
            point_count,
            face_count,
            corner_count,
            triangle_count,
            winding,
        })
    }

    fn corner_ranges(&self) -> impl Iterator<Item = (u32, usize, usize)> {
        let mut end = 0;
        (0..self.face_count)
            .zip(self.counts)
            .map(move |(face, &count)| {
                let start = end;
                end += to_index(count);
                (face, start, end)
            })
    }

    fn triangles(&self) -> impl Iterator<Item = (u32, [usize; 3])> {
        self.corner_ranges().flat_map(move |(face, start, end)| {
            (start + 2..end).map(move |last| {
                let corners = match self.winding {
                    Winding::CounterClockwise => [start, last - 1, last],
                    Winding::Clockwise => [start, last, last - 1],
                };
                (face, corners)
            })
        })
    }

    fn map_triangles<T>(&self, value: impl Fn(u32, [usize; 3]) -> T) -> Arc<[T]> {
        let values = self.triangles().map(|(face, corners)| value(face, corners));
        collect_exact(self.triangle_count, values)
    }

    fn map_corners<T>(&self, value: impl Fn(u32, usize) -> T) -> Arc<[T]> {
        let values = self
            .triangles()
            .flat_map(|(face, corners)| corners.map(|corner| value(face, corner)));
        collect_exact(self.triangle_count * 3, values)
    }

    fn expand<T: Copy>(
        &self,
        name: &str,
        interpolation: Interpolation,
        values: Vec<T>,
    ) -> Result<VertexData<T>> {
        let expected = match interpolation {
            Interpolation::Constant => 1,
            Interpolation::PerFace => self.counts.len(),
            Interpolation::PerPoint => to_index(self.point_count),
            Interpolation::PerCorner => self.corner_count,
        };
        if values.len() != expected {
            return Err(topology_error(format!(
                "there are {} {name} instead of {expected}",
                values.len()
            )));
        }
        Ok(match interpolation {
            Interpolation::Constant => {
                let count = to_index(self.point_count);
                VertexData::PerPoint(std::iter::repeat_n(values[0], count).collect())
            }
            Interpolation::PerFace => {
                VertexData::PerCorner(self.map_corners(|face, _| values[to_index(face)]))
            }
            Interpolation::PerPoint => VertexData::PerPoint(values.into()),
            Interpolation::PerCorner => {
                VertexData::PerCorner(self.map_corners(|_, corner| values[corner]))
            }
        })
    }

    fn expand_slots(&self, count: u32, slots: &[u32]) -> Result<MaterialSlots> {
        if slots.len() != self.counts.len() {
            return Err(topology_error(format!(
                "there are {} material slots for {} faces",
                slots.len(),
                self.face_count
            )));
        }
        if let Some(face) = slots.iter().position(|&slot| slot >= count) {
            return Err(topology_error(format!(
                "face {face} has material slot {} of {count}",
                slots[face]
            )));
        }
        Ok(MaterialSlots::PerTriangle {
            count,
            slots: self.map_triangles(|face, _| slots[to_index(face)]),
        })
    }

    fn count_concave(&self, points: &[Vec3], indices: &[u32]) -> usize {
        let mut corners = Vec::new();
        self.corner_ranges()
            .filter(|&(_, start, end)| {
                let face = &indices[start..end];
                face.len() > 3 && has_concave_corner(points, face, &mut corners)
            })
            .count()
    }
}

fn has_concave_corner(points: &[Vec3], face: &[u32], corners: &mut Vec<[f64; 3]>) -> bool {
    let positions = || face.iter().map(|&index| points[to_index(index)].to_f64());
    let largest = positions()
        .flatten()
        .fold(0.0, |largest: f64, component| largest.max(component.abs()));
    let rounding_error = CONCAVE_TOLERANCE * largest;
    collect_distinct(positions(), rounding_error, corners);
    let count = corners.len();
    if count < 4 {
        return false;
    }

    let edge = |from: usize| subtract(corners[(from + 1) % count], corners[from % count]);
    let mut normal = [0.0; 3];
    for corner in 1..count - 1 {
        let area = cross(subtract(corners[corner], corners[0]), edge(corner));
        for (sum, part) in normal.iter_mut().zip(area) {
            *sum += part;
        }
    }
    let tolerance = rounding_error * length(normal);
    (0..count).any(|corner| {
        let (before, after) = (edge(corner), edge(corner + 1));
        let turn = dot(cross(before, after), normal);
        turn < 0.0 && -turn > tolerance * (length(before) + length(after))
    })
}

fn collect_distinct(
    positions: impl Iterator<Item = [f64; 3]>,
    rounding_error: f64,
    corners: &mut Vec<[f64; 3]>,
) {
    let is_distinct = |a, b| length(subtract(a, b)) > rounding_error;
    corners.clear();
    for position in positions {
        if corners
            .last()
            .is_none_or(|&last| is_distinct(last, position))
        {
            corners.push(position);
        }
    }
    while let [first, .., last] = corners[..]
        && !is_distinct(first, last)
    {
        corners.pop();
    }
}

fn length(vector: [f64; 3]) -> f64 {
    dot(vector, vector).sqrt()
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    #[cfg(test)]
    tests::SUBTRACTIONS.set(tests::SUBTRACTIONS.get() + 1);
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[expect(
    clippy::expect_used,
    reason = "every caller passes one value for each triangle or for each corner of a triangle"
)]
fn collect_exact<T>(count: usize, mut values: impl Iterator<Item = T>) -> Arc<[T]> {
    let array = (0..count)
        .map(|_| values.next().expect(WRONG_COUNT))
        .collect();
    assert!(values.next().is_none(), "{WRONG_COUNT}");
    array
}

fn check_finite<T: Copy>(name: &str, values: &[T], is_finite: fn(T) -> bool) -> Result<()> {
    match values.iter().position(|&value| !is_finite(value)) {
        Some(index) => Err(Error::new(
            ErrorKind::InvalidValue,
            OPERATION,
            format!("{name} {index} is not finite"),
        )),
        None => Ok(()),
    }
}

const OPERATION: &str = "build mesh";

const WRONG_COUNT: &str =
    "internal error: a mesh has one value for each triangle or for each corner of a triangle";
const CONCAVE_TOLERANCE: f64 = 4.0 * f32::EPSILON as f64;

fn topology_error(problem: String) -> Error {
    Error::new(ErrorKind::InvalidTopology, OPERATION, problem)
}

fn to_u64(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

fn bytes_of<T>(count: u64) -> u64 {
    count.saturating_mul(to_u64(size_of::<T>()))
}

fn to_u32(name: &str, count: usize) -> Result<u32> {
    if let Ok(count) = u32::try_from(count) {
        return Ok(count);
    }
    let problem = format!("the number of {name}, {count}, does not fit in 32 bits");
    Err(Error::new(ErrorKind::TooLarge, OPERATION, problem))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{
        Faces, Interpolation, MaterialSlots, Mesh, MeshBuilder, Sidedness, VertexData, Winding,
        to_u32,
    };
    use crate::ErrorKind;
    use crate::math::{Vec2, Vec3};

    thread_local! {
        pub(super) static SUBTRACTIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn point(x: f32, y: f32) -> Vec3 {
        Vec3 { x, y, z: 0.0 }
    }

    fn uv(x: f32) -> Vec2 {
        Vec2 { x, y: 0.0 }
    }

    fn square_and_triangle() -> MeshBuilder {
        let points = vec![
            point(0.0, 0.0),
            point(1.0, 0.0),
            point(1.0, 1.0),
            point(0.0, 1.0),
            point(2.0, 0.5),
        ];
        Mesh::builder(points, vec![4, 3], vec![0, 1, 2, 3, 1, 4, 2])
    }

    fn polygon(points: &[(f32, f32)]) -> MeshBuilder {
        let count = u32::try_from(points.len()).unwrap();
        let points = points.iter().map(|&(x, y)| point(x, y)).collect();
        Mesh::builder(points, vec![count], (0..count).collect())
    }

    fn kind(builder: MeshBuilder) -> Option<ErrorKind> {
        builder.build().err().map(|error| error.kind())
    }

    fn corner_uvs(builder: MeshBuilder) -> Vec<f32> {
        match builder.build().unwrap().uvs() {
            Some(VertexData::PerCorner(values)) => values.iter().map(|value| value.x).collect(),
            other => panic!("expected corner data, got {other:?}"),
        }
    }

    #[test]
    fn build_splits_faces_from_the_first_corner() {
        let mesh = square_and_triangle().build().unwrap();
        assert_eq!(mesh.triangles()[..], [[0, 1, 2], [0, 2, 3], [1, 4, 2]]);
        assert_eq!(mesh.source_faces()[..], [0, 0, 1]);
        assert_eq!(mesh.points().len(), 5);
        assert_eq!(mesh.concave_face_count(), 0);
    }

    #[test]
    fn build_uses_the_documented_defaults() {
        let mesh = square_and_triangle().build().unwrap();
        assert_eq!(mesh.normals(), None);
        assert_eq!(mesh.uvs(), None);
        assert_eq!(mesh.material_slots(), &MaterialSlots::Single);
        assert_eq!(mesh.sidedness(), Sidedness::Single);
    }

    #[test]
    fn build_reverses_clockwise_faces_with_their_corner_data() {
        let builder = square_and_triangle().winding(Winding::Clockwise);
        let mesh = builder.clone().build().unwrap();
        assert_eq!(mesh.triangles()[..], [[0, 2, 1], [0, 3, 2], [1, 2, 4]]);

        let values = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(uv).to_vec();
        assert_eq!(
            corner_uvs(builder.uvs(Interpolation::PerCorner, values)),
            [0.0, 2.0, 1.0, 0.0, 3.0, 2.0, 4.0, 6.0, 5.0]
        );
    }

    #[test]
    fn build_expands_each_interpolation() {
        let uvs = |interpolation, values: &[f32]| {
            let values = values.iter().map(|&value| uv(value)).collect();
            square_and_triangle().uvs(interpolation, values)
        };
        let mesh = uvs(Interpolation::Constant, &[7.0]).build().unwrap();
        let expected = VertexData::PerPoint([uv(7.0); 5].into());
        assert_eq!(mesh.uvs(), Some(&expected));
        assert_eq!(
            corner_uvs(uvs(Interpolation::PerFace, &[1.0, 2.0])),
            [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0]
        );
        assert_eq!(
            corner_uvs(uvs(
                Interpolation::PerCorner,
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
            )),
            [0.0, 1.0, 2.0, 0.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
        let mesh = uvs(Interpolation::PerPoint, &[0.0, 1.0, 2.0, 3.0, 4.0])
            .build()
            .unwrap();
        let expected = [0.0, 1.0, 2.0, 3.0, 4.0].map(uv);
        assert_eq!(mesh.uvs(), Some(&VertexData::PerPoint(expected.into())));
    }

    #[test]
    fn build_rejects_a_wrong_number_of_values() {
        for (interpolation, count) in [
            (Interpolation::Constant, 1),
            (Interpolation::PerFace, 2),
            (Interpolation::PerPoint, 5),
            (Interpolation::PerCorner, 7),
        ] {
            for wrong in [count - 1, count + 1] {
                let uvs = square_and_triangle().uvs(interpolation, vec![uv(0.0); wrong]);
                assert_eq!(kind(uvs), Some(ErrorKind::InvalidTopology));
                let normals =
                    square_and_triangle().normals(interpolation, vec![point(0.0, 1.0); wrong]);
                assert_eq!(kind(normals), Some(ErrorKind::InvalidTopology));
            }
        }
    }

    #[test]
    fn build_keeps_the_length_of_normals() {
        let normals = vec![point(0.0, 3.0); 5];
        let mesh = square_and_triangle()
            .normals(Interpolation::PerPoint, normals.clone())
            .build()
            .unwrap();
        assert_eq!(mesh.normals(), Some(&VertexData::PerPoint(normals.into())));
    }

    #[test]
    fn build_rejects_counts_that_do_not_match_the_indices() {
        for counts in [vec![4], vec![4, 4], vec![u32::MAX, u32::MAX]] {
            let builder = Mesh::builder(vec![point(0.0, 0.0)], counts, vec![0; 7]);
            assert_eq!(kind(builder), Some(ErrorKind::InvalidTopology));
        }
    }

    #[test]
    fn build_rejects_an_index_that_names_no_point() {
        let points = vec![point(0.0, 0.0); 3];
        let triangle = Mesh::builder(points.clone(), vec![3], vec![0, 1, 3]);
        assert_eq!(kind(triangle), Some(ErrorKind::InvalidTopology));
        let edge = Mesh::builder(points, vec![2], vec![0, 3]);
        assert_eq!(kind(edge), Some(ErrorKind::InvalidTopology));
    }

    #[test]
    fn build_rejects_non_finite_numbers() {
        let bad_point = Mesh::builder(vec![point(f32::NAN, 0.0)], vec![], vec![]);
        assert_eq!(kind(bad_point), Some(ErrorKind::InvalidValue));
        let bad_normal =
            square_and_triangle().normals(Interpolation::Constant, vec![point(0.0, f32::INFINITY)]);
        assert_eq!(kind(bad_normal), Some(ErrorKind::InvalidValue));
        let bad_uv = square_and_triangle().uvs(Interpolation::Constant, vec![uv(f32::NAN)]);
        assert_eq!(kind(bad_uv), Some(ErrorKind::InvalidValue));
    }

    #[test]
    fn build_expands_material_slots() {
        let mesh = square_and_triangle()
            .face_materials(3, vec![2, 0])
            .build()
            .unwrap();
        let expected = MaterialSlots::PerTriangle {
            count: 3,
            slots: [2, 2, 0].into(),
        };
        assert_eq!(mesh.material_slots(), &expected);
    }

    #[test]
    fn build_rejects_invalid_material_slots() {
        for (count, slots) in [(2, vec![0]), (2, vec![0, 2]), (0, vec![0, 0])] {
            let builder = square_and_triangle().face_materials(count, slots);
            assert_eq!(kind(builder), Some(ErrorKind::InvalidTopology));
        }
    }

    #[test]
    fn build_drops_faces_with_fewer_than_three_corners() {
        let points = vec![point(0.0, 0.0), point(1.0, 0.0), point(0.0, 1.0)];
        let mesh = Mesh::builder(points, vec![0, 1, 2, 3], vec![0, 0, 1, 0, 1, 2])
            .uvs(
                Interpolation::PerFace,
                vec![uv(0.0), uv(1.0), uv(2.0), uv(3.0)],
            )
            .build()
            .unwrap();
        assert_eq!(mesh.triangles()[..], [[0, 1, 2]]);
        assert_eq!(mesh.source_faces()[..], [3]);
        let expected = VertexData::PerCorner([uv(3.0); 3].into());
        assert_eq!(mesh.uvs(), Some(&expected));
        assert_eq!(mesh.concave_face_count(), 0);
    }

    #[test]
    fn mesh_bytes_is_the_size_of_the_arrays_that_build_makes() {
        fn vertex_bytes<T>(data: Option<&VertexData<T>>) -> usize {
            data.map_or(0, |data| match data {
                VertexData::PerPoint(values) | VertexData::PerCorner(values) => {
                    size_of_val(&**values)
                }
            })
        }
        let normal = point(0.0, 0.0);
        let normal = Vec3 { z: 1.0, ..normal };
        for (interpolation, count) in [
            (Interpolation::Constant, 1),
            (Interpolation::PerFace, 2),
            (Interpolation::PerPoint, 5),
            (Interpolation::PerCorner, 7),
        ] {
            let builder = square_and_triangle();
            let builders = [
                builder.clone().normals(interpolation, vec![normal; count]),
                builder.clone().uvs(interpolation, vec![uv(0.0); count]),
                builder.face_materials(2, vec![0, 1]),
            ];
            for builder in builders {
                let expected = builder.mesh_bytes();
                let mesh = builder.build().unwrap();
                let slots = match mesh.material_slots() {
                    MaterialSlots::Single => 0,
                    MaterialSlots::PerTriangle { count: _, slots } => size_of_val(&**slots),
                };
                let found = size_of_val(&**mesh.points())
                    + size_of_val(&**mesh.triangles())
                    + size_of_val(&**mesh.source_faces())
                    + vertex_bytes(mesh.normals())
                    + vertex_bytes(mesh.uvs())
                    + slots;
                assert_eq!(u64::try_from(found).unwrap(), expected);
            }
        }
    }

    #[test]
    fn build_accepts_an_empty_mesh() {
        let mesh = Mesh::builder(vec![], vec![], vec![]).build().unwrap();
        assert!(mesh.triangles().is_empty());
    }

    #[test]
    fn build_counts_concave_faces_in_each_winding_and_rotation() {
        let arrow = [(0.0, 0.0), (4.0, 0.0), (1.0, 1.0), (0.0, 4.0)];
        for rotation in 0..4 {
            let mut points = arrow;
            points.rotate_left(rotation);
            assert_eq!(polygon(&points).build().unwrap().concave_face_count(), 1);
            points.reverse();
            let reversed = polygon(&points).winding(Winding::Clockwise);
            assert_eq!(reversed.build().unwrap().concave_face_count(), 1);
        }
    }

    fn rotated_grid(dent: f32) -> Mesh {
        const OUTLINE: [(u16, u16); 8] = [
            (0, 0),
            (1, 0),
            (3, 0),
            (3, 2),
            (3, 3),
            (1, 3),
            (0, 3),
            (0, 1),
        ];
        let rotate = |x: f32, y: f32| {
            let (sin, cos) = 0.7_f32.sin_cos();
            let (y, z) = (y * cos, y * sin);
            Vec3 {
                x: x * cos - y * sin + 10.0,
                y: x * sin + y * cos - 20.0,
                z,
            }
        };
        let cells = (0..50_u16).flat_map(|row| (0..50_u16).map(move |column| (column, row)));
        let points: Vec<Vec3> = cells
            .flat_map(|(column, row)| {
                OUTLINE.map(|(x, y)| {
                    let inward = if (x, y) == (1, 0) { dent } else { 0.0 };
                    rotate(
                        f32::from(3 * column + x) * 0.1,
                        (f32::from(3 * row + y) + inward) * 0.1,
                    )
                })
            })
            .collect();
        let count = u32::try_from(points.len()).unwrap();
        Mesh::builder(points, vec![8; 2500], (0..count).collect())
            .build()
            .unwrap()
    }

    #[test]
    fn build_ignores_corners_that_are_straight_up_to_rounding() {
        assert_eq!(rotated_grid(0.0).concave_face_count(), 0);
    }

    #[test]
    fn build_counts_shallow_concave_corners() {
        assert_eq!(rotated_grid(0.01).concave_face_count(), 2500);
    }

    #[test]
    fn build_finds_a_concave_corner_among_repeated_points() {
        let arrow = [(-2.0, -2.0), (0.0, -1.0), (2.0, -2.0), (0.0, 2.0)];
        for repeated in 0..4 {
            for copies in 1..4 {
                let (x, y) = arrow[repeated];
                let near = (x + 5.0e-7, y + 5.0e-7);
                assert!(near.0 > x && near.1 > y);
                for copy in [(x, y), near] {
                    let mut face = arrow.to_vec();
                    face.splice(repeated..repeated, vec![copy; copies]);
                    for _ in 0..face.len() {
                        face.rotate_left(1);
                        let mesh = polygon(&face).build().unwrap();
                        assert_eq!(mesh.concave_face_count(), 1, "{face:?}");
                        let reversed: Vec<(f32, f32)> = face.iter().rev().copied().collect();
                        let clockwise = polygon(&reversed).winding(Winding::Clockwise);
                        assert_eq!(clockwise.build().unwrap().concave_face_count(), 1);
                    }
                }
            }
        }
    }

    #[test]
    fn build_merges_points_up_to_the_rounding_of_large_coordinates() {
        let face = [
            (-200.0, -200.0),
            (0.0, -100.0),
            (0.25, -100.0),
            (200.0, -200.0),
            (0.0, 200.0),
        ]
        .map(|(x, y)| (x + 1.0e6, y + 1.0e6));
        assert_eq!(polygon(&face).build().unwrap().concave_face_count(), 1);
    }

    #[test]
    fn build_ignores_repeated_points_in_convex_faces() {
        let square = [(0.0, 0.0), (0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for rotation in 0..square.len() {
            let mut face = square;
            face.rotate_left(rotation);
            assert_eq!(polygon(&face).build().unwrap().concave_face_count(), 0);
        }
        let single_point = [(1.0, 1.0); 5];
        let mesh = polygon(&single_point).build().unwrap();
        assert_eq!(mesh.concave_face_count(), 0);
    }

    #[test]
    fn build_checks_a_large_face_with_linear_work() {
        const STEP: f32 = 0.75;
        const CORNER: f32 = 1.0e6;
        const STEPS: u16 = 2000;
        const SUBTRACTIONS_PER_CORNER: usize = 8;
        let mut face: Vec<(f32, f32)> = (0..STEPS)
            .flat_map(|step| {
                let position = CORNER + f32::from(step) * STEP;
                [(position, position), (position + STEP, position)]
            })
            .collect();
        let end = CORNER + f32::from(STEPS) * STEP;
        face.extend([(end, end), (CORNER, end)]);

        let mut faces = vec![face.clone()];
        for repeated in [0, face.len() / 2, face.len() - 1] {
            let mut longer = face.clone();
            longer.splice(repeated..repeated, vec![face[repeated]; usize::from(STEPS)]);
            faces.push(longer);
        }

        for face in faces {
            SUBTRACTIONS.set(0);
            let mesh = polygon(&face).build().unwrap();
            let subtractions = SUBTRACTIONS.get();
            println!("{} corners, {subtractions} subtractions", face.len());
            assert_eq!(mesh.concave_face_count(), 0);
            assert!(subtractions >= face.len());
            assert!(subtractions <= SUBTRACTIONS_PER_CORNER * face.len());
        }
    }

    #[test]
    fn build_keeps_the_sidedness() {
        let builder = square_and_triangle().sidedness(Sidedness::Double);
        assert_eq!(builder.build().unwrap().sidedness(), Sidedness::Double);
    }

    #[test]
    fn build_keeps_the_triangles_of_degenerate_faces() {
        let line = [(0.0, 0.0), (3.0, 0.0), (1.0, 0.0), (2.0, 0.0)];
        let bow_tie = [(0.0, 0.0), (1.0, 1.0), (1.0, 0.0), (0.0, 1.0)];
        for points in [line, bow_tie] {
            let mesh = polygon(&points).build().unwrap();
            assert_eq!(mesh.triangles().len(), 2);
            assert_eq!(mesh.concave_face_count(), 0);
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn counts_above_32_bits_are_too_large() {
        let largest = usize::try_from(u32::MAX).unwrap();
        assert_eq!(to_u32("points", largest).unwrap(), u32::MAX);
        let error = to_u32("points", largest + 1).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TooLarge);

        let winding = Winding::CounterClockwise;
        let too_many_points = Faces::new(largest + 1, &[], 0, winding).err().unwrap();
        assert_eq!(too_many_points.kind(), ErrorKind::TooLarge);
        let counts = [u32::MAX, 5];
        let too_many_triangles = Faces::new(1, &counts, largest + 5, winding).err().unwrap();
        assert_eq!(too_many_triangles.kind(), ErrorKind::TooLarge);
    }
}
