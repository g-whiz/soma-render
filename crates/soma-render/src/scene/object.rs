use std::sync::Arc;

use super::{MaterialId, Mesh, ObjectId, Transform};

/// A mesh with its materials, in its own coordinate space.
///
/// An object is not visible by itself. Each [`Instance`] places it in the world
/// once. Two objects can share the arrays of one mesh, because a clone of a
/// [`Mesh`] copies no array, and still have different materials.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Object {
    /// The name, which is for people and need not be unique.
    pub name: Arc<str>,
    /// The triangles of the object.
    pub mesh: Mesh,
    /// One entry for each material slot of the mesh, where [`None`] selects the
    /// default material of the renderer.
    pub materials: Vec<Option<MaterialId>>,
}

/// One placement of an [`Object`] in the world.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers and scene readers construct this record with a literal"
)]
pub struct Instance {
    /// The name, which is for people and need not be unique. The copies that
    /// one source makes can share the text by cloning the [`Arc`].
    pub name: Arc<str>,
    /// The index of the copy, when one source makes many copies with one name.
    pub element: Option<u32>,
    /// The object that this instance places.
    pub object: ObjectId,
    /// The transform from the space of the object to the space of the world.
    pub transform: Transform,
    /// Whether the renderer draws the instance.
    pub visibility: Visibility,
}

/// Whether the renderer draws an [`Instance`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "an instance either is drawn or is not"
)]
pub enum Visibility {
    /// The instance is drawn.
    Visible,
    /// The instance stays in the scene and is not drawn.
    Hidden,
}

#[cfg(test)]
mod tests {
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn stored_instance_takes_at_most_two_cache_lines() {
        assert!(size_of::<Option<super::Instance>>() <= 128);
    }
}
