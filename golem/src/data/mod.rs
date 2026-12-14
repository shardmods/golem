//! Ground-truth game data, extracted from the real game by `extractor/` into `golem/data/<ver>.bin`.
//!
//! Nothing in the data files is hand-typed: registries, block states, shapes, items, entity types,
//! attributes and tags are dumped from a booted copy of each supported version. Floating point
//! values are stored as raw IEEE bits. See `extractor/README.md` for the file format.
//!
//! ```ignore
//! let d = data::get(data::Ver::V26_3);
//! let s = d.state(state_id);                 // 32-byte hot record, O(1)
//! if !s.flags.is_air() { for bb in d.collision_boxes(state_id) { /* ... */ } }
//! ```
//!
//! Loading parses the embedded file once per version (a few ms) into flat tables; every lookup
//! after that is allocation-free.

use std::collections::HashMap;
use std::sync::OnceLock;

mod format;
#[cfg(test)]
mod tests;


/// Versions with an embedded data file. Converts to and from [`crate::version::Version`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
#[repr(u8)]
pub enum Ver {
    /// 26.1.x (data extracted from 26.1.2, protocol 775)
    V26_1 = 0,
    /// 26.2 (protocol 776)
    V26_2 = 1,
    /// 26.3 (protocol 777)
    V26_3 = 2,
}

impl Ver {
    pub const ALL: [Ver; 3] = [Ver::V26_1, Ver::V26_2, Ver::V26_3];

    /// The exact game version the data file was extracted from.
    pub const fn game_version(self) -> &'static str {
        match self {
            Ver::V26_1 => "26.1.2",
            Ver::V26_2 => "26.2",
            Ver::V26_3 => "26.3",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Ver::V26_1 => include_bytes!("../../data/26.1.2.bin"),
            Ver::V26_2 => include_bytes!("../../data/26.2.bin"),
            Ver::V26_3 => include_bytes!("../../data/26.3.bin"),
        }
    }
}

impl From<crate::version::Version> for Ver {
    fn from(v: crate::version::Version) -> Ver {
        Ver::ALL[v as u8 as usize]
    }
}

impl From<Ver> for crate::version::Version {
    fn from(v: Ver) -> Self {
        crate::version::Version::ALL[v as usize]
    }
}

/// The game data for a version. Parsed on first use, then shared for the life of the process.
pub fn get(ver: impl Into<Ver>) -> &'static GameData {
    static CELLS: [OnceLock<GameData>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let ver = ver.into();
    CELLS[ver as usize].get_or_init(|| {
        GameData::parse(ver, ver.bytes())
            .unwrap_or_else(|e| panic!("embedded game data for {} is invalid: {e}", ver.game_version()))
    })
}

/// "No value" marker used for optional ids in the file.
const NONE: u32 = u32::MAX;

// ------------------------------------------------------------------------------------------------
// Plain data types
// ------------------------------------------------------------------------------------------------

/// Axis-aligned box in block-local coordinates, exactly as the game's `AABB`.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(C)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Per-state boolean properties. Bit values are part of the file format.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[repr(transparent)]
pub struct StateFlags(pub u32);

macro_rules! state_flags {
    ($($(#[$doc:meta])* $konst:ident / $getter:ident = $bit:expr;)*) => {
        impl StateFlags {
            $($(#[$doc])* pub const $konst: u32 = 1 << $bit;)*
            $($(#[$doc])* #[inline(always)] pub const fn $getter(self) -> bool { self.0 & (1 << $bit) != 0 })*
            /// (constant name, bit mask) for every defined flag.
            pub const NAMES: &'static [(&'static str, u32)] = &[$((stringify!($konst), 1 << $bit)),*];
        }
    };
}

state_flags! {
    /// `BlockState.isAir()`
    AIR / is_air = 0;
    /// `BlockState.canBeReplaced()` (the static part; placement context can still veto)
    REPLACEABLE / is_replaceable = 1;
    /// `BlockState.blocksMotion()`. The concept was removed in 26.3; always false there
    /// (see [`GameData::has_blocks_motion`]).
    BLOCKS_MOTION / blocks_motion = 2;
    /// `BlockState.isSolid()` (the legacy solid flag)
    SOLID / is_solid = 3;
    /// `BlockState.liquid()`
    LIQUID / is_liquid = 4;
    REQUIRES_TOOL / requires_correct_tool = 5;
    /// `isSuffocating(EmptyBlockGetter, ZERO)`. On 26.3 this is tag driven: the stored bit is the
    /// value under vanilla tags and [`GameData::tag_rule`] names the tag that controls it.
    SUFFOCATING / is_suffocating = 6;
    /// `isViewBlocking`. Render-only. On 26.3 evaluated for a near-plane box covering the whole block.
    VIEW_BLOCKING / is_view_blocking = 7;
    REDSTONE_CONDUCTOR / is_redstone_conductor = 8;
    CAN_OCCLUDE / can_occlude = 9;
    SOLID_RENDER / is_solid_render = 10;
    HAS_BLOCK_ENTITY / has_block_entity = 11;
    /// The stored collision shape is exactly the unit cube.
    COLLISION_FULL_BLOCK / is_collision_full_block = 12;
    /// The stored collision shape reaches outside the unit cube (fences, walls, ...).
    LARGE_COLLISION / has_large_collision = 13;
    /// The real collision shape depends on the `CollisionContext` (entity, sneaking, held item,
    /// being above the block). The stored shape is the one for `CollisionContext.empty()`.
    COLLISION_CTX / collision_depends_on_context = 14;
    /// The real collision shape reads the world (block entity or neighbours).
    COLLISION_LEVEL / collision_depends_on_level = 15;
    /// The real collision shape depends on the block position (random offset). The stored shape
    /// is the un-offset base; the real one is `base.move(offset(pos))`.
    COLLISION_POS / collision_depends_on_pos = 16;
    /// As `COLLISION_CTX`, for the outline shape (`getShape`).
    OUTLINE_CTX / outline_depends_on_context = 17;
    OUTLINE_LEVEL / outline_depends_on_level = 18;
    OUTLINE_POS / outline_depends_on_pos = 19;
    /// The block has an offset function (`OffsetType` XZ or XYZ).
    HAS_OFFSET / has_offset = 20;
    /// `Block.hasDynamicShape()`
    DYNAMIC_SHAPE / has_dynamic_shape = 21;
    USE_SHAPE_FOR_LIGHT_OCCLUSION / use_shape_for_light_occlusion = 22;
    PROPAGATES_SKYLIGHT / propagates_skylight_down = 23;
    IGNITED_BY_LAVA / ignited_by_lava = 24;
    RANDOMLY_TICKING / is_randomly_ticking = 25;
    SIGNAL_SOURCE / is_signal_source = 26;
    /// The block's `hasCollision` property.
    HAS_COLLISION / has_collision = 27;
    /// The state's fluid state is the empty fluid.
    EMPTY_FLUID / has_no_fluid = 28;
}

impl StateFlags {
    /// Any of the three "the stored collision shape is not the whole truth" bits.
    pub const COLLISION_DYNAMIC: u32 = Self::COLLISION_CTX | Self::COLLISION_LEVEL | Self::COLLISION_POS;
    /// Any of the three "the stored outline shape is not the whole truth" bits.
    pub const OUTLINE_DYNAMIC: u32 = Self::OUTLINE_CTX | Self::OUTLINE_LEVEL | Self::OUTLINE_POS;

    #[inline(always)]
    pub const fn has(self, mask: u32) -> bool {
        self.0 & mask != 0
    }
    #[inline(always)]
    pub const fn is_collision_dynamic(self) -> bool {
        self.0 & Self::COLLISION_DYNAMIC != 0
    }
    #[inline(always)]
    pub const fn is_outline_dynamic(self) -> bool {
        self.0 & Self::OUTLINE_DYNAMIC != 0
    }
}

/// `PushReaction` (piston behaviour). 26.3 renamed and reordered the Java enum; the loader maps
/// both spellings onto this one, by constant name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum PushReaction {
    /// `NORMAL` (26.3: `PUSH_PULL`)
    Normal = 0,
    /// `DESTROY` (26.3: `POPPED`)
    Destroy = 1,
    /// `BLOCK` (26.3: `IMMOVEABLE`)
    Block = 2,
    /// `IGNORE` (26.3: `IGNORE_ENTITY`)
    Ignore = 3,
    /// `PUSH_ONLY` (26.3: `PUSH`)
    PushOnly = 4,
}

/// Hot per-state record: everything the physics loop reads, in 32 bytes.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BlockState {
    pub flags: StateFlags,
    /// Owning block (id in `minecraft:block`).
    pub block: u16,
    /// Collision shape id (`getCollisionShape(EmptyBlockGetter, ZERO, CollisionContext.empty())`).
    pub collision_shape: u16,
    /// Outline shape id (`getShape`).
    pub outline_shape: u16,
    /// Fluid state id (index for [`GameData::fluid_state`]); 0 is the empty fluid.
    pub fluid_state: u8,
    pub light_emission: u8,
    pub friction: f32,
    pub speed_factor: f32,
    pub jump_factor: f32,
    /// Hardness (`getDestroySpeed`); -1.0 is unbreakable.
    pub destroy_speed: f32,
    push_reaction: u8,
    pub light_dampening: u8,
    /// Index for [`GameData::tag_rule`]; 0 means no flag of this state depends on tags.
    pub tag_rule: u16,
}

impl BlockState {
    #[inline]
    pub fn push_reaction(&self) -> PushReaction {
        match self.push_reaction {
            0 => PushReaction::Normal,
            1 => PushReaction::Destroy,
            2 => PushReaction::Block,
            3 => PushReaction::Ignore,
            _ => PushReaction::PushOnly,
        }
    }
}

/// Which of context / world / position a shape function depends on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ShapeDeps(pub u8);

impl ShapeDeps {
    pub const CTX: u8 = 1;
    pub const LEVEL: u8 = 2;
    pub const POS: u8 = 4;
    pub const fn is_static(self) -> bool {
        self.0 == 0
    }
    pub const fn context(self) -> bool {
        self.0 & Self::CTX != 0
    }
    pub const fn level(self) -> bool {
        self.0 & Self::LEVEL != 0
    }
    pub const fn pos(self) -> bool {
        self.0 & Self::POS != 0
    }
}

/// The game's five block shape queries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ShapeKind {
    Collision = 0,
    Outline = 1,
    Visual = 2,
    Support = 3,
    Interaction = 4,
}

/// Cold per-state record: shapes and facts the physics loop does not need.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BlockStateExtra {
    /// `getVisualShape`
    pub visual_shape: u16,
    /// `getBlockSupportShape`
    pub support_shape: u16,
    /// `getInteractionShape`
    pub interaction_shape: u16,
    /// `getOcclusionShape`
    pub occlusion_shape: u16,
    /// `isFaceSturdy` bits: `direction.ordinal() * 3 + supportType.ordinal()`.
    pub face_sturdy: u32,
    shape_deps: u16,
}

/// `Direction`, by ordinal.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Direction {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

/// `SupportType`, by ordinal.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum SupportType {
    Full = 0,
    Center = 1,
    Rigid = 2,
}

impl BlockStateExtra {
    #[inline]
    pub fn is_face_sturdy(&self, dir: Direction, support: SupportType) -> bool {
        self.face_sturdy & (1 << (dir as u32 * 3 + support as u32)) != 0
    }
    #[inline]
    pub fn shape_deps(&self, kind: ShapeKind) -> ShapeDeps {
        ShapeDeps((self.shape_deps >> (kind as u16 * 3)) as u8 & 7)
    }
}

/// `BlockBehaviour.OffsetType`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum OffsetType {
    None = 0,
    Xz = 1,
    Xyz = 2,
}

/// The kind of a block state property.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum PropKind {
    Bool = 0,
    Int = 1,
    Enum = 2,
}

/// A block state property and its possible values, in the game's order.
#[derive(Clone, Debug)]
pub struct Prop {
    pub name: &'static str,
    pub kind: PropKind,
    values_start: u32,
    values_len: u32,
}

#[derive(Clone, Debug)]
pub struct Block {
    /// Registry name, e.g. `minecraft:stone`.
    pub name: &'static str,
    /// Class id of the block's Java class (see [`GameData::class_name`], [`GameData::class_extends`]).
    pub class: u32,
    pub first_state: u32,
    pub num_states: u32,
    pub default_state: u32,
    /// The block's item (`asItem`), if it has one.
    pub item: Option<u32>,
    pub friction: f32,
    pub speed_factor: f32,
    pub jump_factor: f32,
    pub explosion_resistance: f32,
    /// `defaultDestroyTime()`
    pub destroy_time: f32,
    /// `getBounceRestitution()` (26.2+; 0 in 26.1.x where the property does not exist).
    pub bounce_restitution: f32,
    pub has_collision: bool,
    pub dynamic_shape: bool,
    pub offset_type: OffsetType,
    /// `getMaxHorizontalOffset()`; only meaningful when `offset_type != None`.
    pub max_horizontal_offset: f32,
    /// `getMaxVerticalOffset()`; only meaningful when `offset_type == Xyz`.
    pub max_vertical_offset: f32,
    props_start: u32,
    props_len: u32,
    prop_values_offset: u32,
}

/// A deduplicated voxel shape. The AABB list is `VoxelShape.toAabbs()`; the coordinate lists and
/// voxel bitset are the game's exact internal representation, for a bit-exact port of
/// `VoxelShape.collide`.
#[derive(Clone, Copy, Debug)]
pub struct Shape<'a> {
    data: &'a GameData,
    meta: &'a ShapeMeta,
}

#[derive(Clone, Copy, Debug)]
struct ShapeMeta {
    kind: u8,
    flags: u8,
    nx: u32,
    ny: u32,
    nz: u32,
    aabb_start: u32,
    aabb_len: u32,
    coords_start: u32,
    voxels: &'static [u8],
}

/// The Java class of a shape; `CubeVoxelShape` has its own `findIndex`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ShapeClass {
    Array = 0,
    Cube = 1,
    Slice = 2,
}

impl<'a> Shape<'a> {
    /// `VoxelShape.toAabbs()`, in the game's order.
    #[inline]
    pub fn aabbs(&self) -> &'a [Aabb] {
        &self.data.aabbs[self.meta.aabb_start as usize..(self.meta.aabb_start + self.meta.aabb_len) as usize]
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.meta.aabb_len == 0
    }
    /// This is the very `Shapes.block()` instance (the game takes identity fast paths on it).
    #[inline]
    pub fn is_block_instance(&self) -> bool {
        self.meta.flags & 1 != 0
    }
    /// This is the very `Shapes.empty()` instance.
    #[inline]
    pub fn is_empty_instance(&self) -> bool {
        self.meta.flags & 2 != 0
    }
    pub fn class(&self) -> ShapeClass {
        match self.meta.kind {
            0 => ShapeClass::Array,
            1 => ShapeClass::Cube,
            _ => ShapeClass::Slice,
        }
    }
    /// Voxel grid size along x, y, z.
    #[inline]
    pub fn size(&self) -> [u32; 3] {
        [self.meta.nx, self.meta.ny, self.meta.nz]
    }
    /// `getCoords(axis)`: `size[axis] + 1` grid coordinates. Axis 0 = x, 1 = y, 2 = z.
    #[inline]
    pub fn coords(&self, axis: usize) -> &'a [f64] {
        let m = self.meta;
        let (start, len) = match axis {
            0 => (m.coords_start, m.nx + 1),
            1 => (m.coords_start + m.nx + 1, m.ny + 1),
            2 => (m.coords_start + m.nx + m.ny + 2, m.nz + 1),
            _ => panic!("axis out of range"),
        };
        &self.data.coords[start as usize..(start + len) as usize]
    }
    /// `DiscreteVoxelShape.isFull(x, y, z)`; false outside the grid.
    #[inline]
    pub fn is_full(&self, x: u32, y: u32, z: u32) -> bool {
        let m = self.meta;
        if x >= m.nx || y >= m.ny || z >= m.nz {
            return false;
        }
        let i = ((x * m.ny + y) * m.nz + z) as usize;
        m.voxels[i >> 3] & (1 << (i & 7)) != 0
    }
}

#[derive(Clone, Debug)]
pub struct Fluid {
    pub name: &'static str,
    pub class: u32,
    /// `FlowingFluid.getSource()` (itself for non-flowing fluids). Two fluids are "the same"
    /// (`Fluid.isSame`) when their source ids match.
    pub source: u32,
    /// `FlowingFluid.getFlowing()`
    pub flowing: u32,
    pub first_state: u32,
    pub num_states: u32,
    pub default_state: u32,
    pub bucket_item: Option<u32>,
    pub explosion_resistance: f32,
}

/// A fluid state (id from `Fluid.FLUID_STATE_REGISTRY`).
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct FluidState {
    /// Fluid id in `minecraft:fluid`.
    pub fluid: u16,
    /// `getAmount()`: 0 for empty, 1..=8.
    pub amount: u8,
    flags: u8,
    /// `getOwnHeight()`
    pub own_height: f32,
    /// `createLegacyBlock()`: the block state this fluid state places.
    pub legacy_block_state: u32,
}

impl FluidState {
    #[inline]
    pub fn is_source(&self) -> bool {
        self.flags & 1 != 0
    }
    #[inline]
    pub fn is_falling(&self) -> bool {
        self.flags & 2 != 0
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.flags & 4 != 0
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub name: &'static str,
    pub class: u32,
    /// For `BlockItem`s, the block it places.
    pub block: Option<u32>,
    pub max_stack_size: u32,
    /// 0 when the item is not damageable.
    pub max_damage: u32,
    comps_start: u32,
    comps_len: u32,
}

/// One default data component of an item (built against the vanilla registries).
#[derive(Clone, Copy, Debug)]
pub struct Component {
    /// Id in `minecraft:data_component_type`.
    pub type_id: u32,
    /// The value in the game's own network encoding, or `None` when it references a data-driven
    /// registry (whose network ids only exist per session).
    pub network_bytes: Option<&'static [u8]>,
}

#[derive(Clone, Debug)]
pub struct EntityType {
    pub name: &'static str,
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    flags: u8,
    /// `MobCategory` ordinal; see [`GameData::mob_category_name`].
    pub category: u8,
    /// In chunks.
    pub client_tracking_range: u32,
    pub update_interval: u32,
    /// Class id of the entity's Java class (`Zombie`, `ItemEntity`, `Player`, ...).
    pub class: u32,
}

impl EntityType {
    /// Fixed dimensions (not scaled by the `scale` attribute / baby state).
    pub fn fixed(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn fire_immune(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn can_summon(&self) -> bool {
        self.flags & 4 != 0
    }
    pub fn can_serialize(&self) -> bool {
        self.flags & 8 != 0
    }
    pub fn track_deltas(&self) -> bool {
        self.flags & 16 != 0
    }
    pub fn can_spawn_far_from_player(&self) -> bool {
        self.flags & 32 != 0
    }
    pub fn is_living(&self) -> bool {
        self.flags & 64 != 0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Attribute {
    pub name: &'static str,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub client_syncable: bool,
    /// `Attribute.Sentiment` ordinal (0 positive, 1 neutral, 2 negative).
    pub sentiment: u8,
}

/// `AttributeModifier.Operation`, by id.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Operation {
    AddValue = 0,
    AddMultipliedBase = 1,
    AddMultipliedTotal = 2,
}

/// `MobEffectCategory`, by ordinal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EffectCategory {
    Beneficial = 0,
    Harmful = 1,
    Neutral = 2,
}

/// An attribute modifier a mob effect applies. `amount` is for amplifier 0; the game scales it
/// linearly, `amount * (amplifier + 1)` (checked by the extractor).
#[derive(Clone, Copy, Debug)]
pub struct EffectModifier {
    pub attribute: u32,
    pub id: &'static str,
    pub amount: f64,
    pub operation: Operation,
}

#[derive(Clone, Debug)]
pub struct MobEffect {
    pub name: &'static str,
    pub class: u32,
    pub category: EffectCategory,
    pub instantaneous: bool,
    pub color: i32,
    mods_start: u32,
    mods_len: u32,
}

/// A static registry: names in network-id order.
#[derive(Debug)]
pub struct Registry {
    pub name: &'static str,
    names: Vec<&'static str>,
    by_name: HashMap<&'static str, u32>,
}

impl Registry {
    #[inline]
    pub fn len(&self) -> usize {
        self.names.len()
    }
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
    /// Network id -> registry name (`minecraft:stone`).
    #[inline]
    pub fn name_of(&self, id: u32) -> Option<&'static str> {
        self.names.get(id as usize).copied()
    }
    /// Registry name -> network id. Accepts `minecraft:stone` or just `stone`.
    #[inline]
    pub fn id(&self, name: &str) -> Option<u32> {
        self.by_name.get(name).copied()
    }
    /// All names, indexed by network id.
    pub fn names(&self) -> &[&'static str] {
        &self.names
    }
}

struct TagSet {
    registry: &'static str,
    by_name: HashMap<&'static str, (u32, u32)>,
    names: Vec<&'static str>,
}

/// Game data of one version. Obtain with [`get`].
pub struct GameData {
    pub ver: Ver,
    /// Version id from the jar's `version.json`, e.g. `26.1.2`.
    pub version_id: &'static str,
    pub version_name: &'static str,
    pub protocol_version: u32,
    pub world_version: u32,
    pub series: &'static str,
    /// The jar's `version.json`, verbatim.
    pub version_json: &'static str,
    caps: u32,

    registries: Vec<Registry>,
    registry_by_name: HashMap<&'static str, u32>,
    block_registry: u32,
    item_registry: u32,
    entity_registry: u32,

    classes: Vec<(&'static str, u32)>,
    class_by_name: HashMap<&'static str, u32>,
    enums: HashMap<&'static str, Vec<&'static str>>,

    blocks: Vec<Block>,
    props: Vec<Prop>,
    prop_values: Vec<&'static str>,
    state_prop_values: &'static [u8],
    states: Vec<BlockState>,
    states_extra: Vec<BlockStateExtra>,
    tag_rules: Vec<(u32, u32)>,
    tag_rule_entries: Vec<(&'static str, u32)>,

    shapes: Vec<ShapeMeta>,
    aabbs: Vec<Aabb>,
    coords: Vec<f64>,

    fluids: Vec<Fluid>,
    fluid_states: Vec<FluidState>,
    items: Vec<Item>,
    components: Vec<Component>,
    entity_types: Vec<EntityType>,
    attributes: Vec<Attribute>,
    effects: Vec<MobEffect>,
    effect_mods: Vec<EffectModifier>,
    default_attrs: Vec<(u32, u32)>,
    default_attr_values: Vec<(u32, f64)>,
    tag_sets: Vec<TagSet>,
    tag_ids: Vec<u32>,
}

impl std::fmt::Debug for GameData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GameData({})", self.version_id)
    }
}

// ------------------------------------------------------------------------------------------------
// Read API
// ------------------------------------------------------------------------------------------------

impl GameData {
    // ---- registries -----------------------------------------------------------------------

    /// All static registries, in registry-of-registries order.
    pub fn registries(&self) -> &[Registry] {
        &self.registries
    }
    /// A registry by name (`minecraft:block` or `block`).
    pub fn registry(&self, name: &str) -> Option<&Registry> {
        self.registry_by_name.get(name).map(|&i| &self.registries[i as usize])
    }
    /// Network id of `entry` in `registry`.
    pub fn registry_id(&self, registry: &str, entry: &str) -> Option<u32> {
        self.registry(registry)?.id(entry)
    }
    /// Name of network id `id` in `registry`.
    pub fn registry_name(&self, registry: &str, id: u32) -> Option<&'static str> {
        self.registry(registry)?.name_of(id)
    }
    #[inline]
    pub fn block_registry(&self) -> &Registry {
        &self.registries[self.block_registry as usize]
    }
    #[inline]
    pub fn item_registry(&self) -> &Registry {
        &self.registries[self.item_registry as usize]
    }
    #[inline]
    pub fn entity_type_registry(&self) -> &Registry {
        &self.registries[self.entity_registry as usize]
    }

    // ---- classes ---------------------------------------------------------------------------

    /// Simple Java class name for a class id (`SlimeBlock`, `BlockItem`, `Zombie`, ...).
    pub fn class_name(&self, class: u32) -> &'static str {
        self.classes[class as usize].0
    }
    /// Class id for a simple Java class name, if any dumped object is (or extends) it.
    pub fn class_id(&self, name: &str) -> Option<u32> {
        self.class_by_name.get(name).copied()
    }
    /// Superclass of a class id (`None` at the top of the dumped hierarchy).
    pub fn class_parent(&self, class: u32) -> Option<u32> {
        let p = self.classes[class as usize].1;
        (p != NONE).then_some(p)
    }
    /// `class` is `ancestor` or a subclass of it (Java `instanceof`, classes only).
    pub fn class_extends(&self, mut class: u32, ancestor: u32) -> bool {
        loop {
            if class == ancestor {
                return true;
            }
            class = self.classes[class as usize].1;
            if class == NONE {
                return false;
            }
        }
    }
    /// Convenience: is `class` named `name`, or a subclass of a class named `name`?
    pub fn class_is(&self, class: u32, name: &str) -> bool {
        self.class_id(name).is_some_and(|a| self.class_extends(class, a))
    }

    // ---- blocks and states ------------------------------------------------------------------

    #[inline]
    pub fn num_blocks(&self) -> usize {
        self.blocks.len()
    }
    #[inline]
    pub fn num_states(&self) -> usize {
        self.states.len()
    }
    #[inline]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    /// Block by id in `minecraft:block`. Panics when out of range.
    #[inline]
    pub fn block(&self, id: u32) -> &Block {
        &self.blocks[id as usize]
    }
    pub fn block_id(&self, name: &str) -> Option<u32> {
        self.block_registry().id(name)
    }
    pub fn block_by_name(&self, name: &str) -> Option<&Block> {
        self.block_id(name).map(|i| self.block(i))
    }
    /// All hot state records, indexed by global block state id.
    #[inline]
    pub fn states(&self) -> &[BlockState] {
        &self.states
    }
    /// Hot record of a global block state id. Panics when out of range.
    #[inline(always)]
    pub fn state(&self, state: u32) -> &BlockState {
        &self.states[state as usize]
    }
    #[inline(always)]
    pub fn get_state(&self, state: u32) -> Option<&BlockState> {
        self.states.get(state as usize)
    }
    /// Cold record of a global block state id.
    #[inline]
    pub fn state_extra(&self, state: u32) -> &BlockStateExtra {
        &self.states_extra[state as usize]
    }
    /// The block owning a state.
    #[inline]
    pub fn state_block(&self, state: u32) -> &Block {
        &self.blocks[self.states[state as usize].block as usize]
    }
    /// Default state id of a block name.
    pub fn default_state(&self, block_name: &str) -> Option<u32> {
        self.block_by_name(block_name).map(|b| b.default_state)
    }

    /// The properties of a block, in the game's order.
    pub fn block_props(&self, block: &Block) -> &[Prop] {
        &self.props[block.props_start as usize..(block.props_start + block.props_len) as usize]
    }
    /// The possible values of a property, in the game's order.
    pub fn prop_values(&self, prop: &Prop) -> &[&'static str] {
        &self.prop_values[prop.values_start as usize..(prop.values_start + prop.values_len) as usize]
    }
    /// Value indices (into each property's value list) of a state, one byte per block property.
    #[inline]
    pub fn state_prop_indices(&self, state: u32) -> &[u8] {
        let b = self.state_block(state);
        let n = b.props_len as usize;
        let start = b.prop_values_offset as usize + (state - b.first_state) as usize * n;
        &self.state_prop_values[start..start + n]
    }
    /// Value of property `name` on a state, as the game prints it (`"true"`, `"3"`, `"bottom"`).
    pub fn state_prop(&self, state: u32, name: &str) -> Option<&'static str> {
        let b = self.state_block(state);
        let props = self.block_props(b);
        let i = props.iter().position(|p| p.name == name)?;
        Some(self.prop_values(&props[i])[self.state_prop_indices(state)[i] as usize])
    }
    /// `(name, value)` for every property of a state.
    pub fn state_props(&self, state: u32) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        let b = self.state_block(state);
        let idx = self.state_prop_indices(state);
        self.block_props(b).iter().zip(idx).map(|(p, &i)| (p.name, self.prop_values(p)[i as usize]))
    }
    /// The state of `block` whose properties match `want`; unlisted properties take the default
    /// state's values. `None` if a property or value does not exist.
    pub fn find_state(&self, block: u32, want: &[(&str, &str)]) -> Option<u32> {
        let b = self.blocks.get(block as usize)?;
        let props = self.block_props(b);
        for (k, v) in want {
            let p = props.iter().find(|p| p.name == *k)?;
            self.prop_values(p).iter().position(|x| x == v)?;
        }
        let def = self.state_prop_indices(b.default_state);
        (b.first_state..b.first_state + b.num_states).find(|&s| {
            let idx = self.state_prop_indices(s);
            props.iter().enumerate().all(|(i, p)| {
                let have = self.prop_values(p)[idx[i] as usize];
                match want.iter().find(|(k, _)| *k == p.name) {
                    Some((_, v)) => have == *v,
                    None => idx[i] == def[i],
                }
            })
        })
    }

    /// False on versions where `BlockState.blocksMotion()` no longer exists (26.3).
    pub fn has_blocks_motion(&self) -> bool {
        self.caps & 1 != 0
    }
    /// True when `isViewBlocking` takes the camera near-plane box (26.3).
    pub fn view_blocking_takes_near_plane(&self) -> bool {
        self.caps & 2 != 0
    }

    /// Tag rule of a state: `(block tag, flag mask)` pairs. The masked [`StateFlags`] bits are
    /// set exactly when the block is in one of the listed tags; the bits stored in
    /// [`BlockState::flags`] are the answer under vanilla tags. Empty for most states (always, before 26.3).
    #[inline]
    pub fn tag_rule(&self, state: u32) -> &[(&'static str, u32)] {
        let (start, len) = self.tag_rules[self.states[state as usize].tag_rule as usize];
        &self.tag_rule_entries[start as usize..(start + len) as usize]
    }
    /// Flags of a state under the given block tags (as sent by the server). `in_tag(tag_name)`
    /// answers whether this state's block is in that block tag.
    pub fn resolve_flags(&self, state: u32, mut in_tag: impl FnMut(&str) -> bool) -> StateFlags {
        let s = &self.states[state as usize];
        if s.tag_rule == 0 {
            return s.flags;
        }
        let mut flags = s.flags.0;
        let rule = self.tag_rule(state);
        for (_, mask) in rule {
            flags &= !mask;
        }
        for (tag, mask) in rule {
            if in_tag(tag) {
                flags |= mask;
            }
        }
        StateFlags(flags)
    }

    // ---- shapes -----------------------------------------------------------------------------

    #[inline]
    pub fn num_shapes(&self) -> usize {
        self.shapes.len()
    }
    /// A shape by id. Id 0 is `Shapes.empty()`, id 1 is `Shapes.block()`.
    #[inline]
    pub fn shape(&self, id: u16) -> Shape<'_> {
        Shape { data: self, meta: &self.shapes[id as usize] }
    }
    /// Boxes of a shape id.
    #[inline(always)]
    pub fn shape_boxes(&self, id: u16) -> &[Aabb] {
        let m = &self.shapes[id as usize];
        &self.aabbs[m.aabb_start as usize..(m.aabb_start + m.aabb_len) as usize]
    }
    /// Collision boxes of a state, block-local (`CollisionContext.empty()`, no offset applied).
    /// Check [`StateFlags::is_collision_dynamic`] for states where this is not the whole truth.
    #[inline(always)]
    pub fn collision_boxes(&self, state: u32) -> &[Aabb] {
        self.shape_boxes(self.states[state as usize].collision_shape)
    }
    /// Outline (`getShape`) boxes of a state, block-local, no offset applied.
    #[inline(always)]
    pub fn outline_boxes(&self, state: u32) -> &[Aabb] {
        self.shape_boxes(self.states[state as usize].outline_shape)
    }
    #[inline]
    pub fn collision_shape(&self, state: u32) -> Shape<'_> {
        self.shape(self.states[state as usize].collision_shape)
    }
    #[inline]
    pub fn outline_shape(&self, state: u32) -> Shape<'_> {
        self.shape(self.states[state as usize].outline_shape)
    }
    /// Shape id of any of the five shape queries for a state.
    pub fn state_shape_id(&self, state: u32, kind: ShapeKind) -> u16 {
        let (s, x) = (&self.states[state as usize], &self.states_extra[state as usize]);
        match kind {
            ShapeKind::Collision => s.collision_shape,
            ShapeKind::Outline => s.outline_shape,
            ShapeKind::Visual => x.visual_shape,
            ShapeKind::Support => x.support_shape,
            ShapeKind::Interaction => x.interaction_shape,
        }
    }

    // ---- fluids -----------------------------------------------------------------------------

    pub fn fluids(&self) -> &[Fluid] {
        &self.fluids
    }
    #[inline]
    pub fn fluid(&self, id: u32) -> &Fluid {
        &self.fluids[id as usize]
    }
    pub fn fluid_states(&self) -> &[FluidState] {
        &self.fluid_states
    }
    /// Fluid state by id (`Fluid.FLUID_STATE_REGISTRY`).
    #[inline(always)]
    pub fn fluid_state(&self, id: u8) -> &FluidState {
        &self.fluid_states[id as usize]
    }
    /// The fluid state of a block state.
    #[inline(always)]
    pub fn state_fluid(&self, state: u32) -> &FluidState {
        &self.fluid_states[self.states[state as usize].fluid_state as usize]
    }

    // ---- items ------------------------------------------------------------------------------

    pub fn items(&self) -> &[Item] {
        &self.items
    }
    #[inline]
    pub fn item(&self, id: u32) -> &Item {
        &self.items[id as usize]
    }
    pub fn item_id(&self, name: &str) -> Option<u32> {
        self.item_registry().id(name)
    }
    pub fn item_by_name(&self, name: &str) -> Option<&Item> {
        self.item_id(name).map(|i| self.item(i))
    }
    /// Default components of an item, sorted by component type id.
    pub fn item_components(&self, item: &Item) -> &[Component] {
        &self.components[item.comps_start as usize..(item.comps_start + item.comps_len) as usize]
    }
    /// One default component of an item by component type id.
    pub fn item_component(&self, item: &Item, type_id: u32) -> Option<&Component> {
        let c = self.item_components(item);
        c.binary_search_by_key(&type_id, |c| c.type_id).ok().map(|i| &c[i])
    }

    // ---- entities, attributes, effects ----------------------------------------------------------

    pub fn entity_types(&self) -> &[EntityType] {
        &self.entity_types
    }
    #[inline]
    pub fn entity_type(&self, id: u32) -> &EntityType {
        &self.entity_types[id as usize]
    }
    pub fn entity_type_id(&self, name: &str) -> Option<u32> {
        self.entity_type_registry().id(name)
    }
    pub fn entity_type_by_name(&self, name: &str) -> Option<&EntityType> {
        self.entity_type_id(name).map(|i| self.entity_type(i))
    }
    /// `MobCategory` name (`MONSTER`, `MISC`, ...) for [`EntityType::category`].
    pub fn mob_category_name(&self, ordinal: u8) -> &'static str {
        self.enums["mob_category"][ordinal as usize]
    }
    /// Constant names of a dumped Java enum, by ordinal. Tables: `push_reaction`,
    /// `mob_effect_category`, `attribute_sentiment`, `attribute_operation`, `support_type`,
    /// `direction`, `mob_category`.
    pub fn enum_names(&self, table: &str) -> Option<&[&'static str]> {
        self.enums.get(table).map(|v| v.as_slice())
    }

    pub fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }
    #[inline]
    pub fn attribute(&self, id: u32) -> &Attribute {
        &self.attributes[id as usize]
    }
    pub fn attribute_id(&self, name: &str) -> Option<u32> {
        self.registry_id("minecraft:attribute", name)
    }
    /// The default attribute set (`DefaultAttributes`) of an entity type: `(attribute id, base value)`
    /// sorted by attribute id. `None` for types without one (non-living entities).
    pub fn default_attributes(&self, entity_type: u32) -> Option<&[(u32, f64)]> {
        let (start, len) = *self.default_attrs.get(entity_type as usize)?;
        (start != NONE).then(|| &self.default_attr_values[start as usize..(start + len) as usize])
    }
    /// Base value of one attribute in an entity type's default attribute set.
    pub fn default_attribute(&self, entity_type: u32, attribute: u32) -> Option<f64> {
        let a = self.default_attributes(entity_type)?;
        a.binary_search_by_key(&attribute, |e| e.0).ok().map(|i| a[i].1)
    }

    pub fn effects(&self) -> &[MobEffect] {
        &self.effects
    }
    #[inline]
    pub fn effect(&self, id: u32) -> &MobEffect {
        &self.effects[id as usize]
    }
    pub fn effect_id(&self, name: &str) -> Option<u32> {
        self.registry_id("minecraft:mob_effect", name)
    }
    pub fn effect_modifiers(&self, effect: &MobEffect) -> &[EffectModifier] {
        &self.effect_mods[effect.mods_start as usize..(effect.mods_start + effect.mods_len) as usize]
    }

    // ---- vanilla tags -----------------------------------------------------------------------

    /// Registries that have vanilla tags (`minecraft:block`, `minecraft:item`, ...).
    pub fn tagged_registries(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.tag_sets.iter().map(|t| t.registry)
    }
    /// Names of the vanilla tags of a registry, sorted.
    pub fn tag_names(&self, registry: &str) -> &[&'static str] {
        self.tag_set(registry).map(|t| t.names.as_slice()).unwrap_or(&[])
    }
    /// Contents of a vanilla datapack tag as network ids, in the order the server sends them.
    /// The live server's tags override these; this is the fallback and the test fixture.
    pub fn tag(&self, registry: &str, tag: &str) -> Option<&[u32]> {
        let &(start, len) = self.tag_set(registry)?.by_name.get(tag)?;
        Some(&self.tag_ids[start as usize..(start + len) as usize])
    }
    /// Is `id` in the vanilla tag? (Linear scan; build your own set for hot paths.)
    pub fn vanilla_tag_contains(&self, registry: &str, tag: &str, id: u32) -> bool {
        self.tag(registry, tag).is_some_and(|t| t.contains(&id))
    }

    fn tag_set(&self, registry: &str) -> Option<&TagSet> {
        self.tag_sets
            .iter()
            .find(|t| t.registry == registry || t.registry.strip_prefix("minecraft:") == Some(registry))
    }
}

// ------------------------------------------------------------------------------------------------
// Parsing
// ------------------------------------------------------------------------------------------------

fn opt(v: u32) -> Option<u32> {
    (v != NONE).then_some(v)
}

/// Inserts `minecraft:foo` under both `minecraft:foo` and `foo`.
fn index_name(map: &mut HashMap<&'static str, u32>, name: &'static str, id: u32) {
    map.insert(name, id);
    if let Some(path) = name.strip_prefix("minecraft:") {
        map.insert(path, id);
    }
}

impl GameData {
    /// Parses a data file. `get` does this for the embedded files; exposed for tools and tests.
    pub fn parse(ver: Ver, bytes: &'static [u8]) -> Result<GameData, String> {
        let file = format::File::open(bytes)?;
        let strs = file.strings()?;
        let s = |id: u32| -> &'static str { strs.get(id) };

        // META
        let mut r = file.section("META")?;
        let (version_id, version_name) = (s(r.u32()), s(r.u32()));
        let (protocol_version, world_version) = (r.u32(), r.u32());
        let (series, version_json, caps) = (s(r.u32()), s(r.u32()), r.u32());
        r.finish("META")?;
        if version_id != ver.game_version() {
            return Err(format!("data file is for {version_id}, expected {}", ver.game_version()));
        }

        // REGS
        let mut r = file.section("REGS")?;
        let mut registries = Vec::new();
        let mut registry_by_name = HashMap::new();
        for i in 0..r.u32() {
            let name = s(r.u32());
            let n = r.u32();
            let mut names = Vec::with_capacity(n as usize);
            let mut by_name = HashMap::with_capacity(n as usize * 2);
            for id in 0..n {
                let e = s(r.u32());
                names.push(e);
                index_name(&mut by_name, e, id);
            }
            index_name(&mut registry_by_name, name, i);
            registries.push(Registry { name, names, by_name });
        }
        r.finish("REGS")?;
        let reg_idx = |n: &str| registry_by_name.get(n).copied().ok_or_else(|| format!("missing registry {n}"));
        let (block_registry, item_registry, entity_registry) =
            (reg_idx("minecraft:block")?, reg_idx("minecraft:item")?, reg_idx("minecraft:entity_type")?);
        let names_of = |i: u32| -> &Vec<&'static str> { &registries[i as usize].names };

        // ENUM
        let mut r = file.section("ENUM")?;
        let mut enums = HashMap::new();
        for _ in 0..r.u32() {
            let name = s(r.u32());
            let n = r.u32();
            enums.insert(name, (0..n).map(|_| s(r.u32())).collect::<Vec<_>>());
        }
        r.finish("ENUM")?;
        // The Rust enums above are indexed by ordinal: refuse data whose enums moved.
        for (table, want) in [
            ("mob_effect_category", &["BENEFICIAL", "HARMFUL", "NEUTRAL"][..]),
            ("attribute_operation", &["ADD_VALUE", "ADD_MULTIPLIED_BASE", "ADD_MULTIPLIED_TOTAL"][..]),
            ("support_type", &["FULL", "CENTER", "RIGID"][..]),
            ("direction", &["DOWN", "UP", "NORTH", "SOUTH", "WEST", "EAST"][..]),
        ] {
            if enums.get(table).map(|v| v.as_slice()) != Some(want) {
                return Err(format!("enum {table} changed: {:?}", enums.get(table)));
            }
        }

        // PushReaction is stored as the Java ordinal, which moved in 26.3: translate by name.
        let mut push_map = Vec::new();
        for name in enums.get("push_reaction").ok_or("missing enum push_reaction")? {
            push_map.push(match *name {
                "NORMAL" | "PUSH_PULL" => PushReaction::Normal,
                "DESTROY" | "POPPED" => PushReaction::Destroy,
                "BLOCK" | "IMMOVEABLE" => PushReaction::Block,
                "IGNORE" | "IGNORE_ENTITY" => PushReaction::Ignore,
                "PUSH_ONLY" | "PUSH" => PushReaction::PushOnly,
                other => return Err(format!("unknown PushReaction {other}")),
            } as u8);
        }

        // CLSS
        let mut r = file.section("CLSS")?;
        let mut classes = Vec::new();
        let mut class_by_name = HashMap::new();
        for i in 0..r.u32() {
            let name = s(r.u32());
            classes.push((name, r.u32()));
            class_by_name.insert(name, i);
        }
        r.finish("CLSS")?;

        // BLKS
        let mut r = file.section("BLKS")?;
        let n_blocks = r.u32();
        if n_blocks as usize != names_of(block_registry).len() {
            return Err("block count != block registry size".into());
        }
        let (mut blocks, mut props, mut prop_values) = (Vec::new(), Vec::new(), Vec::new());
        for id in 0..n_blocks {
            let class = r.u32();
            let (first_state, num_states, default_state) = (r.u32(), r.u32(), r.u32());
            let item = opt(r.u32());
            let (friction, speed_factor, jump_factor) = (r.f32(), r.f32(), r.f32());
            let (explosion_resistance, destroy_time) = (r.f32(), r.f32());
            let bounce_restitution = r.f32();
            let bflags = r.u8();
            let offset_type = match r.u8() {
                0 => OffsetType::None,
                1 => OffsetType::Xz,
                2 => OffsetType::Xyz,
                x => return Err(format!("bad offset type {x}")),
            };
            let (max_horizontal_offset, max_vertical_offset) = (r.f32(), r.f32());
            let props_len = r.u32();
            let prop_values_offset = r.u32();
            let props_start = props.len() as u32;
            for _ in 0..props_len {
                let name = s(r.u32());
                let kind = match r.u8() {
                    0 => PropKind::Bool,
                    1 => PropKind::Int,
                    2 => PropKind::Enum,
                    x => return Err(format!("bad property kind {x}")),
                };
                let values_len = r.u32();
                let values_start = prop_values.len() as u32;
                if values_len > 256 {
                    return Err("property with more than 256 values".into());
                }
                for _ in 0..values_len {
                    prop_values.push(s(r.u32()));
                }
                props.push(Prop { name, kind, values_start, values_len });
            }
            blocks.push(Block {
                name: names_of(block_registry)[id as usize],
                class,
                first_state,
                num_states,
                default_state,
                item,
                friction,
                speed_factor,
                jump_factor,
                explosion_resistance,
                destroy_time,
                bounce_restitution,
                has_collision: bflags & 1 != 0,
                dynamic_shape: bflags & 2 != 0,
                offset_type,
                max_horizontal_offset,
                max_vertical_offset,
                props_start,
                props_len,
                prop_values_offset,
            });
        }
        r.finish("BLKS")?;
        let state_prop_values = file.section("SPRP")?.rest();

        // SHAP
        let mut r = file.section("SHAP")?;
        let (mut shapes, mut aabbs, mut coords) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..r.u32() {
            let (kind, flags) = (r.u8(), r.u8());
            r.u16();
            let (nx, ny, nz, aabb_len) = (r.u32(), r.u32(), r.u32(), r.u32());
            if kind > 2 {
                return Err(format!("bad shape kind {kind}"));
            }
            let coords_start = coords.len() as u32;
            for _ in 0..(nx + ny + nz + 3) {
                coords.push(r.f64());
            }
            let aabb_start = aabbs.len() as u32;
            for _ in 0..aabb_len {
                let v = [r.f64(), r.f64(), r.f64(), r.f64(), r.f64(), r.f64()];
                aabbs.push(Aabb { min: [v[0], v[1], v[2]], max: [v[3], v[4], v[5]] });
            }
            let voxels = r.bytes(((nx * ny * nz + 7) / 8) as usize);
            shapes.push(ShapeMeta { kind, flags, nx, ny, nz, aabb_start, aabb_len, coords_start, voxels });
        }
        r.finish("SHAP")?;
        if shapes.len() < 2 || shapes[0].flags & 2 == 0 || shapes[1].flags & 1 == 0 {
            return Err("shape ids 0/1 are not Shapes.empty()/Shapes.block()".into());
        }

        // TRUL
        let mut r = file.section("TRUL")?;
        let (mut tag_rules, mut tag_rule_entries) = (Vec::new(), Vec::new());
        for _ in 0..r.u32() {
            let n = r.u32();
            tag_rules.push((tag_rule_entries.len() as u32, n));
            for _ in 0..n {
                tag_rule_entries.push((s(r.u32()), r.u32()));
            }
        }
        r.finish("TRUL")?;

        // STAT / STCD
        let mut r = file.section("STAT")?;
        let n_states = r.u32();
        let mut states = Vec::with_capacity(n_states as usize);
        for _ in 0..n_states {
            let mut st = BlockState {
                flags: StateFlags(r.u32()),
                block: r.u16(),
                collision_shape: r.u16(),
                outline_shape: r.u16(),
                fluid_state: r.u8(),
                light_emission: r.u8(),
                friction: r.f32(),
                speed_factor: r.f32(),
                jump_factor: r.f32(),
                destroy_speed: r.f32(),
                push_reaction: r.u8(),
                light_dampening: r.u8(),
                tag_rule: r.u16(),
            };
            if st.block as u32 >= n_blocks
                || st.collision_shape as usize >= shapes.len()
                || st.outline_shape as usize >= shapes.len()
                || st.tag_rule as usize >= tag_rules.len()
                || st.push_reaction as usize >= push_map.len()
            {
                return Err("state record out of range".into());
            }
            st.push_reaction = push_map[st.push_reaction as usize];
            states.push(st);
        }
        r.finish("STAT")?;
        let mut r = file.section("STCD")?;
        if r.u32() != n_states {
            return Err("STCD count mismatch".into());
        }
        let mut states_extra = Vec::with_capacity(n_states as usize);
        for _ in 0..n_states {
            let x = BlockStateExtra {
                visual_shape: r.u16(),
                support_shape: r.u16(),
                interaction_shape: r.u16(),
                occlusion_shape: r.u16(),
                face_sturdy: r.u32(),
                shape_deps: r.u16(),
            };
            r.u16();
            if [x.visual_shape, x.support_shape, x.interaction_shape, x.occlusion_shape]
                .iter()
                .any(|&i| i as usize >= shapes.len())
            {
                return Err("state shape id out of range".into());
            }
            states_extra.push(x);
        }
        r.finish("STCD")?;
        let mut next = 0;
        for (id, b) in blocks.iter().enumerate() {
            let end = b.first_state + b.num_states;
            if b.first_state != next
                || end > n_states
                || !(b.first_state..end).contains(&b.default_state)
                || states[b.first_state as usize..end as usize].iter().any(|s| s.block as usize != id)
                || b.prop_values_offset as usize + (b.num_states * b.props_len) as usize > state_prop_values.len()
            {
                return Err(format!("inconsistent state range for block {}", b.name));
            }
            next = end;
        }
        if next != n_states {
            return Err("states do not cover all blocks".into());
        }

        // FLUD
        let mut r = file.section("FLUD")?;
        let mut fluids = Vec::new();
        for id in 0..r.u32() {
            fluids.push(Fluid {
                name: registries[reg_idx("minecraft:fluid")? as usize].names[id as usize],
                class: r.u32(),
                source: r.u32(),
                flowing: r.u32(),
                first_state: r.u32(),
                num_states: r.u32(),
                default_state: r.u32(),
                bucket_item: opt(r.u32()),
                explosion_resistance: r.f32(),
            });
        }
        let mut fluid_states = Vec::new();
        for _ in 0..r.u32() {
            fluid_states.push(FluidState {
                fluid: r.u16(),
                amount: r.u8(),
                flags: r.u8(),
                own_height: r.f32(),
                legacy_block_state: r.u32(),
            });
        }
        r.finish("FLUD")?;
        if states.iter().any(|s| s.fluid_state as usize >= fluid_states.len()) {
            return Err("fluid state id out of range".into());
        }

        // ITEM
        let mut r = file.section("ITEM")?;
        let (mut items, mut components) = (Vec::new(), Vec::new());
        for id in 0..r.u32() {
            let (class, block, max_stack_size, max_damage) = (r.u32(), opt(r.u32()), r.u32(), r.u32());
            let comps_len = r.u32();
            let comps_start = components.len() as u32;
            for _ in 0..comps_len {
                let (type_id, encodable, len) = (r.u32(), r.u8() != 0, r.u32());
                let bytes = r.bytes(len as usize);
                components.push(Component { type_id, network_bytes: encodable.then_some(bytes) });
            }
            let name = names_of(item_registry)[id as usize];
            items.push(Item { name, class, block, max_stack_size, max_damage, comps_start, comps_len });
        }
        r.finish("ITEM")?;

        // ENTT
        let mut r = file.section("ENTT")?;
        let mut entity_types = Vec::new();
        for id in 0..r.u32() {
            entity_types.push(EntityType {
                name: names_of(entity_registry)[id as usize],
                width: r.f32(),
                height: r.f32(),
                eye_height: r.f32(),
                flags: r.u8(),
                category: r.u8(),
                client_tracking_range: r.u32(),
                update_interval: r.u32(),
                class: r.u32(),
            });
        }
        r.finish("ENTT")?;

        // ATTR
        let mut r = file.section("ATTR")?;
        let attr_names = names_of(reg_idx("minecraft:attribute")?);
        let mut attributes = Vec::new();
        for id in 0..r.u32() {
            attributes.push(Attribute {
                name: attr_names[id as usize],
                default: r.f64(),
                min: r.f64(),
                max: r.f64(),
                client_syncable: r.u8() != 0,
                sentiment: r.u8(),
            });
        }
        r.finish("ATTR")?;

        // EFCT
        let mut r = file.section("EFCT")?;
        let effect_names = names_of(reg_idx("minecraft:mob_effect")?);
        let (mut effects, mut effect_mods) = (Vec::new(), Vec::new());
        for id in 0..r.u32() {
            let class = r.u32();
            let category = match r.u8() {
                0 => EffectCategory::Beneficial,
                1 => EffectCategory::Harmful,
                2 => EffectCategory::Neutral,
                x => return Err(format!("bad effect category {x}")),
            };
            let instantaneous = r.u8() != 0;
            let color = r.u32() as i32;
            let mods_len = r.u32();
            let mods_start = effect_mods.len() as u32;
            for _ in 0..mods_len {
                let (attribute, mid, amount) = (r.u32(), s(r.u32()), r.f64());
                let operation = match r.u8() {
                    0 => Operation::AddValue,
                    1 => Operation::AddMultipliedBase,
                    2 => Operation::AddMultipliedTotal,
                    x => return Err(format!("bad attribute operation {x}")),
                };
                effect_mods.push(EffectModifier { attribute, id: mid, amount, operation });
            }
            let name = effect_names[id as usize];
            effects.push(MobEffect { name, class, category, instantaneous, color, mods_start, mods_len });
        }
        r.finish("EFCT")?;

        // DATT
        let mut r = file.section("DATT")?;
        let mut default_attrs = vec![(NONE, 0u32); entity_types.len()];
        let mut default_attr_values = Vec::new();
        for _ in 0..r.u32() {
            let (ty, n) = (r.u32(), r.u32());
            default_attrs[ty as usize] = (default_attr_values.len() as u32, n);
            for _ in 0..n {
                default_attr_values.push((r.u32(), r.f64()));
            }
        }
        r.finish("DATT")?;

        // TAGS
        let mut r = file.section("TAGS")?;
        let (mut tag_sets, mut tag_ids) = (Vec::new(), Vec::new());
        for _ in 0..r.u32() {
            let registry = s(r.u32());
            let n = r.u32();
            let (mut by_name, mut names) = (HashMap::new(), Vec::new());
            for _ in 0..n {
                let tag = s(r.u32());
                let len = r.u32();
                let start = tag_ids.len() as u32;
                for _ in 0..len {
                    tag_ids.push(r.u32());
                }
                names.push(tag);
                by_name.insert(tag, (start, len));
                if let Some(path) = tag.strip_prefix("minecraft:") {
                    by_name.insert(path, (start, len));
                }
            }
            tag_sets.push(TagSet { registry, by_name, names });
        }
        r.finish("TAGS")?;

        Ok(GameData {
            ver,
            version_id,
            version_name,
            protocol_version,
            world_version,
            series,
            version_json,
            caps,
            registries,
            registry_by_name,
            block_registry,
            item_registry,
            entity_registry,
            classes,
            class_by_name,
            enums,
            blocks,
            props,
            prop_values,
            state_prop_values,
            states,
            states_extra,
            tag_rules,
            tag_rule_entries,
            shapes,
            aabbs,
            coords,
            fluids,
            fluid_states,
            items,
            components,
            entity_types,
            attributes,
            effects,
            effect_mods,
            default_attrs,
            default_attr_values,
            tag_sets,
            tag_ids,
        })
    }
}

const _: () = assert!(std::mem::size_of::<BlockState>() == 32);
const _: () = assert!(std::mem::size_of::<BlockStateExtra>() == 16);
const _: () = assert!(std::mem::size_of::<Aabb>() == 48);
