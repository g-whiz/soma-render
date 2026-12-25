use std::fmt;
use std::iter::FusedIterator;

use super::table::{Entries, Table};
use super::{
    Camera, CameraId, Instance, InstanceId, Light, LightId, Material, MaterialId, Object, ObjectId,
    Revision, SceneEdit, SceneMetadata,
};
use crate::Result;

/// Everything that is rendered, at one point in time.
///
/// Read the items through the methods here, and change them through
/// [`Scene::edit`]. Each type of item has identifiers of its own, which count
/// up from 1 and are never assigned twice.
///
/// Every reference leads to an item: each instance names an object of the
/// scene, and each object names materials of the scene, one for each material
/// slot of its mesh.
///
/// A clone has the same items and identifiers. It shares the large arrays, and
/// copies the lists of items. It counts as another scene, so its [`Revision`]
/// never equals one of the original.
pub struct Scene {
    pub(super) metadata: SceneMetadata,
    pub(super) revision: Revision,
    pub(super) objects: Table<ObjectId, Object>,
    pub(super) instances: Table<InstanceId, Instance>,
    pub(super) materials: Table<MaterialId, Material>,
    pub(super) lights: Table<LightId, Light>,
    pub(super) cameras: Table<CameraId, Camera>,
}

impl Scene {
    /// Creates a scene without items.
    ///
    /// The [crate-level documentation](crate) has an example.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) when
    /// a number of the metadata is not finite or is outside the range that its
    /// field states.
    pub fn new(metadata: SceneMetadata) -> Result<Self> {
        metadata.check()?;
        Ok(Self {
            metadata,
            revision: Revision::new(),
            objects: Table::new(),
            instances: Table::new(),
            materials: Table::new(),
            lights: Table::new(),
            cameras: Table::new(),
        })
    }

    /// Returns the units, the up axis, and the time line.
    #[must_use]
    pub fn metadata(&self) -> &SceneMetadata {
        &self.metadata
    }

    /// Returns the current revision, which every commit that changes something
    /// replaces.
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.revision.clone()
    }

    /// Returns one object, or [`None`] when it does not exist.
    #[must_use]
    pub fn object(&self, id: ObjectId) -> Option<&Object> {
        self.objects.get(id)
    }

    /// Returns an iterator over the objects, in ascending order of the
    /// identifier.
    #[must_use]
    pub fn objects(&self) -> Objects<'_> {
        Objects(self.objects.iter())
    }

    /// Returns one instance, or [`None`] when it does not exist.
    #[must_use]
    pub fn instance(&self, id: InstanceId) -> Option<&Instance> {
        self.instances.get(id)
    }

    /// Returns an iterator over the instances, in ascending order of the
    /// identifier.
    #[must_use]
    pub fn instances(&self) -> Instances<'_> {
        Instances(self.instances.iter())
    }

    /// Returns one material, or [`None`] when it does not exist.
    #[must_use]
    pub fn material(&self, id: MaterialId) -> Option<&Material> {
        self.materials.get(id)
    }

    /// Returns an iterator over the materials, in ascending order of the
    /// identifier.
    #[must_use]
    pub fn materials(&self) -> Materials<'_> {
        Materials(self.materials.iter())
    }

    /// Returns one light, or [`None`] when it does not exist.
    #[must_use]
    pub fn light(&self, id: LightId) -> Option<&Light> {
        self.lights.get(id)
    }

    /// Returns an iterator over the lights, in ascending order of the
    /// identifier.
    #[must_use]
    pub fn lights(&self) -> Lights<'_> {
        Lights(self.lights.iter())
    }

    /// Returns one camera, or [`None`] when it does not exist.
    #[must_use]
    pub fn camera(&self, id: CameraId) -> Option<&Camera> {
        self.cameras.get(id)
    }

    /// Returns an iterator over the cameras, in ascending order of the
    /// identifier.
    #[must_use]
    pub fn cameras(&self) -> Cameras<'_> {
        Cameras(self.cameras.iter())
    }

    /// Starts a set of changes, which [`SceneEdit::commit`] applies.
    pub fn edit(&mut self) -> SceneEdit<'_> {
        SceneEdit::new(self)
    }
}

impl Clone for Scene {
    fn clone(&self) -> Self {
        let Self {
            metadata,
            revision: _,
            objects,
            instances,
            materials,
            lights,
            cameras,
        } = self;
        Self {
            metadata: *metadata,
            revision: Revision::new(),
            objects: objects.clone(),
            instances: instances.clone(),
            materials: materials.clone(),
            lights: lights.clone(),
            cameras: cameras.clone(),
        }
    }
}

impl fmt::Debug for Scene {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            metadata: _,
            revision,
            objects,
            instances,
            materials: _,
            lights: _,
            cameras: _,
        } = self;
        f.debug_struct("Scene")
            .field("revision", revision)
            .field("object_count", &objects.iter().len())
            .field("instance_count", &instances.iter().len())
            .finish_non_exhaustive()
    }
}

macro_rules! item_iterators {
    ($($(#[$attribute:meta])* $name:ident($id:ident, $item:ident),)*) => {
        $(
            $(#[$attribute])*
            #[derive(Clone)]
            pub struct $name<'a>(Entries<'a, $id, $item>);

            impl<'a> Iterator for $name<'a> {
                type Item = ($id, &'a $item);

                fn next(&mut self) -> Option<Self::Item> {
                    self.0.next()
                }

                fn size_hint(&self) -> (usize, Option<usize>) {
                    self.0.size_hint()
                }
            }

            impl DoubleEndedIterator for $name<'_> {
                fn next_back(&mut self) -> Option<Self::Item> {
                    self.0.next_back()
                }
            }

            impl ExactSizeIterator for $name<'_> {}

            impl FusedIterator for $name<'_> {}

            impl fmt::Debug for $name<'_> {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.debug_struct(stringify!($name))
                        .field("remaining", &self.0.len())
                        .finish_non_exhaustive()
                }
            }
        )*
    };
}

item_iterators! {
    /// An iterator over the objects of a scene, from [`Scene::objects`].
    Objects(ObjectId, Object),
    /// An iterator over the instances of a scene, from [`Scene::instances`].
    Instances(InstanceId, Instance),
    /// An iterator over the materials of a scene, from [`Scene::materials`].
    Materials(MaterialId, Material),
    /// An iterator over the lights of a scene, from [`Scene::lights`].
    Lights(LightId, Light),
    /// An iterator over the cameras of a scene, from [`Scene::cameras`].
    Cameras(CameraId, Camera),
}
