//! Batch "signs_beds" (ported from ref/src/26.2/net/minecraft/world/level/block): SignBlock StandingSignBlock WallSignBlock CeilingHangingSignBlock WallHangingSignBlock BannerBlock WallBannerBlock AbstractSkullBlock SkullBlock WallSkullBlock WitherSkullBlock WitherWallSkullBlock BedBlock.

use super::{can_be_replaced, can_survive, BlockClass, Lv, UseHit};
use crate::client::Client;
use crate::interact::hand::Hand;
use crate::interact::level;
use crate::interact::place::PlaceCtx;
use crate::interact::result::IResult;
use crate::interact::world::Table;
use crate::interact::block_entities::BlockEntity;
use golem::data::SupportType;
use golem::nbt::Tag;
use golem_math::mth;
use golem_math::shapes::VoxelShape;
use golem_math::{BlockPos, Direction};
use golem_proto::item::ItemStack;

pub(super) const CLASSES: &[BlockClass] = &[
    BlockClass {
        name: "SignBlock",
        update_shape: Some(sign_update_shape),
        set_placed_by: Some(sign_set_placed_by),
        use_without_item: Some(sign_use_without_item),
        use_item_on: Some(sign_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "StandingSignBlock",
        get_state_for_placement: Some(standing_sign_get_state_for_placement),
        can_survive: Some(standing_sign_can_survive),
        update_shape: Some(standing_sign_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "WallSignBlock",
        get_state_for_placement: Some(wall_sign_get_state_for_placement),
        can_survive: Some(wall_sign_can_survive),
        update_shape: Some(wall_sign_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "CeilingHangingSignBlock",
        get_state_for_placement: Some(ceiling_sign_get_state_for_placement),
        can_survive: Some(ceiling_sign_can_survive),
        update_shape: Some(ceiling_sign_update_shape),
        use_item_on: Some(ceiling_sign_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "WallHangingSignBlock",
        get_state_for_placement: Some(wall_hanging_sign_get_state_for_placement),
        update_shape: Some(wall_hanging_sign_update_shape),
        use_item_on: Some(wall_hanging_sign_use_item_on),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BannerBlock",
        get_state_for_placement: Some(banner_get_state_for_placement),
        can_survive: Some(banner_can_survive),
        update_shape: Some(banner_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "WallBannerBlock",
        get_state_for_placement: Some(wall_banner_get_state_for_placement),
        can_survive: Some(wall_banner_can_survive),
        update_shape: Some(wall_banner_update_shape),
        ..BlockClass::EMPTY
    },
    BlockClass { name: "AbstractSkullBlock", get_state_for_placement: Some(abstract_skull_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass { name: "SkullBlock", get_state_for_placement: Some(skull_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass { name: "WallSkullBlock", get_state_for_placement: Some(wall_skull_get_state_for_placement), ..BlockClass::EMPTY },
    BlockClass { name: "WitherSkullBlock", set_placed_by: Some(wither_skull_set_placed_by), ..BlockClass::EMPTY },
    BlockClass { name: "WitherWallSkullBlock", set_placed_by: Some(wither_wall_skull_set_placed_by), ..BlockClass::EMPTY },
    // 26.3 abstract parent of BedBlock and StrawBedBlock. It declares getStateForPlacement, updateShape,
    // setPlacedBy and useWithoutItem with the same bodies as 26.2's BedBlock, so the same functions
    // serve. StrawBedBlock (26.3 only) declares none of these and inherits them.
    BlockClass {
        name: "AbstractBedBlock",
        get_state_for_placement: Some(bed_get_state_for_placement),
        update_shape: Some(bed_update_shape),
        set_placed_by: Some(bed_set_placed_by),
        use_without_item: Some(bed_use_without_item),
        ..BlockClass::EMPTY
    },
    BlockClass {
        name: "BedBlock",
        get_state_for_placement: Some(bed_get_state_for_placement),
        update_shape: Some(bed_update_shape),
        set_placed_by: Some(bed_set_placed_by),
        use_without_item: Some(bed_use_without_item),
        ..BlockClass::EMPTY
    },
];

// ---- helpers ------------------------------------------------------------------------------------

/// `level.getBlockEntity(pos) instanceof SignBlockEntity`: the client's block entity at `pos`
/// (`SignBlockEntity` and its subclass `HangingSignBlockEntity`; a sign block only ever holds one).
fn sign_entity<'a>(lv: &Lv<'a>, pos: BlockPos) -> Option<&'a BlockEntity> {
    lv.c.interact.block_entities.get(pos)
}

/// `SignBlockEntity.isWaxed()`: the synced `is_waxed` (false for a sign the client created).
fn sign_is_waxed(sign: &BlockEntity) -> bool {
    matches!(sign.field("is_waxed"), Some(Tag::Byte(b)) if *b != 0)
}

/// `SignBlockEntity.isFacingFrontText(player)` (26.3: `getSlotPlayerIsFacing(player) == FRONT`).
fn sign_is_facing_front_text(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let t = lv.t;
    // getBlockState().getBlock() instanceof SignBlock (the state at the entity's position)
    if !t.instance_of(state, "SignBlock") {
        return true;
    }
    // sign.getSignHitboxCenterPosition(state): WallSignBlock overrides it with its shape's centre
    let (ox, oz) = if t.instance_of(state, "WallSignBlock") {
        // SHAPES.get(FACING).bounds().getCenter(): getShape is exactly SHAPES.get(FACING)
        match t.shape(t.d.state(state as u32).outline_shape).bounds() {
            Some(b) => {
                let c = b.center();
                (c.x, c.z)
            }
            None => (0.5, 0.5),
        }
    } else {
        (0.5, 0.5)
    };
    let xd = lv.player.get_x() - (pos.x as f64 + ox);
    let zd = lv.player.get_z() - (pos.z as f64 + oz);
    // getYRotationDegrees: FACING.toYRot() for wall signs, RotationSegment.convertToDegrees(ROTATION) otherwise
    let sign_y_rot = if t.has_prop(state, "rotation") {
        rotation_segment_to_degrees(t.get_int(state, "rotation"))
    } else {
        t.get_dir(state, "facing").to_y_rot()
    };
    // `atan2 * 180.0F / (float)Math.PI` is one constant in the bytecode (javac folds it):
    // ldc2_w 57.2957763671875; dmul; d2f
    let player_y_rot = (mth::atan2(zd, xd) * 57.2957763671875) as f32 - 90.0f32;
    mth::degrees_difference_abs(sign_y_rot, player_y_rot) <= 90.0f32
}

/// `RotationSegment.convertToDegrees(segment)` = `SegmentedAnglePrecision(4).toDegrees(segment)`
fn rotation_segment_to_degrees(segment: i32) -> f32 {
    let degrees = (segment & 15) as f32 * (360.0f32 / 16.0f32);
    if degrees >= 180.0f32 {
        degrees - 360.0f32
    } else {
        degrees
    }
}

/// `SignBlockEntity.canExecuteClickCommands(isFrontText, player)`:
/// `isWaxed() && getText(isFrontText).hasAnyClickCommands(player)`.
fn sign_can_execute_click_commands(sign: &BlockEntity, is_front_text: bool) -> bool {
    sign_is_waxed(sign) && sign_text_has_any_click_commands(sign.field(if is_front_text { "front_text" } else { "back_text" }))
}

/// `SignText.hasAnyClickCommands(player)`: any line of `getMessages(player.isTextFilteringEnabled())`
/// whose style has a `RUN_COMMAND` click event. Text filtering is the profanity-filter user flag,
/// which golem's offline user properties never set, so the unfiltered `messages` are read.
fn sign_text_has_any_click_commands(text: Option<&Tag>) -> bool {
    let Some(Tag::Compound(text)) = text else { return false };
    let Some((_, Tag::List(messages))) = text.iter().find(|(k, _)| k == "messages") else { return false };
    messages.iter().any(|m| component_click_action(m) == Some("run_command"))
}

/// `component.getStyle().getClickEvent().action()` of a component in its NBT form
/// (`ComponentSerialization.CODEC`): a string has no style, a list takes the style of its first
/// element, a compound carries `click_event: {action: ...}` itself.
fn component_click_action(c: &Tag) -> Option<&str> {
    match c {
        Tag::List(v) => v.first().and_then(component_click_action),
        Tag::Compound(v) => match v.iter().find(|(k, _)| k == "click_event") {
            Some((_, Tag::Compound(e))) => match e.iter().find(|(k, _)| k == "action") {
                Some((_, Tag::String(a))) => Some(a.as_str()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// `itemStack.getItem() instanceof X` for a class (subclasses included).
fn item_instance_of(t: &Table, stack: &ItemStack, class: &str) -> bool {
    !stack.is_empty() && t.d.class_is(t.d.item(stack.item as u32).class, class)
}

/// `itemStack.getItem() instanceof SignApplicator`: the interface is implemented by DyeItem,
/// InkSacItem, GlowInkSacItem and HoneycombItem (Java interfaces are not in the class table).
fn is_sign_applicator(t: &Table, stack: &ItemStack) -> bool {
    ["DyeItem", "InkSacItem", "GlowInkSacItem", "HoneycombItem"].iter().any(|c| item_instance_of(t, stack, c))
}

/// `state.isSolid()` of the block at `pos`.
fn is_solid_at(lv: &Lv, pos: BlockPos) -> bool {
    lv.t.flags(lv.get(pos)).is_solid()
}

/// `RotationSegment.convertToSegment(float)`: `SegmentedAnglePrecision(4).fromDegrees`
/// (`Math.round(degrees * 16/360)` masked to 4 bits).
fn segment_from_degrees(degrees: f32) -> i32 {
    let turns = ((degrees * (16.0f32 / 360.0f32)) + 0.5f32).floor() as i32;
    turns & 15
}

/// `RotationSegment.convertToSegment(Direction)`: `SegmentedAnglePrecision.fromDirection`
/// (vertical: 0; otherwise the 2D data value shifted to the 4-bit segment).
fn segment_from_direction(d: Direction) -> i32 {
    match d {
        Direction::Up | Direction::Down => 0,
        _ => d.get_2d_data_value() << 2,
    }
}

/// `RotationSegment.convertToDirection(int)`
fn direction_from_segment(segment: i32) -> Option<Direction> {
    match segment {
        0 => Some(Direction::North),
        4 => Some(Direction::East),
        8 => Some(Direction::South),
        12 => Some(Direction::West),
        _ => None,
    }
}


/// `SignBlock.updateShape(...)`: `if (waterlogged) ticks.scheduleTick(...)` (server-side tick, skipped
/// on the client), then `super.updateShape` = BlockBehaviour's: the state unchanged.
fn sign_update_shape(_lv: &Lv, state: u16, _pos: BlockPos, _direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    state
}

/// `SignBlock.useItemOn(itemStack, state, level, pos, player, hand, hitResult)`, client branch:
/// `!hasApplicatorToUse && !sign.isWaxed() ? CONSUME : SUCCESS`.
fn sign_use_item_on(c: &mut Client, _state: u16, stack: &ItemStack, _hand: Hand, hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    // level.getBlockEntity(pos) instanceof SignBlockEntity sign
    let Some(sign) = sign_entity(&lv, hit.pos) else { return IResult::Pass };
    // `signApplicator != null && player.mayBuild()`
    let has_applicator_to_use = is_sign_applicator(lv.t, stack) && lv.may_build();
    // `level instanceof ServerLevel` is false on the client
    if !has_applicator_to_use && !sign_is_waxed(sign) {
        IResult::CONSUME
    } else {
        IResult::SUCCESS
    }
}

/// `SignBlock.useWithoutItem(...)`, client branch: `Util.pauseInIde(...)` (a no-op outside an IDE)
/// and `InteractionResult.CONSUME`.
fn sign_use_without_item(c: &mut Client, _state: u16, hit: &UseHit) -> IResult {
    let Some(lv) = Lv::new(c) else { return IResult::Pass };
    // level.getBlockEntity(pos) instanceof SignBlockEntity sign, else PASS
    if sign_entity(&lv, hit.pos).is_none() {
        return IResult::Pass;
    }
    IResult::CONSUME
}

/// `SignBlock.setPlacedBy(level, pos, state, by, itemStack)` (26.3 only; 26.2 has none, so nothing):
/// `if (!level.isClientSide() && by instanceof ServerPlayer ...) openTextEdit(...)`. The whole body
/// is behind `!isClientSide()`, so the client does nothing.
fn sign_set_placed_by(_c: &mut Client, _pos: BlockPos, _state: u16, _stack: &ItemStack) {}

// ---- StandingSignBlock ----------------------------------------------------------------------------

/// `StandingSignBlock.getStateForPlacement(context)`
fn standing_sign_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    // context.getLevel().getFluidState(clickedPos).is(Fluids.WATER)
    let replaced_water = lv.fluid_is_water(ctx.clicked_pos());
    let s = t.default_state(block);
    let s = t.with_int(s, "rotation", segment_from_degrees(ctx.rotation() + 180.0));
    Some(t.with_bool(s, "waterlogged", replaced_water))
}

/// `StandingSignBlock.canSurvive(state, level, pos)`: `level.getBlockState(pos.below()).isSolid()`
fn standing_sign_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    is_solid_at(lv, pos.below())
}

/// `StandingSignBlock.updateShape(...)`
fn standing_sign_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !standing_sign_can_survive(lv, state, pos) {
        lv.t.air
    } else {
        sign_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    }
}

// ---- WallSignBlock --------------------------------------------------------------------------------

/// `WallSignBlock.getStateForPlacement(context)`
fn wall_sign_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut state = t.default_state(block);
    let replaced_water = lv.fluid_is_water(pos);
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            let facing = direction.opposite();
            state = t.with_dir(state, "facing", facing);
            if can_survive(lv, state, pos) {
                return Some(t.with_bool(state, "waterlogged", replaced_water));
            }
        }
    }
    None
}

/// `WallSignBlock.canSurvive(state, level, pos)`
fn wall_sign_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    is_solid_at(lv, pos.relative(facing.opposite()))
}

/// `WallSignBlock.updateShape(...)`
fn wall_sign_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction.opposite() == lv.t.get_dir(state, "facing") && !wall_sign_can_survive(lv, state, pos) {
        lv.t.air
    } else {
        sign_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    }
}

// ---- CeilingHangingSignBlock ----------------------------------------------------------------------

/// `CeilingHangingSignBlock.useItemOn(...)`:
/// `signEntity && shouldTryToChainAnotherHangingSign(...) ? PASS : super.useItemOn(...)`.
fn ceiling_sign_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let chain = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        // level.getBlockEntity(pos) instanceof SignBlockEntity signEntity && shouldTryToChainAnotherHangingSign:
        // !canExecuteClickCommands(isFacingFrontText(player)) && HangingSignItem && hit DOWN
        sign_entity(&lv, hit.pos).is_some_and(|sign| {
            !sign_can_execute_click_commands(sign, sign_is_facing_front_text(&lv, state, hit.pos))
                && item_instance_of(lv.t, stack, "HangingSignItem")
                && hit.direction == Direction::Down
        })
    };
    if chain {
        return IResult::Pass;
    }
    sign_use_item_on(c, state, stack, hand, hit)
}

/// `CeilingHangingSignBlock.getStateForPlacement(context)`
fn ceiling_sign_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let replaced_water = lv.fluid_is_water(pos);
    let above = pos.above();
    let state_above = lv.get(above);
    let is_below_hanging_sign = lv.in_tag(state_above, "all_hanging_signs");
    let direction = Direction::from_y_rot(ctx.rotation() as f64);
    // !Block.isFaceFull(stateAbove.getCollisionShape(level, above), DOWN) || context.isSecondaryUseActive()
    let mut attached_to_middle = !crate::interact::world::is_face_full(t.collision(state_above), Direction::Down) || ctx.is_secondary_use_active();
    if is_below_hanging_sign && !ctx.is_secondary_use_active() {
        if t.has_prop(state_above, "facing") {
            let above_direction = t.get_dir(state_above, "facing");
            if above_direction.axis() == direction.axis() {
                attached_to_middle = false;
            }
        } else if t.has_prop(state_above, "rotation") {
            let above_direction = direction_from_segment(t.get_int(state_above, "rotation"));
            if above_direction.is_some_and(|d| d.axis() == direction.axis()) {
                attached_to_middle = false;
            }
        }
    }
    let rotation_segment = if !attached_to_middle {
        segment_from_direction(direction.opposite())
    } else {
        segment_from_degrees(ctx.rotation() + 180.0)
    };
    let s = t.with_bool(t.default_state(block), "attached", attached_to_middle);
    let s = t.with_int(s, "rotation", rotation_segment);
    Some(t.with_bool(s, "waterlogged", replaced_water))
}

/// `CeilingHangingSignBlock.canSurvive(state, level, pos)`:
/// `level.getBlockState(pos.above()).isFaceSturdy(level, pos.above(), DOWN, CENTER)`
fn ceiling_sign_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    lv.can_support_center(pos.above(), Direction::Down)
}

/// `CeilingHangingSignBlock.updateShape(...)`
fn ceiling_sign_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    if direction == Direction::Up && !ceiling_sign_can_survive(lv, state, pos) {
        lv.t.air
    } else {
        sign_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    }
}

// ---- WallHangingSignBlock -------------------------------------------------------------------------

/// `WallHangingSignBlock.useItemOn(...)`:
/// `signEntity && shouldTryToChainAnotherHangingSign(state, ...) ? PASS : super.useItemOn(...)`.
fn wall_hanging_sign_use_item_on(c: &mut Client, state: u16, stack: &ItemStack, hand: Hand, hit: &UseHit) -> IResult {
    let chain = {
        let Some(lv) = Lv::new(c) else { return IResult::Pass };
        // isHittingEditableSide: hitResult.getDirection().getAxis() == state.getValue(FACING).getAxis()
        let hitting_editable_side = hit.direction.axis() == lv.t.get_dir(state, "facing").axis();
        // level.getBlockEntity(pos) instanceof SignBlockEntity signEntity && shouldTryToChainAnotherHangingSign
        sign_entity(&lv, hit.pos).is_some_and(|sign| {
            !sign_can_execute_click_commands(sign, sign_is_facing_front_text(&lv, state, hit.pos))
                && item_instance_of(lv.t, stack, "HangingSignItem")
                && !hitting_editable_side
        })
    };
    if chain {
        return IResult::Pass;
    }
    sign_use_item_on(c, state, stack, hand, hit)
}

/// `WallHangingSignBlock.canPlace(state, level, pos)`
fn wall_hanging_can_place(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    let clockwise = facing.clockwise();
    let counter_clockwise = facing.counter_clockwise();
    wall_hanging_can_attach_to(lv, state, pos.relative(clockwise), counter_clockwise)
        || wall_hanging_can_attach_to(lv, state, pos.relative(counter_clockwise), clockwise)
}

/// `WallHangingSignBlock.canAttachTo(level, state, attachPos, attachFace)`
fn wall_hanging_can_attach_to(lv: &Lv, state: u16, attach_pos: BlockPos, attach_face: Direction) -> bool {
    let attach_state = lv.get(attach_pos);
    if lv.in_tag(attach_state, "wall_hanging_signs") {
        lv.t.get_dir(attach_state, "facing").axis() == lv.t.get_dir(state, "facing").axis()
    } else {
        lv.face_sturdy(attach_pos, attach_face, SupportType::Full)
    }
}

/// `WallHangingSignBlock.getStateForPlacement(context)`
fn wall_hanging_sign_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let mut state = t.default_state(block);
    let pos = ctx.clicked_pos();
    let replaced_water = lv.fluid_is_water(pos);
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() && direction.axis() != ctx.clicked_face().axis() {
            let facing = direction.opposite();
            state = t.with_dir(state, "facing", facing);
            if can_survive(lv, state, pos) && wall_hanging_can_place(lv, state, pos) {
                return Some(t.with_bool(state, "waterlogged", replaced_water));
            }
        }
    }
    None
}

/// `WallHangingSignBlock.updateShape(...)`
fn wall_hanging_sign_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let facing = lv.t.get_dir(state, "facing");
    if direction.axis() == facing.clockwise().axis() && !can_survive(lv, state, pos) {
        lv.t.air
    } else {
        sign_update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state)
    }
}

// ---- BannerBlock / WallBannerBlock ----------------------------------------------------------------

/// `BannerBlock.getStateForPlacement(context)`
fn banner_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_int(t.default_state(block), "rotation", segment_from_degrees(ctx.rotation() + 180.0)))
}

/// `BannerBlock.canSurvive(state, level, pos)`: `level.getBlockState(pos.below()).isSolid()`
fn banner_can_survive(lv: &Lv, _state: u16, pos: BlockPos) -> bool {
    is_solid_at(lv, pos.below())
}

/// `BannerBlock.updateShape(...)`
fn banner_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == Direction::Down && !banner_can_survive(lv, state, pos) {
        lv.t.air
    } else {
        // super.updateShape: BlockBehaviour keeps the state
        state
    }
}

/// `WallBannerBlock.getStateForPlacement(context)`
fn wall_banner_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut state = t.default_state(block);
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            let facing = direction.opposite();
            state = t.with_dir(state, "facing", facing);
            if can_survive(lv, state, pos) {
                return Some(state);
            }
        }
    }
    None
}

/// `WallBannerBlock.canSurvive(state, level, pos)`:
/// `level.getBlockState(pos.relative(state.getValue(FACING).getOpposite())).isSolid()`
fn wall_banner_can_survive(lv: &Lv, state: u16, pos: BlockPos) -> bool {
    let facing = lv.t.get_dir(state, "facing");
    is_solid_at(lv, pos.relative(facing.opposite()))
}

/// `WallBannerBlock.updateShape(...)`
fn wall_banner_update_shape(lv: &Lv, state: u16, pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, _neighbour_state: u16) -> u16 {
    if direction == lv.t.get_dir(state, "facing").opposite() && !wall_banner_can_survive(lv, state, pos) {
        lv.t.air
    } else {
        state
    }
}

// ---- Skulls ---------------------------------------------------------------------------------------

/// `AbstractSkullBlock.getStateForPlacement(context)`:
/// `defaultBlockState().setValue(POWERED, level.hasNeighborSignal(clickedPos))`
fn abstract_skull_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    Some(t.with_bool(t.default_state(block), "powered", lv.has_neighbor_signal(ctx.clicked_pos())))
}

/// `SkullBlock.getStateForPlacement(context)`:
/// `super.getStateForPlacement(context).setValue(ROTATION, convertToSegment(context.getRotation()))`
fn skull_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let s = abstract_skull_get_state_for_placement(lv, block, ctx)?;
    Some(lv.t.with_int(s, "rotation", segment_from_degrees(ctx.rotation())))
}

/// `WallSkullBlock.getStateForPlacement(context)`
fn wall_skull_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let pos = ctx.clicked_pos();
    let mut state = abstract_skull_get_state_for_placement(lv, block, ctx)?;
    for direction in ctx.nearest_looking_directions() {
        if direction.axis().is_horizontal() {
            let facing = direction.opposite();
            state = t.with_dir(state, "facing", facing);
            if !can_be_replaced(lv, lv.get(pos.relative(direction)), ctx) {
                return Some(state);
            }
        }
    }
    None
}

/// `WitherSkullBlock.setPlacedBy(...)` = `checkSpawn(level, pos)`. Its body only runs
/// `if (!level.isClientSide())`, so on the client nothing happens.
fn wither_skull_set_placed_by(c: &mut Client, pos: BlockPos, _state: u16, _stack: &ItemStack) {
    wither_check_spawn(c, pos);
}

/// `WitherWallSkullBlock.setPlacedBy(...)` = `WitherSkullBlock.checkSpawn(level, pos)`.
fn wither_wall_skull_set_placed_by(c: &mut Client, pos: BlockPos, _state: u16, _stack: &ItemStack) {
    wither_check_spawn(c, pos);
}

/// `WitherSkullBlock.checkSpawn(level, pos)`: `getBlockEntity(pos) instanceof SkullBlockEntity`
/// then `checkSpawn(level, pos, skull)`, whose work is under `if (!level.isClientSide())`.
/// SEAM block entity: the skull entity is taken as present; the spawn check is server-only.
fn wither_check_spawn(_c: &mut Client, _pos: BlockPos) {}

// ---- BedBlock -------------------------------------------------------------------------------------

/// `BedBlock.getStateForPlacement(context)`:
/// `level.getBlockState(relative).canBeReplaced(context) && level.getWorldBorder().isWithinBounds(relative)`
fn bed_get_state_for_placement(lv: &Lv, block: u32, ctx: &PlaceCtx) -> Option<u16> {
    let t = lv.t;
    let facing = ctx.horizontal_direction();
    let pos = ctx.clicked_pos();
    let relative = pos.relative(facing);
    let replaceable = can_be_replaced(lv, lv.get(relative), ctx);
    let within_border = lv.c.play.as_ref().map(|pl| pl.border.is_within_bounds(relative.x as f64, relative.z as f64, 0.0)).unwrap_or(true);
    if replaceable && within_border {
        Some(t.with_dir(t.default_state(block), "facing", facing))
    } else {
        None
    }
}

/// `BedBlock.getNeighbourDirection(part, facing)`
fn bed_neighbour_direction(part: &str, facing: Direction) -> Direction {
    if part == "foot" {
        facing
    } else {
        facing.opposite()
    }
}

/// `BedBlock.updateShape(...)`
fn bed_update_shape(lv: &Lv, state: u16, _pos: BlockPos, direction: Direction, _neighbour_pos: BlockPos, neighbour_state: u16) -> u16 {
    let t = lv.t;
    let part = t.prop(state, "part").unwrap_or("foot");
    let facing = t.get_dir(state, "facing");
    if direction == bed_neighbour_direction(part, facing) {
        if t.same_block(neighbour_state, state) && t.prop(neighbour_state, "part") != t.prop(state, "part") {
            t.with_bool(state, "occupied", t.get_bool(neighbour_state, "occupied"))
        } else {
            t.air
        }
    } else {
        // super.updateShape: HorizontalDirectionalBlock keeps the state
        state
    }
}

/// `BedBlock.setPlacedBy(...)`: `super.setPlacedBy` does nothing, then
/// `level.setBlockAndUpdate(pos.relative(facing), state.setValue(PART, HEAD))`.
fn bed_set_placed_by(c: &mut Client, pos: BlockPos, state: u16, _stack: &ItemStack) {
    if c.v == golem_proto::Version::V26_1 {
        // 26.1.2: the head half is placed inside `if (!level.isClientSide())`
        return;
    }
    let t = Table::get(c.v);
    let other_pos = pos.relative(t.get_dir(state, "facing"));
    level::set_block(c, other_pos, t.with(state, "part", "head"), 3);
}

/// `BedBlock.useWithoutItem(...)`: `if (level.isClientSide()) return SUCCESS_SERVER;`. The rest runs
/// on the server only.
fn bed_use_without_item(_c: &mut Client, _state: u16, _hit: &UseHit) -> IResult {
    IResult::SUCCESS_SERVER
}
