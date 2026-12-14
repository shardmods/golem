//! The client's entity storage, with vanilla's iteration orders:
//!
//! * `EntityLookup.byId` (`Int2ObjectLinkedOpenHashMap`): insertion order.
//! * `EntitySectionStorage`: sections sorted by packed section key, entities inside a section
//!   in insertion order (`ClassInstanceMultiMap`'s backing `ArrayList`). This is the order of
//!   every `Level.getEntities(...)` query, which is observable (collision shape order, who gets
//!   pushed first).
//! * `EntityTickList` (`Int2ObjectLinkedOpenHashMap`): the order entities started ticking in.

use super::entity::{Entity, H};
use golem_math::{mth, Vec3, AABB};
use std::collections::{BTreeMap, HashMap, HashSet};

/// `EntitySection`
#[derive(Default)]
struct Section {
    entities: Vec<H>,
    /// `Visibility.TICKING` (otherwise `TRACKED`).
    ticking: bool,
}

/// Sort key reproducing the order of `SectionPos.asLong` keys within `LongAVLTreeSet.subSet`
/// as `forEachAccessibleNonEmptySection` walks them: x ascending, then the packed (z, y) bits
/// compared as an unsigned number.
#[inline]
fn section_key(x: i32, y: i32, z: i32) -> (i32, u32, u32) {
    (x, (z as u32) & 0x3F_FFFF, (y as u32) & 0xF_FFFF)
}

#[inline]
fn key_y(k: (i32, u32, u32)) -> i32 {
    ((k.2 << 12) as i32) >> 12
}
#[inline]
fn key_z(k: (i32, u32, u32)) -> i32 {
    ((k.1 << 10) as i32) >> 10
}

#[derive(Default)]
pub struct Store {
    slots: Vec<Option<Box<Entity>>>,
    free: Vec<H>,
    /// `EntityLookup.byId` in insertion order.
    by_id_order: Vec<(i32, H)>,
    by_id: HashMap<i32, H>,
    by_uuid: HashMap<u128, H>,
    sections: BTreeMap<(i32, u32, u32), Section>,
    /// `TransientEntitySectionManager.tickingChunks`
    ticking_chunks: HashSet<(i32, i32)>,
    /// `ClientLevel.tickingEntities` (`EntityTickList.active`): (entity id, handle) in insertion order.
    tick_list: Vec<(i32, H)>,
}

impl Store {
    #[inline]
    pub fn get(&self, h: H) -> Option<&Entity> {
        self.slots.get(h as usize).and_then(|s| s.as_deref())
    }
    #[inline]
    pub fn get_mut(&mut self, h: H) -> Option<&mut Entity> {
        self.slots.get_mut(h as usize).and_then(|s| s.as_deref_mut())
    }
    /// A slot that is known to be live.
    #[inline]
    pub fn e(&self, h: H) -> &Entity {
        self.slots[h as usize].as_deref().expect("live entity handle")
    }
    #[inline]
    pub fn e_mut(&mut self, h: H) -> &mut Entity {
        self.slots[h as usize].as_deref_mut().expect("live entity handle")
    }

    /// `ClientLevel.getEntity(id)`
    #[inline]
    pub fn by_id(&self, id: i32) -> Option<H> {
        self.by_id.get(&id).copied()
    }

    /// `LevelEntityGetter.getAll()`: every entity in `EntityLookup` order.
    pub fn all(&self) -> impl Iterator<Item = (H, &Entity)> + '_ {
        self.by_id_order.iter().filter_map(|&(_, h)| self.get(h).map(|e| (h, e)))
    }

    pub fn len(&self) -> usize {
        self.by_id_order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.by_id_order.is_empty()
    }

    /// Snapshot of `tickingEntities` for one `forEach` (the list may change while iterating;
    /// vanilla then iterates the old copy).
    pub fn tick_snapshot(&self) -> Vec<H> {
        self.tick_list.iter().map(|&(_, h)| h).collect()
    }

    /// `ClientLevel.isTickingEntity(entity)`
    pub fn is_ticking(&self, h: H) -> bool {
        self.get(h).map(|e| e.ticking).unwrap_or(false)
    }

    fn section_of_block(&self, e: &Entity) -> (i32, u32, u32) {
        let b = e.block_position;
        section_key(b.x >> 4, b.y >> 4, b.z >> 4)
    }

    fn section_ticking_default(&self, key: (i32, u32, u32)) -> bool {
        self.ticking_chunks.contains(&(key.0, key_z(key)))
    }

    fn tick_list_add(&mut self, id: i32, h: H) {
        // Int2ObjectLinkedOpenHashMap.put: an existing key keeps its position.
        if let Some(slot) = self.tick_list.iter_mut().find(|(i, _)| *i == id) {
            slot.1 = h;
        } else {
            self.tick_list.push((id, h));
        }
    }

    fn tick_list_remove(&mut self, id: i32) {
        self.tick_list.retain(|(i, _)| *i != id);
    }

    /// `TransientEntitySectionManager.addEntity(entity)`; `always_ticking` is
    /// `entity.isAlwaysTicking()` (players).
    pub fn add(&mut self, mut entity: Entity, always_ticking: bool) -> H {
        let h = match self.free.pop() {
            Some(h) => h,
            None => {
                self.slots.push(None);
                (self.slots.len() - 1) as H
            }
        };
        let (id, uuid) = (entity.id, entity.uuid);
        // EntityLookup.add: a duplicate UUID is logged and not indexed
        if !self.by_uuid.contains_key(&uuid) {
            self.by_uuid.insert(uuid, h);
            if self.by_id.insert(id, h).is_none() {
                self.by_id_order.push((id, h));
            } else if let Some(slot) = self.by_id_order.iter_mut().find(|(i, _)| *i == id) {
                slot.1 = h;
            }
        }
        let key = self.section_of_block(&entity);
        let default_ticking = self.section_ticking_default(key);
        let section = self.sections.entry(key).or_insert_with(|| Section { entities: Vec::new(), ticking: default_ticking });
        section.entities.push(h);
        let section_ticking = section.ticking;
        entity.section = key;
        entity.ticking = always_ticking || section_ticking;
        if entity.ticking {
            self.tick_list_add(id, h);
        }
        self.slots[h as usize] = Some(Box::new(entity));
        h
    }

    /// `Callback.onRemove(reason)` after `setRemoved`: unfile the entity. Relations
    /// (`stopRiding`, passengers) must already have been unlinked by the caller.
    pub fn remove(&mut self, h: H, always_ticking: bool) {
        let Some(e) = self.slots[h as usize].take() else { return };
        let mut section_ticking = false;
        if let Some(s) = self.sections.get_mut(&e.section) {
            s.entities.retain(|x| *x != h);
            section_ticking = s.ticking;
            if s.entities.is_empty() {
                self.sections.remove(&e.section);
            }
        }
        if section_ticking || always_ticking {
            // onTickingEnd: tickingEntities.remove(entity) removes by id
            if self.tick_list.iter().any(|&(i, x)| i == e.id && x == h) || e.ticking {
                self.tick_list_remove(e.id);
            }
        }
        if self.by_uuid.get(&e.uuid) == Some(&h) {
            self.by_uuid.remove(&e.uuid);
        }
        // EntityLookup.remove(entity): byId.remove(entity.getId())
        if self.by_id.remove(&e.id).is_some() {
            self.by_id_order.retain(|(i, _)| *i != e.id);
        }
        self.free.push(h);
        self.maybe_shrink();
    }

    /// Release high-water-mark capacity after a temporary entity spike (e.g., many players
    /// joining at world spawn before spreading apart). Uses 4x hysteresis to avoid thrashing.
    fn maybe_shrink(&mut self) {
        let live = self.by_id_order.len();
        let slots_over = self.slots.capacity() >= 64 && live * 4 < self.slots.capacity();
        let maps_over = self.by_id.capacity() >= 64 && live * 4 < self.by_id.capacity();
        if !slots_over && !maps_over {
            return;
        }
        if slots_over {
            let prev_len = self.slots.len();
            while matches!(self.slots.last(), Some(None)) {
                self.slots.pop();
            }
            let new_len = self.slots.len();
            if new_len < prev_len {
                self.free.retain(|&h| (h as usize) < new_len);
            }
            let target_slots = new_len.max((live * 2).max(16));
            if self.slots.capacity() > target_slots * 2 {
                self.slots.shrink_to(target_slots);
            }
            let target_free = self.free.len().max(16);
            if self.free.capacity() > target_free * 2 {
                self.free.shrink_to(target_free);
            }
        }
        let target = (live * 2).max(16);
        if self.by_id.capacity() > target * 2 {
            self.by_id.shrink_to(target);
        }
        if self.by_uuid.capacity() > target * 2 {
            self.by_uuid.shrink_to(target);
        }
        if self.by_id_order.capacity() > target * 2 {
            self.by_id_order.shrink_to(target);
        }
        if self.tick_list.capacity() > target * 2 {
            self.tick_list.shrink_to(target);
        }
    }

    /// `Entity.setPosRaw` + `Callback.onMove()`: store the position and refile the entity when
    /// it crossed into another section. Returns true when the position changed.
    pub fn set_pos_raw(&mut self, h: H, x: f64, y: f64, z: f64, always_ticking: bool) -> bool {
        let e = self.e_mut(h);
        if e.position.x == x && e.position.y == y && e.position.z == z {
            return false;
        }
        e.position = Vec3::new(x, y, z);
        let (fx, fy, fz) = (mth::floor(x), mth::floor(y), mth::floor(z));
        if fx != e.block_position.x || fy != e.block_position.y || fz != e.block_position.z {
            e.block_position = golem_math::BlockPos::new(fx, fy, fz);
        }
        let new_key = section_key(fx >> 4, fy >> 4, fz >> 4);
        let old_key = e.section;
        if new_key != old_key {
            let id = e.id;
            let mut was_ticking = false;
            if let Some(s) = self.sections.get_mut(&old_key) {
                was_ticking = s.ticking;
                s.entities.retain(|x| *x != h);
                if s.entities.is_empty() {
                    self.sections.remove(&old_key);
                }
            }
            let default_ticking = self.section_ticking_default(new_key);
            let section = self.sections.entry(new_key).or_insert_with(|| Section { entities: Vec::new(), ticking: default_ticking });
            section.entities.push(h);
            let is_ticking = section.ticking;
            let e = self.e_mut(h);
            e.section = new_key;
            if !always_ticking {
                if was_ticking && !is_ticking {
                    e.ticking = false;
                    self.tick_list_remove(id);
                } else if !was_ticking && is_ticking {
                    e.ticking = true;
                    self.tick_list_add(id, h);
                }
            }
        }
        true
    }

    /// `TransientEntitySectionManager.startTicking(chunk)` (`ClientLevel.onChunkLoaded`).
    /// `always_ticking(h)` is `entity.isAlwaysTicking()`.
    pub fn start_ticking(&mut self, cx: i32, cz: i32, always_ticking: impl Fn(&Entity) -> bool) {
        self.ticking_chunks.insert((cx, cz));
        self.set_chunk_ticking(cx, cz, true, always_ticking);
    }

    /// `TransientEntitySectionManager.stopTicking(chunk)` (`ClientLevel.unload`).
    pub fn stop_ticking(&mut self, cx: i32, cz: i32, always_ticking: impl Fn(&Entity) -> bool) {
        self.ticking_chunks.remove(&(cx, cz));
        self.set_chunk_ticking(cx, cz, false, always_ticking);
    }

    fn set_chunk_ticking(&mut self, cx: i32, cz: i32, ticking: bool, always_ticking: impl Fn(&Entity) -> bool) {
        // getExistingSectionsInChunk: the chunk's sections in key order (y as unsigned bits)
        let zk = (cz as u32) & 0x3F_FFFF;
        let mut changed: Vec<H> = Vec::new();
        for (_, s) in self.sections.range_mut((cx, zk, 0)..=(cx, zk, u32::MAX)) {
            let previous = s.ticking;
            s.ticking = ticking;
            if previous != ticking {
                changed.extend(s.entities.iter().copied());
            }
        }
        for h in changed {
            let Some(e) = self.get(h) else { continue };
            if always_ticking(e) {
                continue;
            }
            let id = e.id;
            self.e_mut(h).ticking = ticking;
            if ticking {
                self.tick_list_add(id, h);
            } else {
                self.tick_list_remove(id);
            }
        }
    }

    /// `EntitySectionStorage.getEntities(bb, consumer)`: handles of all entities whose bounding
    /// box intersects `bb`, in vanilla's order. `bb_of` supplies the bounding box (the local
    /// player's lives outside the store).
    pub fn for_each_in(&self, bb: &AABB, mut bb_of: impl FnMut(H, &Entity) -> AABB, mut f: impl FnMut(H, &Entity) -> bool) {
        let x_min = mth::floor(bb.min_x - 2.0) >> 4;
        let y_min = mth::floor(bb.min_y - 4.0) >> 4;
        let z_min = mth::floor(bb.min_z - 2.0) >> 4;
        let x_max = mth::floor(bb.max_x + 2.0) >> 4;
        let y_max = mth::floor(bb.max_y + 0.0) >> 4;
        let z_max = mth::floor(bb.max_z + 2.0) >> 4;
        for x in x_min..=x_max {
            for (key, section) in self.sections.range((x, 0, 0)..=(x, u32::MAX, u32::MAX)) {
                let (y, z) = (key_y(*key), key_z(*key));
                if y >= y_min && y <= y_max && z >= z_min && z <= z_max {
                    for &h in &section.entities {
                        let Some(e) = self.get(h) else { continue };
                        if bb_of(h, e).intersects(bb) && !f(h, e) {
                            return;
                        }
                    }
                }
            }
        }
    }

    /// Drop everything (a new `ClientLevel`).
    pub fn clear(&mut self) {
        *self = Store::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::kinds;
    use golem_proto::Version;

    #[test]
    fn shrinks_after_entity_spike() {
        let mut store = Store::default();
        let info = kinds::Types::get(Version::V26_2).info(0).expect("entity type 0");
        let local = store.add(Entity::new(1, 1, 0, info), true);
        let mut remote = Vec::with_capacity(800);
        for i in 2..=801i32 {
            remote.push(store.add(Entity::new(i, i as u128, 0, info), true));
        }
        assert_eq!(store.len(), 801);
        for h in remote {
            store.remove(h, true);
        }
        assert_eq!(store.len(), 1);
        assert_eq!(store.e(local).id, 1);
        assert!(store.slots.capacity() <= 64, "slots capacity stayed {}", store.slots.capacity());
        assert!(store.free.capacity() <= 64, "free capacity stayed {}", store.free.capacity());
        assert!(store.by_id.capacity() <= 64, "by_id capacity stayed {}", store.by_id.capacity());
        assert!(store.by_uuid.capacity() <= 64, "by_uuid capacity stayed {}", store.by_uuid.capacity());
        assert!(store.by_id_order.capacity() <= 64, "by_id_order capacity stayed {}", store.by_id_order.capacity());
        assert!(store.tick_list.capacity() <= 64, "tick_list capacity stayed {}", store.tick_list.capacity());
    }

    #[test]
    fn preserves_high_handle_when_middle_removed() {
        let mut store = Store::default();
        let info = kinds::Types::get(Version::V26_2).info(0).expect("entity type 0");
        let mut handles = Vec::new();
        for i in 1..=200i32 {
            handles.push(store.add(Entity::new(i, i as u128, 0, info), true));
        }
        let last = *handles.last().unwrap();
        for &h in &handles[..199] {
            store.remove(h, true);
        }
        assert_eq!(store.len(), 1);
        assert_eq!(store.e(last).id, 200);
        // Adding again reuses freed slots without panicking.
        let reused = store.add(Entity::new(999, 999, 0, info), true);
        assert!(reused < last);
        assert_eq!(store.e(reused).id, 999);
        assert_eq!(store.e(last).id, 200);
    }
}
