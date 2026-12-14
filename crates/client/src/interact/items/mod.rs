//! Client-side item behaviour, one table entry per Java item class: `Item.use` / `useOn` and the
//! hooks `BlockItem` subclasses override for placement. Dispatch walks the item's class chain like
//! a Java virtual call (see `blocks/mod.rs`); nothing registered = the `Item` / `BlockItem`
//! default. Family modules port their classes literally from
//! `ref/src/<ver>/net/minecraft/world/item`.

mod block_items;
mod placing;
mod throwables;
mod tools;
mod using;
mod weapons;

use super::blocks::{Lv, UseHit};
use super::hand::Hand;
use super::place::{self, PlaceCtx};
use super::result::IResult;
use crate::client::Client;
use golem_item::{Kind, Value};
use golem_proto::item::ItemStack;
use golem_proto::Version;
use golem_sim::UseEffects;
use std::collections::HashMap;
use std::sync::OnceLock;

/// `Item.useOn(context)`
pub type UseOn = fn(c: &mut Client, ctx: &UseOnCtx) -> IResult;
/// `Item.use(level, player, hand)`
pub type Use = fn(c: &mut Client, hand: Hand) -> IResult;
/// `BlockItem.updatePlacementContext(context)`
pub type UpdatePlacementContext = fn(lv: &Lv, item: i32, ctx: PlaceCtx) -> Option<PlaceCtx>;
/// `BlockItem.getPlacementState(context)`
pub type GetPlacementState = fn(lv: &Lv, item: i32, ctx: &PlaceCtx) -> Option<u16>;
/// `BlockItem.canPlace(context, stateForPlacement)`
pub type CanPlace = fn(lv: &Lv, item: i32, ctx: &PlaceCtx, state: u16) -> bool;
/// `BlockItem.placeBlock(context, placementState)`
pub type PlaceBlock = fn(c: &mut Client, item: i32, ctx: &PlaceCtx, state: u16) -> bool;
/// `BlockItem.mustSurvive()`
pub type MustSurvive = fn(lv: &Lv, item: i32) -> bool;
/// `Item.getUseDuration(itemStack, user)`
pub type GetUseDuration = fn(stack: &ItemStack, v: Version) -> i32;
/// `Item.releaseUsing(itemStack, level, entity, remainingTime)` on the stack in `hand`
pub type ReleaseUsing = fn(c: &mut Client, hand: Hand, remaining_time: i32) -> bool;
/// `Item.finishUsingItem(itemStack, level, entity)` on the stack in `hand`: the stack that replaces
/// it when it is another object
pub type FinishUsingItem = fn(c: &mut Client, hand: Hand) -> Option<ItemStack>;
/// `Item.onUseTick(level, entity, itemStack, ticksRemaining)` on the stack in `hand`
pub type OnUseTick = fn(c: &mut Client, hand: Hand, ticks_remaining: i32);
/// `Item.useOnRelease(itemStack)`
pub type UseOnRelease = fn(stack: &ItemStack, v: Version) -> bool;

/// `UseOnContext` (with a player).
#[derive(Clone, Copy, Debug)]
pub struct UseOnCtx {
    pub hand: Hand,
    pub hit: UseHit,
}

/// The methods one Java item class overrides. Unset = inherited.
#[derive(Clone, Copy)]
pub struct ItemClass {
    pub name: &'static str,
    pub use_on: Option<UseOn>,
    pub use_: Option<Use>,
    pub update_placement_context: Option<UpdatePlacementContext>,
    pub get_placement_state: Option<GetPlacementState>,
    pub can_place: Option<CanPlace>,
    pub place_block: Option<PlaceBlock>,
    pub must_survive: Option<MustSurvive>,
    pub get_use_duration: Option<GetUseDuration>,
    pub release_using: Option<ReleaseUsing>,
    pub finish_using_item: Option<FinishUsingItem>,
    pub on_use_tick: Option<OnUseTick>,
    pub use_on_release: Option<UseOnRelease>,
}

impl ItemClass {
    pub const EMPTY: ItemClass = ItemClass {
        name: "",
        use_on: None,
        use_: None,
        update_placement_context: None,
        get_placement_state: None,
        can_place: None,
        place_block: None,
        must_survive: None,
        get_use_duration: None,
        release_using: None,
        finish_using_item: None,
        on_use_tick: None,
        use_on_release: None,
    };
}

/// Every ported item class, by family module.
const ALL: &[&[ItemClass]] = &[block_items::CLASSES, placing::CLASSES, throwables::CLASSES, tools::CLASSES, using::CLASSES, weapons::CLASSES];

fn by_name() -> &'static HashMap<&'static str, &'static ItemClass> {
    static M: OnceLock<HashMap<&'static str, &'static ItemClass>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = HashMap::new();
        for family in ALL {
            for c in family.iter() {
                assert!(m.insert(c.name, c).is_none(), "item class {} registered twice", c.name);
            }
        }
        m
    })
}

/// The class registered for a Java simple class name (coverage tooling).
pub fn registered(name: &str) -> Option<&'static ItemClass> {
    by_name().get(name).copied()
}

#[derive(Clone, Copy, Default)]
struct Resolved {
    use_on: Option<UseOn>,
    use_: Option<Use>,
    update_placement_context: Option<UpdatePlacementContext>,
    get_placement_state: Option<GetPlacementState>,
    can_place: Option<CanPlace>,
    place_block: Option<PlaceBlock>,
    must_survive: Option<MustSurvive>,
    get_use_duration: Option<GetUseDuration>,
    release_using: Option<ReleaseUsing>,
    finish_using_item: Option<FinishUsingItem>,
    on_use_tick: Option<OnUseTick>,
    use_on_release: Option<UseOnRelease>,
}

fn resolved(v: Version, item: i32) -> &'static Resolved {
    static TABLES: [OnceLock<Vec<Resolved>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let table = TABLES[v.idx()].get_or_init(|| {
        let d = golem::data::get(v);
        let names = by_name();
        d.items()
            .iter()
            .map(|it| {
                let mut r = Resolved::default();
                let mut class = Some(it.class);
                while let Some(cl) = class {
                    if let Some(ic) = names.get(d.class_name(cl)) {
                        r.use_on = r.use_on.or(ic.use_on);
                        r.use_ = r.use_.or(ic.use_);
                        r.update_placement_context = r.update_placement_context.or(ic.update_placement_context);
                        r.get_placement_state = r.get_placement_state.or(ic.get_placement_state);
                        r.can_place = r.can_place.or(ic.can_place);
                        r.place_block = r.place_block.or(ic.place_block);
                        r.must_survive = r.must_survive.or(ic.must_survive);
                        r.get_use_duration = r.get_use_duration.or(ic.get_use_duration);
                        r.release_using = r.release_using.or(ic.release_using);
                        r.finish_using_item = r.finish_using_item.or(ic.finish_using_item);
                        r.on_use_tick = r.on_use_tick.or(ic.on_use_tick);
                        r.use_on_release = r.use_on_release.or(ic.use_on_release);
                    }
                    class = d.class_parent(cl);
                }
                r
            })
            .collect()
    });
    &table[item.max(0) as usize]
}

/// `BlockItem.updatePlacementContext` (default: the context itself)
pub fn update_placement_context(lv: &Lv, item: i32, ctx: PlaceCtx) -> Option<PlaceCtx> {
    match resolved(lv.v(), item).update_placement_context {
        Some(f) => f(lv, item, ctx),
        None => Some(ctx),
    }
}

/// `BlockItem.getPlacementState`
pub fn get_placement_state(lv: &Lv, item: i32, ctx: &PlaceCtx) -> Option<u16> {
    match resolved(lv.v(), item).get_placement_state {
        Some(f) => f(lv, item, ctx),
        None => place::block_item_get_placement_state(lv, item, ctx),
    }
}

/// `BlockItem.canPlace`
pub fn can_place(lv: &Lv, item: i32, ctx: &PlaceCtx, state: u16) -> bool {
    match resolved(lv.v(), item).can_place {
        Some(f) => f(lv, item, ctx, state),
        None => place::block_item_can_place(lv, item, ctx, state),
    }
}

/// `BlockItem.placeBlock`
pub(crate) fn place_block(c: &mut Client, item: i32, ctx: &PlaceCtx, state: u16) -> bool {
    match resolved(c.v, item).place_block {
        Some(f) => f(c, item, ctx, state),
        None => place::block_item_place_block(c, ctx, state),
    }
}

/// `BlockItem.mustSurvive` (default true)
pub fn must_survive(lv: &Lv, item: i32) -> bool {
    match resolved(lv.v(), item).must_survive {
        Some(f) => f(lv, item),
        None => true,
    }
}

/// `stack.getOrDefault(DataComponents.USE_EFFECTS, UseEffects.DEFAULT)` in the sim's form.
pub fn use_effects(stack: &ItemStack, v: Version) -> UseEffects {
    match stack.get(Kind::UseEffects, v) {
        Some(Value::UseEffects(u)) => UseEffects { can_sprint: u.can_sprint, speed_multiplier: u.speed_multiplier },
        _ => UseEffects::DEFAULT,
    }
}

/// `ItemStack.getUseDuration(player)` → `Item.getUseDuration(stack, user)`
pub fn get_use_duration(stack: &ItemStack, v: Version) -> i32 {
    match resolved(v, stack.item_or_air()).get_use_duration {
        Some(f) => f(stack, v),
        None => item_get_use_duration(stack, v),
    }
}

/// `Item.getUseDuration(itemStack, user)` (the default)
pub fn item_get_use_duration(stack: &ItemStack, v: Version) -> i32 {
    if let Some(Value::Consumable(c)) = stack.get(Kind::Consumable, v) {
        // Consumable.consumeTicks(): (int)(consumeSeconds * 20.0F)
        return (c.consume_seconds * 20.0f32) as i32;
    }
    if stack.has(Kind::BlocksAttacks, v) || stack.has(Kind::KineticWeapon, v) {
        72000
    } else {
        0
    }
}

/// `stack.is(ItemTags.X)` with the server's tags.
pub fn item_in_tag(c: &Client, stack: &ItemStack, tag: &str) -> bool {
    !stack.is_empty() && c.tags.contains(c.v, "item", tag, stack.item as u32)
}

/// `stack.is(Items.X)` by registry name (`minecraft:arrow`).
pub fn item_is(c: &Client, stack: &ItemStack, name: &str) -> bool {
    !stack.is_empty() && golem::data::get(c.v).item_id(name) == Some(stack.item as u32)
}

/// `player.hasInfiniteMaterials()`
pub fn has_infinite_materials(c: &Client) -> bool {
    c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false)
}

/// `LocalPlayer.startUsingItem(hand)`
pub(crate) fn start_using_item(c: &mut Client, hand: Hand) {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    let Some(pl) = c.play.as_mut() else { return };
    if !stack.is_empty() && !pl.player.is_using_item() {
        // LivingEntity.startUsingItem
        c.interact.use_item_remaining = get_use_duration(&stack, v);
        pl.player.start_using_item(use_effects(&stack, v));
        c.interact.use_item = stack;
        c.interact.using_item_hand = hand;
    }
}

/// `LocalPlayer.stopUsingItem()`
pub(crate) fn stop_using_item(c: &mut Client) {
    c.interact.use_item = ItemStack::default();
    c.interact.use_item_remaining = 0;
    if let Some(pl) = c.play.as_mut() {
        pl.player.stop_using_item();
    }
}

/// `LivingEntity.releaseUsingItem()`
pub(crate) fn release_using_item(c: &mut Client) {
    let hand = c.interact.using_item_hand;
    // if (!useItem.isEmpty() && ItemStack.isSameItem(itemInUsedHand, useItem))
    if !c.interact.use_item.is_empty() && is_same_item_as_use_item(c, hand) {
        c.interact.use_item = crate::interact::hand::held(c, hand).clone();
        let remaining = c.interact.use_item_remaining;
        // useItem.releaseUsing(level, this, getUseItemRemainingTicks()) = ItemStack.releaseUsing:
        // stackBeforeUsing = copy; if (item.releaseUsing(...)) applyAfterUseComponentSideEffects
        let stack_before_using = c.interact.use_item.clone();
        let item = stack_before_using.item_or_air();
        let released = match resolved(c.v, item).release_using {
            Some(f) => f(c, hand, remaining),
            None => false,
        };
        if released {
            if let Some(with_side_effects) = apply_after_use_component_side_effects(c, hand, &stack_before_using) {
                crate::interact::hand::set_held(c, hand, with_side_effects);
            }
        }
        // if (useItem.useOnRelease()) updatingUsingItem()
        let use_on_release = resolved(c.v, item).use_on_release.is_some_and(|f| f(&stack_before_using, c.v));
        if use_on_release {
            updating_using_item(c);
        }
    }
    stop_using_item(c);
}

/// `LivingEntity.drop(itemStack, randomly, thrownFromHand)` on the client: nothing is dropped
/// (the server does that); a non-empty stack swings the main hand (`LocalPlayer.swing`).
pub(crate) fn player_drop(c: &mut Client, stack: &ItemStack) {
    if !stack.is_empty() {
        crate::interact::swing(c, Hand::Main);
    }
}

/// `ItemStack.useOn(context)`
pub(crate) fn use_on(c: &mut Client, hand: Hand, hit: &UseHit) -> IResult {
    let Some(pl) = c.play.as_ref() else { return IResult::Pass };
    if !pl.player.abilities().may_build && !super::destroy::can_place_on_block_in_adventure_mode(c, crate::interact::hand::held(c, hand), hit.pos) {
        return IResult::Pass;
    }
    let item = crate::interact::hand::held(c, hand).item;
    let ctx = UseOnCtx { hand, hit: *hit };
    match resolved(c.v, item).use_on {
        Some(f) => f(c, &ctx),
        // BlockItem.useOn for block items, Item.useOn (PASS) otherwise
        None if is_block_item(c.v, item) => place::block_item_use_on(c, hand, hit),
        None => IResult::Pass,
    }
}

/// `item instanceof BlockItem` (every item with a block in the data is one).
pub fn is_block_item(v: Version, item: i32) -> bool {
    item > 0 && golem::data::get(v).item(item as u32).block.is_some()
}

/// `ItemStack.use(level, player, hand)`
pub(crate) fn use_(c: &mut Client, hand: Hand) -> IResult {
    let item = crate::interact::hand::held(c, hand).item;
    // stackBeforeUse / isInstantlyUsed / applyAfterUseComponentSideEffects: the side effects
    // (USE_REMAINDER, USE_COOLDOWN) of instantly used items are server side or come back as
    // slot updates.
    let stack_before_use = crate::interact::hand::held(c, hand).clone();
    let is_instantly_used = get_use_duration(&stack_before_use, c.v) <= 0;
    let result = match resolved(c.v, item).use_ {
        Some(f) => f(c, hand),
        None => item_use_default(c, hand),
    };
    // isInstantlyUsed && result instanceof Success: heldItemTransformedTo(...applyAfterUseComponentSideEffects)
    if is_instantly_used && result.consumes_action() {
        let transformed = match &result {
            IResult::Success { transformed: Some(t), .. } => Some(t.clone()),
            _ => None,
        };
        // the side effects act on the transformed stack when there is one, else on the held one
        let replaced = match transformed {
            Some(t) => {
                let saved = crate::interact::hand::held(c, hand).clone();
                crate::interact::hand::set_held(c, hand, t);
                let r = apply_after_use_component_side_effects(c, hand, &stack_before_use);
                let now = crate::interact::hand::held(c, hand).clone();
                crate::interact::hand::set_held(c, hand, saved);
                Some(r.unwrap_or(now))
            }
            None => apply_after_use_component_side_effects(c, hand, &stack_before_use),
        };
        if let Some(stack) = replaced {
            return result.held_item_transformed_to(stack);
        }
        // heldItemTransformedTo(this): the same stack object; MultiPlayerGameMode.useItem only
        // replaces the hand when it is another object
        return result;
    }
    result
}

/// `Item.useOn(context)` itself (what `super.useOn(...)` calls): the `Item` class entry's `use_on`,
/// PASS when it has none (26.2 `Item.useOn` answers PASS; 26.3 applies block transformers).
pub(crate) fn item_use_on_default(c: &mut Client, hand: Hand, hit: &UseHit) -> IResult {
    match registered("Item").and_then(|i| i.use_on) {
        Some(f) => f(c, &UseOnCtx { hand, hit: *hit }),
        None => IResult::Pass,
    }
}

/// `Item.use(level, player, hand)` itself (what `super.use(...)` in a subclass calls): the `Item`
/// class entry (items/using.rs).
pub(crate) fn item_use_default(c: &mut Client, hand: Hand) -> IResult {
    match registered("Item").and_then(|i| i.use_) {
        Some(f) => f(c, hand),
        None => item_use_fallback(c, hand),
    }
}

/// `Item.use` before the `Item` class entry existed (kept for a table without it).
fn item_use_fallback(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    if stack.has(Kind::Consumable, v) {
        // Consumable.startConsuming: canConsume → startUsingItem → CONSUME (instant ones differ)
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    if stack.has(Kind::BlocksAttacks, v) || stack.has(Kind::KineticWeapon, v) {
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    IResult::Pass
}

/// `ItemStack.isSameItem(getItemInHand(hand), useItem)`. In Java `useItem` IS the hand's stack
/// object (re-taken every tick), so when that object was emptied in place (`split` by the drop
/// key, `shrink` by placing the last one) both sides are the same empty stack: `AIR.is(AIR)`,
/// true. Golem keeps a copy, so an in-place emptied stack (count 0, item kept) counts as the
/// same object; a stack replaced by the server is a different item (or `EMPTY`).
fn is_same_item_as_use_item(c: &Client, hand: Hand) -> bool {
    let held = crate::interact::hand::held(c, hand);
    let use_item = &c.interact.use_item;
    if held.count <= 0 && held.item == use_item.item && held.item > 0 {
        return true;
    }
    ItemStack::is_same_item(held, use_item)
}

/// `LivingEntity.updatingUsingItem()` (in `LivingEntity.tick`, before `aiStep`)
pub(crate) fn updating_using_item(c: &mut Client) {
    let Some(pl) = c.play.as_ref() else { return };
    if pl.player.is_using_item() {
        let hand = c.interact.using_item_hand;
        if is_same_item_as_use_item(c, hand) {
            c.interact.use_item = crate::interact::hand::held(c, hand).clone();
            // updateUsingItem: useItem.onUseTick(level, this, getUseItemRemainingTicks())
            let remaining = c.interact.use_item_remaining;
            let item = c.interact.use_item.item_or_air();
            if let Some(f) = resolved(c.v, item).on_use_tick {
                f(c, hand, remaining);
            }
            // --useItemRemaining; completeUsingItem only `if (!level.isClientSide())`
            c.interact.use_item_remaining -= 1;
        } else {
            stop_using_item(c);
        }
    }
}

/// `LivingEntity.completeUsingItem()` (entity event 9 for the local player)
pub(crate) fn complete_using_item(c: &mut Client) {
    let Some(pl) = c.play.as_ref() else { return };
    // if (!level.isClientSide() || isUsingItem())
    if !pl.player.is_using_item() {
        return;
    }
    let hand = c.interact.using_item_hand;
    // if (!useItem.equals(getItemInHand(hand))): identity; `useItem` is re-taken from the hand
    // every tick while it is the same item (updatingUsingItem)
    if !ItemStack::is_same_item(crate::interact::hand::held(c, hand), &c.interact.use_item) {
        release_using_item(c);
    } else if !c.interact.use_item.is_empty() {
        // useItem.finishUsingItem(level, this) on the stack in the hand
        let result = finish_using_item(c, hand);
        // if (result != useItem) setItemInHand(hand, result)
        if let Some(result) = result {
            crate::interact::hand::set_held(c, hand, result);
        }
        stop_using_item(c);
    }
}

/// `ItemStack.finishUsingItem(level, entity)` on the stack held in `hand`: `Item.finishUsingItem`
/// (`Consumable.onConsume`), then `applyAfterUseComponentSideEffects`. Returns the stack that
/// replaces the held one when it is another object.
fn finish_using_item(c: &mut Client, hand: Hand) -> Option<ItemStack> {
    let stack_before_use = crate::interact::hand::held(c, hand).clone();
    // Item.finishUsingItem (per class), then applyAfterUseComponentSideEffects
    let replaced = match resolved(c.v, stack_before_use.item_or_air()).finish_using_item {
        Some(f) => f(c, hand),
        None => item_finish_using_item(c, hand),
    };
    if let Some(r) = replaced {
        crate::interact::hand::set_held(c, hand, r);
    }
    apply_after_use_component_side_effects(c, hand, &stack_before_use)
}

/// `Item.finishUsingItem(itemStack, level, entity)` (the default):
/// `consumable != null ? consumable.onConsume(level, entity, stack) : stack`
pub(crate) fn item_finish_using_item(c: &mut Client, hand: Hand) -> Option<ItemStack> {
    let v = c.v;
    let stack_before_use = crate::interact::hand::held(c, hand).clone();
    // Item.finishUsingItem: consumable != null ? consumable.onConsume(level, entity, stack) : stack
    if stack_before_use.has(Kind::Consumable, v) {
        // ConsumableListener components: FoodProperties.onConsume → player.getFoodData().eat(food)
        if let Some(Value::Food(food)) = stack_before_use.get(Kind::Food, v) {
            if let Some(pl) = c.play.as_mut() {
                // FoodData.add(nutrition, saturation): foodLevel = clamp(nutrition + foodLevel, 0, 20)
                pl.player.food_level = (food.nutrition + pl.player.food_level).clamp(0, 20);
            }
        }
        // (potion / stew / ominous bottle listeners and onConsumeEffects act on the server)
        // stack.consume(1, user)
        consume(c, hand, 1);
    }
    None
}

/// `ItemStack.applyAfterUseComponentSideEffects(user, stackBeforeUsing)` on the stack in `hand`.
/// Returns a replacement stack when the use remainder replaces it.
pub(crate) fn apply_after_use_component_side_effects(c: &mut Client, hand: Hand, stack_before_using: &ItemStack) -> Option<ItemStack> {
    let v = c.v;
    let mut result = None;
    if let Some(Value::Stack(remainder)) = stack_before_using.get(Kind::UseRemainder, v) {
        // UseRemainder.convertIntoRemainder(result, countBefore, hasInfiniteMaterials, handleExtra)
        let used = crate::interact::hand::held(c, hand);
        if !has_infinite_materials(c) && used.count < stack_before_using.count {
            let remainder_stack = remainder.to_stack();
            if used.is_empty() {
                result = Some(remainder_stack);
            } else {
                // SEAM inventory: player.handleExtraItemsCreatedOnUse(remainder) adds it to the
                // inventory (or drops it); the server's slot update follows.
            }
        }
    }
    if let Some(Value::UseCooldown(cd)) = stack_before_using.get(Kind::UseCooldown, v) {
        // UseCooldown.apply: player.getCooldowns().addCooldown(stack, ticks()) with ticks = (int)(seconds * 20)
        let group = cd.cooldown_group.clone().unwrap_or_else(|| super::Cooldowns::group(stack_before_using, v));
        let ticks = (cd.seconds * 20.0f32) as i32;
        c.interact.cooldowns.add_cooldown(&group, ticks);
    }
    result
}

/// `itemStack.consume(amount, player)` on the stack held in `hand`: shrinks it unless the player
/// has infinite materials.
pub(crate) fn consume(c: &mut Client, hand: Hand, amount: i32) {
    if !has_infinite_materials(c) {
        crate::interact::hand::held_mut(c, hand).shrink(amount);
    }
}
