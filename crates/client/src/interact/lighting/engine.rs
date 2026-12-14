//! `LightEngine` with `BlockLightEngine` and `SkyLightEngine` (one struct; `sky` picks the
//! overrides), and `LightEngine.QueueEntry`.

use super::longset::LongOpenHashSet;
use super::pos::*;
use super::props::LightProps;
use super::sources::ChunkSkyLightSources;
use super::storage::Storage;
use std::collections::VecDeque;

/// `LightChunkGetter` as the engines use it.
pub trait LightChunkGetter {
    fn props(&self) -> &LightProps;
    /// `LightEngine.getState(pos)`: bedrock when the chunk is not loaded.
    fn get_state(&self, x: i32, y: i32, z: i32) -> u16;
    /// `getChunkForLighting(x, z).getSkyLightSources()`, None when the chunk is not loaded.
    fn sources(&self, cx: i32, cz: i32) -> Option<&ChunkSkyLightSources>;
}

// LightEngine.QueueEntry
mod entry {
    pub const DIRECTIONS_MASK: i64 = 1008;
    pub const FLAG_FROM_EMPTY_SHAPE: i64 = 1024;
    pub const FLAG_INCREASE_FROM_EMISSION: i64 = 2048;

    #[inline]
    pub fn with_level(e: i64, level: i32) -> i64 {
        e & -16 | (level as i64 & 15)
    }
    #[inline]
    pub fn with_direction(e: i64, dir: usize) -> i64 {
        e | 1 << (dir + 4)
    }
    #[inline]
    pub fn without_direction(e: i64, dir: usize) -> i64 {
        e & !(1 << (dir + 4))
    }
    pub fn decrease_skip_one_direction(old_from_level: i32, skip: usize) -> i64 {
        with_level(without_direction(DIRECTIONS_MASK, skip), old_from_level)
    }
    pub fn decrease_all_directions(old_from_level: i32) -> i64 {
        with_level(DIRECTIONS_MASK, old_from_level)
    }
    pub fn increase_light_from_emission(new_from_level: i32, from_empty_shape: bool) -> i64 {
        let mut e = DIRECTIONS_MASK | FLAG_INCREASE_FROM_EMISSION;
        if from_empty_shape {
            e |= FLAG_FROM_EMPTY_SHAPE;
        }
        with_level(e, new_from_level)
    }
    pub fn increase_skip_one_direction(new_from_level: i32, from_empty_shape: bool, skip: usize) -> i64 {
        let mut e = without_direction(DIRECTIONS_MASK, skip);
        if from_empty_shape {
            e |= FLAG_FROM_EMPTY_SHAPE;
        }
        with_level(e, new_from_level)
    }
    pub fn increase_only_one_direction(new_from_level: i32, from_empty_shape: bool, dir: usize) -> i64 {
        let mut e = 0;
        if from_empty_shape {
            e |= FLAG_FROM_EMPTY_SHAPE;
        }
        with_level(with_direction(e, dir), new_from_level)
    }
    /// (server side: `SkyLightEngine.propagateLightSources`, which the client never calls)
    #[allow(dead_code)]
    pub fn increase_sky_source_in_directions(down: bool, north: bool, south: bool, west: bool, east: bool) -> i64 {
        let mut e = with_level(0, 15);
        if down {
            e = with_direction(e, super::DOWN);
        }
        if north {
            e = with_direction(e, super::NORTH);
        }
        if south {
            e = with_direction(e, super::SOUTH);
        }
        if west {
            e = with_direction(e, super::WEST);
        }
        if east {
            e = with_direction(e, super::EAST);
        }
        e
    }
    #[inline]
    pub fn get_from_level(e: i64) -> i32 {
        (e & 15) as i32
    }
    #[inline]
    pub fn is_from_empty_shape(e: i64) -> bool {
        e & FLAG_FROM_EMPTY_SHAPE != 0
    }
    #[inline]
    pub fn is_increase_from_emission(e: i64) -> bool {
        e & FLAG_INCREASE_FROM_EMISSION != 0
    }
    #[inline]
    pub fn should_propagate_in_direction(e: i64, dir: usize) -> bool {
        e & 1 << (dir + 4) != 0
    }
}

/// `PULL_LIGHT_IN_ENTRY`
fn pull_light_in_entry() -> i64 {
    entry::decrease_all_directions(1)
}
/// SkyLightEngine constants
fn remove_top_sky_source_entry() -> i64 {
    entry::decrease_all_directions(15)
}
fn remove_sky_source_entry() -> i64 {
    entry::decrease_skip_one_direction(15, UP)
}
fn add_sky_source_entry() -> i64 {
    entry::increase_skip_one_direction(15, false, UP)
}

pub struct LightEngine {
    pub sky: bool,
    pub storage: Storage,
    block_nodes_to_check: LongOpenHashSet,
    decrease_queue: VecDeque<(i64, i64)>,
    increase_queue: VecDeque<(i64, i64)>,
    /// `SkyLightEngine.emptyChunkSources`
    empty_chunk_sources: ChunkSkyLightSources,
}

impl LightEngine {
    pub fn new(sky: bool, level_min_y: i32) -> LightEngine {
        LightEngine {
            sky,
            storage: Storage::new(sky),
            block_nodes_to_check: LongOpenHashSet::new(512, 0.5),
            decrease_queue: VecDeque::new(),
            increase_queue: VecDeque::new(),
            empty_chunk_sources: ChunkSkyLightSources::new(level_min_y),
        }
    }

    #[inline]
    fn state(g: &dyn LightChunkGetter, node: i64) -> u16 {
        g.get_state(block_x(node), block_y(node), block_z(node))
    }

    pub fn check_block(&mut self, x: i32, y: i32, z: i32) {
        self.block_nodes_to_check.add(block_as_long(x, y, z));
    }

    pub fn queue_section_data(&mut self, node: i64, data: Option<super::storage::DataLayer>) {
        self.storage.queue_section_data(node, data);
    }

    pub fn retain_data(&mut self, cx: i32, cz: i32, retain: bool) {
        self.storage.retain_data(section_as_long(cx, 0, cz), retain);
    }

    pub fn update_section_status(&mut self, node: i64, section_empty: bool) {
        self.storage.update_section_status(node, section_empty);
    }

    /// `setLightEnabled(pos, enable)` (with SkyLightEngine's override)
    pub fn set_light_enabled(&mut self, g: &dyn LightChunkGetter, cx: i32, cz: i32, enable: bool) {
        let zero = section_as_long(cx, 0, cz);
        self.storage.set_light_enabled(zero, enable);
        if self.sky && enable {
            let sources = g.sources(cx, cz).unwrap_or(&self.empty_chunk_sources);
            let highest_non_source_y = sources.get_highest_lowest_source_y().wrapping_sub(1);
            let lowest_fully_source_section_y = (highest_non_source_y >> 4).wrapping_add(1);
            let top_section_y = self.storage.get_top_section_y(zero);
            let bottom_section_y = self.storage.get_bottom_section_y().max(lowest_fully_source_section_y);
            let mut sy = top_section_y.wrapping_sub(1);
            while sy >= bottom_section_y {
                if let Some(l) = self.storage.get_data_layer_to_write(section_as_long(cx, sy, cz)) {
                    let mut l = l.borrow_mut();
                    if l.is_empty() {
                        l.fill(15);
                    }
                }
                sy -= 1;
            }
        }
    }

    pub fn has_light_work(&self) -> bool {
        self.storage.has_inconsistencies() || !self.block_nodes_to_check.is_empty() || !self.decrease_queue.is_empty() || !self.increase_queue.is_empty()
    }

    /// `runLightUpdates()`
    pub fn run_light_updates(&mut self, g: &dyn LightChunkGetter) -> i32 {
        for node in self.block_nodes_to_check.to_vec() {
            self.check_node(g, node);
        }
        self.block_nodes_to_check.clear();
        self.block_nodes_to_check.trim(512);
        let mut count = 0;
        count += self.propagate_decreases(g);
        count += self.propagate_increases(g);
        self.storage.mark_new_inconsistencies();
        self.storage.swap_section_map();
        count
    }

    fn propagate_increases(&mut self, g: &dyn LightChunkGetter) -> i32 {
        let mut count = 0;
        while let Some((from_node, increase_data)) = self.increase_queue.pop_front() {
            let mut from_level = self.storage.get_stored_level(from_node);
            let from_target_level = entry::get_from_level(increase_data);
            if entry::is_increase_from_emission(increase_data) && from_level < from_target_level {
                self.storage.set_stored_level(from_node, from_target_level);
                from_level = from_target_level;
            }
            if from_level == from_target_level {
                self.propagate_increase(g, from_node, increase_data, from_level);
            }
            count += 1;
        }
        count
    }

    fn propagate_decreases(&mut self, g: &dyn LightChunkGetter) -> i32 {
        let mut count = 0;
        while let Some((from_node, decrease_data)) = self.decrease_queue.pop_front() {
            self.propagate_decrease(g, from_node, decrease_data);
            count += 1;
        }
        count
    }

    #[inline]
    fn enqueue_decrease(&mut self, from_node: i64, data: i64) {
        self.decrease_queue.push_back((from_node, data));
    }

    #[inline]
    fn enqueue_increase(&mut self, from_node: i64, data: i64) {
        self.increase_queue.push_back((from_node, data));
    }

    /// `getLightValue(pos)`
    pub fn get_light_value(&self, x: i32, y: i32, z: i32) -> i32 {
        self.storage.get_light_value(block_as_long(x, y, z))
    }

    // ---------------------------------------------------------------- BlockLightEngine

    fn get_emission(&self, g: &dyn LightChunkGetter, node: i64, state: u16) -> i32 {
        let emission = g.props().state(state).emission as i32;
        if emission > 0 && self.storage.light_on_in_section(block_to_section(node)) {
            emission
        } else {
            0
        }
    }

    fn check_node(&mut self, g: &dyn LightChunkGetter, node: i64) {
        if self.sky {
            return self.sky_check_node(g, node);
        }
        let section = block_to_section(node);
        if self.storage.storing_light_for_section(section) {
            let state = Self::state(g, node);
            let emission = self.get_emission(g, node, state);
            let old_level = self.storage.get_stored_level(node);
            if emission < old_level {
                self.storage.set_stored_level(node, 0);
                self.enqueue_decrease(node, entry::decrease_all_directions(old_level));
            } else {
                self.enqueue_decrease(node, pull_light_in_entry());
            }
            if emission > 0 {
                self.enqueue_increase(node, entry::increase_light_from_emission(emission, g.props().state(state).empty_shape));
            }
        }
    }

    fn propagate_increase(&mut self, g: &dyn LightChunkGetter, from_node: i64, increase_data: i64, from_level: i32) {
        let p = g.props();
        let mut from_state: Option<u16> = None;
        let empty_sections_below = if self.sky { self.count_empty_sections_below_if_at_border(from_node) } else { 0 };
        for dir in 0..6 {
            if !entry::should_propagate_in_direction(increase_data, dir) {
                continue;
            }
            let to_node = block_offset(from_node, dir);
            if !self.storage.storing_light_for_section(block_to_section(to_node)) {
                continue;
            }
            let to_level = self.storage.get_stored_level(to_node);
            let max_possible_new_to_level = from_level - 1;
            if max_possible_new_to_level <= to_level {
                continue;
            }
            let to_state = Self::state(g, to_node);
            let new_to_level = from_level - p.opacity(to_state);
            if new_to_level <= to_level {
                continue;
            }
            let fs = *from_state.get_or_insert_with(|| if entry::is_from_empty_shape(increase_data) { p.air } else { Self::state(g, from_node) });
            if !p.shape_occludes(fs, to_state, dir) {
                self.storage.set_stored_level(to_node, new_to_level);
                if new_to_level > 1 {
                    self.enqueue_increase(to_node, entry::increase_skip_one_direction(new_to_level, p.state(to_state).empty_shape, dir ^ 1));
                }
                if self.sky {
                    self.propagate_from_empty_sections(to_node, dir, new_to_level, true, empty_sections_below);
                }
            }
        }
    }

    fn propagate_decrease(&mut self, g: &dyn LightChunkGetter, from_node: i64, decrease_data: i64) {
        let empty_sections_below = if self.sky { self.count_empty_sections_below_if_at_border(from_node) } else { 0 };
        let old_from_level = entry::get_from_level(decrease_data);
        for dir in 0..6 {
            if !entry::should_propagate_in_direction(decrease_data, dir) {
                continue;
            }
            let to_node = block_offset(from_node, dir);
            if !self.storage.storing_light_for_section(block_to_section(to_node)) {
                continue;
            }
            let to_level = self.storage.get_stored_level(to_node);
            if to_level == 0 {
                continue;
            }
            if to_level <= old_from_level - 1 {
                if self.sky {
                    self.storage.set_stored_level(to_node, 0);
                    self.enqueue_decrease(to_node, entry::decrease_skip_one_direction(to_level, dir ^ 1));
                    self.propagate_from_empty_sections(to_node, dir, to_level, false, empty_sections_below);
                } else {
                    let to_state = Self::state(g, to_node);
                    let to_emission = self.get_emission(g, to_node, to_state);
                    self.storage.set_stored_level(to_node, 0);
                    if to_emission < to_level {
                        self.enqueue_decrease(to_node, entry::decrease_skip_one_direction(to_level, dir ^ 1));
                    }
                    if to_emission > 0 {
                        self.enqueue_increase(to_node, entry::increase_light_from_emission(to_emission, g.props().state(to_state).empty_shape));
                    }
                }
            } else {
                self.enqueue_increase(to_node, entry::increase_only_one_direction(to_level, false, dir ^ 1));
            }
        }
    }

    // ---------------------------------------------------------------- SkyLightEngine

    fn get_lowest_source_y(&self, g: &dyn LightChunkGetter, x: i32, z: i32, default: i32) -> i32 {
        match g.sources(x >> 4, z >> 4) {
            None => default,
            Some(s) => s.get_lowest_source_y(x & 15, z & 15),
        }
    }

    fn sky_check_node(&mut self, g: &dyn LightChunkGetter, node: i64) {
        let (x, y, z) = (block_x(node), block_y(node), block_z(node));
        let section = block_to_section(node);
        let lowest_source_y = if self.storage.light_on_in_section(section) { self.get_lowest_source_y(g, x, z, i32::MAX) } else { i32::MAX };
        if lowest_source_y != i32::MAX {
            self.update_sources_in_column(g, x, z, lowest_source_y);
        }
        if self.storage.storing_light_for_section(section) {
            let is_source = y >= lowest_source_y;
            if is_source {
                self.enqueue_decrease(node, remove_sky_source_entry());
                self.enqueue_increase(node, add_sky_source_entry());
            } else {
                let old_level = self.storage.get_stored_level(node);
                if old_level > 0 {
                    self.storage.set_stored_level(node, 0);
                    self.enqueue_decrease(node, entry::decrease_all_directions(old_level));
                } else {
                    self.enqueue_decrease(node, pull_light_in_entry());
                }
            }
        }
    }

    fn update_sources_in_column(&mut self, g: &dyn LightChunkGetter, x: i32, z: i32, lowest_source_y: i32) {
        let world_bottom_y = self.storage.get_bottom_section_y().wrapping_shl(4);
        self.remove_sources_below(x, z, lowest_source_y, world_bottom_y);
        self.add_sources_above(g, x, z, lowest_source_y, world_bottom_y);
    }

    fn remove_sources_below(&mut self, x: i32, z: i32, lowest_source_y: i32, world_bottom_y: i32) {
        if lowest_source_y <= world_bottom_y {
            return;
        }
        let (sx, sz) = (x >> 4, z >> 4);
        let start_y = lowest_source_y - 1;
        let mut sy = start_y >> 4;
        while self.storage.has_light_data_at_or_below(sy) {
            if self.storage.storing_light_for_section(section_as_long(sx, sy, sz)) {
                let section_bottom_y = sy << 4;
                let section_top_y = section_bottom_y + 15;
                let mut y = section_top_y.min(start_y);
                while y >= section_bottom_y {
                    let node = block_as_long(x, y, z);
                    if self.storage.get_stored_level(node) != 15 {
                        return;
                    }
                    self.storage.set_stored_level(node, 0);
                    self.enqueue_decrease(node, if y == lowest_source_y - 1 { remove_top_sky_source_entry() } else { remove_sky_source_entry() });
                    y -= 1;
                }
            }
            sy -= 1;
        }
    }

    fn add_sources_above(&mut self, g: &dyn LightChunkGetter, x: i32, z: i32, lowest_source_y: i32, world_bottom_y: i32) {
        let (sx, sz) = (x >> 4, z >> 4);
        let neighbor_lowest_source_y = self
            .get_lowest_source_y(g, x - 1, z, i32::MIN)
            .max(self.get_lowest_source_y(g, x + 1, z, i32::MIN))
            .max(self.get_lowest_source_y(g, x, z - 1, i32::MIN).max(self.get_lowest_source_y(g, x, z + 1, i32::MIN)));
        let start_y = lowest_source_y.max(world_bottom_y);
        let mut node = section_as_long(sx, start_y >> 4, sz);
        while !self.storage.is_above_data(node) {
            if self.storage.storing_light_for_section(node) {
                let section_bottom_y = section_y(node) << 4;
                let section_top_y = section_bottom_y + 15;
                for y in section_bottom_y.max(start_y)..=section_top_y {
                    let bn = block_as_long(x, y, z);
                    if self.storage.get_stored_level(bn) == 15 {
                        return;
                    }
                    self.storage.set_stored_level(bn, 15);
                    if y < neighbor_lowest_source_y || y == lowest_source_y {
                        self.enqueue_increase(bn, add_sky_source_entry());
                    }
                }
            }
            node = section_offset(node, 0, 1, 0);
        }
    }

    fn count_empty_sections_below_if_at_border(&self, node: i64) -> i32 {
        let y = block_y(node);
        if y & 15 != 0 {
            return 0;
        }
        let (x, z) = (block_x(node), block_z(node));
        let (lx, lz) = (x & 15, z & 15);
        if lx != 0 && lx != 15 && lz != 0 && lz != 15 {
            return 0;
        }
        let (sx, sy, sz) = (x >> 4, y >> 4, z >> 4);
        let mut n = 0;
        while !self.storage.storing_light_for_section(section_as_long(sx, sy - n - 1, sz)) && self.storage.has_light_data_at_or_below(sy - n - 1) {
            n += 1;
        }
        n
    }

    fn propagate_from_empty_sections(&mut self, to_node: i64, dir: usize, to_level: i32, increase: bool, empty_sections_below: i32) {
        if empty_sections_below == 0 {
            return;
        }
        let (x, z) = (block_x(to_node), block_z(to_node));
        let crossed = match dir {
            NORTH => z & 15 == 15,
            SOUTH => z & 15 == 0,
            WEST => x & 15 == 15,
            EAST => x & 15 == 0,
            _ => false,
        };
        if !crossed {
            return;
        }
        let y = block_y(to_node);
        let (sx, sz) = (x >> 4, z >> 4);
        let mut sy = (y >> 4) - 1;
        let bottom = sy - empty_sections_below + 1;
        while sy >= bottom {
            if !self.storage.storing_light_for_section(section_as_long(sx, sy, sz)) {
                sy -= 1;
                continue;
            }
            let min_y = sy << 4;
            for ly in (0..16).rev() {
                let bn = block_as_long(x, min_y + ly, z);
                if increase {
                    self.storage.set_stored_level(bn, to_level);
                    if to_level > 1 {
                        self.enqueue_increase(bn, entry::increase_skip_one_direction(to_level, true, dir ^ 1));
                    }
                } else {
                    self.storage.set_stored_level(bn, 0);
                    self.enqueue_decrease(bn, entry::decrease_skip_one_direction(to_level, dir ^ 1));
                }
            }
            sy -= 1;
        }
    }
}
