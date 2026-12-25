use std::iter::{FusedIterator, Zip};
use std::num::NonZeroU32;
use std::slice;

use super::check::to_index;
use super::id::Id;

const MISSING_ITEM: &str = "internal error: a staged change names an item of the scene";

#[derive(Clone)]
pub(super) struct Table<I, T> {
    ids: Vec<I>,
    items: Vec<Option<T>>,
    live_count: usize,
    last_id: u32,
}

impl<I: Id, T> Table<I, T> {
    pub(super) fn new() -> Self {
        Self {
            ids: Vec::new(),
            items: Vec::new(),
            live_count: 0,
            last_id: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn with_last_id(last_id: u32) -> Self {
        Self {
            last_id,
            ..Self::new()
        }
    }

    pub(super) fn last_id(&self) -> u32 {
        self.last_id
    }

    pub(super) fn assign_id(&mut self) -> Option<I> {
        let id = NonZeroU32::MIN.checked_add(self.last_id)?;
        self.last_id = id.get();
        Some(I::from_raw(id))
    }

    pub(super) fn get(&self, id: I) -> Option<&T> {
        self.items[self.position(id)?].as_ref()
    }

    #[expect(
        clippy::expect_used,
        reason = "an edit stages a change only for an item that it found, and it borrows the scene until the commit"
    )]
    pub(super) fn get_stored(&self, id: I) -> &T {
        self.get(id).expect(MISSING_ITEM)
    }

    #[expect(
        clippy::expect_used,
        reason = "an edit stages a change only for an item that it found, and it borrows the scene until the commit"
    )]
    pub(super) fn get_stored_mut(&mut self, id: I) -> &mut T {
        let position = self.position(id).expect(MISSING_ITEM);
        self.items[position].as_mut().expect(MISSING_ITEM)
    }

    pub(super) fn iter(&self) -> Entries<'_, I, T> {
        Entries {
            slots: self.ids.iter().zip(&self.items),
            remaining: self.live_count,
        }
    }

    pub(super) fn append(&mut self, ids: Vec<I>, items: Vec<Option<T>>) {
        self.live_count += items.iter().flatten().count();
        if self.items.is_empty() {
            self.ids = ids;
            self.items = items;
        } else {
            self.ids.extend(ids);
            self.items.extend(items);
        }
        self.compact_if_sparse();
    }

    #[expect(
        clippy::expect_used,
        reason = "an edit stages a removal only for an item that it found, and it borrows the scene until the commit"
    )]
    pub(super) fn remove_stored(&mut self, id: I) {
        let position = self.position(id).expect(MISSING_ITEM);
        self.items[position].take().expect(MISSING_ITEM);
        self.live_count -= 1;
    }

    fn compact_if_sparse(&mut self) {
        if self.live_count >= self.items.len().div_ceil(2) {
            return;
        }
        let mut items = self.items.iter();
        self.ids
            .retain(|_| items.next().is_some_and(Option::is_some));
        self.items.retain(Option::is_some);
        self.ids.shrink_to_fit();
        self.items.shrink_to_fit();
    }

    fn position(&self, id: I) -> Option<usize> {
        let limit = to_index(id.raw().get());
        if self.ids.get(limit - 1) == Some(&id) {
            return Some(limit - 1);
        }
        let candidates = &self.ids[..limit.min(self.ids.len())];
        candidates.binary_search(&id).ok()
    }
}

pub(super) struct Entries<'a, I, T> {
    slots: Zip<slice::Iter<'a, I>, slice::Iter<'a, Option<T>>>,
    remaining: usize,
}

impl<I, T> Clone for Entries<'_, I, T> {
    fn clone(&self) -> Self {
        let Self { slots, remaining } = self;
        Self {
            slots: slots.clone(),
            remaining: *remaining,
        }
    }
}

impl<'a, I: Id, T> Iterator for Entries<'a, I, T> {
    type Item = (I, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        let entry = self
            .slots
            .find_map(|(&id, item)| Some((id, item.as_ref()?)))?;
        self.remaining -= 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl<I: Id, T> DoubleEndedIterator for Entries<'_, I, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let entry = self
            .slots
            .by_ref()
            .rev()
            .find_map(|(&id, item)| Some((id, item.as_ref()?)))?;
        self.remaining -= 1;
        Some(entry)
    }
}

impl<I: Id, T> ExactSizeIterator for Entries<'_, I, T> {}

impl<I: Id, T> FusedIterator for Entries<'_, I, T> {}

#[cfg(test)]
mod tests {
    use super::Table;
    use crate::scene::LightId;

    fn table(count: u32) -> (Table<LightId, u32>, Vec<LightId>) {
        let mut table = Table::new();
        let ids: Vec<LightId> = (0..count).map(|_| table.assign_id().unwrap()).collect();
        table.append(ids.clone(), (0..count).map(Some).collect());
        (table, ids)
    }

    #[test]
    fn assign_id_stops_at_the_largest_number() {
        let mut table = Table::<LightId, u32>::with_last_id(u32::MAX - 1);
        assert_eq!(table.assign_id().unwrap().get().get(), u32::MAX);
        assert_eq!(table.assign_id(), None);
        assert_eq!(table.assign_id(), None);
    }

    #[test]
    fn lookup_and_iteration_skip_removed_items_before_and_after_compaction() {
        let (mut table, ids) = table(10);
        for removed in 0..9_u32 {
            let index = usize::try_from(removed).unwrap();
            table.remove_stored(ids[index]);
            table.append(Vec::new(), Vec::new());

            let expected: Vec<(LightId, u32)> =
                ids.iter().copied().zip(0..10).skip(index + 1).collect();
            let forward: Vec<(LightId, u32)> = table.iter().map(|(id, &item)| (id, item)).collect();
            let mut backward: Vec<(LightId, u32)> =
                table.iter().rev().map(|(id, &item)| (id, item)).collect();
            backward.reverse();
            assert_eq!(forward, expected);
            assert_eq!(backward, expected);
            assert_eq!(table.iter().len(), expected.len());
            for (position, &id) in ids.iter().enumerate() {
                assert_eq!(table.get(id).is_some(), position > index);
            }
            assert!(table.items.len() <= 2 * expected.len());
        }
    }
}
