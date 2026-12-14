//! `DataLayer`, `DataLayerStorageMap`, `LayerLightSectionStorage` with `BlockLightSectionStorage`
//! and `SkyLightSectionStorage` (one struct; the sky parts are used when `sky`).
//!
//! Data layers are shared objects in Java: the visible map is a copy of the updating map that
//! shares its layers, and a layer is copied before its first write after a swap
//! (`changedSections`). `Rc<RefCell<_>>` keeps that identity (`updatingSectionData.getLayer(node)
//! != data` compares objects).

use super::pos::{block_to_section, block_x, block_y, block_z, section_offset, section_y, section_zero_node};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// `DataLayer`
#[derive(Clone)]
pub struct DataLayer {
    data: Option<Box<[u8; 2048]>>,
    default_value: i32,
}

pub type Layer = Rc<RefCell<DataLayer>>;

impl DataLayer {
    pub fn new() -> DataLayer {
        DataLayer { data: None, default_value: 0 }
    }
    pub fn filled(default_value: i32) -> DataLayer {
        DataLayer { data: None, default_value }
    }
    pub fn from_bytes(bytes: &[u8]) -> DataLayer {
        let mut d = Box::new([0u8; 2048]);
        let n = bytes.len().min(2048);
        d[..n].copy_from_slice(&bytes[..n]);
        DataLayer { data: Some(d), default_value: 0 }
    }
    #[inline]
    fn index(x: i32, y: i32, z: i32) -> usize {
        (y << 8 | z << 4 | x) as usize
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> i32 {
        match &self.data {
            None => self.default_value,
            Some(d) => {
                let i = Self::index(x, y, z);
                (d[i >> 1] >> (4 * (i & 1))) as i32 & 15
            }
        }
    }
    pub fn set(&mut self, x: i32, y: i32, z: i32, val: i32) {
        let i = Self::index(x, y, z);
        let d = self.get_data();
        let nibble = 4 * (i & 1);
        d[i >> 1] = (d[i >> 1] as i32 & !(15 << nibble) | (val & 15) << nibble) as u8;
    }
    pub fn fill(&mut self, value: i32) {
        self.default_value = value;
        self.data = None;
    }
    /// `getData()`: materialises the array.
    pub fn get_data(&mut self) -> &mut [u8; 2048] {
        if self.data.is_none() {
            let packed = (self.default_value & 15 | (self.default_value & 15) << 4) as u8;
            self.data = Some(Box::new([if self.default_value != 0 { packed } else { 0 }; 2048]));
        }
        self.data.as_mut().unwrap()
    }
    pub fn is_definitely_homogenous(&self) -> bool {
        self.data.is_none()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_none() && self.default_value == 0
    }
    /// `copy()`
    pub fn copy(&self) -> DataLayer {
        self.clone()
    }
}

fn layer(d: DataLayer) -> Layer {
    Rc::new(RefCell::new(d))
}

/// `DataLayerStorageMap` (+ `SkyDataLayerStorageMap`'s `topSections` / `currentLowestY`).
#[derive(Clone)]
pub struct StorageMap {
    pub map: HashMap<i64, Layer>,
    pub top_sections: HashMap<i64, i32>,
    pub current_lowest_y: i32,
}

impl StorageMap {
    fn new() -> StorageMap {
        StorageMap { map: HashMap::new(), top_sections: HashMap::new(), current_lowest_y: i32::MAX }
    }
    #[inline]
    pub fn get_layer(&self, node: i64) -> Option<&Layer> {
        self.map.get(&node)
    }
    /// `topSections.get(zeroNode)` (default `currentLowestY`)
    #[inline]
    pub fn top(&self, zero_node: i64) -> i32 {
        self.top_sections.get(&zero_node).copied().unwrap_or(self.current_lowest_y)
    }
    fn copy_data_layer(&mut self, node: i64) -> Layer {
        let l = layer(self.map[&node].borrow().copy());
        self.map.insert(node, l.clone());
        l
    }
}

// LayerLightSectionStorage.SectionState
const HAS_DATA_BIT: u8 = 32;

fn section_state_has_data(state: u8, has_data: bool) -> u8 {
    if has_data {
        state | HAS_DATA_BIT
    } else {
        state & !HAS_DATA_BIT
    }
}

fn section_state_neighbor_count(state: u8) -> i32 {
    (state & 31) as i32
}

fn section_state_with_neighbor_count(state: u8, count: i32) -> u8 {
    assert!((0..=26).contains(&count), "Neighbor count was not within range [0; 26]");
    state & !31 | (count & 31) as u8
}

pub struct Storage {
    pub sky: bool,
    section_states: HashMap<i64, u8>,
    columns_with_sources: HashSet<i64>,
    pub visible: StorageMap,
    pub updating: StorageMap,
    changed_sections: HashSet<i64>,
    queued_sections: HashMap<i64, Layer>,
    columns_to_retain_queued_data_for: HashSet<i64>,
    to_remove: Vec<i64>,
    to_remove_set: HashSet<i64>,
    has_inconsistencies: bool,
}

impl Storage {
    pub fn new(sky: bool) -> Storage {
        let initial = StorageMap::new();
        Storage {
            sky,
            section_states: HashMap::new(),
            columns_with_sources: HashSet::new(),
            visible: initial.clone(),
            updating: initial,
            changed_sections: HashSet::new(),
            queued_sections: HashMap::new(),
            columns_to_retain_queued_data_for: HashSet::new(),
            to_remove: Vec::new(),
            to_remove_set: HashSet::new(),
            has_inconsistencies: false,
        }
    }

    #[inline]
    pub fn storing_light_for_section(&self, node: i64) -> bool {
        self.updating.map.contains_key(&node)
    }

    pub fn get_data_layer_to_write(&mut self, node: i64) -> Option<Layer> {
        let l = self.updating.get_layer(node)?.clone();
        if self.changed_sections.insert(node) {
            let copy = layer(l.borrow().copy());
            self.updating.map.insert(node, copy.clone());
            return Some(copy);
        }
        Some(l)
    }

    #[inline]
    pub fn get_stored_level(&self, block: i64) -> i32 {
        let l = &self.updating.map[&block_to_section(block)];
        l.borrow().get(block_x(block) & 15, block_y(block) & 15, block_z(block) & 15)
    }

    pub fn set_stored_level(&mut self, block: i64, level: i32) {
        let node = block_to_section(block);
        let l = if self.changed_sections.insert(node) { self.updating.copy_data_layer(node) } else { self.updating.map[&node].clone() };
        l.borrow_mut().set(block_x(block) & 15, block_y(block) & 15, block_z(block) & 15, level);
        // SectionPos.aroundAndAtBlockPos(blockNode, sectionsAffectedByLightUpdates::add): render only
    }

    fn create_data_layer(&self, node: i64) -> Layer {
        if let Some(q) = self.queued_sections.get(&node) {
            return q.clone();
        }
        if !self.sky {
            return layer(DataLayer::new());
        }
        // SkyLightSectionStorage.createDataLayer
        let top = self.updating.top(section_zero_node(node));
        if top != self.updating.current_lowest_y && section_y(node) < top {
            let mut above = section_offset(node, 0, 1, 0);
            loop {
                if let Some(a) = self.updating.get_layer(above) {
                    return layer(repeat_first_layer(&a.borrow()));
                }
                above = section_offset(above, 0, 1, 0);
            }
        }
        layer(if self.light_on_in_section(node) { DataLayer::filled(15) } else { DataLayer::new() })
    }

    pub fn has_inconsistencies(&self) -> bool {
        self.has_inconsistencies
    }

    pub fn mark_new_inconsistencies(&mut self) {
        if !self.has_inconsistencies {
            return;
        }
        self.has_inconsistencies = false;
        let to_remove = std::mem::take(&mut self.to_remove);
        self.to_remove_set.clear();
        for &node in &to_remove {
            let queued = self.queued_sections.remove(&node);
            let stored = self.updating.map.remove(&node);
            if self.columns_to_retain_queued_data_for.contains(&section_zero_node(node)) {
                if let Some(q) = queued {
                    self.queued_sections.insert(node, q);
                } else if let Some(s) = stored {
                    self.queued_sections.insert(node, s);
                }
            }
        }
        for &node in &to_remove {
            self.on_node_removed(node);
            self.changed_sections.insert(node);
        }
        let keys: Vec<i64> = self.queued_sections.keys().copied().collect();
        for node in keys {
            if self.storing_light_for_section(node) {
                let data = self.queued_sections.remove(&node).unwrap();
                let same = self.updating.get_layer(node).map(|l| Rc::ptr_eq(l, &data)).unwrap_or(false);
                if !same {
                    self.updating.map.insert(node, data);
                    self.changed_sections.insert(node);
                }
            }
        }
    }

    fn on_node_added(&mut self, node: i64) {
        if !self.sky {
            return;
        }
        let y = section_y(node);
        if self.updating.current_lowest_y > y {
            self.updating.current_lowest_y = y;
        }
        let zero = section_zero_node(node);
        let old_top = self.updating.top(zero);
        if old_top < y + 1 {
            self.updating.top_sections.insert(zero, y + 1);
        }
    }

    fn on_node_removed(&mut self, node: i64) {
        if !self.sky {
            return;
        }
        let zero = section_zero_node(node);
        let mut y = section_y(node);
        if self.updating.top(zero) == y + 1 {
            let mut new_top = node;
            while !self.storing_light_for_section(new_top) && self.has_light_data_at_or_below(y) {
                y -= 1;
                new_top = section_offset(new_top, 0, -1, 0);
            }
            if self.storing_light_for_section(new_top) {
                self.updating.top_sections.insert(zero, y + 1);
            } else {
                self.updating.top_sections.remove(&zero);
            }
        }
    }

    pub fn set_light_enabled(&mut self, zero_node: i64, enable: bool) {
        if enable {
            self.columns_with_sources.insert(zero_node);
        } else {
            self.columns_with_sources.remove(&zero_node);
        }
    }

    #[inline]
    pub fn light_on_in_section(&self, node: i64) -> bool {
        self.columns_with_sources.contains(&section_zero_node(node))
    }

    pub fn light_on_in_column(&self, zero_node: i64) -> bool {
        self.columns_with_sources.contains(&zero_node)
    }

    pub fn retain_data(&mut self, zero_node: i64, retain: bool) {
        if retain {
            self.columns_to_retain_queued_data_for.insert(zero_node);
        } else {
            self.columns_to_retain_queued_data_for.remove(&zero_node);
        }
    }

    pub fn queue_section_data(&mut self, node: i64, data: Option<DataLayer>) {
        match data {
            Some(d) => {
                self.queued_sections.insert(node, layer(d));
                self.has_inconsistencies = true;
            }
            None => {
                self.queued_sections.remove(&node);
            }
        }
    }

    pub fn update_section_status(&mut self, node: i64, section_empty: bool) {
        let state = self.section_states.get(&node).copied().unwrap_or(0);
        let new_state = section_state_has_data(state, !section_empty);
        if state != new_state {
            self.put_section_state(node, new_state);
            let inc = if section_empty { -1 } else { 1 };
            for ox in -1..=1 {
                for oy in -1..=1 {
                    for oz in -1..=1 {
                        if ox != 0 || oy != 0 || oz != 0 {
                            let n = section_offset(node, ox, oy, oz);
                            let ns = self.section_states.get(&n).copied().unwrap_or(0);
                            self.put_section_state(n, section_state_with_neighbor_count(ns, section_state_neighbor_count(ns) + inc));
                        }
                    }
                }
            }
        }
    }

    fn put_section_state(&mut self, node: i64, state: u8) {
        if state != 0 {
            if self.section_states.insert(node, state).unwrap_or(0) == 0 {
                self.initialize_section(node);
            }
        } else if self.section_states.remove(&node).unwrap_or(0) != 0 {
            self.remove_section(node);
        }
    }

    fn initialize_section(&mut self, node: i64) {
        if self.to_remove_set.remove(&node) {
            self.to_remove.retain(|&n| n != node);
            return;
        }
        let l = self.create_data_layer(node);
        self.updating.map.insert(node, l);
        self.changed_sections.insert(node);
        self.on_node_added(node);
        // markSectionAndNeighborsAsAffected: render only
        self.has_inconsistencies = true;
    }

    fn remove_section(&mut self, node: i64) {
        if self.to_remove_set.insert(node) {
            self.to_remove.push(node);
        }
        self.has_inconsistencies = true;
    }

    pub fn swap_section_map(&mut self) {
        if !self.changed_sections.is_empty() {
            self.visible = self.updating.clone();
            self.changed_sections.clear();
        }
    }

    // ---- SkyLightSectionStorage ----

    pub fn has_light_data_at_or_below(&self, section_y: i32) -> bool {
        section_y >= self.updating.current_lowest_y
    }

    pub fn is_above_data(&self, node: i64) -> bool {
        let top = self.updating.top(section_zero_node(node));
        top == self.updating.current_lowest_y || section_y(node) >= top
    }

    pub fn get_top_section_y(&self, zero_node: i64) -> i32 {
        self.updating.top(zero_node)
    }

    pub fn get_bottom_section_y(&self) -> i32 {
        self.updating.current_lowest_y
    }

    /// `getLightValue(blockNode)` (the visible data).
    pub fn get_light_value(&self, block: i64) -> i32 {
        let sections = &self.visible;
        let mut node = block_to_section(block);
        if !self.sky {
            return match sections.get_layer(node) {
                None => 0,
                Some(l) => l.borrow().get(block_x(block) & 15, block_y(block) & 15, block_z(block) & 15),
            };
        }
        let mut sy = section_y(node);
        let top = sections.top(section_zero_node(node));
        if top != sections.current_lowest_y && sy < top {
            let mut local_y = block_y(block) & 15;
            let l = loop {
                if let Some(l) = sections.get_layer(node) {
                    break l;
                }
                // blockNode = BlockPos.getFlatIndex(blockNode): the bottom of the section above
                local_y = 0;
                sy += 1;
                if sy >= top {
                    return 15;
                }
                node = section_offset(node, 0, 1, 0);
            };
            l.borrow().get(block_x(block) & 15, local_y, block_z(block) & 15)
        } else {
            15
        }
    }
}

/// `SkyLightSectionStorage.repeatFirstLayer`
fn repeat_first_layer(data: &DataLayer) -> DataLayer {
    if data.is_definitely_homogenous() {
        return data.copy();
    }
    let input = data.data.as_ref().unwrap();
    let mut out = [0u8; 2048];
    for i in 0..16 {
        out[i * 128..(i + 1) * 128].copy_from_slice(&input[..128]);
    }
    DataLayer { data: Some(Box::new(out)), default_value: 0 }
}
