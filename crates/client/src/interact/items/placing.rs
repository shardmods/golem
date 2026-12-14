//! Batch "placing" (ported from ref/src/26.2/net/minecraft/world/item): StandingAndWallBlockItem SignItem HangingSignItem BedItem ScaffoldingBlockItem GameMasterBlockItem PlaceOnWaterBlockItem SolidBucketItem ArmorStandItem EndCrystalItem HangingEntityItem MinecartItem LeadItem CompassItem MapItem SpawnEggItem.

use super::{has_infinite_materials, ItemClass, UseOnCtx};
use crate::client::Client;
use crate::interact::blocks::{self, Lv, UseHit};
use crate::interact::destroy;
use crate::interact::hand::Hand;
use crate::interact::level;
use crate::interact::place::{self, PlaceCtx};
use crate::interact::pick::{clip_outline, Hit};
use crate::interact::result::IResult;
use crate::interact::world::Table;
use golem::data::SupportType;
use golem_item::{Kind, Value};
use golem_math::shapes::{join, join_is_not_empty, BooleanOp};
use golem_math::{BlockPos, Direction, Vec3, AABB, VoxelShape};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use golem_sim::clip::traverse_blocks;
use golem_sim::Attribute;

pub(super) const CLASSES: &[ItemClass] = &[
    // StandingAndWallBlockItem: getPlacementState (the 3-argument canPlace is `standing_can_place`
    // below: ItemClass has no slot for it, so HangingSignItem's override is dispatched there).
    ItemClass { name: "StandingAndWallBlockItem", get_placement_state: Some(standing_get_placement_state), ..ItemClass::EMPTY },
    // SignItem: its only override is updateCustomBlockEntityTag, which on the client does nothing.
    ItemClass { name: "SignItem", ..ItemClass::EMPTY },
    // HangingSignItem: canPlace(level, state, pos), dispatched from standing_can_place.
    ItemClass { name: "HangingSignItem", ..ItemClass::EMPTY },
    ItemClass { name: "BedItem", place_block: Some(bed_place_block), ..ItemClass::EMPTY },
    ItemClass {
        name: "ScaffoldingBlockItem",
        update_placement_context: Some(scaffolding_update_placement_context),
        must_survive: Some(scaffolding_must_survive),
        ..ItemClass::EMPTY
    },
    ItemClass { name: "GameMasterBlockItem", get_placement_state: Some(game_master_get_placement_state), ..ItemClass::EMPTY },
    ItemClass { name: "PlaceOnWaterBlockItem", use_on: Some(place_on_water_use_on), use_: Some(place_on_water_use), ..ItemClass::EMPTY },
    ItemClass { name: "SolidBucketItem", use_on: Some(solid_bucket_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "ArmorStandItem", use_on: Some(armor_stand_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "EndCrystalItem", use_on: Some(end_crystal_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "HangingEntityItem", use_on: Some(hanging_entity_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "MinecartItem", use_on: Some(minecart_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "LeadItem", use_on: Some(lead_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "CompassItem", use_on: Some(compass_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "MapItem", use_on: Some(map_use_on), ..ItemClass::EMPTY },
    ItemClass { name: "SpawnEggItem", use_on: Some(spawn_egg_use_on), use_: Some(spawn_egg_use), ..ItemClass::EMPTY },
    ItemClass { name: "CushionItem", use_on: Some(cushion_use_on), ..ItemClass::EMPTY },
];

// ---------------------------------------------------------------------------------------------
// helpers

/// The registry name of the item's block (`this.getBlock()`).
fn item_block(lv: &Lv, item: i32) -> Option<u32> {
    lv.t.d.item(item as u32).block
}

/// `Item.getPlayerPOVHitResult(level, player, ClipContext.Fluid.SOURCE_ONLY)`: the block hit of
/// the player's eye ray, with source fluids picked. Returns the hit and whether it is a block hit
/// (`BlockHitResult.getType() == BLOCK`) rather than a miss. The block part is the outline clip
/// (`pick::clip_outline`); the fluid part is `FluidState.getShape` of source fluids. The first
/// block on the ray wins, and at equal distance the block beats the fluid (`BlockGetter.clip`).
fn pov_hit_source_only(c: &mut Client) -> Option<(UseHit, bool)> {
    let t = Table::get(c.v);
    let (from, to) = {
        let pl = c.play.as_mut()?;
        let p = &mut pl.player;
        // Player.getEyePosition(): the current position, not interpolated
        let pos = p.position();
        let from = Vec3::new(pos.x, pos.y + p.get_eye_height() as f64, pos.z);
        // calculateViewVector(xRot, yRot).scale(blockInteractionRange())
        let range = p.get_attribute_value(Attribute::BlockInteractionRange);
        let view = p.get_view_vector();
        (from, from.add(view.x * range, view.y * range, view.z * range))
    };
    let pl = c.play.as_ref()?;
    let block = clip_outline(&pl.level, t, &c.interact.block_entities, from, to, None);
    let fluid = traverse_blocks(from, to, |bp| {
        let state = pl.level.get(bp.x, bp.y, bp.z);
        let fs = t.fluid(state);
        // ClipContext.Fluid.SOURCE_ONLY: FluidState::isSource
        if !fs.is_source() {
            return None;
        }
        // FlowingFluid.getHeight: 1 when the same fluid is above, else getOwnHeight() = amount / 9
        let above = pl.level.get(bp.x, bp.y + 1, bp.z);
        let height = if t.fluid(above).fluid == fs.fluid { 1.0f32 } else { fs.amount as f32 / 9.0 };
        let shape = VoxelShape::create(0.0, 0.0, 0.0, 1.0, height as f64, 1.0);
        shape.view().clip(from, to, bp)
    });
    let block_hit = match block {
        Hit::Block { pos, direction, location, inside } => Some((UseHit { pos, direction, location, inside }, location.distance_to_sqr(from))),
        _ => None,
    };
    let fluid_hit = fluid.map(|h| (UseHit { pos: h.pos, direction: h.direction, location: h.location, inside: h.inside }, h.location.distance_to_sqr(from)));
    match (block_hit, fluid_hit) {
        // blockDistanceSquared <= liquidDistanceSquared ? blockResult : liquidResult
        (Some((b, bd)), Some((f, fd))) => Some(if bd <= fd { (b, true) } else { (f, true) }),
        (Some((b, _)), None) => Some((b, true)),
        (None, Some((f, _))) => Some((f, true)),
        (None, None) => match block {
            Hit::Miss { location, direction, pos } => Some((UseHit { pos, direction, location, inside: false }, false)),
            _ => None,
        },
    }
}

/// `Entity.getBoundingBox()` of a `width` x `height` entity at (x, y, z): `EntityDimensions.makeBoundingBox`.
fn make_bounding_box(x: f64, y: f64, z: f64, width: f32, height: f32) -> AABB {
    let w = width / 2.0;
    AABB::new(x - w as f64, y, z - w as f64, x + w as f64, y + height as f64, z + w as f64)
}

/// `level.noCollision(null, box)` over block collision shapes (the entity part of that query is
/// covered by the caller's `getEntities(null, box).isEmpty()` test, which includes every
/// collidable entity). Returns false when a block shape overlaps `bb`.
fn no_block_collision(lv: &Lv, bb: &AABB) -> bool {
    let t = lv.t;
    let (x0, x1) = (bb.min_x.floor() as i32 - 1, bb.max_x.ceil() as i32 + 1);
    let (y0, y1) = (bb.min_y.floor() as i32 - 1, bb.max_y.ceil() as i32 + 1);
    let (z0, z1) = (bb.min_z.floor() as i32 - 1, bb.max_z.ceil() as i32 + 1);
    let bb_shape = VoxelShape::create_aabb(bb);
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let pos = BlockPos::new(x, y, z);
                let state = lv.get(pos);
                let shape = t.collision(state);
                if shape.is_empty() {
                    continue;
                }
                let off = t.collision_offset(state, pos);
                let moved = shape.moved_with_offset(off, pos);
                if join_is_not_empty(moved, bb_shape.view(), BooleanOp::And) {
                    return false;
                }
            }
        }
    }
    true
}

/// `Player.mayUseItemAt(pos, direction, itemStack)`
fn may_use_item_at(c: &Client, pos: BlockPos, direction: Direction, stack: &ItemStack) -> bool {
    let may_build = c.play.as_ref().map(|p| p.player.abilities().may_build).unwrap_or(false);
    if may_build {
        return true;
    }
    let target = pos.relative(direction.opposite());
    destroy::can_place_on_block_in_adventure_mode(c, stack, target)
}

/// `EntityType.canSpawn(level)` for the type a spawn egg holds (`ENTITY_DATA`), or None when the
/// stack has no type. Difficulty is not tracked by golem and every type in the vanilla feature set
/// is enabled, so a typed egg can spawn here.
fn spawn_egg_type(c: &Client, stack: &ItemStack) -> Option<i32> {
    match stack.get(Kind::EntityData, c.v) {
        Some(Value::EntityData(data)) => Some(data.kind),
        _ => None,
    }
}

/// `StandingAndWallBlockItem.wallBlock`: the Items.java constructor argument. The wall variant's
/// registry name is the standing block's name with `wall_` put before its last word (`oak_sign`
/// -> `oak_wall_sign`, `torch` -> `wall_torch`, `tube_coral_fan` -> `tube_coral_wall_fan`), and
/// `X_hanging_sign` -> `X_wall_hanging_sign`.
fn wall_block(lv: &Lv, item: i32) -> Option<u32> {
    let block = item_block(lv, item)?;
    let standing = lv.t.d.block(block).name.strip_prefix("minecraft:")?;
    let wall = if let Some(head) = standing.strip_suffix("_hanging_sign") {
        format!("minecraft:{head}_wall_hanging_sign")
    } else if let Some(i) = standing.rfind('_') {
        format!("minecraft:{}_wall_{}", &standing[..i], &standing[i + 1..])
    } else {
        format!("minecraft:wall_{standing}")
    };
    lv.t.block_id(&wall)
}

/// `StandingAndWallBlockItem.attachmentDirection`: `SignItem` uses DOWN, `HangingSignItem` UP;
/// every other user (torches, coral fans, heads, banners) uses DOWN.
fn attachment_direction(lv: &Lv, item: i32) -> Direction {
    if lv.t.d.class_is(lv.t.d.item(item as u32).class, "HangingSignItem") {
        Direction::Up
    } else {
        Direction::Down
    }
}

// ---------------------------------------------------------------------------------------------
// StandingAndWallBlockItem / SignItem / HangingSignItem

/// `StandingAndWallBlockItem.canPlace(level, possibleState, pos)`: `possibleState.canSurvive(level, pos)`.
/// `HangingSignItem` overrides it: a `WallHangingSignBlock` state must also pass
/// `WallHangingSignBlock.canPlace`. Dispatched here on the item's class (see `CLASSES`).
fn standing_can_place(lv: &Lv, item: i32, possible_state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    if lv.t.d.class_is(lv.t.d.item(item as u32).class, "HangingSignItem") && t.instance_of(possible_state, "WallHangingSignBlock") && !wall_hanging_sign_can_place(lv, possible_state, pos) {
        return false;
    }
    blocks::can_survive(lv, possible_state, pos)
}

/// `WallHangingSignBlock.canPlace(state, level, pos)`
fn wall_hanging_sign_can_place(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    let clockwise = facing.clockwise();
    let counter_clockwise = facing.counter_clockwise();
    wall_hanging_sign_can_attach_to(lv, state, pos.relative(clockwise), counter_clockwise)
        || wall_hanging_sign_can_attach_to(lv, state, pos.relative(counter_clockwise), clockwise)
}

/// `WallHangingSignBlock.canAttachTo(level, state, attachPos, attachFace)`
fn wall_hanging_sign_can_attach_to(lv: &Lv, state: u16, attach_pos: BlockPos, attach_face: Direction) -> bool {
    let attach_state = lv.get(attach_pos);
    if lv.in_tag(attach_state, "wall_hanging_signs") {
        lv.t.get_dir(attach_state, "facing").axis() == lv.t.get_dir(state, "facing").axis()
    } else {
        lv.face_sturdy(attach_pos, attach_face, SupportType::Full)
    }
}

/// `StandingAndWallBlockItem.getPlacementState(context)`
fn standing_get_placement_state(lv: &Lv, item: i32, ctx: &PlaceCtx) -> Option<u16> {
    let block = item_block(lv, item)?;
    let wall = wall_block(lv, item)?;
    // this.wallBlock.getStateForPlacement(context)
    let wall_state = blocks::get_state_for_placement(lv, wall, ctx);
    let mut state_for_placement = None;
    let pos = ctx.clicked_pos();
    let attachment = attachment_direction(lv, item);
    for direction in ctx.nearest_looking_directions() {
        if direction != attachment.opposite() {
            let possible = if direction == attachment { blocks::get_state_for_placement(lv, block, ctx) } else { wall_state };
            if let Some(possible) = possible {
                if standing_can_place(lv, item, possible, pos) {
                    state_for_placement = Some(possible);
                    break;
                }
            }
        }
    }
    // level.isUnobstructed(stateForPlacement, pos, CollisionContext.empty())
    match state_for_placement {
        Some(s) if place::is_unobstructed(lv, s, pos) => Some(s),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// BedItem

/// `BedItem.placeBlock(context, placementState)`: `level.setBlock(clickedPos, placementState, 26)`
fn bed_place_block(c: &mut Client, _item: i32, ctx: &PlaceCtx, state: u16) -> bool {
    level::set_block(c, ctx.clicked_pos(), state, 26)
}

// ---------------------------------------------------------------------------------------------
// ScaffoldingBlockItem

/// `ScaffoldingBlock.getDistance(level, pos)`
fn scaffolding_distance(lv: &Lv, pos: BlockPos) -> i32 {
    let t = lv.t;
    let below_pos = pos.below();
    let below = lv.get(below_pos);
    let mut distance = 7;
    if t.is_block(below, "minecraft:scaffolding") {
        distance = t.get_int(below, "distance");
    } else if lv.face_sturdy(below_pos, Direction::Up, SupportType::Full) {
        return 0;
    }
    // Direction.Plane.HORIZONTAL
    for direction in [Direction::North, Direction::East, Direction::South, Direction::West] {
        let relative = lv.get(pos.relative(direction));
        if t.is_block(relative, "minecraft:scaffolding") {
            distance = distance.min(t.get_int(relative, "distance") + 1);
            if distance == 1 {
                break;
            }
        }
    }
    distance
}

/// `ScaffoldingBlockItem.updatePlacementContext(context)`. The world-bounds branch is server only.
fn scaffolding_update_placement_context(lv: &Lv, item: i32, context: PlaceCtx) -> Option<PlaceCtx> {
    let t = lv.t;
    let pos = context.clicked_pos();
    let block = item_block(lv, item)?;
    let replaced_state = lv.get(pos);
    if t.block_of(replaced_state) != block {
        return if scaffolding_distance(lv, pos) == 7 { None } else { Some(context) };
    }
    let direction = if context.is_secondary_use_active() {
        if context.is_inside() {
            context.clicked_face().opposite()
        } else {
            context.clicked_face()
        }
    } else if context.clicked_face() == Direction::Up {
        context.horizontal_direction()
    } else {
        Direction::Up
    };
    let mut horizontal_distance = 0;
    let mut placement_pos = pos.relative(direction);
    while horizontal_distance < 7 {
        let replaced = lv.get(placement_pos);
        if t.block_of(replaced) != block {
            if blocks::can_be_replaced(lv, replaced, &context) {
                return Some(context.at(lv, placement_pos, direction));
            }
            break;
        }
        placement_pos = placement_pos.relative(direction);
        if direction.axis().is_horizontal() {
            horizontal_distance += 1;
        }
    }
    None
}

/// `ScaffoldingBlockItem.mustSurvive()`
fn scaffolding_must_survive(_lv: &Lv, _item: i32) -> bool {
    false
}

// ---------------------------------------------------------------------------------------------
// GameMasterBlockItem

/// `GameMasterBlockItem.getPlacementState(context)`: the placing player must be able to use
/// game master blocks (the context always has a player on the client).
fn game_master_get_placement_state(lv: &Lv, item: i32, ctx: &PlaceCtx) -> Option<u16> {
    if !destroy::can_use_game_master_blocks(lv.c) {
        return None;
    }
    place::block_item_get_placement_state(lv, item, ctx)
}

// ---------------------------------------------------------------------------------------------
// PlaceOnWaterBlockItem

/// `PlaceOnWaterBlockItem.useOn(context)`: always PASS.
fn place_on_water_use_on(_c: &mut Client, _ctx: &UseOnCtx) -> IResult {
    IResult::Pass
}

/// `PlaceOnWaterBlockItem.use(level, player, hand)`: places on the block above the water the
/// player looks at.
fn place_on_water_use(c: &mut Client, hand: Hand) -> IResult {
    let Some((hit, _)) = pov_hit_source_only(c) else { return IResult::Pass };
    let above = UseHit { pos: hit.pos.above(), ..hit };
    // super.useOn(new UseOnContext(player, hand, blockAboveResult)) = BlockItem.useOn
    place::block_item_use_on(c, hand, &above)
}

// ---------------------------------------------------------------------------------------------
// SolidBucketItem

/// `SolidBucketItem.useOn(context)`: BlockItem.useOn, then an empty bucket replaces the block item
/// in hand when placing consumed the action (`BucketItem.getEmptySuccessItem`).
fn solid_bucket_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let place_result = place::block_item_use_on(c, ctx.hand, &ctx.hit);
    if place_result.consumes_action() {
        if !has_infinite_materials(c) {
            if let Some(bucket) = golem::data::get(c.v).item_id("minecraft:bucket") {
                crate::interact::hand::set_held(c, ctx.hand, ItemStack::new(bucket as i32, 1));
            }
        }
    }
    place_result
}

// ---------------------------------------------------------------------------------------------
// ArmorStandItem

/// `ArmorStandItem.useOn(context)`: the client side of the placement check and the shrink.
fn armor_stand_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    if ctx.hit.direction == Direction::Down {
        return IResult::Fail;
    }
    let held = crate::interact::hand::held(c, ctx.hand).clone();
    let ok = {
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        // new BlockPlaceContext(context).getClickedPos()
        let block_pos = PlaceCtx::new(&lv, ctx.hand, held, ctx.hit).clicked_pos();
        // Vec3.atBottomCenterOf(blockPos); EntityTypes.ARMOR_STAND.getDimensions() = 0.5 x 1.975
        let (x, y, z) = (block_pos.x as f64 + 0.5, block_pos.y as f64, block_pos.z as f64 + 0.5);
        let bb = make_bounding_box(x, y, z, 0.5, 1.975);
        no_block_collision(&lv, &bb) && c.entities.entities_intersecting(None, &bb).is_empty()
    };
    if ok {
        // itemStack.shrink(1): not gated on creative
        crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
        IResult::SUCCESS
    } else {
        IResult::Fail
    }
}

// ---------------------------------------------------------------------------------------------
// EndCrystalItem

/// `EndCrystalItem.useOn(context)`
fn end_crystal_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let ok = {
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        let t = lv.t;
        let pos = ctx.hit.pos;
        let state = lv.get(pos);
        if !t.is_block(state, "minecraft:obsidian") && !t.is_block(state, "minecraft:bedrock") {
            return IResult::Fail;
        }
        let above = pos.above();
        // level.isEmptyBlock(above)
        if !t.is_air(lv.get(above)) {
            return IResult::Fail;
        }
        let (x, y, z) = (above.x as f64, above.y as f64, above.z as f64);
        let area = AABB::new(x, y, z, x + 1.0, y + 2.0, z + 1.0);
        // level.getEntities(null, area).isEmpty()
        c.entities.entities_intersecting(None, &area).is_empty()
    };
    if !ok {
        return IResult::Fail;
    }
    // context.getItemInHand().shrink(1); the end crystal entity is spawned by the server
    crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// HangingEntityItem

/// `HangingEntityItem.useOn(context)` for paintings, item frames and glow item frames.
///
/// SEAM entity: the hanging entity's survival (`HangingEntity.survives`: its pop box, support box
/// and `canCoexist`) and `Painting.create` (variant choice) need entity geometry golem does not
/// model; the block-side checks (`mayPlace`) are ported and the entity is treated as surviving
/// only when `survives_entity` says so.
fn hanging_entity_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let pos = ctx.hit.pos;
    let clicked_face = ctx.hit.direction;
    let block_pos = pos.relative(clicked_face);
    let held = crate::interact::hand::held(c, ctx.hand).clone();
    let d = golem::data::get(c.v);
    // player != null (always on the client): mayPlace(player, clickedFace, itemInHand, blockPos)
    let may_place = if d.class_is(d.item(held.item as u32).class, "ItemFrameItem") {
        // ItemFrameItem.mayPlace: level.isInsideBuildHeight(blockPos) && player.mayUseItemAt(...)
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        block_pos.y >= lv.min_y() && block_pos.y <= lv.max_y() && may_use_item_at(c, block_pos, clicked_face, &held)
    } else {
        // HangingEntityItem.mayPlace: !direction.getAxis().isVertical() && player.mayUseItemAt(...)
        clicked_face.axis() != golem_math::direction::Axis::Y && may_use_item_at(c, block_pos, clicked_face, &held)
    };
    if !may_place {
        return IResult::Fail;
    }
    // the entity type is the item's (`type` field)
    let survives = match d.item(held.item as u32).name {
        // Painting.create(level, blockPos, clickedFace): empty → CONSUME
        "minecraft:painting" => {
            if !painting_create(c, block_pos, clicked_face) {
                return IResult::CONSUME;
            }
            // the created painting has a surviving variant, so entity.survives() holds
            true
        }
        "minecraft:item_frame" | "minecraft:glow_item_frame" => item_frame_survives(c, block_pos, clicked_face),
        _ => return IResult::SUCCESS,
    };
    // EntityType.createDefaultStackConfig(level, itemInHand, player).apply(entity): entity data only
    if survives {
        // if (!level.isClientSide()) { sound, gameEvent, addFreshEntity }
        crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
        IResult::SUCCESS
    } else {
        IResult::CONSUME
    }
}

/// `Painting.create(level, pos, direction)` is present: some `#placeable` painting variant
/// survives at `pos` facing `direction`. Which one is chosen (the largest, then
/// `Util.getRandomSafe` with the entity's unseeded random) does not change the client's result.
/// The variants are the client's built-in ones (vanilla servers send these entries without data).
/// SEAM registry: variants a data pack adds with data are not known.
fn painting_create(c: &Client, pos: BlockPos, direction: Direction) -> bool {
    let t = Table::get(c.v);
    t.paintings.iter().filter(|p| p.3).any(|&(_, w, h, _)| painting_survives(c, pos, direction, w, h))
}

/// `Painting.calculateBoundingBox(pos, direction)` for a `width` x `height` variant.
fn painting_bounding_box(pos: BlockPos, direction: Direction, width: i32, height: i32) -> AABB {
    // attachedToWall = Vec3.atCenterOf(pos).relative(direction, -0.46875)
    let (sx, sy, sz) = (direction.step_x() as f64, direction.step_y() as f64, direction.step_z() as f64);
    let (mut x, mut y, mut z) = (pos.x as f64 + 0.5 + sx * -0.46875, pos.y as f64 + 0.5 + sy * -0.46875, pos.z as f64 + 0.5 + sz * -0.46875);
    // offsetForPaintingSize(size) = size % 2 == 0 ? 0.5 : 0.0
    let horizontal_offset = if width % 2 == 0 { 0.5 } else { 0.0 };
    let vertical_offset = if height % 2 == 0 { 0.5 } else { 0.0 };
    let left = direction.counter_clockwise();
    x += left.step_x() as f64 * horizontal_offset;
    y += left.step_y() as f64 * horizontal_offset;
    z += left.step_z() as f64 * horizontal_offset;
    y += vertical_offset;
    let axis = direction.axis();
    let x_size = if axis == golem_math::direction::Axis::X { 0.0625 } else { width as f64 };
    let y_size = height as f64;
    let z_size = if axis == golem_math::direction::Axis::Z { 0.0625 } else { width as f64 };
    // AABB.ofSize(position, x, y, z)
    AABB::new(x - x_size / 2.0, y - y_size / 2.0, z - z_size / 2.0, x + x_size / 2.0, y + y_size / 2.0, z + z_size / 2.0)
}

/// `HangingEntity.survives()` for a painting of the given size (`getPopBox()` is the bounding box).
fn painting_survives(c: &Client, pos: BlockPos, direction: Direction, width: i32, height: i32) -> bool {
    let Some(lv) = Lv::new(c) else { return false };
    let t = lv.t;
    let bb = painting_bounding_box(pos, direction, width, height);
    // hasLevelCollision(popBox): the painting's position is the box centre (recalculateBoundingBox)
    let (cx, cy, cz) = ((bb.min_x + bb.max_x) / 2.0, (bb.min_y + bb.max_y) / 2.0, (bb.min_z + bb.max_z) / 2.0);
    if hanging_has_level_collision(&lv, &bb, cx, cy, cz) {
        return false;
    }
    // calculateSupportBox = getBoundingBox().move(getDirection().step().mul(-0.5F)).deflate(1.0E-7)
    let (dx, dy, dz) = (direction.step_x() as f64 * -0.5, direction.step_y() as f64 * -0.5, direction.step_z() as f64 * -0.5);
    let e = 1.0E-7;
    let sb = AABB::new(bb.min_x + dx + e, bb.min_y + dy + e, bb.min_z + dz + e, bb.max_x + dx - e, bb.max_y + dy - e, bb.max_z + dz - e);
    // BlockPos.betweenClosedStream(box): floor(min)..floor(max) on each axis
    let (x0, y0, z0) = (sb.min_x.floor() as i32, sb.min_y.floor() as i32, sb.min_z.floor() as i32);
    let (x1, y1, z1) = (sb.max_x.floor() as i32, sb.max_y.floor() as i32, sb.max_z.floor() as i32);
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let state = lv.get(BlockPos::new(x, y, z));
                if !(t.flags(state).is_solid() || t.instance_of(state, "DiodeBlock")) {
                    return false;
                }
            }
        }
    }
    // canCoexist(false): SEAM entities, other hanging entities are not considered
    true
}

/// `HangingEntity.hasLevelCollision(popBox)`: `!noBlockCollision(this, popBox) || !noBorderCollision(this, popBox)`
/// for a hanging entity whose position is (x, y, z).
fn hanging_has_level_collision(lv: &Lv, pop_box: &AABB, x: f64, y: f64, z: f64) -> bool {
    let ctx = golem_sim::collision::CollisionCtx { descending: false, entity_bottom: y, fall_distance: 0.0, can_walk_on_powder_snow: false, falling_block: false };
    let border = &lv.c.play.as_ref().unwrap().border;
    let world = crate::simworld::SimWorld { level: lv.level, table: lv.c.tags.state_table(lv.v()), border, block_shapes: Some(&lv.c.interact.block_entities.shapes) };
    !golem_sim::collision::no_block_collision(&world, &ctx, pop_box) || !no_border_collision(border, pop_box, x, z)
}

/// `CollisionGetter.noBorderCollision(entity, box)`: the world border's collision shape does not
/// overlap `box`, checked only when the entity is close to the border.
pub(super) fn no_border_collision(border: &golem_sim::WorldBorder, bb: &AABB, x: f64, z: f64) -> bool {
    // borderCollision: isInsideCloseToBorder(entity, box) ? getCollisionShape() : null
    if !border.is_inside_close_to_border(x, z, bb) {
        return true;
    }
    let shape = VoxelShape::create(bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.max_y, bb.max_z);
    !join_is_not_empty(border.shape.view(), shape.view(), BooleanOp::And)
}

/// `new ItemFrame(level, pos, direction).survives()` (not fixed, no framed map).
fn item_frame_survives(c: &Client, pos: BlockPos, direction: Direction) -> bool {
    let Some(lv) = Lv::new(c) else { return false };
    let t = lv.t;
    // ItemFrame.getPopBox() = createBoundingBox(pos, direction, false):
    // AABB.ofSize(Vec3.atCenterOf(pos).relative(direction, -0.46875), x, y, z)
    let (sx, sy, sz) = (direction.step_x() as f64, direction.step_y() as f64, direction.step_z() as f64);
    let cx = pos.x as f64 + 0.5 + sx * -0.46875;
    let cy = pos.y as f64 + 0.5 + sy * -0.46875;
    let cz = pos.z as f64 + 0.5 + sz * -0.46875;
    let axis = direction.axis();
    let width = 0.75f32 as f64;
    let x_size = if axis == golem_math::direction::Axis::X { 0.0625 } else { width };
    let y_size = if axis == golem_math::direction::Axis::Y { 0.0625 } else { width };
    let z_size = if axis == golem_math::direction::Axis::Z { 0.0625 } else { width };
    let pop_box = AABB::new(cx - x_size / 2.0, cy - y_size / 2.0, cz - z_size / 2.0, cx + x_size / 2.0, cy + y_size / 2.0, cz + z_size / 2.0);
    // HangingEntity.hasLevelCollision(popBox) (the frame's position is the box centre:
    // recalculateBoundingBox sets it there)
    if hanging_has_level_collision(&lv, &pop_box, cx, cy, cz) {
        return false;
    }
    let state = lv.get(pos.relative(direction.opposite()));
    // state.isSolid() || direction horizontal && DiodeBlock.isDiode(state) ? canCoexist(true) : false
    if t.flags(state).is_solid() || axis != golem_math::direction::Axis::Y && t.instance_of(state, "DiodeBlock") {
        // canCoexist(true): no other hanging entity facing the same way in the pop box.
        // SEAM entities: hanging entities' facings are not tracked by the entity store; none is
        // assumed to conflict.
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------------------------------------
// MinecartItem

/// `MinecartItem.useOn(context)`
fn minecart_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let ok = {
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        let t = lv.t;
        let pos = ctx.hit.pos;
        let state = lv.get(pos);
        if !lv.in_tag(state, "rails") {
            return IResult::Fail;
        }
        // BaseRailBlock.getShapeProperty(): the "shape" property; slopes are the ascending shapes
        let slope = t.instance_of(state, "BaseRailBlock") && t.prop(state, "shape").is_some_and(|s| s.starts_with("ascending_"));
        let offset = if slope { 0.5 } else { 0.0 };
        let (x, y, z) = (pos.x as f64 + 0.5, pos.y as f64 + 0.0625 + offset, pos.z as f64 + 0.5);
        // EntityTypes.*_MINECART dimensions: 0.98 x 0.7; setInitialPos -> the cart's bounding box
        let bb = make_bounding_box(x, y, z, 0.98, 0.7);
        // AbstractMinecart.useExperimentalMovement(level): MINECART_IMPROVEMENTS is a vanilla flag
        let mut blocked = false;
        for id in c.entities.entities_intersecting(None, &bb) {
            if c.entities.entity(id).is_some_and(|e| e.info.is("AbstractMinecart")) {
                blocked = true;
                break;
            }
        }
        !blocked
    };
    if !ok {
        return IResult::Fail;
    }
    // itemStack.shrink(1); the cart itself is spawned by the server
    crate::interact::hand::held_mut(c, ctx.hand).shrink(1);
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// LeadItem

/// `LeadItem.useOn(context)`: binding leashes is server side; the client answers PASS.
fn lead_use_on(_c: &mut Client, _ctx: &UseOnCtx) -> IResult {
    IResult::Pass
}

// ---------------------------------------------------------------------------------------------
// CompassItem

/// `CompassItem.useOn(context)`: a lodestone turns the compass into a lodestone compass on the
/// client too (`itemStack.set(LODESTONE_TRACKER, ...)` or a transmuted copy in the inventory).
fn compass_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let is_lodestone = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        lv.t.is_block(lv.get(ctx.hit.pos), "minecraft:lodestone")
    };
    if !is_lodestone {
        // super.useOn(context) = Item.useOn
        return IResult::Pass;
    }
    let held_count = crate::interact::hand::held(c, ctx.hand).count;
    let replace_existing_stack = !has_infinite_materials(c) && held_count == 1;
    // SEAM: the LODESTONE_TRACKER component needs the level's dimension name, which golem does
    // not track; the component write is skipped (it only changes the item's name and glint).
    if !replace_existing_stack {
        // itemStack.consume(1, player)
        super::consume(c, ctx.hand, 1);
    }
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// MapItem

/// `MapItem.useOn(context)`: on banners the client answers SUCCESS (the server toggles the banner
/// marker); anything else is `Item.useOn`, PASS.
fn map_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    if lv.in_tag(lv.get(ctx.hit.pos), "banners") {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

// ---------------------------------------------------------------------------------------------
// SpawnEggItem

/// `SpawnEggItem.useOn(context)`: FAIL without a spawnable type; the client otherwise answers
/// SUCCESS (the spawn itself is server side).
fn spawn_egg_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    // 26.1.2: the client returns SUCCESS before any type check (that check is in the server branch)
    if c.v == Version::V26_1 {
        return IResult::SUCCESS;
    }
    let stack = crate::interact::hand::held(c, ctx.hand).clone();
    if spawn_egg_type(c, &stack).is_none() {
        return IResult::Fail;
    }
    IResult::SUCCESS
}

/// `SpawnEggItem.use(level, player, hand)`
fn spawn_egg_use(c: &mut Client, hand: Hand) -> IResult {
    let Some((_, is_block)) = pov_hit_source_only(c) else { return IResult::Pass };
    if !is_block {
        return IResult::Pass;
    }
    // 26.1.2: no type check on the client (SpawnEggItem.use checks the type only in the server branch)
    if c.v == Version::V26_1 {
        return IResult::SUCCESS;
    }
    let stack = crate::interact::hand::held(c, hand).clone();
    if spawn_egg_type(c, &stack).is_none() {
        return IResult::Fail;
    }
    IResult::SUCCESS
}

// ---------------------------------------------------------------------------------------------
// CushionItem (26.3)

fn next_up(x: f64) -> f64 {
    if x == 0.0 {
        f64::from_bits(1)
    } else if x > 0.0 {
        f64::from_bits(x.to_bits() + 1)
    } else {
        f64::from_bits(x.to_bits() - 1)
    }
}

fn next_down(x: f64) -> f64 {
    if x == 0.0 {
        -f64::from_bits(1)
    } else if x > 0.0 {
        f64::from_bits(x.to_bits() - 1)
    } else {
        f64::from_bits(x.to_bits() + 1)
    }
}

/// `AABB.nextDeflated()`
fn next_deflated(b: &AABB) -> AABB {
    AABB::new(next_up(b.min_x), next_up(b.min_y), next_up(b.min_z), next_down(b.max_x), next_down(b.max_y), next_down(b.max_z))
}

/// The block positions of `BlockPos.betweenClosed(box)` (`containing(min)` .. `containing(max)`).
fn block_range(b: &AABB) -> impl Iterator<Item = BlockPos> {
    let (x0, y0, z0) = (b.min_x.floor() as i32, b.min_y.floor() as i32, b.min_z.floor() as i32);
    let (x1, y1, z1) = (b.max_x.floor() as i32, b.max_y.floor() as i32, b.max_z.floor() as i32);
    (x0..=x1).flat_map(move |x| (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| BlockPos::new(x, y, z))))
}

/// `Cushion.hasAnchorBelow(level, box)`: some block's outline shape meets the anchor slice.
fn cushion_has_anchor_below(lv: &Lv, bb: &AABB) -> bool {
    let t = lv.t;
    let anchor = AABB::new(bb.min_x, bb.min_y - 0.015625, bb.min_z, next_down(bb.max_x), bb.min_y, next_down(bb.max_z));
    // level.findBlocksIn(anchorBox.expandTowards(0, -0.125, 0)): the blocks looked at; the test
    // itself is against the unexpanded anchorBox
    block_range(&anchor.expand_towards(0.0, -0.125, 0.0)).any(|pos| {
        let (shape, off) = t.outline(lv.get(pos), pos, None);
        if shape.is_empty() {
            return false;
        }
        match shape.bounds() {
            Some(b) => b.move_vec(off).move_pos(pos).intersects(&anchor),
            None => false,
        }
    })
}

/// `Cushion.isCoveredBySuffocatingBlocks(level, box)`: every block of the inner box suffocates
/// (`BlockBehaviour.isSuffocating` default: `CAUSES_SUFFOCATION` and a full collision shape; no
/// block in the data overrides it).
fn cushion_covered_by_suffocating(lv: &Lv, bb: &AABB) -> bool {
    block_range(&next_deflated(bb)).all(|pos| {
        let state = lv.get(pos);
        lv.in_tag(state, "causes_suffocation") && lv.t.flags(state).is_collision_full_block()
    })
}

/// `Cushion.isAnchorBuried(level, box)`: the resting slice is covered by block collision shapes.
fn cushion_anchor_buried(lv: &Lv, bb: &AABB) -> bool {
    let t = lv.t;
    let slice = next_deflated(&AABB::new(bb.min_x, bb.min_y, bb.min_z, bb.max_x, bb.min_y + 0.015625, bb.max_z));
    let slice_shape = VoxelShape::create_aabb(&slice);
    let mut exposed = VoxelShape::create_aabb(&slice);
    // level.getBlockCollisions(null, slice): BlockCollisions over the box grown by a block
    let x0 = (slice.min_x - 1.0e-7).floor() as i32 - 1;
    let x1 = (slice.max_x + 1.0e-7).floor() as i32 + 1;
    let y0 = (slice.min_y - 1.0e-7).floor() as i32 - 1;
    let y1 = (slice.max_y + 1.0e-7).floor() as i32 + 1;
    let z0 = (slice.min_z - 1.0e-7).floor() as i32 - 1;
    let z1 = (slice.max_z + 1.0e-7).floor() as i32 + 1;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let pos = BlockPos::new(x, y, z);
                let state = lv.get(pos);
                let shape = t.collision(state);
                if shape.is_empty() {
                    continue;
                }
                let moved = shape.moved_with_offset(t.collision_offset(state, pos), pos);
                if !join_is_not_empty(moved, slice_shape.view(), BooleanOp::And) {
                    continue;
                }
                let mut boxes = Vec::new();
                moved.for_each_aabb(|b| boxes.push(b));
                let collider = VoxelShape::from_aabbs(&boxes);
                // exposedSurface = Shapes.join(exposedSurface, collider, ONLY_FIRST)
                exposed = join(&exposed, &collider, BooleanOp::OnlyFirst);
                if exposed.is_empty() {
                    return true;
                }
            }
        }
    }
    false
}

/// `Cushion.canBePlacedAt(level, box)` = `wouldSurviveAt && !isAnchorBuried`.
fn cushion_can_be_placed_at(lv: &Lv, bb: &AABB) -> bool {
    let survives = cushion_has_anchor_below(lv, bb) && !cushion_covered_by_suffocating(lv, bb);
    survives && !cushion_anchor_buried(lv, bb)
}

/// `CushionItem.recalculateContextForSpecialCollisionShapes(context)`: on a block tagged
/// `cushion_uses_collision_shape` the click is re-taken against its collision shape, along the ray
/// from the eye to the click point, extended a little past it.
fn cushion_recalculated_hit(c: &mut Client, hit: UseHit) -> UseHit {
    let eye = match c.play.as_mut() {
        Some(pl) => {
            let p = &mut pl.player;
            let pos = p.position();
            Vec3::new(pos.x, pos.y + p.get_eye_height() as f64, pos.z)
        }
        None => return hit,
    };
    let Some(lv) = Lv::new(c) else { return hit };
    let state = lv.get(hit.pos);
    if !lv.in_tag(state, "cushion_uses_collision_shape") {
        return hit;
    }
    let ray = hit.location.subtract(eye);
    let ray_to = hit.location.add_vec(ray.normalize().scale(0.001));
    match lv.t.collision(state).clip(eye, ray_to, hit.pos) {
        Some(b) => UseHit { pos: b.pos, direction: b.direction, location: b.location, inside: b.inside },
        None => hit,
    }
}

/// `CushionItem.useOn(context)`: the client answers SUCCESS when a cushion could be placed (the
/// entity is spawned on the server).
fn cushion_use_on(c: &mut Client, ctx: &UseOnCtx) -> IResult {
    let hit = cushion_recalculated_hit(c, ctx.hit);
    if hit.direction != Direction::Up {
        return IResult::Fail;
    }
    let ok = {
        let held = crate::interact::hand::held(c, ctx.hand).clone();
        let Some(lv) = Lv::new(c) else { return IResult::Fail };
        // new BlockPlaceContext(context).getClickedPos()
        let block_pos = PlaceCtx::new(&lv, ctx.hand, held, hit).clicked_pos();
        // Vec3.atCenterOfWithY(blockPos, clickLocation.y); EntityTypes.CUSHION: 1.0 x 0.25 (scale 1)
        let (x, y, z) = (block_pos.x as f64 + 0.5, hit.location.y, block_pos.z as f64 + 0.5);
        let bb = AABB::new(x - 0.5, y, z - 0.5, x + 0.5, y + 0.25, z + 0.5);
        cushion_can_be_placed_at(&lv, &bb)
    };
    if ok {
        IResult::SUCCESS
    } else {
        IResult::Fail
    }
}
