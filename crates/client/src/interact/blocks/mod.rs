//! Client-side block behaviour, one table entry per Java block class.
//!
//! Every block method the client runs during interaction (`getStateForPlacement`,
//! `canBeReplaced`, `canSurvive`, `updateShape`, `setPlacedBy`, `useWithoutItem`, `useItemOn`)
//! is dispatched like Java's virtual call: walk the block's class chain (most derived first, from
//! `golem::data`) and take the first class in [`ALL`] that defines the method; nothing found means
//! the `Block` / `BlockBehaviour` default. Each family module (`slab.rs`, `door.rs`, ...) ports
//! the overrides of its classes literally from `ref/src/<ver>/net/minecraft/world/level/block`.
//! Coverage: crates/client/INTERACT_COVERAGE.md. Gate: `interact::golden` (INTERACT_GOLDEN.md).

mod attached;
mod connecting;
mod containers;
mod door;
mod plants;
mod redstone;
mod signs_beds;
mod slab;
mod stair;
mod stations;
pub(crate) mod terrain;
mod usable;
mod water_plants;

use super::hand::Hand;
use super::place::PlaceCtx;
use super::result::IResult;
use super::world::Table;
use crate::client::Client;
use golem::data::SupportType;
use golem_item::types::{PropertyMatcher, ValueMatcher};
use golem_math::{BlockPos, Direction, Vec3};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use golem_sim::LocalPlayer;
use golem_world::Level;
use std::collections::HashMap;
use std::sync::OnceLock;

/// `BlockBehaviour.getStateForPlacement(context)` for block `block` (registry id).
pub type GetStateForPlacement = fn(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16>;
/// `canBeReplaced(state, context)`
pub type CanBeReplaced = fn(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool;
/// `canSurvive(state, level, pos)`
pub type CanSurvive = fn(lv: &Lv, state: u16, pos: BlockPos) -> bool;
/// `updateShape(state, level, ticks, pos, directionToNeighbour, neighbourPos, neighbourState, random)`
pub type UpdateShape = fn(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16;
/// `setPlacedBy(level, pos, state, placer, itemStack)`: client-side block changes only.
pub type SetPlacedBy = fn(c: &mut Client, pos: BlockPos, state: u16, stack: &ItemStack);
/// `useWithoutItem(state, level, pos, player, hitResult)`
pub type UseWithoutItem = fn(c: &mut Client, state: u16, hit: &UseHit) -> IResult;
/// `useItemOn(itemStack, state, level, pos, player, hand, hitResult)`
pub type UseItemOn = fn(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult;
/// `VegetationBlock.mayPlaceOn(state, level, pos)` of the plant `this_state` over `support`
/// (the block below, at `support_pos`); also the same-named methods of other plant families.
pub type MayPlaceOn = fn(lv: &Lv, this_state: u16, support: u16, support_pos: BlockPos) -> bool;
/// `BonemealableBlock.isValidBonemealTarget(level, pos, state)`; registered exactly on the classes
/// that implement `BonemealableBlock`.
pub type IsValidBonemealTarget = fn(lv: &Lv, state: u16, pos: BlockPos) -> bool;
/// `attack(state, level, pos, player)` (left click on the block)
pub type Attack = fn(c: &mut Client, state: u16, pos: BlockPos);
/// `getSignal(state, level, pos, direction)` / `getDirectSignal(...)` (default 0)
pub type Signal = fn(lv: &Lv, state: u16, pos: BlockPos, direction: Direction) -> i32;
/// `ownSignal(state, level, pos)` (default 0; the default `getSignal` returns it)
pub type OwnSignal = fn(lv: &Lv, state: u16, pos: BlockPos) -> i32;

/// The methods one Java block class overrides. Unset = inherited.
#[derive(Clone, Copy)]
pub struct BlockClass {
    /// Java simple class name (`SlabBlock`).
    pub name: &'static str,
    pub get_state_for_placement: Option<GetStateForPlacement>,
    pub can_be_replaced: Option<CanBeReplaced>,
    pub can_survive: Option<CanSurvive>,
    pub update_shape: Option<UpdateShape>,
    pub set_placed_by: Option<SetPlacedBy>,
    pub use_without_item: Option<UseWithoutItem>,
    pub use_item_on: Option<UseItemOn>,
    pub get_signal: Option<Signal>,
    pub get_direct_signal: Option<Signal>,
    pub own_signal: Option<OwnSignal>,
    pub attack: Option<Attack>,
    pub may_place_on: Option<MayPlaceOn>,
    pub is_valid_bonemeal_target: Option<IsValidBonemealTarget>,
}

impl BlockClass {
    pub const EMPTY: BlockClass = BlockClass {
        name: "",
        get_state_for_placement: None,
        can_be_replaced: None,
        can_survive: None,
        update_shape: None,
        set_placed_by: None,
        use_without_item: None,
        use_item_on: None,
        get_signal: None,
        get_direct_signal: None,
        own_signal: None,
        attack: None,
        may_place_on: None,
        is_valid_bonemeal_target: None,
    };
}

/// Every ported block class, by family module.
const ALL: &[&[BlockClass]] = &[
    attached::CLASSES,
    connecting::CLASSES,
    containers::CLASSES,
    door::CLASSES,
    plants::CLASSES,
    redstone::CLASSES,
    signs_beds::CLASSES,
    slab::CLASSES,
    stair::CLASSES,
    stations::CLASSES,
    terrain::CLASSES,
    usable::CLASSES,
    water_plants::CLASSES,
];

/// A block's methods after walking its class chain.
#[derive(Clone, Copy, Default)]
struct Resolved {
    get_state_for_placement: Option<GetStateForPlacement>,
    can_be_replaced: Option<CanBeReplaced>,
    can_survive: Option<CanSurvive>,
    update_shape: Option<UpdateShape>,
    set_placed_by: Option<SetPlacedBy>,
    use_without_item: Option<UseWithoutItem>,
    use_item_on: Option<UseItemOn>,
    get_signal: Option<Signal>,
    get_direct_signal: Option<Signal>,
    own_signal: Option<OwnSignal>,
    attack: Option<Attack>,
    may_place_on: Option<MayPlaceOn>,
    is_valid_bonemeal_target: Option<IsValidBonemealTarget>,
}

fn by_name() -> &'static HashMap<&'static str, &'static BlockClass> {
    static M: OnceLock<HashMap<&'static str, &'static BlockClass>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = HashMap::new();
        for family in ALL {
            for c in family.iter() {
                assert!(m.insert(c.name, c).is_none(), "block class {} registered twice", c.name);
            }
        }
        m
    })
}

/// The class registered for a Java simple class name (coverage tooling).
pub fn registered(name: &str) -> Option<&'static BlockClass> {
    by_name().get(name).copied()
}

fn resolved(v: Version, block: u32) -> &'static Resolved {
    static TABLES: [OnceLock<Vec<Resolved>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let table = TABLES[v.idx()].get_or_init(|| {
        let d = golem::data::get(v);
        let names = by_name();
        d.blocks()
            .iter()
            .map(|b| {
                let mut r = Resolved::default();
                let mut class = Some(b.class);
                while let Some(cl) = class {
                    if let Some(bc) = names.get(d.class_name(cl)) {
                        r.get_state_for_placement = r.get_state_for_placement.or(bc.get_state_for_placement);
                        r.can_be_replaced = r.can_be_replaced.or(bc.can_be_replaced);
                        r.can_survive = r.can_survive.or(bc.can_survive);
                        r.update_shape = r.update_shape.or(bc.update_shape);
                        r.set_placed_by = r.set_placed_by.or(bc.set_placed_by);
                        r.use_without_item = r.use_without_item.or(bc.use_without_item);
                        r.use_item_on = r.use_item_on.or(bc.use_item_on);
                        r.get_signal = r.get_signal.or(bc.get_signal);
                        r.get_direct_signal = r.get_direct_signal.or(bc.get_direct_signal);
                        r.own_signal = r.own_signal.or(bc.own_signal);
                        r.attack = r.attack.or(bc.attack);
                        r.may_place_on = r.may_place_on.or(bc.may_place_on);
                        r.is_valid_bonemeal_target = r.is_valid_bonemeal_target.or(bc.is_valid_bonemeal_target);
                    }
                    class = d.class_parent(cl);
                }
                r
            })
            .collect()
    });
    &table[block as usize]
}

/// Read access to the client level for block behaviour (`LevelReader` / `BlockGetter`), plus
/// the local player and the server's tags.
#[derive(Clone, Copy)]
pub struct Lv<'a> {
    pub c: &'a Client,
    pub t: &'static Table,
    pub level: &'a Level,
    pub player: &'a LocalPlayer,
}

impl<'a> Lv<'a> {
    /// None outside the play phase.
    pub fn new(c: &'a Client) -> Option<Lv<'a>> {
        let pl = c.play.as_ref()?;
        Some(Lv { c, t: Table::get(c.v), level: &pl.level, player: &pl.player })
    }
    pub fn v(&self) -> Version {
        self.c.v
    }
    /// `getBlockState(pos)`
    #[inline]
    pub fn get(&self, pos: BlockPos) -> u16 {
        self.level.get(pos.x, pos.y, pos.z)
    }
    /// `getFluidState(pos).is(Fluids.WATER)`
    pub fn fluid_is_water(&self, pos: BlockPos) -> bool {
        self.t.fluid_is_water(self.get(pos))
    }
    /// `state.is(BlockTags.X)` with the server's tags (`tag` with or without `minecraft:`).
    pub fn in_tag(&self, state: u16, tag: &str) -> bool {
        self.c.tags.contains(self.c.v, "block", tag, self.t.block_of(state))
    }
    /// `level.getBlockState(pos).isFaceSturdy(level, pos, direction, support)`
    pub fn face_sturdy(&self, pos: BlockPos, direction: Direction, support: SupportType) -> bool {
        self.t.face_sturdy(self.get(pos), direction, support)
    }
    /// `Block.canSupportRigidBlock(level, below)`: `isFaceSturdy(level, below, UP, RIGID)`.
    pub fn can_support_rigid_block(&self, pos: BlockPos) -> bool {
        self.face_sturdy(pos, Direction::Up, SupportType::Rigid)
    }
    /// `Block.canSupportCenter(level, belowPos, direction)`: `isFaceSturdy(level, pos, direction, CENTER)`.
    pub fn can_support_center(&self, pos: BlockPos, direction: Direction) -> bool {
        self.face_sturdy(pos, direction, SupportType::Center)
    }
    /// `level.isClientSide()`: always true here; spelled out where Java branches on it.
    pub const fn is_client_side(&self) -> bool {
        true
    }
    /// `player.getAbilities().mayBuild`
    pub fn may_build(&self) -> bool {
        self.player.abilities().may_build
    }
    /// `getMaxY()`: the dimension's highest block y.
    pub fn max_y(&self) -> i32 {
        self.level.min_y + self.level.height - 1
    }
    /// `getMinY()`
    pub fn min_y(&self) -> i32 {
        self.level.min_y
    }
    /// `isWaterAt(pos)`: `getFluidState(pos).is(FluidTags.WATER)`
    pub fn is_water_at(&self, pos: BlockPos) -> bool {
        self.t.fluid_in_water_tag(self.get(pos))
    }
    /// `SignalGetter.getDirectSignal(pos, direction)`
    pub fn get_direct_signal(&self, pos: BlockPos, direction: Direction) -> i32 {
        self.state_direct_signal(self.get(pos), pos, direction)
    }
    /// `SignalGetter.getDirectSignalTo(pos)`
    pub fn get_direct_signal_to(&self, pos: BlockPos) -> i32 {
        let mut result = 0;
        for d in Direction::VALUES {
            result = result.max(self.get_direct_signal(pos.relative(d), d));
            if result >= 15 {
                return result;
            }
        }
        result
    }
    /// `SignalGetter.getSignal(pos, direction)`
    pub fn get_signal(&self, pos: BlockPos, direction: Direction) -> i32 {
        let state = self.get(pos);
        let signal = self.state_signal(state, pos, direction);
        if self.t.flags(state).is_redstone_conductor() {
            signal.max(self.get_direct_signal_to(pos))
        } else {
            signal
        }
    }
    /// `state.getSignal(level, pos, direction)` (default: `ownSignal`)
    pub fn state_signal(&self, state: u16, pos: BlockPos, direction: Direction) -> i32 {
        let r = resolved(self.v(), self.t.block_of(state));
        match r.get_signal {
            Some(f) => f(self, state, pos, direction),
            None => self.own_signal(state, pos),
        }
    }
    /// `state.getOwnSignal(level, pos)`
    pub fn own_signal(&self, state: u16, pos: BlockPos) -> i32 {
        match resolved(self.v(), self.t.block_of(state)).own_signal {
            Some(f) => f(self, state, pos),
            None => 0,
        }
    }
    /// `state.getDirectSignal(level, pos, direction)` for a given state
    pub fn state_direct_signal(&self, state: u16, pos: BlockPos, direction: Direction) -> i32 {
        match resolved(self.v(), self.t.block_of(state)).get_direct_signal {
            Some(f) => f(self, state, pos, direction),
            None => 0,
        }
    }
    /// `SignalGetter.hasNeighborSignal(pos)`
    pub fn has_neighbor_signal(&self, pos: BlockPos) -> bool {
        Direction::VALUES.iter().any(|&d| self.get_signal(pos.relative(d), d) > 0)
    }
    /// `SignalGetter.getBestNeighborSignal(pos)`
    pub fn get_best_neighbor_signal(&self, pos: BlockPos) -> i32 {
        let mut best = 0;
        for d in Direction::VALUES {
            let signal = self.get_signal(pos.relative(d), d);
            if signal >= 15 {
                return 15;
            }
            best = best.max(signal);
        }
        best
    }
    /// `level.getBlockEntity(pos)`: the client's block entity (interact/block_entities.rs)
    pub fn block_entity(&self, pos: BlockPos) -> Option<&'a crate::interact::block_entities::BlockEntity> {
        self.c.interact.block_entities.get(pos)
    }
    /// `getRawBrightness(pos, darkening)` (interact/light.rs: the client light engine)
    pub fn raw_brightness(&self, pos: BlockPos, darkening: i32) -> i32 {
        self.c.interact.light.raw_brightness(pos, darkening)
    }
    /// `player.hasInfiniteMaterials()` (creative)
    pub fn has_infinite_materials(&self) -> bool {
        self.player.abilities().instabuild
    }
}

/// `BlockHitResult` of a use.
#[derive(Clone, Copy, Debug)]
pub struct UseHit {
    pub pos: BlockPos,
    pub direction: Direction,
    pub location: Vec3,
    pub inside: bool,
}

/// `block instanceof GameMasterBlock`
pub fn is_game_master_block(t: &Table, state: u16) -> bool {
    matches!(t.class(state), "CommandBlock" | "StructureBlock" | "JigsawBlock" | "TestBlock" | "TestInstanceBlock")
}

/// `StatePropertiesPredicate.matches(state)`
pub fn properties_match(t: &Table, state: u16, props: &[PropertyMatcher]) -> bool {
    props.iter().all(|m| {
        let Some(value) = t.prop(state, &m.name) else { return false };
        match &m.matcher {
            ValueMatcher::Exact(v) => v == value,
            ValueMatcher::Range { min, max } => {
                // Property values compare by their index in the property's value list.
                let b = t.d.state_block(state as u32);
                let Some(p) = t.d.block_props(b).iter().find(|p| p.name == m.name) else { return false };
                let values = t.d.prop_values(p);
                let idx = |s: &str| values.iter().position(|v| *v == s);
                let Some(cur) = idx(value) else { return false };
                if let Some(min) = min {
                    match idx(min) {
                        Some(i) if cur >= i => {}
                        _ => return false,
                    }
                }
                if let Some(max) = max {
                    match idx(max) {
                        Some(i) if cur <= i => {}
                        _ => return false,
                    }
                }
                true
            }
        }
    })
}

/// `BlockState.attack(level, pos, player)`: left-click behaviour. Of the three classes that
/// override it only `RedStoneOreBlock` changes client state (it lights up); `NoteBlock` plays
/// on the server and `DragonEggBlock` only shows particles on the client.
pub(crate) fn attack(c: &mut Client, state: u16, pos: BlockPos) {
    let t = Table::get(c.v);
    if let Some(f) = resolved(c.v, t.block_of(state)).attack {
        f(c, state, pos);
    }
}

/// `BlockState.useItemOn(stack, level, player, hand, hit)` (default `TRY_WITH_EMPTY_HAND`)
pub(crate) fn use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    match resolved(c.v, t.block_of(state)).use_item_on {
        Some(f) => f(c, state, stack, hand, hit),
        None => IResult::TryEmptyHand,
    }
}

/// `BlockState.useWithoutItem(level, player, hit)` (default `PASS`)
pub(crate) fn use_without_item(c: &mut Client, state: u16, hit: &UseHit) -> IResult {
    let t = Table::get(c.v);
    match resolved(c.v, t.block_of(state)).use_without_item {
        Some(f) => f(c, state, hit),
        None => IResult::Pass,
    }
}

/// `block.getStateForPlacement(context)` (default `defaultBlockState()`)
pub fn get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    match resolved(lv.v(), block).get_state_for_placement {
        Some(f) => f(lv, block, ctx),
        None => Some(lv.t.default_state(block)),
    }
}

/// `state.canBeReplaced(context)`; default `BlockBehaviour.canBeReplaced`:
/// `state.canBeReplaced() && (item empty || !item.is(asItem()))`.
pub fn can_be_replaced(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    match resolved(lv.v(), lv.t.block_of(state)).can_be_replaced {
        Some(f) => f(lv, state, ctx),
        None => can_be_replaced_default(lv, state, ctx),
    }
}

/// `BlockBehaviour.canBeReplaced(state, context)` (for overrides calling `super`).
pub fn can_be_replaced_default(lv: &Lv, state: u16, ctx: &PlaceCtx) -> bool {
    lv.t.flags(state).is_replaceable() && (ctx.item.is_empty() || !item_is_block_item(lv.t, &ctx.item, lv.t.block_of(state)))
}

/// `stack.is(block.asItem())`
pub fn item_is_block_item(t: &Table, stack: &ItemStack, block: u32) -> bool {
    !stack.is_empty() && t.block_item(block) == Some(stack.item as u32)
}

/// `state.canSurvive(level, pos)` (default true)
pub fn can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    match resolved(lv.v(), lv.t.block_of(state)).can_survive {
        Some(f) => f(lv, state, pos),
        None => true,
    }
}

/// `state.updateShape(level, ticks, pos, direction, neighbourPos, neighbourState, random)`
/// (default: the state unchanged)
pub fn update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    match resolved(lv.v(), lv.t.block_of(state)).update_shape {
        Some(f) => f(lv, state, pos, direction, neighbour_pos, neighbour_state),
        None => state,
    }
}

/// `this.mayPlaceOn(support, level, supportPos)` of the plant `this_state` (false for a block
/// without the method).
pub fn may_place_on(lv: &Lv, this_state: u16, support: u16, support_pos: BlockPos) -> bool {
    match resolved(lv.v(), lv.t.block_of(this_state)).may_place_on {
        Some(f) => f(lv, this_state, support, support_pos),
        None => false,
    }
}

/// `state.getBlock() instanceof BonemealableBlock`
pub fn is_bonemealable(lv: &Lv, state: u16) -> bool {
    resolved(lv.v(), lv.t.block_of(state)).is_valid_bonemeal_target.is_some()
}

/// `((BonemealableBlock)block).isValidBonemealTarget(level, pos, state)`
pub fn is_valid_bonemeal_target(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    match resolved(lv.v(), lv.t.block_of(state)).is_valid_bonemeal_target {
        Some(f) => f(lv, state, pos),
        None => false,
    }
}

/// `block.setPlacedBy(level, pos, state, placer, stack)` (default: nothing)
pub(crate) fn set_placed_by(c: &mut Client, pos: BlockPos, state: u16, stack: &ItemStack) {
    let t = Table::get(c.v);
    if let Some(f) = resolved(c.v, t.block_of(state)).set_placed_by {
        f(c, pos, state, stack);
    }
}
