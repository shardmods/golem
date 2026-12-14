//! Glue between the extracted game data + loaded chunks and the movement simulation's `World`.
//!
//! `StateTable` is the per-version table of what golem-sim needs to know about every block
//! state, filled from `golem::data` the way `crates/sim/golden/java/golden/StateTable.java`
//! fills it from the real game.

use golem::data::{self, GameData, OffsetType, SupportType};
use golem::version::Version;
use golem_math::{BlockPos, Direction, VoxelShape, AABB};
use golem_sim::world::flags;
use golem_sim::{BlockKind, BlockProps, FluidKind, FluidState, ShapeOffset, StateId, World, WorldBorder};
use golem_world::Level;
use std::sync::OnceLock;

pub struct StateTable {
    props: Vec<BlockProps>,
    /// Collision shape per shape id.
    shapes: Vec<VoxelShape>,
    state_shape: Vec<u16>,
}

fn direction(name: &str) -> Direction {
    match name {
        "down" => Direction::Down,
        "up" => Direction::Up,
        "north" => Direction::North,
        "south" => Direction::South,
        "west" => Direction::West,
        _ => Direction::East,
    }
}

impl StateTable {
    /// The table under the vanilla datapack's block tags.
    fn build(d: &'static GameData) -> StateTable {
        Self::build_with_tags(d, &|t, block| d.vanilla_tag_contains("block", t, block))
    }

    /// The table under the given block tags: `in_tag(tag path, block id)`. A server can send its
    /// own tags (`ClientboundUpdateTagsPacket`); `crate::registry::Tags` rebuilds the table with
    /// them when they differ from vanilla's.
    pub(crate) fn build_with_tags(d: &'static GameData, in_tag: &dyn Fn(&str, u32) -> bool) -> StateTable {
        let n = d.states().len();
        let class = |name: &str| d.class_id(name);
        let (fence_gate, ice, trapdoor, bed) = (class("FenceGateBlock"), class("IceBlock"), class("TrapDoorBlock"), class("BedBlock"));
        let is_a = |c: u32, anc: Option<u32>| anc.map(|a| d.class_extends(c, a)).unwrap_or(false);
        let tag = |t: &str, block: u32| in_tag(t, block);
        let water_src = d.registry_id("fluid", "water");
        let lava_src = d.registry_id("fluid", "lava");
        let mut props = Vec::with_capacity(n);
        let mut state_shape = Vec::with_capacity(n);
        let mut max_shape = 0u16;
        for s in 0..n as u32 {
            let st = d.state(s);
            let ex = d.state_extra(s);
            let b = d.state_block(s);
            let bid = st.block as u32;
            // Flags that are tag driven in the data itself (26.3: suffocation and friends).
            let st_flags = d.resolve_flags(s, |t| in_tag(t.strip_prefix("minecraft:").unwrap_or(t), bid));
            let name = b.name;
            let mut f = 0u32;
            let set = |f: &mut u32, on: bool, bit: u32| {
                if on {
                    *f |= bit
                }
            };
            set(&mut f, st_flags.is_air(), flags::AIR);
            set(&mut f, tag("climbable", bid), flags::CLIMBABLE);
            set(&mut f, tag("fences", bid), flags::FENCES);
            set(&mut f, tag("walls", bid), flags::WALLS);
            set(&mut f, is_a(b.class, fence_gate), flags::FENCE_GATE);
            set(&mut f, tag("suppresses_bounce", bid), flags::SUPPRESSES_BOUNCE);
            set(&mut f, tag("can_glide_through", bid), flags::CAN_GLIDE_THROUGH);
            set(&mut f, tag("fall_damage_resetting", bid), flags::FALL_DAMAGE_RESETTING);
            set(&mut f, st_flags.is_suffocating(), flags::SUFFOCATING);
            set(&mut f, st_flags.blocks_motion(), flags::BLOCKS_MOTION);
            set(&mut f, st_flags.is_collision_full_block(), flags::COLLISION_SHAPE_FULL_BLOCK);
            // BlockStateBase.hasLargeCollisionShape(): `cache == null || cache.largeCollisionShape`; a
            // block with a dynamic shape (shulker boxes, moving pistons, scaffolding) has no cache
            set(&mut f, st_flags.has_large_collision() || st_flags.has_dynamic_shape(), flags::LARGE_COLLISION_SHAPE);
            set(&mut f, is_a(b.class, ice), flags::ICE);
            set(&mut f, name == "minecraft:scaffolding", flags::SCAFFOLDING);
            set(&mut f, name == "minecraft:powder_snow", flags::POWDER_SNOW);
            set(&mut f, name == "minecraft:bubble_column", flags::BUBBLE_COLUMN);
            set(&mut f, tag("blocks_fluid_flow", bid), flags::BLOCKS_FLUID_FLOW);
            set(&mut f, name == "minecraft:lily_pad", flags::LILY_PAD);
            set(&mut f, st_flags.collision_depends_on_level(), flags::COLLISION_LEVEL);
            let p = |k: &str| d.state_prop(s, k).unwrap_or("");
            let kind = match name {
                "minecraft:cobweb" => BlockKind::Cobweb,
                "minecraft:sweet_berry_bush" => BlockKind::SweetBerryBush,
                "minecraft:powder_snow" => BlockKind::PowderSnow,
                "minecraft:honey_block" => BlockKind::Honey,
                "minecraft:slime_block" => BlockKind::Slime,
                "minecraft:bubble_column" => BlockKind::BubbleColumn { drag_down: p("drag") == "true" },
                "minecraft:scaffolding" => BlockKind::Scaffolding { distance: p("distance").parse().unwrap_or(0), bottom: p("bottom") == "true" },
                "minecraft:ladder" => BlockKind::Ladder { facing: direction(p("facing")) },
                "minecraft:water" => BlockKind::WaterBlock,
                "minecraft:end_portal" | "minecraft:end_gateway" => BlockKind::EndPortalOrGateway,
                "minecraft:moving_piston" => BlockKind::MovingPiston,
                _ if is_a(b.class, trapdoor) => BlockKind::Trapdoor { open: p("open") == "true", facing: direction(p("facing")) },
                _ if is_a(b.class, bed) => BlockKind::Bed,
                _ => BlockKind::Normal,
            };
            let fs = d.state_fluid(s);
            let fluid = if fs.is_empty() {
                FluidState::EMPTY
            } else {
                // FluidTags.WATER / LAVA contain exactly the source + flowing fluid of each kind.
                let src = d.fluid(fs.fluid as u32).source;
                let kind = if Some(src) == water_src {
                    FluidKind::Water
                } else if Some(src) == lava_src {
                    FluidKind::Lava
                } else {
                    FluidKind::Empty
                };
                FluidState { kind, amount: fs.amount, falling: fs.is_falling() }
            };
            let mut sturdy = 0u8;
            for (i, dir) in [data::Direction::Down, data::Direction::Up, data::Direction::North, data::Direction::South, data::Direction::West, data::Direction::East].into_iter().enumerate() {
                if ex.is_face_sturdy(dir, SupportType::Full) {
                    sturdy |= 1 << i;
                }
            }
            let offset = match b.offset_type {
                OffsetType::None => ShapeOffset::None,
                OffsetType::Xz => ShapeOffset::Xz { max_horizontal: b.max_horizontal_offset },
                OffsetType::Xyz => ShapeOffset::Xyz { max_horizontal: b.max_horizontal_offset, max_vertical: b.max_vertical_offset },
            };
            props.push(BlockProps { friction: st.friction, speed_factor: st.speed_factor, jump_factor: st.jump_factor, bounce_restitution: b.bounce_restitution, flags: f, kind, fluid, sturdy_faces: sturdy, offset });
            state_shape.push(st.collision_shape);
            max_shape = max_shape.max(st.collision_shape);
        }
        let shapes = (0..=max_shape)
            .map(|id| {
                let boxes: Vec<AABB> = d.shape_boxes(id).iter().map(|a| AABB::new(a.min[0], a.min[1], a.min[2], a.max[0], a.max[1], a.max[2])).collect();
                VoxelShape::from_aabbs(&boxes)
            })
            .collect();
        StateTable { props, shapes, state_shape }
    }

    pub fn get(v: Version) -> &'static StateTable {
        static TABLES: [OnceLock<StateTable>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        TABLES[v.idx()].get_or_init(|| StateTable::build(data::get(v)))
    }
}

/// Level-dependent block shapes from block entities (`crate::interact::block_entities`): the
/// shulker boxes whose lid is not closed (`ShulkerBoxBlock.getShape`: the lid box; no entry = a full
/// block), and the shulker boxes that are not closed (not suffocating: `Blocks.NOT_CLOSED_SHULKER`).
#[derive(Default)]
pub struct LevelShapes {
    pub shapes: std::collections::HashMap<BlockPos, VoxelShape>,
    pub not_closed: std::collections::HashSet<BlockPos>,
}

/// A `World` over the client's loaded chunks.
pub struct SimWorld<'a> {
    pub level: &'a Level,
    pub table: &'a StateTable,
    pub border: &'a WorldBorder,
    /// Collision shapes that come from block entities (the shulker box lid), by position
    /// (`crate::interact::block_entities`); None: the per-state shapes.
    pub block_shapes: Option<&'a LevelShapes>,
}

impl World for SimWorld<'_> {
    #[inline]
    fn block_state(&self, pos: BlockPos) -> StateId {
        StateId(self.level.get(pos.x, pos.y, pos.z))
    }
    #[inline]
    fn props(&self, state: StateId) -> &BlockProps {
        &self.table.props[state.0 as usize]
    }
    #[inline]
    fn collision_shape(&self, state: StateId) -> &VoxelShape {
        &self.table.shapes[self.table.state_shape[state.0 as usize] as usize]
    }
    /// Only for states flagged `COLLISION_LEVEL` (shulker boxes, moving pistons). A shulker box
    /// without a moving or open lid (or without its block entity) has the per-state full block.
    /// SEAM: moving pistons (`PistonMovingBlockEntity.getCollisionShape`) are not tracked; their
    /// per-state shape (empty) is used.
    fn level_collision_shape(&self, state: StateId, pos: BlockPos) -> &VoxelShape {
        match self.block_shapes.and_then(|m| m.shapes.get(&pos)) {
            Some(s) => s,
            None => self.collision_shape(state),
        }
    }
    /// The shulker box is suffocating only while its block entity is closed (`isClosed()`).
    fn level_suffocating(&self, _state: StateId, pos: BlockPos) -> bool {
        !self.block_shapes.is_some_and(|m| m.not_closed.contains(&pos))
    }
    #[inline]
    fn has_chunk_at(&self, block_x: i32, block_z: i32) -> bool {
        self.level.has_chunk(block_x >> 4, block_z >> 4)
    }
    fn min_y(&self) -> i32 {
        self.level.min_y
    }
    fn max_y(&self) -> i32 {
        self.level.min_y + self.level.height - 1
    }
    fn world_border(&self) -> &WorldBorder {
        self.border
    }
}
