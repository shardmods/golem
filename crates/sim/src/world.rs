//! What the simulation needs to ask the world.
//!
//! [`World`] is the only interface between the sim and chunk storage. It is used
//! through static dispatch (`W: World`) so the block lookup in the collision loop
//! is a direct call. Everything per-block-state is reached through [`BlockProps`]
//! (one small POD per state) and the state's collision [`VoxelShape`].

use golem_math::shapes::VoxelShape;
use golem_math::{mth, BlockPos, Direction, Vec3, AABB};

/// Opaque block state id (the integration layer's global palette id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct StateId(pub u16);

/// Fluid type as far as movement cares: `Fluid.isSame` class, which coincides with the
/// `#minecraft:water` / `#minecraft:lava` tags in vanilla data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum FluidKind {
    #[default]
    Empty = 0,
    Water = 1,
    Lava = 2,
}

/// `FluidState` of a block state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FluidState {
    pub kind: FluidKind,
    /// `FluidState.getAmount()`: 8 for sources and falling fluid, 1..=7 for flowing, 0 if empty.
    pub amount: u8,
    /// `FlowingFluid.FALLING`
    pub falling: bool,
}

impl FluidState {
    pub const EMPTY: FluidState = FluidState { kind: FluidKind::Empty, amount: 0, falling: false };

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.kind == FluidKind::Empty
    }

    /// `FluidState.isSource()`
    #[inline(always)]
    pub fn is_source(&self) -> bool {
        !self.is_empty() && self.amount == 8 && !self.falling
    }

    /// `FluidState.getOwnHeight()`: `amount / 9.0F` (0 for the empty fluid).
    #[inline(always)]
    pub fn own_height(&self) -> f32 {
        if self.is_empty() {
            0.0
        } else {
            self.amount as f32 / 9.0f32
        }
    }
}

/// Block classes the movement code special-cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Normal,
    /// `Blocks.COBWEB` (`WebBlock.entityInside`)
    Cobweb,
    /// `SweetBerryBushBlock`
    SweetBerryBush,
    /// `PowderSnowBlock`
    PowderSnow,
    /// `HoneyBlock`
    Honey,
    /// `SlimeBlock` (`stepOn`)
    Slime,
    /// `BubbleColumnBlock` with its `DRAG_DOWN` property
    BubbleColumn { drag_down: bool },
    /// `ScaffoldingBlock` with `DISTANCE` and `BOTTOM`
    Scaffolding { distance: u8, bottom: bool },
    /// `Blocks.LADDER` with `FACING`
    Ladder { facing: Direction },
    /// `TrapDoorBlock` with `OPEN` and `FACING`
    Trapdoor { open: bool, facing: Direction },
    /// `Blocks.WATER` (the liquid block itself, not waterlogged blocks)
    WaterBlock,
    /// `Blocks.END_PORTAL` / `Blocks.END_GATEWAY`
    EndPortalOrGateway,
    /// `Blocks.MOVING_PISTON`
    MovingPiston,
    /// `BedBlock` (26.1.x only needs this: `BedBlock.updateEntityMovementAfterFallOn` bounce;
    /// from 26.2 on beds bounce through `bounce_restitution`).
    Bed,
}

/// `BlockBehaviour.OffsetType` of the state's block (bamboo, pointed dripstone, plants).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum ShapeOffset {
    #[default]
    None,
    /// `OffsetType.XZ` with `getMaxHorizontalOffset()`
    Xz { max_horizontal: f32 },
    /// `OffsetType.XYZ` with `getMaxHorizontalOffset()` and `getMaxVerticalOffset()`
    Xyz { max_horizontal: f32, max_vertical: f32 },
}

impl ShapeOffset {
    /// `BlockBehaviour.BlockStateBase.getOffset(pos)`
    pub fn evaluate(&self, pos: BlockPos) -> Vec3 {
        match *self {
            ShapeOffset::None => Vec3::ZERO,
            ShapeOffset::Xz { max_horizontal } => {
                let seed = mth::get_seed(pos.x, 0, pos.z);
                // ((float)(seed & 15L) / 15.0F - 0.5) * 0.5
                let x = mth::clamp(
                    (((seed & 15) as f32 / 15.0f32) as f64 - 0.5) * 0.5,
                    -max_horizontal as f64,
                    max_horizontal as f64,
                );
                let z = mth::clamp(
                    ((((seed >> 8) & 15) as f32 / 15.0f32) as f64 - 0.5) * 0.5,
                    -max_horizontal as f64,
                    max_horizontal as f64,
                );
                Vec3::new(x, 0.0, z)
            }
            ShapeOffset::Xyz { max_horizontal, max_vertical } => {
                let seed = mth::get_seed(pos.x, 0, pos.z);
                // ((float)(seed >> 4 & 15L) / 15.0F - 1.0) * block.getMaxVerticalOffset()
                let y = ((((seed >> 4) & 15) as f32 / 15.0f32) as f64 - 1.0) * max_vertical as f64;
                let x = mth::clamp(
                    (((seed & 15) as f32 / 15.0f32) as f64 - 0.5) * 0.5,
                    -max_horizontal as f64,
                    max_horizontal as f64,
                );
                let z = mth::clamp(
                    ((((seed >> 8) & 15) as f32 / 15.0f32) as f64 - 0.5) * 0.5,
                    -max_horizontal as f64,
                    max_horizontal as f64,
                );
                Vec3::new(x, y, z)
            }
        }
    }
}

/// Boolean per-state facts (tags, class tests, cached shape predicates).
pub mod flags {
    /// `BlockState.isAir()`
    pub const AIR: u32 = 1 << 0;
    /// `#minecraft:climbable`
    pub const CLIMBABLE: u32 = 1 << 1;
    /// `#minecraft:fences`
    pub const FENCES: u32 = 1 << 2;
    /// `#minecraft:walls`
    pub const WALLS: u32 = 1 << 3;
    /// `block instanceof FenceGateBlock`
    pub const FENCE_GATE: u32 = 1 << 4;
    /// `#minecraft:suppresses_bounce`
    pub const SUPPRESSES_BOUNCE: u32 = 1 << 5;
    /// `#minecraft:can_glide_through`
    pub const CAN_GLIDE_THROUGH: u32 = 1 << 6;
    /// `#minecraft:fall_damage_resetting`
    pub const FALL_DAMAGE_RESETTING: u32 = 1 << 7;
    /// `BlockState.isSuffocating(level, pos)`
    pub const SUFFOCATING: u32 = 1 << 8;
    /// `BlockState.blocksMotion()`
    pub const BLOCKS_MOTION: u32 = 1 << 9;
    /// `BlockState.isCollisionShapeFullBlock(level, pos)`
    pub const COLLISION_SHAPE_FULL_BLOCK: u32 = 1 << 10;
    /// `BlockState.hasLargeCollisionShape()`
    pub const LARGE_COLLISION_SHAPE: u32 = 1 << 11;
    /// `block instanceof IceBlock`
    pub const ICE: u32 = 1 << 12;
    /// `state.is(Blocks.SCAFFOLDING)`
    pub const SCAFFOLDING: u32 = 1 << 13;
    /// `state.is(Blocks.POWDER_SNOW)`
    pub const POWDER_SNOW: u32 = 1 << 14;
    /// `state.is(Blocks.BUBBLE_COLUMN)`
    pub const BUBBLE_COLUMN: u32 = 1 << 15;
    /// `#minecraft:blocks_fluid_flow` (26.3+; `FlowingFluid.getFlow` used `blocksMotion()` before).
    pub const BLOCKS_FLUID_FLOW: u32 = 1 << 16;
    /// `LilyPadBlock` (ignored by `AbstractBoat.getGroundFriction`)
    pub const LILY_PAD: u32 = 1 << 17;
    /// The collision shape depends on the level, not only on the state (`ShulkerBoxBlock`: its
    /// block entity's lid; `MovingPistonBlock`): ask [`super::World::level_collision_shape`].
    pub const COLLISION_LEVEL: u32 = 1 << 18;
}

/// Everything the sim needs to know about one block state besides its shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockProps {
    /// `Block.getFriction()`
    pub friction: f32,
    /// `Block.getSpeedFactor()`
    pub speed_factor: f32,
    /// `Block.getJumpFactor()`
    pub jump_factor: f32,
    /// `Block.getBounceRestitution()` (26.2+; the property does not exist in 26.1.x, where
    /// slime and beds are recognised by [`BlockKind`] instead).
    pub bounce_restitution: f32,
    /// Bit set of [`flags`].
    pub flags: u32,
    pub kind: BlockKind,
    /// `BlockState.getFluidState()`
    pub fluid: FluidState,
    /// `BlockState.isFaceSturdy(level, pos, dir)` (`SupportType.FULL`) per `Direction` ordinal bit.
    pub sturdy_faces: u8,
    /// Per-position offset applied to the collision shape.
    pub offset: ShapeOffset,
}

impl BlockProps {
    /// Properties of `minecraft:air`.
    pub const AIR: BlockProps = BlockProps {
        friction: 0.6,
        speed_factor: 1.0,
        jump_factor: 1.0,
        bounce_restitution: 0.0,
        flags: flags::AIR,
        kind: BlockKind::Normal,
        fluid: FluidState::EMPTY,
        sturdy_faces: 0,
        offset: ShapeOffset::None,
    };

    #[inline(always)]
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    #[inline(always)]
    pub fn is_air(&self) -> bool {
        self.has(flags::AIR)
    }

    #[inline(always)]
    pub fn is_face_sturdy(&self, dir: Direction) -> bool {
        self.sturdy_faces & (1 << dir.ordinal()) != 0
    }
}

/// `WorldBorder` as the collision code sees it.
#[derive(Clone, Debug)]
pub struct WorldBorder {
    pub min_x: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_z: f64,
    /// `WorldBorder.getCollisionShape()`
    pub shape: VoxelShape,
}

impl WorldBorder {
    /// A static border from its bounds (`getMinX()` ... `getMaxZ()`).
    pub fn new(min_x: f64, min_z: f64, max_x: f64, max_z: f64) -> WorldBorder {
        WorldBorder { min_x, min_z, max_x, max_z, shape: golem_math::shapes::world_border_shape(min_x, min_z, max_x, max_z) }
    }

    /// The vanilla default: centre 0,0 size 5.9999968E7.
    pub fn default_border() -> WorldBorder {
        let size = 5.9999968E7f64;
        // StaticBorderExtent: minX = clamp(centerX - size / 2, -absoluteMaxSize, absoluteMaxSize)
        let max = 2.9999984E7f64;
        Self::new(
            mth::clamp(0.0 - size / 2.0, -max, max),
            mth::clamp(0.0 - size / 2.0, -max, max),
            mth::clamp(0.0 + size / 2.0, -max, max),
            mth::clamp(0.0 + size / 2.0, -max, max),
        )
    }

    /// `WorldBorder.getDistanceToBorder(x, z)`
    #[inline]
    pub fn distance_to_border(&self, x: f64, z: f64) -> f64 {
        let from_north = z - self.min_z;
        let from_south = self.max_z - z;
        let from_west = x - self.min_x;
        let from_east = self.max_x - x;
        let mut min = golem_math::java::min(from_west, from_east);
        min = golem_math::java::min(min, from_north);
        golem_math::java::min(min, from_south)
    }

    /// `WorldBorder.isWithinBounds(x, z, margin)`
    #[inline]
    pub fn is_within_bounds(&self, x: f64, z: f64, margin: f64) -> bool {
        x >= self.min_x - margin && x < self.max_x + margin && z >= self.min_z - margin && z < self.max_z + margin
    }

    /// `WorldBorder.isInsideCloseToBorder(entity, boundingBox)`
    #[inline]
    pub fn is_inside_close_to_border(&self, entity_x: f64, entity_z: f64, bb: &AABB) -> bool {
        let bb_max = golem_math::java::max(mth::abs_max(bb.x_size(), bb.z_size()), 1.0);
        self.distance_to_border(entity_x, entity_z) < bb_max * 2.0 && self.is_within_bounds(entity_x, entity_z, bb_max)
    }
}

/// Everything the simulation asks the world.
///
/// Semantics follow the client's `ClientLevel`:
/// * [`World::block_state`] returns an air state outside the build height and in
///   unloaded chunks (`VOID_AIR` / `EmptyLevelChunk`).
/// * Entity queries must return entities in the order `ClientLevel.getEntities`
///   would (entity section storage order); the order is observable through
///   floating point accumulation and `Shapes.collide`'s early exit.
pub trait World {
    /// `Level.getBlockState(pos)`
    fn block_state(&self, pos: BlockPos) -> StateId;

    /// Properties of a state.
    fn props(&self, state: StateId) -> &BlockProps;

    /// The state's collision shape for an empty `CollisionContext`
    /// (`VoxelShape::from_aabbs` of the extracted `toAabbs()` list), without the
    /// per-position offset of [`ShapeOffset`] blocks.
    ///
    /// Context dependent blocks are resolved by the sim from [`BlockKind`]: for
    /// scaffolding this must be the stable shape (what an empty context yields); for
    /// powder snow and liquids it is ignored.
    fn collision_shape(&self, state: StateId) -> &VoxelShape;

    /// `getCollisionShape(level, pos)` of a state flagged [`flags::COLLISION_LEVEL`] at `pos`
    /// (block entity dependent shapes; empty context, before any offset). Only asked for flagged
    /// states, so the per-state path stays the hot one. The default is the per-state shape.
    #[inline]
    fn level_collision_shape(&self, state: StateId, _pos: BlockPos) -> &VoxelShape {
        self.collision_shape(state)
    }

    /// `state.isSuffocating(level, pos)` for a state flagged [`flags::COLLISION_LEVEL`] that is
    /// flagged [`flags::SUFFOCATING`] (the shulker box: suffocating only while its block entity is
    /// closed). The default keeps the flag.
    #[inline]
    fn level_suffocating(&self, _state: StateId, _pos: BlockPos) -> bool {
        true
    }

    /// Whether the chunk containing the block column is loaded on the client
    /// (`ClientChunkCache.getChunk(chunkX, chunkZ, FULL, false) != null`, i.e.
    /// `getChunkForCollisions(..) != null`). Note this is *not* `Level.hasChunkAt`, which is
    /// constantly true on the client.
    fn has_chunk_at(&self, block_x: i32, block_z: i32) -> bool;

    /// `Level.getMinY()`
    fn min_y(&self) -> i32;

    /// `Level.getMaxY()` (inclusive: `minY + height - 1`)
    fn max_y(&self) -> i32;

    /// `Level.getWorldBorder()`
    fn world_border(&self) -> &WorldBorder;

    /// `environmentAttributes().getDimensionValue(EnvironmentAttributes.FAST_LAVA)` (the nether).
    fn fast_lava(&self) -> bool {
        false
    }

    /// The entity the collision queries are made for is a `LivingEntity` that
    /// `canStandOnFluid(lava)` (a strider): `LiquidBlock.getCollisionShape` gives lava sources
    /// its liquid collision shape.
    fn collider_stands_on_lava(&self) -> bool {
        false
    }

    /// `EntityGetter.getEntityCollisions(player, area)`: bounding boxes of entities with hard
    /// collision (`canBeCollidedWith`: boats, shulkers, ...) intersecting `area.inflate(1.0E-7)`,
    /// excluding the player's own vehicle. Append to `out`.
    fn entity_colliders(&self, _area: &AABB, _out: &mut Vec<AABB>) {}

    /// Whether `Level.getEntities(player, bb)` contains a `LivingEntity` (ends a riptide spin
    /// attack, `LivingEntity.checkAutoSpinAttack`).
    fn any_living_entity_in(&self, _bb: &AABB) -> bool {
        false
    }

    /// `EntityFluidInteraction.hasFluidAndLoaded`: false when a chunk in the range is not
    /// loaded or no section in range contains fluid. The default only checks loadedness,
    /// which is equivalent as long as [`World::block_state`] is cheap (the scan then simply
    /// finds no fluid).
    fn has_fluid_and_loaded(&self, x0: i32, _y0: i32, z0: i32, x1: i32, _y1: i32, z1: i32) -> bool {
        let (cx0, cz0, cx1, cz1) = (x0 >> 4, z0 >> 4, x1 >> 4, z1 >> 4);
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                if !self.has_chunk_at(cx << 4, cz << 4) {
                    return false;
                }
            }
        }
        true
    }

    /// `Level.getFluidState(pos)`
    #[inline(always)]
    fn fluid_state(&self, pos: BlockPos) -> FluidState {
        self.props(self.block_state(pos)).fluid
    }
}

/// A small in-memory [`World`] for tests and tools: a hash map of blocks over air.
pub struct TestWorld {
    pub states: Vec<(BlockProps, VoxelShape)>,
    pub blocks: std::collections::HashMap<BlockPos, StateId>,
    pub border: WorldBorder,
    pub min_y: i32,
    pub max_y: i32,
    pub fast_lava: bool,
    /// Chunks (chunk x, chunk z) considered loaded; `None` = everything is loaded.
    pub loaded_chunks: Option<std::collections::HashSet<(i32, i32)>>,
    pub colliders: Vec<AABB>,
}

impl Default for TestWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl TestWorld {
    /// An empty overworld-like world; state 0 is air.
    pub fn new() -> TestWorld {
        TestWorld {
            states: vec![(BlockProps::AIR, VoxelShape::empty())],
            blocks: Default::default(),
            border: WorldBorder::default_border(),
            min_y: -64,
            max_y: 319,
            fast_lava: false,
            loaded_chunks: None,
            colliders: Vec::new(),
        }
    }

    /// Register a block state; returns its id.
    pub fn add_state(&mut self, props: BlockProps, collision: VoxelShape) -> StateId {
        self.states.push((props, collision));
        StateId((self.states.len() - 1) as u16)
    }

    /// A full solid cube state with default physical properties.
    pub fn add_solid(&mut self) -> StateId {
        let props = BlockProps {
            flags: flags::SUFFOCATING | flags::BLOCKS_MOTION | flags::COLLISION_SHAPE_FULL_BLOCK,
            sturdy_faces: 0x3f,
            ..BlockProps::AIR
        };
        self.add_state(props, VoxelShape::block())
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, state: StateId) {
        if state.0 == 0 {
            self.blocks.remove(&BlockPos::new(x, y, z));
        } else {
            self.blocks.insert(BlockPos::new(x, y, z), state);
        }
    }

    pub fn fill(&mut self, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, state: StateId) {
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    self.set(x, y, z, state);
                }
            }
        }
    }
}

impl World for TestWorld {
    #[inline]
    fn block_state(&self, pos: BlockPos) -> StateId {
        if pos.y < self.min_y || pos.y > self.max_y {
            return StateId(0);
        }
        if let Some(loaded) = &self.loaded_chunks {
            if !loaded.contains(&(pos.x >> 4, pos.z >> 4)) {
                return StateId(0);
            }
        }
        self.blocks.get(&pos).copied().unwrap_or(StateId(0))
    }

    #[inline]
    fn props(&self, state: StateId) -> &BlockProps {
        &self.states[state.0 as usize].0
    }

    #[inline]
    fn collision_shape(&self, state: StateId) -> &VoxelShape {
        &self.states[state.0 as usize].1
    }

    fn has_chunk_at(&self, block_x: i32, block_z: i32) -> bool {
        match &self.loaded_chunks {
            None => true,
            Some(l) => l.contains(&(block_x >> 4, block_z >> 4)),
        }
    }

    fn min_y(&self) -> i32 {
        self.min_y
    }

    fn max_y(&self) -> i32 {
        self.max_y
    }

    fn world_border(&self) -> &WorldBorder {
        &self.border
    }

    fn fast_lava(&self) -> bool {
        self.fast_lava
    }

    fn entity_colliders(&self, area: &AABB, out: &mut Vec<AABB>) {
        let a = area.inflate1(1.0E-7);
        for c in &self.colliders {
            if c.intersects(&a) {
                out.push(*c);
            }
        }
    }
}
