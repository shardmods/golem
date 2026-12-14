//! What the interaction code needs to know about block states: shapes for ray-picks, classes,
//! tags and properties, read from `golem::data`.

use golem::data::{self, GameData, OffsetType, ShapeKind, StateFlags};
use golem::version::Version;
use golem_math::direction::Axis;
use golem_math::shapes::{join_is_not_empty, BooleanOp};
use golem_math::{BlockPos, Direction, VoxelShape, Vec3, AABB};
use golem_sim::ShapeOffset;
use golem_world::Level;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Per-version lookup tables built once from the game data.
pub struct Table {
    pub d: &'static GameData,
    /// Every shape of the data file as a `VoxelShape`, by shape id (0 = empty, 1 = block).
    shapes: Vec<VoxelShape>,
    /// Block id per class name, for `state.is(Blocks.X)` style checks.
    block_ids: HashMap<&'static str, u32>,
    pub air: u16,
    /// Blocks whose `getShape` asks `context.isHoldingItem(asItem())`.
    pub scaffolding: Option<u32>,
    pub light: Option<u32>,
    pub light_item: Option<u32>,
    pub scaffolding_item: Option<u32>,
    /// `BlockState.instrument()` runs of non-harp states (data/state_facts_<ver>.txt, from the game).
    instruments: Vec<(u32, u32, &'static str)>,
    /// The client's built-in painting variants: (id, width, height, in `#placeable`).
    pub paintings: Vec<(&'static str, i32, i32, bool)>,
    /// `FireBlock.igniteOdds` by block id (data/state_facts_<ver>.txt, from the game; 0 = not flammable).
    ignite_odds: HashMap<u32, i32>,
    /// `JukeboxSong.lengthInTicks()` of each item's default `jukebox_playable` song (state_facts).
    jukebox_songs: HashMap<&'static str, i32>,
}

impl Table {
    fn build(d: &'static GameData, v: Version) -> Table {
        let shapes = (0..d.num_shapes() as u16)
            .map(|id| {
                let boxes: Vec<AABB> = d.shape_boxes(id).iter().map(|a| AABB::new(a.min[0], a.min[1], a.min[2], a.max[0], a.max[1], a.max[2])).collect();
                match id {
                    0 => VoxelShape::empty(),
                    1 => VoxelShape::block(),
                    _ => VoxelShape::from_aabbs(&boxes),
                }
            })
            .collect();
        let mut block_ids = HashMap::new();
        for (i, b) in d.blocks().iter().enumerate() {
            block_ids.insert(b.name, i as u32);
        }
        Table {
            d,
            shapes,
            block_ids,
            air: d.default_state("minecraft:air").unwrap_or(0) as u16,
            scaffolding: d.block_id("minecraft:scaffolding"),
            light: d.block_id("minecraft:light"),
            light_item: d.item_id("minecraft:light"),
            scaffolding_item: d.item_id("minecraft:scaffolding"),
            instruments: state_facts(v)
                .lines()
                .filter_map(|l| {
                    let f: Vec<&'static str> = l.split_whitespace().collect();
                    (f.len() == 4 && f[0] == "instrument").then(|| (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3]))
                })
                .collect(),
            paintings: state_facts(v)
                .lines()
                .filter_map(|l| {
                    let f: Vec<&'static str> = l.split_whitespace().collect();
                    (f.len() == 5 && f[0] == "painting").then(|| (f[1], f[2].parse().unwrap(), f[3].parse().unwrap(), f[4] == "1"))
                })
                .collect(),
            jukebox_songs: state_facts(v)
                .lines()
                .filter_map(|l| {
                    let f: Vec<&'static str> = l.split_whitespace().collect();
                    (f.len() == 3 && f[0] == "jukebox").then(|| (f[1], f[2].parse().unwrap()))
                })
                .collect(),
            ignite_odds: state_facts(v)
                .lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    (f.len() == 3 && f[0] == "ignite").then(|| (d.block_id(f[1]).expect("ignite: block") as u32, f[2].parse().unwrap()))
                })
                .collect(),
        }
    }

    pub fn get(v: Version) -> &'static Table {
        static TABLES: [OnceLock<Table>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        TABLES[v.idx()].get_or_init(|| Table::build(data::get(v), v))
    }

    /// `JukeboxSong.fromStack(new ItemStack(item)).lengthInTicks()` for an item id (`minecraft:music_disc_cat`).
    pub fn jukebox_song_length(&self, item: &str) -> Option<i32> {
        self.jukebox_songs.get(item).copied()
    }

    /// `FireBlock.igniteOdds.getInt(state.getBlock())`
    pub fn ignite_odds(&self, state: u16) -> i32 {
        self.ignite_odds.get(&(self.d.state(state as u32).block as u32)).copied().unwrap_or(0)
    }

    #[inline]
    pub fn shape(&self, id: u16) -> &VoxelShape {
        &self.shapes[id as usize]
    }

    /// Block registry id by full name (`minecraft:stone`).
    pub fn block_id(&self, name: &str) -> Option<u32> {
        self.block_ids.get(name).copied()
    }

    /// `state.is(Blocks.X)`
    #[inline]
    pub fn is_block(&self, state: u16, name: &str) -> bool {
        self.d.state_block(state as u32).name == name
    }

    #[inline]
    pub fn flags(&self, state: u16) -> StateFlags {
        self.d.state(state as u32).flags
    }

    #[inline]
    pub fn is_air(&self, state: u16) -> bool {
        self.flags(state).is_air()
    }

    /// Java class name of the state's block (`SlabBlock`).
    pub fn class(&self, state: u16) -> &'static str {
        self.d.class_name(self.d.state_block(state as u32).class)
    }

    /// `state.getBlock() instanceof X`
    pub fn instance_of(&self, state: u16, class: &str) -> bool {
        self.d.class_is(self.d.state_block(state as u32).class, class)
    }

    /// `state.is(BlockTags.X)` under vanilla tags.
    pub fn in_tag(&self, state: u16, tag: &str) -> bool {
        self.d.vanilla_tag_contains("block", tag, self.d.state(state as u32).block as u32)
    }

    /// `BlockStateBase.getOffset(pos)`
    pub fn offset(&self, state: u16, pos: BlockPos) -> Vec3 {
        let b = self.d.state_block(state as u32);
        let off = match b.offset_type {
            OffsetType::None => return Vec3::ZERO,
            OffsetType::Xz => ShapeOffset::Xz { max_horizontal: b.max_horizontal_offset },
            OffsetType::Xyz => ShapeOffset::Xyz { max_horizontal: b.max_horizontal_offset, max_vertical: b.max_vertical_offset },
        };
        off.evaluate(pos)
    }

    /// `BlockState.getShape(level, pos, CollisionContext.of(player))` (the outline shape):
    /// returns the shape and the offset it has to be moved by before the block position.
    ///
    /// `held_item` is the entity's main-hand item id (`EntityCollisionContext.heldItem`).
    pub fn outline(&self, state: u16, pos: BlockPos, held_item: Option<u32>) -> (&VoxelShape, Vec3) {
        let st = self.d.state(state as u32);
        let mut id = st.outline_shape;
        if st.flags.outline_depends_on_context() {
            let block = st.block as u32;
            if Some(block) == self.scaffolding {
                // ScaffoldingBlock.getShape: block shape while holding scaffolding
                if held_item.is_some() && held_item == self.scaffolding_item {
                    id = 1;
                }
            } else if Some(block) == self.light {
                // LightBlock.getShape: context.isHoldingItem(Items.LIGHT) ? block : empty
                id = if held_item.is_some() && held_item == self.light_item { 1 } else { 0 };
            }
        }
        // Only blocks whose getShape itself calls `state.getOffset(pos)` (flowers, bamboo,
        // mangrove propagules, speleothems) move their outline; tall grass, ferns and the like
        // have an offset function for rendering only. The data's OUTLINE_POS flag says which.
        let off = if st.flags.outline_depends_on_pos() { self.offset(state, pos) } else { Vec3::ZERO };
        (&self.shapes[id as usize], off)
    }

    /// The offset `getCollisionShape(level, pos, ...)` moves the state's collision shape by: the
    /// state's offset when its collision shape depends on the position (COLLISION_POS), else zero.
    pub fn collision_offset(&self, state: u16, pos: BlockPos) -> Vec3 {
        if self.flags(state).collision_depends_on_pos() {
            self.offset(state, pos)
        } else {
            Vec3::ZERO
        }
    }

    /// `BlockState.getInteractionShape(level, pos)`
    pub fn interaction(&self, state: u16) -> &VoxelShape {
        &self.shapes[self.d.state_shape_id(state as u32, ShapeKind::Interaction) as usize]
    }

    /// `BlockState.getCollisionShape(level, pos)` with `CollisionContext.empty()`.
    pub fn collision(&self, state: u16) -> &VoxelShape {
        &self.shapes[self.d.state(state as u32).collision_shape as usize]
    }

    /// Value of a block state property as text.
    #[inline]
    pub fn prop(&self, state: u16, name: &str) -> Option<&'static str> {
        self.d.state_prop(state as u32, name)
    }

    pub fn prop_is(&self, state: u16, name: &str, value: &str) -> bool {
        self.prop(state, name) == Some(value)
    }

    /// `state.setValue(prop, value)`; the state unchanged when the block has no such property.
    pub fn with(&self, state: u16, name: &str, value: &str) -> u16 {
        let block = self.d.state(state as u32).block as u32;
        let mut want: Vec<(&str, &str)> = self.d.state_props(state as u32).collect();
        let Some(slot) = want.iter_mut().find(|(n, _)| *n == name) else { return state };
        slot.1 = value;
        self.d.find_state(block, &want).map(|s| s as u16).unwrap_or(state)
    }

    /// `state.cycle(prop)`: the next value in the property's value order.
    pub fn cycle(&self, state: u16, name: &str) -> u16 {
        let b = self.d.state_block(state as u32);
        let Some(p) = self.d.block_props(b).iter().find(|p| p.name == name) else { return state };
        let values = self.d.prop_values(p);
        let Some(cur) = self.prop(state, name) else { return state };
        let i = values.iter().position(|v| *v == cur).unwrap_or(0);
        self.with(state, name, values[(i + 1) % values.len()])
    }

    /// `state.instrument().getSerializedName()`
    pub fn instrument(&self, state: u16) -> &'static str {
        let s = state as u32;
        match self.instruments.binary_search_by(|r| if r.1 < s { std::cmp::Ordering::Less } else if r.0 > s { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal }) {
            Ok(i) => self.instruments[i].2,
            Err(_) => "harp",
        }
    }

    /// `block.defaultBlockState()`
    pub fn default_state(&self, block: u32) -> u16 {
        self.d.block(block).default_state as u16
    }

    /// Block registry id of a state (`state.getBlock()`).
    #[inline]
    pub fn block_of(&self, state: u16) -> u32 {
        self.d.state(state as u32).block as u32
    }

    /// `a.is(b.getBlock())`
    #[inline]
    pub fn same_block(&self, a: u16, b: u16) -> bool {
        self.block_of(a) == self.block_of(b)
    }

    /// `Block.asItem()` (None for AIR).
    pub fn block_item(&self, block: u32) -> Option<u32> {
        self.d.block(block).item
    }

    /// `state.hasProperty(prop)`
    pub fn has_prop(&self, state: u16, name: &str) -> bool {
        self.prop(state, name).is_some()
    }

    /// `state.getValue(BooleanProperty)`; false when absent.
    pub fn get_bool(&self, state: u16, name: &str) -> bool {
        self.prop(state, name) == Some("true")
    }

    /// `state.getValue(IntegerProperty)`; 0 when absent.
    pub fn get_int(&self, state: u16, name: &str) -> i32 {
        self.prop(state, name).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// `state.getValue(EnumProperty<Direction>)`; DOWN when absent.
    pub fn get_dir(&self, state: u16, name: &str) -> Direction {
        self.prop(state, name).and_then(dir_by_name).unwrap_or(Direction::Down)
    }

    pub fn with_bool(&self, state: u16, name: &str, value: bool) -> u16 {
        self.with(state, name, if value { "true" } else { "false" })
    }

    pub fn with_int(&self, state: u16, name: &str, value: i32) -> u16 {
        self.with(state, name, &value.to_string())
    }

    pub fn with_dir(&self, state: u16, name: &str, value: Direction) -> u16 {
        self.with(state, name, dir_name(value))
    }

    /// `block.defaultBlockState()` by registry name (`minecraft:air`).
    pub fn default_of(&self, name: &str) -> u16 {
        self.d.default_state(name).map(|s| s as u16).unwrap_or(self.air)
    }

    /// `state.isFaceSturdy(level, pos, direction, supportType)` (no block reads the level for it).
    pub fn face_sturdy(&self, state: u16, direction: Direction, support: data::SupportType) -> bool {
        let d = match direction {
            Direction::Down => data::Direction::Down,
            Direction::Up => data::Direction::Up,
            Direction::North => data::Direction::North,
            Direction::South => data::Direction::South,
            Direction::West => data::Direction::West,
            Direction::East => data::Direction::East,
        };
        self.d.state_extra(state as u32).is_face_sturdy(d, support)
    }

    /// `state.getFluidState()`
    pub fn fluid(&self, state: u16) -> &'static data::FluidState {
        self.d.state_fluid(state as u32)
    }

    /// Fluid registry name of a state's fluid (`minecraft:empty`, `minecraft:water`, `minecraft:flowing_water`, ...).
    pub fn fluid_name(&self, state: u16) -> &'static str {
        self.d.fluid(self.fluid(state).fluid as u32).name
    }

    /// `state.getFluidState().is(Fluids.WATER)` (the source fluid type, any amount).
    pub fn fluid_is_water(&self, state: u16) -> bool {
        self.fluid_name(state) == "minecraft:water"
    }

    /// `state.getFluidState().is(FluidTags.WATER)` (water or flowing water).
    pub fn fluid_in_water_tag(&self, state: u16) -> bool {
        let f = self.fluid(state).fluid as u32;
        self.d.vanilla_tag_contains("fluid", "water", f)
    }

    /// `state.getFluidState().is(FluidTags.LAVA)`
    pub fn fluid_in_lava_tag(&self, state: u16) -> bool {
        let f = self.fluid(state).fluid as u32;
        self.d.vanilla_tag_contains("fluid", "lava", f)
    }
}

// Face shapes (moved here from the connecting batch, where a worker ported them).

/// `VoxelShape.isCubeLikeAlong(axis)`: the shape's grid along `axis` is exactly [0, 1].
pub fn cube_like_along(s: &VoxelShape, axis: Axis) -> bool {
    let c = s.coords(axis);
    c.size() == 2 && c.get(0).abs() <= 1.0E-7 && (c.get(1) - 1.0).abs() <= 1.0E-7
}

/// `VoxelShape.findIndex(axis, coord)` cell as a box: the grid cell along `axis` that holds
/// `coord` (the bottom cell for DOWN / UP are the extremes used by `calculateFace`), with the
/// other two axes spanning [0, 1]. None when the coordinate is outside the shape's grid.
fn cell_slab(s: &VoxelShape, axis: Axis, positive: bool) -> Option<VoxelShape> {
    let c = s.coords(axis);
    let n = c.size();
    let coord = if positive { 0.9999999 } else { 1.0E-7 };
    // largest j with coords[j] <= coord (or -1)
    let mut j: i32 = -1;
    for i in 0..n {
        if c.get(i) <= coord {
            j = i;
        } else {
            break;
        }
    }
    if j < 0 || j + 1 >= n {
        return None;
    }
    let mut min = [0.0f64; 3];
    let mut max = [1.0f64; 3];
    min[axis.ordinal()] = c.get(j);
    max[axis.ordinal()] = c.get(j + 1);
    Some(VoxelShape::box_shape(min[0], min[1], min[2], max[0], max[1], max[2]))
}

/// `calculateFace` gives `Shapes.block()` for a slice that is cube-like (`SliceShape.isCubeLike`
/// judges the slice's own cells): the slice cell is entirely filled.
pub fn slice_is_block(s: &VoxelShape, axis: Axis, positive: bool) -> bool {
    match cell_slab(s, axis, positive) {
        Some(slab) => !join_is_not_empty(slab.view(), s.view(), BooleanOp::OnlyFirst),
        None => false,
    }
}

/// `Block.isFaceFull(shape, direction)` = `isShapeFullBlock(shape.getFaceShape(direction))`.
/// `getFaceShape` is the shape itself when cube-like along the axis of `direction`, else the
/// slice at that end, which is `Shapes.block()` when cube-like; `isShapeFullBlock` is "equals block".
pub fn is_face_full(s: &VoxelShape, dir: Direction) -> bool {
    if s.is_empty() {
        return false;
    }
    let axis = dir.axis();
    let positive = matches!(dir, Direction::Up | Direction::East | Direction::South);
    if cube_like_along(s, axis) {
        let block = VoxelShape::block();
        !join_is_not_empty(block.view(), s.view(), BooleanOp::NotSame)
    } else {
        slice_is_block(s, axis, positive)
    }
}

/// `MultifaceBlock.canAttachTo(level, directionTowardsNeighbour, neighbourPos, neighbourState)`:
/// `isFaceFull(getBlockSupportShape, dir.opposite()) || isFaceFull(getCollisionShape, dir.opposite())`.
pub fn multiface_can_attach_to(t: &Table, direction: Direction, neighbour_state: u16) -> bool {
    t.face_sturdy(neighbour_state, direction.opposite(), data::SupportType::Full) || is_face_full(t.collision(neighbour_state), direction.opposite())
}

pub(crate) fn state_facts(v: Version) -> &'static str {
    match v {
        Version::V26_1 => include_str!("../../data/state_facts_26.1.2.txt"),
        Version::V26_2 => include_str!("../../data/state_facts_26.2.txt"),
        Version::V26_3 => include_str!("../../data/state_facts_26.3.txt"),
    }
}

/// `Direction.getSerializedName()`
pub fn dir_name(d: Direction) -> &'static str {
    match d {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// `Direction.byName(name)`
pub fn dir_by_name(name: &str) -> Option<Direction> {
    Some(match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        "east" => Direction::East,
        _ => return None,
    })
}

/// `Level.getBlockState(pos)`
#[inline]
pub fn get(level: &Level, pos: BlockPos) -> u16 {
    level.get(pos.x, pos.y, pos.z)
}
