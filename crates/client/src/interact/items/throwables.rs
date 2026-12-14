//! Batch "throwables" (ported from ref/src/26.2/net/minecraft/world/item): BucketItem BottleItem BoatItem EggItem SnowballItem EnderpearlItem ExperienceBottleItem ThrowablePotionItem SplashPotionItem LingeringPotionItem WindChargeItem EnderEyeItem EmptyMapItem FishingRodItem FoodOnAStickItem.

use super::{consume, has_infinite_materials, item_is, start_using_item, ItemClass, UseOnCtx};
use crate::client::Client;
use crate::interact::blocks::{can_survive, Lv};
use crate::interact::destroy;
use crate::interact::hand::Hand;
use crate::interact::level;
use crate::interact::pick::{self, Hit};
use crate::interact::result::IResult;
use crate::interact::world::Table;
use golem_item::types::PotionContents;
use golem_item::{Kind, Value};
use golem_math::shapes::{join_is_not_empty, BooleanOp};
use golem_math::{BlockHitResult, BlockPos, Direction, VoxelShape, AABB};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use golem_sim::clip::traverse_blocks;
use golem_sim::{Attribute, GameMode, LocalPlayer};

pub(super) const CLASSES: &[ItemClass] = &[
    ItemClass { name: "BucketItem", use_: Some(bucket_use), ..ItemClass::EMPTY },
    ItemClass { name: "BottleItem", use_: Some(bottle_use), ..ItemClass::EMPTY },
    ItemClass { name: "BoatItem", use_: Some(boat_use), ..ItemClass::EMPTY },
    ItemClass { name: "EggItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "SnowballItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "EnderpearlItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "ExperienceBottleItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "ThrowablePotionItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "SplashPotionItem", use_: Some(splash_potion_use), ..ItemClass::EMPTY },
    ItemClass { name: "LingeringPotionItem", use_: Some(lingering_potion_use), ..ItemClass::EMPTY },
    ItemClass { name: "WindChargeItem", use_: Some(throw_use), ..ItemClass::EMPTY },
    ItemClass { name: "EnderEyeItem", use_on: Some(ender_eye_use_on), use_: Some(ender_eye_use), get_use_duration: Some(ender_eye_use_duration), ..ItemClass::EMPTY },
    ItemClass { name: "EmptyMapItem", use_: Some(empty_map_use), ..ItemClass::EMPTY },
    ItemClass { name: "FishingRodItem", use_: Some(fishing_rod_use), ..ItemClass::EMPTY },
    ItemClass { name: "FoodOnAStickItem", use_: Some(food_on_a_stick_use), ..ItemClass::EMPTY },
];

/// `BucketItem.content`: the Java constructor argument. Golem's data does not carry it, so the
/// 26.2 bucket items are matched by registry name (water-type mob buckets hold water too).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Content {
    Empty,
    Water,
    Lava,
}

/// `ClipContext.Fluid` as passed to `getPlayerPOVHitResult`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FluidPick {
    None,
    SourceOnly,
    Any,
}

/// The registry id of an item name in 26.2 (0 when unknown).
fn item_id(v: Version, name: &str) -> i32 {
    golem::data::get(v).item_id(name).map(|i| i as i32).unwrap_or(0)
}

/// `new ItemStack(item)`
fn new_item(v: Version, name: &str) -> ItemStack {
    ItemStack::new(item_id(v, name), 1)
}

/// `player.hasInfiniteMaterials()` for the local player, with the `Player.isCreative()` check
/// used by the waterlogging helpers.
fn is_creative(c: &Client) -> bool {
    c.play.as_ref().map(|p| p.player.game_mode() == GameMode::Creative).unwrap_or(false)
}

/// `player.getAbilities().mayBuild`
fn may_build(c: &Client) -> bool {
    c.play.as_ref().map(|p| p.player.abilities().may_build).unwrap_or(false)
}

/// `Item.getPlayerPOVHitResult(level, player, fluid)`:
/// `level.clip(new ClipContext(eye, eye + view * blockInteractionRange, OUTLINE, fluid, player))`.
/// `None` only outside the play phase.
fn pov_hit(c: &mut Client, fluid: FluidPick) -> Option<Hit> {
    let t = Table::get(c.v);
    let held = crate::interact::hand::main_hand_item_id(c);
    let pl = c.play.as_mut()?;
    let reach = pl.player.get_attribute_value(Attribute::BlockInteractionRange);
    let from = pl.player.get_eye_position();
    let view = LocalPlayer::calculate_view_vector(pl.player.get_x_rot(), pl.player.get_y_rot());
    let d = view.scale(reach);
    let to = from.add(d.x, d.y, d.z);
    let level = &pl.level;
    // BlockGetter.clip: per block, the block shape (OUTLINE) and the fluid shape compete, the
    // nearer one wins (block on a tie).
    let hit = traverse_blocks(from, to, |pos| {
        let state = level.get(pos.x, pos.y, pos.z);
        // clipWithInteractionOverride (as in `pick::clip_outline`)
        let block_hit = if t.is_air(state) {
            None
        } else {
            let (shape, off) = t.outline(state, pos, held);
            let has_offset = off.x != 0.0 || off.y != 0.0 || off.z != 0.0;
            let local = if has_offset { shape.moved_by(off.x, off.y, off.z) } else { shape.view() };
            match local.clip(from, to, pos) {
                None => None,
                Some(result) => {
                    let inter = t.interaction(state);
                    let mut out = result;
                    if !inter.is_empty() {
                        if let Some(h) = inter.view().clip(from, to, pos) {
                            if h.location.subtract(from).length_sqr() < result.location.subtract(from).length_sqr() {
                                out = BlockHitResult { direction: h.direction, ..result };
                            }
                        }
                    }
                    Some(out)
                }
            }
        };
        // ClipContext.getFluidShape: FlowingFluid.getShape = box(0, 0, 0, 1, getHeight, 1)
        let f = t.fluid(state);
        let picks = match fluid {
            FluidPick::None => false,
            FluidPick::SourceOnly => f.is_source(),
            FluidPick::Any => !f.is_empty(),
        };
        let fluid_hit = if picks {
            let above_state = level.get(pos.x, pos.y + 1, pos.z);
            let same_above = fluid_family(t.fluid_name(above_state)) == fluid_family(t.fluid_name(state));
            let height = if same_above { 1.0f32 } else { f.own_height };
            VoxelShape::box_shape(0.0, 0.0, 0.0, 1.0, height as f64, 1.0).view().clip(from, to, pos)
        } else {
            None
        };
        let block_dist = block_hit.map(|h| from.distance_to_sqr(h.location)).unwrap_or(f64::MAX);
        let fluid_dist = fluid_hit.map(|h| from.distance_to_sqr(h.location)).unwrap_or(f64::MAX);
        if block_dist <= fluid_dist {
            block_hit
        } else {
            fluid_hit
        }
    });
    Some(match hit {
        Some(h) => Hit::Block { pos: h.pos, direction: h.direction, location: h.location, inside: h.inside },
        None => {
            let delta = from.subtract(to);
            Hit::Miss { location: to, direction: Direction::get_approximate_nearest(delta.x, delta.y, delta.z), pos: BlockPos::containing(to.x, to.y, to.z) }
        }
    })
}

/// `Fluid.isSame`: flowing and source water are the same fluid, likewise lava.
fn fluid_family(name: &str) -> &str {
    if name.ends_with("water") {
        "water"
    } else if name.ends_with("lava") {
        "lava"
    } else {
        name
    }
}

/// `BucketItem.getFluidContext()` and the bucket's `content`.
fn bucket_content(c: &Client, stack: &ItemStack) -> Content {
    const WATER_TYPE: [&str; 7] = [
        "minecraft:water_bucket",
        "minecraft:cod_bucket",
        "minecraft:salmon_bucket",
        "minecraft:pufferfish_bucket",
        "minecraft:tropical_fish_bucket",
        "minecraft:axolotl_bucket",
        "minecraft:tadpole_bucket",
    ];
    if WATER_TYPE.iter().any(|n| item_is(c, stack, n)) {
        Content::Water
    } else if item_is(c, stack, "minecraft:lava_bucket") {
        Content::Lava
    } else {
        Content::Empty
    }
}

/// `BucketItem.use(level, player, hand)`
fn bucket_use(c: &mut Client, hand: Hand) -> IResult {
    let stack = crate::interact::hand::held(c, hand).clone();
    let content = bucket_content(c, &stack);
    let pick = if content == Content::Empty { FluidPick::SourceOnly } else { FluidPick::None };
    let Some(Hit::Block { pos, direction, .. }) = pov_hit(c, pick) else { return IResult::Pass };
    let direction_offset_pos = pos.relative(direction);
    // level.mayInteract(player, pos) (always true) && player.mayUseItemAt(directionOffsetPos, direction, stack)
    // mayUseItemAt checks the block it is clicked on (`pos`, one step back from the offset position).
    let may_use = may_build(c) || destroy::can_place_on_block_in_adventure_mode(c, &stack, pos);
    if !may_use {
        return IResult::Fail;
    }
    let place_pos = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        let clicked = lv.get(pos);
        if is_liquid_container(lv.t, clicked) && content == Content::Water {
            pos
        } else {
            direction_offset_pos
        }
    };
    if empty_contents(c, content, place_pos, Some((pos, direction))) {
        // checkExtraContent: nothing. The criteria trigger and the stat are server side.
        // getEmptySuccessItem: a new bucket, or the held stack itself when creative
        let empty_success = if has_infinite_materials(c) { stack.clone() } else { new_item(c.v, "minecraft:bucket") };
        let result = create_filled_result(c, hand, empty_success, true);
        return IResult::SUCCESS.held_item_transformed_to(result);
    }
    if content == Content::Empty {
        let state = {
            let Some(lv) = Lv::new(c) else { return IResult::Pass };
            lv.get(pos)
        };
        let taken = pickup_block(c, pos, state);
        if !taken.is_empty() {
            // awardStat, the pickup sound and the game event are client side effects with no packet
            let result = create_filled_result(c, hand, taken, true);
            return IResult::SUCCESS.held_item_transformed_to(result);
        }
    }
    IResult::Fail
}

/// `BucketItem.emptyContents(user, level, pos, hitResult)` for the local player as `user`.
/// The sound, particles and game events are skipped; the level changes are kept.
fn empty_contents(c: &mut Client, content: Content, pos: BlockPos, hit: Option<(BlockPos, Direction)>) -> bool {
    // `!(this.content instanceof FlowingFluid)`: the empty bucket holds no flowing fluid
    if content == Content::Empty {
        return false;
    }
    let t = Table::get(c.v);
    let water = content == Content::Water;
    let (state, can_place_inside) = {
        let Some(lv) = Lv::new(c) else { return false };
        let state = lv.get(pos);
        // blockState.canBeReplaced(content)
        let may_replace = fluid_can_be_replaced(t, state);
        let shift_key_down = lv.player.is_shift_key_down();
        let container = is_liquid_container(t, state);
        // mayReplace || (block instanceof LiquidBlockContainer && canPlaceLiquid(...))
        let place_liquid = may_replace || (container && can_place_liquid(&lv, state, water));
        // blockState.isAir() || placeLiquid && (!shiftKeyDown || hitResult == null)
        let inside = t.is_air(state) || (place_liquid && (!shift_key_down || hit.is_none()));
        (state, inside)
    };
    if !can_place_inside {
        return match hit {
            Some((p, d)) => empty_contents(c, content, p.relative(d), None),
            None => false,
        };
    }
    // WATER_EVAPORATES (environment attribute): false in the overworld, the only dimension the
    // goldens use. SEAM dimension: the Nether and End branch (sounds, particles, `return true`)
    // is not ported.
    if water && is_liquid_container(t, state) {
        // container.placeLiquid(level, pos, blockState, Fluids.WATER.getSource(false))
        place_liquid(c, pos, state);
        return true;
    }
    // the server-side destroyBlock of a replaceable block is skipped on the client
    // level.setBlock(pos, content.defaultFluidState().createLegacyBlock(), 11)
    let new_state = t.default_of(if water { "minecraft:water" } else { "minecraft:lava" });
    let changed = level::set_block(c, pos, new_state, 11);
    if !changed && !t.fluid(state).is_source() {
        return false;
    }
    true
}

/// `BlockState.canBeReplaced(Fluid)` → `BlockBehaviour.canBeReplaced(state, fluid)`:
/// `state.canBeReplaced() || !state.isSolid()`; EndPortalBlock and EndGatewayBlock say no.
fn fluid_can_be_replaced(t: &Table, state: u16) -> bool {
    if t.instance_of(state, "EndPortalBlock") || t.instance_of(state, "EndGatewayBlock") {
        return false;
    }
    let flags = t.flags(state);
    flags.is_replaceable() || !flags.is_solid()
}

/// Blocks whose Java class implements `SimpleWaterloggedBlock` (which extends `LiquidBlockContainer`
/// and `BucketPickup`), by simple class name (the implementers in ref/src of all three versions).
/// Subclasses are covered by `instance_of`.
const SIMPLE_WATERLOGGED: &[&str] = &[
    "WaterloggedTransparentBlock",
    "HangingRootsBlock",
    "ChainBlock",
    "HeavyCoreBlock",
    "SignBlock",
    "ScaffoldingBlock",
    "EnderChestBlock",
    "MultifaceBlock",
    "BaseRailBlock",
    "LightBlock",
    "TrapDoorBlock",
    "LightningRodBlock",
    "ShelfBlock",
    "CopperGolemStatueBlock",
    "WallBlock",
    "BigDripleafStemBlock",
    "LanternBlock",
    "BaseCoralPlantTypeBlock",
    "SculkShriekerBlock",
    "SlabBlock",
    "ChestBlock",
    "SmallDripleafBlock",
    "LeavesBlock",
    "MangroveRootsBlock",
    "ConduitBlock",
    "DecoratedPotBlock",
    "LadderBlock",
    "CrossCollisionBlock",
    "CandleBlock",
    "MangrovePropaguleBlock",
    "BarrierBlock",
    "BigDripleafBlock",
    "DriedGhastBlock",
    "SpeleothemBlock",
    // 26.1.2 has no SpeleothemBlock: PointedDripstoneBlock implements it itself
    "PointedDripstoneBlock",
    "CampfireBlock",
    "SculkSensorBlock",
    "SeaPickleBlock",
    "AmethystClusterBlock",
    "StairBlock",
];

/// `LiquidBlockContainer` implementers that are not `SimpleWaterlogged`: they never take a liquid.
const LIQUID_NEVER: &[&str] = &["TallSeagrassBlock", "KelpPlantBlock", "SeagrassBlock", "KelpBlock"];

/// `block instanceof LiquidBlockContainer`
fn is_liquid_container(t: &Table, state: u16) -> bool {
    SIMPLE_WATERLOGGED.iter().chain(LIQUID_NEVER.iter()).any(|n| t.instance_of(state, n))
}

/// `block instanceof SimpleWaterloggedBlock`
fn is_simple_waterlogged(t: &Table, state: u16) -> bool {
    SIMPLE_WATERLOGGED.iter().any(|n| t.instance_of(state, n))
}

/// `LiquidBlockContainer.canPlaceLiquid(user, level, pos, state, type)` with `user` the local
/// player, `type` water when `water` (else lava, which no container takes).
fn can_place_liquid(lv: &Lv, state: u16, water: bool) -> bool {
    let t = lv.t;
    if LIQUID_NEVER.iter().any(|n| t.instance_of(state, n)) {
        return false;
    }
    // SlabBlock: `TYPE != DOUBLE ? super.canPlaceLiquid : false`
    if t.instance_of(state, "SlabBlock") {
        return !t.prop_is(state, "type", "double") && water;
    }
    // BarrierBlock: `user instanceof Player p && p.isCreative() ? super : false`
    if t.instance_of(state, "BarrierBlock") {
        return lv.player.game_mode() == GameMode::Creative && water;
    }
    // SimpleWaterloggedBlock.canPlaceLiquid: `type == Fluids.WATER`
    water
}

/// `LiquidBlockContainer.placeLiquid(level, pos, state, Fluids.WATER.getSource(false))` for the
/// client. `SimpleWaterloggedBlock.placeLiquid` only returns true there (its level changes are
/// server side); candles, campfires and slabs change their state.
fn place_liquid(c: &mut Client, pos: BlockPos, state: u16) -> bool {
    let t = Table::get(c.v);
    if LIQUID_NEVER.iter().any(|n| t.instance_of(state, n)) {
        return false;
    }
    if t.instance_of(state, "SlabBlock") && t.prop_is(state, "type", "double") {
        return false;
    }
    let waterlogged = t.has_prop(state, "waterlogged") && t.get_bool(state, "waterlogged");
    if waterlogged {
        return false;
    }
    if t.instance_of(state, "CandleBlock") {
        // placeLiquid: newState = state.setValue(WATERLOGGED, true); lit → extinguish (setLit: setBlock 11)
        let new_state = t.with_bool(state, "waterlogged", true);
        if t.get_bool(state, "lit") {
            level::set_block(c, pos, t.with_bool(new_state, "lit", false), 11);
        } else {
            level::set_block(c, pos, new_state, 3);
        }
        return true;
    }
    if t.instance_of(state, "CampfireBlock") {
        // setBlock(pos, state.setValue(WATERLOGGED, true).setValue(LIT, false), 3)
        let new_state = t.with_bool(t.with_bool(state, "waterlogged", true), "lit", false);
        level::set_block(c, pos, new_state, 3);
        return true;
    }
    // SimpleWaterlogged default and DriedGhastBlock: the client only answers true
    true
}

/// `BucketPickup.pickupBlock(user, level, pos, state)` for the local player as `user`; empty when
/// the block gives nothing. Covers LiquidBlock, PowderSnowBlock, BubbleColumnBlock and the
/// `SimpleWaterloggedBlock` default (BarrierBlock: creative only).
fn pickup_block(c: &mut Client, pos: BlockPos, state: u16) -> ItemStack {
    let t = Table::get(c.v);
    let v = c.v;
    if t.instance_of(state, "LiquidBlock") {
        // state.getValue(LEVEL) == 0: the source; fluid.getBucket()
        if t.get_int(state, "level") == 0 {
            level::set_block(c, pos, t.air, 11);
            let bucket = if t.is_block(state, "minecraft:lava") { "minecraft:lava_bucket" } else { "minecraft:water_bucket" };
            return new_item(v, bucket);
        }
        return ItemStack::default();
    }
    if t.instance_of(state, "PowderSnowBlock") {
        level::set_block(c, pos, t.air, 11);
        return new_item(v, "minecraft:powder_snow_bucket");
    }
    if t.instance_of(state, "BubbleColumnBlock") {
        level::set_block(c, pos, t.air, 11);
        return new_item(v, "minecraft:water_bucket");
    }
    if is_simple_waterlogged(t, state) {
        if t.instance_of(state, "BarrierBlock") && !is_creative(c) {
            return ItemStack::default();
        }
        // SimpleWaterloggedBlock.pickupBlock
        if t.has_prop(state, "waterlogged") && t.get_bool(state, "waterlogged") {
            level::set_block(c, pos, t.with_bool(state, "waterlogged", false), 3);
            // `!state.canSurvive(level, pos)` → level.destroyBlock(pos, true): no fluid is left, so air
            let survives = match Lv::new(c) {
                Some(lv) => can_survive(&lv, state, pos),
                None => true,
            };
            if !survives {
                level::set_block(c, pos, t.air, 3);
            }
            return new_item(v, "minecraft:water_bucket");
        }
    }
    ItemStack::default()
}

/// `player.getInventory().add(itemStack)` (golem-menu's `Inventory.add`): moves what fits into the
/// inventory; `stack` keeps the rest.
fn inventory_add(c: &mut Client, stack: &mut ItemStack) -> bool {
    crate::interact::hand::inventory_add(c, stack)
}

/// `player.getInventory().contains(stack)`
fn inventory_contains(c: &Client, stack: &ItemStack) -> bool {
    crate::interact::hand::inventory(c).is_some_and(|i| i.contains(stack))
}

/// `ItemUtils.createFilledResult(itemStack, player, newItemStack, limitCreativeStackSize)`.
/// `itemStack` is the stack in `hand`; the returned stack is what the hand holds afterwards.
fn create_filled_result(c: &mut Client, hand: Hand, new_stack: ItemStack, limit_creative_stack_size: bool) -> ItemStack {
    if limit_creative_stack_size && has_infinite_materials(c) {
        if !inventory_contains(c, &new_stack) {
            let mut n = new_stack;
            inventory_add(c, &mut n);
        }
        return crate::interact::hand::held(c, hand).clone();
    }
    consume(c, hand, 1);
    if crate::interact::hand::held(c, hand).is_empty() {
        return new_stack;
    }
    let mut n = new_stack;
    if !inventory_add(c, &mut n) {
        // player.drop(newItemStack, false): on the client it only swings the arm
        crate::interact::swing(c, Hand::Main);
    }
    crate::interact::hand::held(c, hand).clone()
}

/// `PotionContents.createItemStack(Items.POTION, Potions.WATER)`
fn water_potion(c: &Client) -> ItemStack {
    let v = c.v;
    let mut stack = new_item(v, "minecraft:potion");
    let potion = golem::data::get(v).registry_id("potion", "minecraft:water").map(|i| i as i32);
    let contents = PotionContents { potion, custom_color: None, custom_effects: Vec::new(), custom_name: None };
    stack.set(Kind::PotionContents, Value::PotionContents(Box::new(contents)), v);
    stack
}

/// `BottleItem.use(level, player, hand)`
fn bottle_use(c: &mut Client, hand: Hand) -> IResult {
    // The AreaEffectCloud owned by an EnderDragon within 2 blocks (dragon breath): SEAM entities,
    // the golden rig has none, so the bottle takes water from the block only.
    let Some(Hit::Block { pos, .. }) = pov_hit(c, FluidPick::SourceOnly) else { return IResult::Pass };
    // level.mayInteract(player, pos): always true
    let is_water = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        lv.t.fluid_in_water_tag(lv.get(pos))
    };
    if is_water {
        // awardStat, the sound and the game event are client side; the bottle turns into a potion
        let potion = water_potion(c);
        let result = create_filled_result(c, hand, potion, true);
        return IResult::SUCCESS.held_item_transformed_to(result);
    }
    IResult::Pass
}

/// `BoatItem.use(level, player, hand)`
fn boat_use(c: &mut Client, hand: Hand) -> IResult {
    let stack = crate::interact::hand::held(c, hand).clone();
    let Some(hit) = pov_hit(c, FluidPick::Any) else { return IResult::Pass };
    let location = match hit {
        Hit::Block { location, .. } => location,
        _ => return IResult::Pass,
    };
    // An entity in the way, whose pick box holds the eye: pass to it
    {
        let Some(pl) = c.play.as_ref() else { return IResult::Pass };
        let from = pl.player.get_eye_position();
        let view = pl.player.get_view_vector();
        let area = pl.player.get_bounding_box().expand_towards_vec(view.scale(5.0)).inflate1(1.0);
        let blocked = pick::pickable_entities(c, &area).iter().any(|e| e.bb.inflate1(e.pick_radius as f64).contains(from));
        if blocked {
            return IResult::Pass;
        }
    }
    // getBoat: entityType.create(), setInitialPos(location). The boat's entity type is the item's
    // name (oak_boat → minecraft:oak_boat).
    let v = c.v;
    let Some(item) = golem::data::get(v).items().get(stack.item.max(0) as usize).map(|i| i.name) else { return IResult::Fail };
    let Some(boat_type) = golem::data::get(v).entity_type_by_name(item) else { return IResult::Fail };
    // EntityDimensions.makeBoundingBox(x, y, z)
    let half_width = boat_type.width / 2.0;
    let (x, y, z) = (location.x, location.y, location.z);
    let bb = AABB::new(x - half_width as f64, y, z - half_width as f64, x + half_width as f64, y + boat_type.height as f64, z + half_width as f64);
    // level.noCollision(boat, bb) false → FAIL
    if !no_collision(c, &bb) || !no_boat_entity_collision(c, &bb) || !no_boat_border_collision(c, &bb, x, z) {
        return IResult::Fail;
    }
    // the addFreshEntity, the game event and the consume are server side; stat is client side
    IResult::SUCCESS
}

/// `CollisionGetter.noEntityCollision(boat, box)`: `getEntityCollisions(boat, box)` is empty, i.e.
/// no entity (the local player included) whose box intersects `box.inflate(1.0E-7)` is
/// `NO_SPECTATORS.and(boat::canCollideWith)` = `AbstractBoat.canVehicleCollide(boat, entity)`:
/// `(entity.canBeCollidedWith(boat) || entity.isPushable()) && !boat.isPassengerOfSameVehicle(entity)`
/// (a fresh boat has no passengers or vehicle).
fn no_boat_entity_collision(c: &mut Client, bb: &AABB) -> bool {
    use crate::entities::kinds::Kind;
    // getEntityCollisions: testArea.getSize() < 1.0E-7 → none
    let size = ((bb.max_x - bb.min_x) + (bb.max_y - bb.min_y) + (bb.max_z - bb.min_z)) / 3.0;
    if size < 1.0E-7 {
        return true;
    }
    let test = bb.inflate1(1.0E-7);
    let Some(pl) = c.play.as_mut() else { return true };
    let local_id = pl.player_id;
    for id in c.entities.entities_intersecting(None, &test) {
        let Some(e) = c.entities.entity(id) else { continue };
        let collides = if id == local_id {
            // the local player: its own bounding box and LivingEntity.isPushable()
            // (isAlive() && !isSpectator() && !onClimbable())
            let world = crate::simworld::SimWorld { level: &pl.level, table: c.tags.state_table(c.v), border: &pl.border, block_shapes: Some(&c.interact.block_entities.shapes) };
            pl.player.get_bounding_box().intersects(&test) && pl.player.is_alive() && !pl.player.is_spectator() && !pl.player.on_climbable(&world)
        } else if c.entities.is_spectator(e, None) {
            false
        } else {
            // canBeCollidedWith(boat) || isPushable(). SEAM: onClimbable() of a remote living
            // entity is not evaluated (as in the entities module's vehicle collisions).
            e.can_be_collided_with()
                || match e.kind {
                    Kind::Boat | Kind::Minecart => true,
                    Kind::ArmorStand | Kind::Bat => false,
                    Kind::RemotePlayer | Kind::Living | Kind::Parrot | Kind::Shulker | Kind::EnderDragon => e.is_alive(),
                    _ => false,
                }
        };
        if collides {
            return false;
        }
    }
    true
}

/// `CollisionGetter.noBorderCollision(boat, box)` for a boat at (x, _, z).
fn no_boat_border_collision(c: &Client, bb: &AABB, x: f64, z: f64) -> bool {
    let Some(pl) = c.play.as_ref() else { return true };
    super::placing::no_border_collision(&pl.border, bb, x, z)
}

/// `CollisionGetter.noBlockCollision(entity, box)` for a box: no block collision shape overlaps it.
fn no_collision(c: &Client, bb: &AABB) -> bool {
    let Some(lv) = Lv::new(c) else { return false };
    let t = lv.t;
    let (min_x, min_y, min_z) = (bb.min_x.floor() as i32 - 1, bb.min_y.floor() as i32 - 1, bb.min_z.floor() as i32 - 1);
    let (max_x, max_y, max_z) = (bb.max_x.ceil() as i32 + 1, bb.max_y.ceil() as i32 + 1, bb.max_z.ceil() as i32 + 1);
    let box_shape = VoxelShape::create(bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                let pos = BlockPos::new(x, y, z);
                let state = lv.get(pos);
                let shape = t.collision(state);
                if shape.is_empty() {
                    continue;
                }
                let off = t.collision_offset(state, pos);
                let moved = shape.moved_with_offset(off, pos);
                if join_is_not_empty(moved, box_shape.view(), BooleanOp::And) {
                    return false;
                }
            }
        }
    }
    true
}

/// `EggItem` / `SnowballItem` / `EnderpearlItem` / `ExperienceBottleItem` / `ThrowablePotionItem` /
/// `WindChargeItem`.use: the throw is server side, the client only plays a sound, consumes one
/// item and answers SUCCESS.
fn throw_use(c: &mut Client, hand: Hand) -> IResult {
    consume(c, hand, 1);
    IResult::SUCCESS
}

/// `SplashPotionItem.use`: a sound, then `super.use` (ThrowablePotionItem.use).
fn splash_potion_use(c: &mut Client, hand: Hand) -> IResult {
    throw_use(c, hand)
}

/// `LingeringPotionItem.use`: a sound, then `super.use` (ThrowablePotionItem.use).
fn lingering_potion_use(c: &mut Client, hand: Hand) -> IResult {
    throw_use(c, hand)
}

/// `EnderEyeItem.useOn(context)`
fn ender_eye_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    let state = lv.get(ctx.hit.pos);
    // `!targetState.is(END_PORTAL_FRAME) || targetState.getValue(HAS_EYE)`
    if !lv.t.is_block(state, "minecraft:end_portal_frame") || lv.t.get_bool(state, "eye") {
        return IResult::Pass;
    }
    // level.isClientSide(): the server places the eye
    IResult::SUCCESS
}

/// `EnderEyeItem.getUseDuration` = 0
fn ender_eye_use_duration(_stack: &ItemStack, _v: Version) -> i32 {
    0
}

/// `EnderEyeItem.use(level, player, hand)`
fn ender_eye_use(c: &mut Client, hand: Hand) -> IResult {
    // `hitResult.getType() == BLOCK && level.getBlockState(pos).is(END_PORTAL_FRAME)`: PASS
    let Some(hit) = pov_hit(c, FluidPick::None) else { return IResult::Pass };
    if let Hit::Block { pos, .. } = hit {
        let frame = {
            let Some(lv) = Lv::new(c) else { return IResult::Pass };
            lv.t.is_block(lv.get(pos), "minecraft:end_portal_frame")
        };
        if frame {
            return IResult::Pass;
        }
    }
    // player.startUsingItem(hand); the server finds the stronghold and throws the eye
    start_using_item(c, hand);
    IResult::SUCCESS_SERVER
}

/// `EmptyMapItem.use`: the client answers SUCCESS, the server makes the map.
fn empty_map_use(_c: &mut Client, _hand: Hand) -> IResult {
    IResult::SUCCESS
}

/// `FishingRodItem.use`: SUCCESS whether the bobber is out or not (the retrieve and the throw are
/// server side).
fn fishing_rod_use(_c: &mut Client, _hand: Hand) -> IResult {
    IResult::SUCCESS
}

/// `FoodOnAStickItem.use`: the client always passes.
fn food_on_a_stick_use(_c: &mut Client, _hand: Hand) -> IResult {
    IResult::Pass
}
