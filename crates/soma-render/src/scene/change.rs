use std::fmt;
use std::iter::{Copied, FusedIterator};
use std::slice;
use std::sync::Arc;

use super::{CameraId, InstanceId, LightId, MaterialId, ObjectId};

/// A state of one [`Scene`](super::Scene), for comparison with another state.
///
/// Two revisions are equal only when they come from the same scene with no
/// change in between. A clone of a scene counts as another scene.
#[derive(Clone)]
pub struct Revision {
    number: u64,
    scene: Arc<()>,
}

impl Revision {
    pub(super) fn new() -> Self {
        Self {
            number: 0,
            scene: Arc::new(()),
        }
    }

    pub(super) fn next(&self) -> Self {
        Self {
            number: self.number + 1,
            scene: Arc::clone(&self.scene),
        }
    }
}

impl PartialEq for Revision {
    fn eq(&self, other: &Self) -> bool {
        let Self { number, scene } = self;
        Arc::ptr_eq(scene, &other.scene) && *number == other.number
    }
}

impl Eq for Revision {}

impl fmt::Debug for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { number, scene: _ } = self;
        f.debug_struct("Revision")
            .field("number", number)
            .finish_non_exhaustive()
    }
}

/// The net effect of one [`SceneEdit::commit`](super::SceneEdit::commit).
///
/// Use this to update data that was made from the scene, such as buffers on the
/// GPU. When the revision of that data differs from [`Changes::from`], a commit
/// was missed or the data belongs to another scene, so rebuild the data from
/// the whole scene.
///
/// # Examples
///
/// ```
/// use soma_render::scene::{Change, Changes, Revision};
///
/// fn must_rebuild(built_from: &Revision, changes: &Changes) -> bool {
///     *built_from != changes.from()
/// }
///
/// fn count_moved(changes: &Changes) -> usize {
///     changes
///         .iter()
///         .filter(|change| matches!(change, Change::InstanceMoved(_)))
///         .count()
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Changes {
    from: Revision,
    to: Revision,
    list: Vec<Change>,
}

impl Changes {
    pub(super) fn new(from: Revision, to: Revision, list: Vec<Change>) -> Self {
        Self { from, to, list }
    }

    /// Returns the revision of the scene before the commit.
    #[must_use]
    pub fn from(&self) -> Revision {
        self.from.clone()
    }

    /// Returns the revision of the scene after the commit.
    ///
    /// It equals [`Changes::from`] when the commit changed nothing.
    #[must_use]
    pub fn to(&self) -> Revision {
        self.to.clone()
    }

    /// Returns an iterator over the changes, each of which appears once.
    ///
    /// The metadata comes first, and then materials, objects, instances,
    /// lights, and cameras, each in ascending order of the identifier.
    #[must_use]
    pub fn iter(&self) -> Iter<'_> {
        Iter {
            changes: self.list.iter().copied(),
        }
    }
}

impl<'a> IntoIterator for &'a Changes {
    type Item = Change;
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

/// An iterator over [`Changes`], from [`Changes::iter`].
#[derive(Clone, Debug)]
pub struct Iter<'a> {
    changes: Copied<slice::Iter<'a, Change>>,
}

impl Iterator for Iter<'_> {
    type Item = Change;

    fn next(&mut self) -> Option<Change> {
        self.changes.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.changes.size_hint()
    }
}

impl DoubleEndedIterator for Iter<'_> {
    fn next_back(&mut self) -> Option<Change> {
        self.changes.next_back()
    }
}

impl ExactSizeIterator for Iter<'_> {}

impl FusedIterator for Iter<'_> {}

/// One difference between a scene before and after a commit.
///
/// An item that was added appears only as added, even when the same edit also
/// changed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Change {
    /// The metadata of the scene is different.
    MetadataReplaced,
    /// The object is new.
    ObjectAdded(ObjectId),
    /// The object has another mesh.
    ObjectMeshReplaced(ObjectId),
    /// The object has other materials.
    ObjectMaterialsReplaced(ObjectId),
    /// The object no longer exists.
    ObjectRemoved(ObjectId),
    /// The instance is new.
    InstanceAdded(InstanceId),
    /// The instance has another transform.
    InstanceMoved(InstanceId),
    /// The instance became visible or hidden.
    InstanceVisibilityChanged(InstanceId),
    /// The instance no longer exists.
    InstanceRemoved(InstanceId),
    /// The material is new.
    MaterialAdded(MaterialId),
    /// The material has other content.
    MaterialReplaced(MaterialId),
    /// The material no longer exists.
    MaterialRemoved(MaterialId),
    /// The light is new.
    LightAdded(LightId),
    /// The light has other content.
    LightReplaced(LightId),
    /// The light no longer exists.
    LightRemoved(LightId),
    /// The camera is new.
    CameraAdded(CameraId),
    /// The camera has other content.
    CameraReplaced(CameraId),
    /// The camera no longer exists.
    CameraRemoved(CameraId),
}
