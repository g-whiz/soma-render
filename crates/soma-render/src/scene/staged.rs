use std::collections::BTreeMap;

use super::id::Id;
use super::table::Table;
use super::{
    Camera, CameraId, Change, Instance, InstanceId, Light, LightId, Material, MaterialId, Mesh,
    Object, ObjectId, Transform, Visibility,
};
use crate::{Error, ErrorKind, Result};

pub(super) trait Item: Sized {
    type Id: Id;
    type Patch: Default;
    const NAME: &'static str;

    fn added(id: Self::Id) -> Change;
    fn removed(id: Self::Id) -> Change;
    fn apply(&mut self, id: Self::Id, patch: Self::Patch, changes: &mut Vec<Change>);
}

#[derive(Default)]
pub(super) struct ObjectPatch {
    pub(super) mesh: Option<Mesh>,
    pub(super) materials: Option<Vec<Option<MaterialId>>>,
}

#[derive(Default)]
pub(super) struct InstancePatch {
    pub(super) transform: Option<Transform>,
    pub(super) visibility: Option<Visibility>,
}

pub(super) fn replace_if_different<T: PartialEq>(current: &mut T, new: Option<T>) -> bool {
    match new {
        Some(new) if new != *current => {
            *current = new;
            true
        }
        _ => false,
    }
}

impl Item for Object {
    type Id = ObjectId;
    type Patch = ObjectPatch;
    const NAME: &'static str = "object";

    fn added(id: ObjectId) -> Change {
        Change::ObjectAdded(id)
    }

    fn removed(id: ObjectId) -> Change {
        Change::ObjectRemoved(id)
    }

    fn apply(&mut self, id: ObjectId, patch: ObjectPatch, changes: &mut Vec<Change>) {
        if replace_if_different(&mut self.mesh, patch.mesh) {
            changes.push(Change::ObjectMeshReplaced(id));
        }
        if replace_if_different(&mut self.materials, patch.materials) {
            changes.push(Change::ObjectMaterialsReplaced(id));
        }
    }
}

impl Item for Instance {
    type Id = InstanceId;
    type Patch = InstancePatch;
    const NAME: &'static str = "instance";

    fn added(id: InstanceId) -> Change {
        Change::InstanceAdded(id)
    }

    fn removed(id: InstanceId) -> Change {
        Change::InstanceRemoved(id)
    }

    fn apply(&mut self, id: InstanceId, patch: InstancePatch, changes: &mut Vec<Change>) {
        if replace_if_different(&mut self.transform, patch.transform) {
            changes.push(Change::InstanceMoved(id));
        }
        if replace_if_different(&mut self.visibility, patch.visibility) {
            changes.push(Change::InstanceVisibilityChanged(id));
        }
    }
}

impl Item for Material {
    type Id = MaterialId;
    type Patch = Option<Self>;
    const NAME: &'static str = "material";

    fn added(id: MaterialId) -> Change {
        Change::MaterialAdded(id)
    }

    fn removed(id: MaterialId) -> Change {
        Change::MaterialRemoved(id)
    }

    fn apply(&mut self, id: MaterialId, patch: Option<Self>, changes: &mut Vec<Change>) {
        if replace_if_different(self, patch) {
            changes.push(Change::MaterialReplaced(id));
        }
    }
}

impl Item for Light {
    type Id = LightId;
    type Patch = Option<Self>;
    const NAME: &'static str = "light";

    fn added(id: LightId) -> Change {
        Change::LightAdded(id)
    }

    fn removed(id: LightId) -> Change {
        Change::LightRemoved(id)
    }

    fn apply(&mut self, id: LightId, patch: Option<Self>, changes: &mut Vec<Change>) {
        if replace_if_different(self, patch) {
            changes.push(Change::LightReplaced(id));
        }
    }
}

impl Item for Camera {
    type Id = CameraId;
    type Patch = Option<Self>;
    const NAME: &'static str = "camera";

    fn added(id: CameraId) -> Change {
        Change::CameraAdded(id)
    }

    fn removed(id: CameraId) -> Change {
        Change::CameraRemoved(id)
    }

    fn apply(&mut self, id: CameraId, patch: Option<Self>, changes: &mut Vec<Change>) {
        if replace_if_different(self, patch) {
            changes.push(Change::CameraReplaced(id));
        }
    }
}

enum Pending<P> {
    Patched(P),
    Removed,
}

pub(super) enum Target<'a, T: Item> {
    Added(&'a mut T),
    Existing(&'a mut T::Patch),
}

pub(super) struct Staged<T: Item> {
    existing: BTreeMap<T::Id, Pending<T::Patch>>,
    added_ids: Vec<T::Id>,
    added: Vec<Option<T>>,
    first_added: u32,
}

impl<T: Item> Staged<T> {
    pub(super) fn new(table: &Table<T::Id, T>) -> Self {
        Self {
            existing: BTreeMap::new(),
            added_ids: Vec::new(),
            added: Vec::new(),
            first_added: table.last_id().saturating_add(1),
        }
    }

    pub(super) fn add(&mut self, table: &mut Table<T::Id, T>, item: T) -> Result<T::Id> {
        let Some(id) = table.assign_id() else {
            return Err(Error::new(
                ErrorKind::TooLarge,
                "add item",
                format!("every {} identifier has been used", T::NAME),
            ));
        };
        self.added_ids.push(id);
        self.added.push(Some(item));
        Ok(id)
    }

    pub(super) fn target(&mut self, table: &Table<T::Id, T>, id: T::Id) -> Result<Target<'_, T>> {
        const OPERATION: &str = "change item";
        if let Some(index) = self.added_index(id) {
            let item = self.added[index].as_mut().map(Target::Added);
            return item.ok_or_else(|| unknown::<T>(OPERATION, id));
        }
        if table.get(id).is_none() {
            return Err(unknown::<T>(OPERATION, id));
        }
        let pending = self
            .existing
            .entry(id)
            .or_insert_with(|| Pending::Patched(T::Patch::default()));
        match pending {
            Pending::Patched(patch) => Ok(Target::Existing(patch)),
            Pending::Removed => Err(unknown::<T>(OPERATION, id)),
        }
    }

    pub(super) fn remove(&mut self, table: &Table<T::Id, T>, id: T::Id) -> Result<()> {
        let is_present = match self.added_index(id) {
            Some(index) => self.added[index].take().is_some(),
            None => {
                table.get(id).is_some()
                    && !matches!(
                        self.existing.insert(id, Pending::Removed),
                        Some(Pending::Removed)
                    )
            }
        };
        if is_present {
            Ok(())
        } else {
            Err(unknown::<T>("remove item", id))
        }
    }

    pub(super) fn is_removed(&self, id: T::Id) -> bool {
        match self.added_index(id) {
            Some(index) => self.added[index].is_none(),
            None => matches!(self.existing.get(&id), Some(Pending::Removed)),
        }
    }

    pub(super) fn removes_existing(&self) -> bool {
        self.existing
            .values()
            .any(|pending| matches!(pending, Pending::Removed))
    }

    pub(super) fn changes_existing(&self, id: T::Id) -> bool {
        self.existing.contains_key(&id)
    }

    pub(super) fn added(&self) -> impl Iterator<Item = (T::Id, &T)> {
        self.added_ids
            .iter()
            .zip(&self.added)
            .filter_map(|(&id, item)| Some((id, item.as_ref()?)))
    }

    pub(super) fn patches(&self) -> impl Iterator<Item = (T::Id, &T::Patch)> {
        self.existing
            .iter()
            .filter_map(|(&id, pending)| match pending {
                Pending::Patched(patch) => Some((id, patch)),
                Pending::Removed => None,
            })
    }

    pub(super) fn check_reference(
        &self,
        table: &Table<T::Id, T>,
        id: T::Id,
        user: impl FnOnce() -> String,
    ) -> Result<()> {
        let (kind, problem) = if self.is_removed(id) {
            (ErrorKind::StillReferenced, "which the edit removes")
        } else if self.added_index(id).is_some() || table.get(id).is_some() {
            return Ok(());
        } else {
            (ErrorKind::UnknownIdentifier, "which does not exist")
        };
        let detail = format!("{} names {} {}, {problem}", user(), T::NAME, id.raw());
        Err(Error::new(kind, "commit scene edit", detail))
    }

    pub(super) fn apply(self, table: &mut Table<T::Id, T>, changes: &mut Vec<Change>) {
        for (id, pending) in self.existing {
            match pending {
                Pending::Removed => {
                    table.remove(id);
                    changes.push(T::removed(id));
                }
                Pending::Patched(patch) => {
                    if let Some(item) = table.get_mut(id) {
                        item.apply(id, patch, changes);
                    }
                }
            }
        }
        changes.extend(
            self.added_ids
                .iter()
                .zip(&self.added)
                .filter(|(_, item)| item.is_some())
                .map(|(&id, _)| T::added(id)),
        );
        table.append(self.added_ids, self.added);
    }

    fn added_index(&self, id: T::Id) -> Option<usize> {
        let index = id.raw().get().checked_sub(self.first_added)?;
        let index = usize::try_from(index).ok()?;
        (index < self.added.len()).then_some(index)
    }
}

fn unknown<T: Item>(operation: &'static str, id: T::Id) -> Error {
    let detail = format!("the scene has no {} {}", T::NAME, id.raw());
    Error::new(ErrorKind::UnknownIdentifier, operation, detail)
}
