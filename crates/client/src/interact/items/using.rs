//! Batch "using" (ported from ref/src/26.2/net/minecraft/world/item): Item KnowledgeBookItem WritableBookItem WrittenBookItem InstrumentItem SpyglassItem CrossbowItem TridentItem BundleItem FireworkRocketItem.

use super::{consume, has_infinite_materials, item_in_tag, item_is, start_using_item, ItemClass};
use crate::client::Client;
use crate::entities::equipment::{slot, slot_id};
use crate::interact::hand::Hand;
use crate::interact::result::IResult;
use crate::interact::Cooldowns;
use golem_item::{HolderSet, Kind, Value};
use golem_math::mth;
use golem_proto::item::ItemStack;
use golem_proto::Version;

pub(super) const CLASSES: &[ItemClass] = &[
    ItemClass { name: "Item", use_on: Some(item_use_on), use_: Some(item_use), ..ItemClass::EMPTY },
    ItemClass { name: "KnowledgeBookItem", use_: Some(knowledge_book_use), ..ItemClass::EMPTY },
    ItemClass { name: "WritableBookItem", use_: Some(writable_book_use), ..ItemClass::EMPTY },
    ItemClass { name: "WrittenBookItem", use_: Some(written_book_use), ..ItemClass::EMPTY },
    ItemClass { name: "InstrumentItem", use_: Some(instrument_use), get_use_duration: Some(instrument_get_use_duration), ..ItemClass::EMPTY },
    ItemClass {
        name: "SpyglassItem",
        use_: Some(spyglass_use),
        get_use_duration: Some(spyglass_get_use_duration),
        finish_using_item: Some(spyglass_finish_using_item),
        release_using: Some(spyglass_release_using),
        ..ItemClass::EMPTY
    },
    ItemClass {
        name: "CrossbowItem",
        use_: Some(crossbow_use),
        get_use_duration: Some(use_duration_72000),
        release_using: Some(crossbow_release_using_entry),
        use_on_release: Some(crossbow_use_on_release),
        ..ItemClass::EMPTY
    },
    ItemClass { name: "TridentItem", use_: Some(trident_use), get_use_duration: Some(use_duration_72000), release_using: Some(trident_release_using_entry), ..ItemClass::EMPTY },
    ItemClass { name: "BundleItem", use_: Some(bundle_use), get_use_duration: Some(bundle_get_use_duration), on_use_tick: Some(bundle_on_use_tick), ..ItemClass::EMPTY },
    ItemClass { name: "FireworkRocketItem", use_: Some(firework_rocket_use), use_on: Some(firework_rocket_use_on), ..ItemClass::EMPTY },
];

// ───────────────────────────── shared helpers ─────────────────────────────

/// `ItemStack.getUseDuration` of a class that returns 72000 (`CrossbowItem`, `TridentItem`).
fn use_duration_72000(_stack: &ItemStack, _v: Version) -> i32 {
    72000
}

/// `Player.isFallFlying()` of the local player.
fn is_fall_flying(c: &Client) -> bool {
    c.play.as_ref().is_some_and(|pl| pl.player.is_fall_flying())
}

/// `ItemStack.nextDamageWillBreak()`: `isDamageableItem() && getDamageValue() >= getMaxDamage() - 1`
fn next_damage_will_break(stack: &ItemStack, v: Version) -> bool {
    stack.is_damageable_item(v) && stack.damage_value(v) >= stack.max_damage(v) - 1
}

/// `EnchantmentHelper.getTridentSpinAttackStrength(stack, player)`: the vanilla enchantments with a
/// `TRIDENT_SPIN_ATTACK_STRENGTH` effect are riptide only, `AddValue(LevelBasedValue.perLevel(1.5F,
/// 0.75F))` (same in 26.1.2 / 26.2 / 26.3). Enchantment ids are the server's (a synchronised
/// registry); assumes the vanilla enchantment definitions.
fn trident_spin_attack_strength(c: &Client, stack: &ItemStack) -> f32 {
    let Some(riptide) = c.registries.id_of("enchantment", "minecraft:riptide") else { return 0.0 };
    let level = stack.enchantment_level(riptide as i32, c.v);
    if level <= 0 {
        return 0.0;
    }
    0.0f32 + (1.5f32 + 0.75f32 * (level - 1) as f32)
}

/// `ProjectileWeaponItem.getProjectile(weapon)` is not empty (`CrossbowItem`'s supported
/// predicates: `ARROW_OR_FIREWORK` held, `ARROW_ONLY` in the inventory).
fn crossbow_has_projectile(c: &Client) -> bool {
    fn held(c: &Client, s: &ItemStack) -> bool {
        item_in_tag(c, s, "arrows") || item_is(c, s, "minecraft:firework_rocket")
    }
    fn all(c: &Client, s: &ItemStack) -> bool {
        item_in_tag(c, s, "arrows")
    }
    super::weapons::has_projectile(c, held, all)
}

/// `LocalPlayer.openItemGui(itemStack, hand)`: only a writable book (its content component)
/// opens the edit screen.
fn open_item_gui(c: &mut Client, hand: Hand) {
    let v = c.v;
    if crate::interact::hand::held(c, hand).has(Kind::WritableBookContent, v) {
        crate::inventory::screens::replace_unmodelled(c, "net.minecraft.client.gui.screens.inventory.BookEditScreen");
    }
}

/// `Inventory` index of an `EquipmentSlot` ordinal, in golem's inventory shim.
fn equipment_index(c: &Client, ordinal: i32) -> usize {
    match ordinal {
        slot::MAINHAND => crate::interact::hand::selected(c) as usize,
        slot::OFFHAND => crate::interact::hand::SLOT_OFFHAND as usize,
        slot::FEET..=slot::HEAD => 36 + (ordinal - slot::FEET) as usize,
        slot::BODY => 41,
        _ => 42, // SADDLE
    }
}

/// `EquipmentSlot` ordinal of an `Equippable.slot` id (`EquipmentSlot.id`).
fn ordinal_of_slot_id(id: i32) -> Option<i32> {
    (0..8).find(|&o| slot_id(o) == id)
}

/// `player.getInventory().add(stack)` (golem-menu's `Inventory.add`).
fn inventory_add(c: &mut Client, mut stack: ItemStack) -> bool {
    crate::interact::hand::inventory_add(c, &mut stack)
}

// ───────────────────────────── Item ─────────────────────────────

/// `Item.useOn(context)`, the root of every item's class chain. A block item takes its placement
/// (`BlockItem.useOn`, the default this entry replaces); otherwise PASS, except 26.3 where the
/// `block_transformer` component of an axe, shovel or hoe acts.
fn item_use_on(c: &mut Client, ctx: &super::UseOnCtx) -> IResult {
    // (block items never get here: `BlockItem` has its own `useOn`, registered in block_items.rs;
    // its 26.3 `super.useOn` call lands here on purpose)
    super::tools::item_block_transformer_use_on(c, ctx)
}

/// `Item.use(level, player, hand)` (the default for every item without its own `use`).
fn item_use(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    if let Some(Value::Consumable(consumable)) = stack.get(Kind::Consumable, v) {
        let consume_ticks = (consumable.consume_seconds * 20.0f32) as i32;
        return consumable_start_consuming(c, consume_ticks, hand);
    }
    if let Some(Value::Equippable(equippable)) = stack.get(Kind::Equippable, v) {
        if equippable.swappable {
            return equippable_swap_with_equipment_slot(c, hand, equippable.slot, equippable.allowed_entities.clone());
        }
    }
    if stack.has(Kind::BlocksAttacks, v) {
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    if stack.has(Kind::KineticWeapon, v) {
        // kineticWeapon.makeSound(player): client sound only
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    IResult::Pass
}

/// `Consumable.canConsume(user, stack)` for the local player.
fn consumable_can_consume(c: &Client, hand: Hand) -> bool {
    let v = c.v;
    let Some(Value::Food(food)) = crate::interact::hand::held(c, hand).get(Kind::Food, v) else { return true };
    // Player.canEat(canAlwaysEat): invulnerable || canAlwaysEat || foodData.needsFood() (food < 20)
    let Some(pl) = c.play.as_ref() else { return true };
    pl.player.abilities().invulnerable || food.can_always_eat || pl.player.food_level < 20
}

/// `Consumable.startConsuming(user, stack, hand)`
fn consumable_start_consuming(c: &mut Client, consume_ticks: i32, hand: Hand) -> IResult {
    if !consumable_can_consume(c, hand) {
        return IResult::Fail;
    }
    let consumes_over_time = consume_ticks > 0;
    if consumes_over_time {
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    // Consumable.onConsume(level, user, stack): the client's part is `stack.consume(1, user)`
    // (particles, sounds, stats, game events and the server-side effects are not modelled).
    consume(c, hand, 1);
    let result = crate::interact::hand::held(c, hand).clone();
    IResult::CONSUME.held_item_transformed_to(result)
}

/// `Equippable.canBeEquippedBy(type)` for the local player (`EntityType` `minecraft:player`).
fn equippable_can_be_equipped_by(c: &Client, allowed: &Option<HolderSet>) -> bool {
    let v = c.v;
    let Some(set) = allowed else { return true };
    let player = golem::data::get(v).entity_type_registry().id("minecraft:player");
    let Some(player) = player else { return false };
    match set {
        HolderSet::Tag(tag) => c.tags.contains(v, "entity_type", tag, player),
        HolderSet::Ids(ids) => ids.contains(&(player as i32)),
    }
}

/// `Equippable.swapWithEquipmentSlot(inHand, player)`
fn equippable_swap_with_equipment_slot(c: &mut Client, hand: Hand, slot_id_value: i32, allowed: Option<HolderSet>) -> IResult {
    let v = c.v;
    // player.canUseSlot(slot): LivingEntity returns true; no local player subclass overrides it.
    let Some(ordinal) = ordinal_of_slot_id(slot_id_value) else { return IResult::Pass };
    if !equippable_can_be_equipped_by(c, &allowed) {
        return IResult::Pass;
    }
    let equip = equipment_index(c, ordinal);
    let in_equipment_slot = crate::interact::hand::slot(c, equip as i32).clone();
    let creative = has_infinite_materials(c);
    // EnchantmentHelper.has(inEquipmentSlot, PREVENT_ARMOR_CHANGE)
    // SEAM enchantments: golem has no enchantment effect data; in vanilla the only
    // prevent_armor_change enchantment is binding_curse, which is checked here by id.
    let prevent_armor_change = !in_equipment_slot.is_empty()
        && golem::data::get(v).registry_id("enchantment", "minecraft:binding_curse").is_some_and(|id| in_equipment_slot.enchantment_level(id as i32, v) > 0);
    let in_hand = crate::interact::hand::held(c, hand).clone();
    if !((!prevent_armor_change || creative) && !ItemStack::is_same_item_same_components(&in_hand, &in_equipment_slot)) {
        return IResult::Fail;
    }
    // stats (awardStat) are server side for the item used count, and skipped on the client.
    if in_hand.count <= 1 {
        // swappedToHand = inEquipmentSlot.isEmpty() ? inHand : inEquipmentSlot.copyAndClear()
        let swapped_to_hand_copy = if in_equipment_slot.is_empty() {
            None
        } else {
            crate::interact::hand::inventory_mut(c).and_then(|i| i.get_mut(equip as i32)).map(|s| s.copy_and_clear())
        };
        // swappedToEquipment = creative ? inHand.copy() : inHand.copyAndClear()
        let swapped_to_equipment = if creative {
            crate::interact::hand::held(c, hand).copy()
        } else {
            crate::interact::hand::held_mut(c, hand).copy_and_clear()
        };
        // player.setItemSlot(slot, swappedToEquipment)
        crate::interact::hand::set_slot(c, equip as i32, swapped_to_equipment);
        // swappedToHand is the held stack itself when the equipment slot was empty
        let swapped_to_hand = match swapped_to_hand_copy {
            Some(s) => s,
            None => crate::interact::hand::held(c, hand).clone(),
        };
        return IResult::SUCCESS.held_item_transformed_to(swapped_to_hand);
    }
    // swappedToInventory = inEquipmentSlot.copyAndClear()
    let swapped_to_inventory = crate::interact::hand::inventory_mut(c).and_then(|i| i.get_mut(equip as i32)).map(|s| s.copy_and_clear()).unwrap_or_default();
    // swappedToEquipment = inHand.consumeAndReturn(1, player)
    let swapped_to_equipment = crate::interact::hand::held(c, hand).copy_with_count(1);
    consume(c, hand, 1);
    crate::interact::hand::set_slot(c, equip as i32, swapped_to_equipment);
    if !inventory_add(c, swapped_to_inventory) {
        // player.drop(swappedToInventory, false): not modelled (see inventory_add)
    }
    IResult::SUCCESS.held_item_transformed_to(crate::interact::hand::held(c, hand).clone())
}

// ───────────────────────────── KnowledgeBookItem ─────────────────────────────

/// `KnowledgeBookItem.use(level, player, hand)`
fn knowledge_book_use(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    // List<ResourceKey> recipeIds = itemStack.getOrDefault(RECIPES, List.of()), read before the shrink
    let has_recipes = match crate::interact::hand::held(c, hand).get(Kind::Recipes, v) {
        Some(Value::Nbt(golem::nbt::Tag::List(list))) => !list.is_empty(),
        _ => false,
    };
    // itemStack.consume(1, player): shrinks even when the book has no recipes
    consume(c, hand, 1);
    if !has_recipes {
        return IResult::Fail;
    }
    // Client side: the recipes are awarded by the server (the server-only block is skipped).
    IResult::SUCCESS
}

// ───────────────────────────── WritableBookItem / WrittenBookItem ─────────────────────────────

/// `WritableBookItem.use(level, player, hand)`
fn writable_book_use(c: &mut Client, hand: Hand) -> IResult {
    open_item_gui(c, hand);
    IResult::SUCCESS
}

/// `WrittenBookItem.use(level, player, hand)`
fn written_book_use(c: &mut Client, hand: Hand) -> IResult {
    open_item_gui(c, hand);
    IResult::SUCCESS
}

// ───────────────────────────── InstrumentItem ─────────────────────────────

/// `Instruments.register(..., 7.0F, 256.0F)`: every instrument vanilla registers (the eight goat
/// horns) has use duration 7.0 seconds.
// SEAM registry: golem's data has no instrument registry, and the get_use_duration hook gets no
// client to read the synced `minecraft:instrument` registry from. A holder given by id is taken as
// a goat horn (7.0); an inline `Holder::Direct` instrument uses its own duration.
const GOAT_HORN_DURATION: f32 = 7.0;

/// `InstrumentItem.getInstrument(stack).value().useDuration()` in seconds; `None` without the component.
fn instrument_use_duration(stack: &ItemStack, v: Version) -> Option<f32> {
    match stack.get(Kind::Instrument, v) {
        Some(Value::Instrument(golem_item::Holder::Direct(instrument))) => Some(instrument.use_duration),
        Some(Value::Instrument(golem_item::Holder::Ref(_))) => Some(GOAT_HORN_DURATION),
        _ => None,
    }
}

/// `InstrumentItem.use(level, player, hand)`
fn instrument_use(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    let Some(use_duration) = instrument_use_duration(&stack, v) else { return IResult::Fail };
    start_using_item(c, hand);
    // play(level, player, instrument): level.playSound and gameEvent are not modelled (client sound)
    // player.getCooldowns().addCooldown(itemStack, Mth.floor(useDuration * 20.0F))
    let cooldown = (use_duration * 20.0f32).floor() as i32;
    let group = Cooldowns::group(&stack, v);
    c.interact.cooldowns.add_cooldown(&group, cooldown);
    IResult::CONSUME
}

/// `InstrumentItem.getUseDuration(itemStack, user)`
fn instrument_get_use_duration(stack: &ItemStack, v: Version) -> i32 {
    instrument_use_duration(stack, v).map(|d| (d * 20.0f32).floor() as i32).unwrap_or(0)
}

// ───────────────────────────── SpyglassItem ─────────────────────────────

/// `SpyglassItem.USE_DURATION`
const SPYGLASS_USE_DURATION: i32 = 1200;

/// `SpyglassItem.use(level, player, hand)`
fn spyglass_use(c: &mut Client, hand: Hand) -> IResult {
    // player.playSound(SPYGLASS_USE): client sound only
    // ItemUtils.startUsingInstantly(level, player, hand)
    start_using_item(c, hand);
    IResult::CONSUME
}

/// `SpyglassItem.getUseDuration(itemStack, user)`
fn spyglass_get_use_duration(_stack: &ItemStack, _v: Version) -> i32 {
    SPYGLASS_USE_DURATION
}

/// `SpyglassItem.finishUsingItem(itemStack, level, entity)`: `stopUsing(entity)` (the stop
/// sound, client only); returns the same stack.
fn spyglass_finish_using_item(_c: &mut Client, _hand: Hand) -> Option<ItemStack> {
    None
}

/// `SpyglassItem.releaseUsing(itemStack, level, entity, remainingTime)`
fn spyglass_release_using(_c: &mut Client, _hand: Hand, _remaining_time: i32) -> bool {
    // stopUsing(entity): client sound only
    true
}

// ───────────────────────────── CrossbowItem ─────────────────────────────

/// `CrossbowItem.getChargeDuration(crossbow, user)`:
/// `Mth.floor(EnchantmentHelper.modifyCrossbowChargingTime(crossbow, user, 1.25F) * 20.0F)`
// SEAM enchantments: Quick Charge (modifyCrossbowChargingTime) is not modelled; 1.25 is exact
// for an un-enchanted crossbow.
fn crossbow_charge_duration(_stack: &ItemStack) -> i32 {
    (1.25f32 * 20.0f32).floor() as i32
}

/// `CrossbowItem.use(level, player, hand)`
fn crossbow_use(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    // chargedProjectiles != null && !chargedProjectiles.isEmpty(): performShooting is server side
    // (`level instanceof ServerLevel`), so the client only reports the use.
    let charged = match stack.get(Kind::ChargedProjectiles, v) {
        Some(Value::Stacks(list)) => !list.is_empty(),
        _ => false,
    };
    if charged {
        return IResult::CONSUME;
    }
    if crossbow_has_projectile(c) {
        // startSoundPlayed / midLoadSoundPlayed = false: client sound state, not modelled
        start_using_item(c, hand);
        return IResult::CONSUME;
    }
    IResult::Fail
}

/// `CrossbowItem.releaseUsing` on the stack in `hand`.
fn crossbow_release_using_entry(c: &mut Client, hand: Hand, remaining_time: i32) -> bool {
    let stack = crate::interact::hand::held(c, hand).clone();
    crossbow_release_using(c, &stack, remaining_time)
}

/// `CrossbowItem.useOnRelease(itemStack)`: `itemStack.is(this)` (the stack being used is this
/// crossbow's item).
fn crossbow_use_on_release(stack: &ItemStack, v: Version) -> bool {
    let d = golem::data::get(v);
    !stack.is_empty() && d.class_is(d.item(stack.item as u32).class, "CrossbowItem")
}

/// `CrossbowItem.releaseUsing(itemStack, level, entity, remainingTime)`
fn crossbow_release_using(c: &Client, stack: &ItemStack, remaining_time: i32) -> bool {
    let v = c.v;
    let time_held = use_duration_72000(stack, v) - remaining_time;
    // getPowerForTime(timeHeld, stack, holder) >= 1.0F && isCharged(stack)
    let charge = crossbow_charge_duration(stack);
    let pow = (time_held as f32 / charge as f32).min(1.0);
    let charged = match stack.get(Kind::ChargedProjectiles, v) {
        Some(Value::Stacks(list)) => !list.is_empty(),
        _ => false,
    };
    pow >= 1.0 && charged
}

// ───────────────────────────── TridentItem ─────────────────────────────

/// `TridentItem.use(level, player, hand)`
fn trident_use(c: &mut Client, hand: Hand) -> IResult {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    if next_damage_will_break(&stack, v) {
        return IResult::Fail;
    }
    // EnchantmentHelper.getTridentSpinAttackStrength(itemInHand, player) > 0 && !isInWaterOrRain()
    if trident_spin_attack_strength(c, &stack) > 0.0 && !is_in_water_or_rain(c) {
        return IResult::Fail;
    }
    start_using_item(c, hand);
    IResult::CONSUME
}

/// `TridentItem.releaseUsing` on the stack in `hand`.
fn trident_release_using_entry(c: &mut Client, hand: Hand, remaining_time: i32) -> bool {
    let stack = crate::interact::hand::held(c, hand).clone();
    trident_release_using(c, &stack, remaining_time)
}

/// `Entity.isInWaterOrRain()` of the local player (`isInRain`: `weather.rs`).
fn is_in_water_or_rain(c: &Client) -> bool {
    c.play.as_ref().is_some_and(|pl| pl.player.is_in_water()) || crate::interact::weather::local_player_is_in_rain(c)
}

/// `TridentItem.releaseUsing(itemStack, level, entity, remainingTime)` (client part)
fn trident_release_using(c: &mut Client, stack: &ItemStack, remaining_time: i32) -> bool {
    let v = c.v;
    // a non-player entity returns false; the local entity is a Player
    let time_held = use_duration_72000(stack, v) - remaining_time;
    if time_held < 10 {
        return false;
    }
    let riptide_strength = trident_spin_attack_strength(c, stack);
    let is_passenger = c.play.as_ref().is_some_and(|pl| pl.player.is_passenger());
    if !(riptide_strength > 0.0) || is_in_water_or_rain(c) && !is_passenger {
        if next_damage_will_break(stack, v) {
            return false;
        }
        // sound, awardStat and hurtWithoutBreaking / the thrown trident are server side
        if riptide_strength > 0.0 {
            let Some(pl) = c.play.as_mut() else { return true };
            let y_rot = pl.player.get_y_rot();
            let x_rot = pl.player.get_x_rot();
            const D2R: f32 = (std::f64::consts::PI / 180.0) as f32;
            let mut xd = -mth::sinf(y_rot * D2R) * mth::cosf(x_rot * D2R);
            let mut yd = -mth::sinf(x_rot * D2R);
            let mut zd = mth::cosf(y_rot * D2R) * mth::cosf(x_rot * D2R);
            let dist = mth::sqrt(xd * xd + yd * yd + zd * zd);
            xd *= riptide_strength / dist;
            yd *= riptide_strength / dist;
            zd *= riptide_strength / dist;
            pl.player.push(xd as f64, yd as f64, zd as f64);
            // startAutoSpinAttack(20, 8.0F, itemStack)
            pl.player.start_auto_spin_attack(20);
            if pl.player.on_ground() {
                let world = crate::entities::world::EntityWorld {
                    base: crate::simworld::SimWorld { level: &pl.level, table: c.tags.state_table(c.v), border: &pl.border, block_shapes: Some(&c.interact.block_entities.shapes) },
                    st: &c.entities,
                    source: c.entities.player,
                };
                pl.player.move_self(&world, golem_math::Vec3::new(0.0, 1.1999999f32 as f64, 0.0));
            }
            return true;
        }
        return false;
    }
    false
}

// ───────────────────────────── BundleItem ─────────────────────────────

/// `BundleItem.onUseTick(level, entity, itemStack, ticksRemaining)`
fn bundle_on_use_tick(c: &mut Client, hand: Hand, ticks_remaining: i32) {
    let v = c.v;
    let use_duration = super::get_use_duration(crate::interact::hand::held(c, hand), v);
    let is_first_tick = ticks_remaining == use_duration;
    if is_first_tick || ticks_remaining < use_duration - 10 && ticks_remaining % 2 == 0 {
        bundle_drop_content(c, hand);
    }
}

/// `BundleItem.dropContent(level, player, itemStack)` → `dropContent(bundle, player)`: the client
/// takes one item out of the bundle's contents (`removeOneItemFromBundle`, which sets the
/// component on the held stack) and `player.drop(removed, true)` (a swing on the client).
fn bundle_drop_content(c: &mut Client, hand: Hand) {
    let v = c.v;
    let stack = crate::interact::hand::held(c, hand).clone();
    let Some(Value::Stacks(items)) = stack.get(Kind::BundleContents, v) else { return };
    if items.is_empty() {
        return;
    }
    let mut contents = golem_menu::bundle::Mutable::of(items, golem_menu::bundle::selected(&stack), v);
    let Ok(Some(removed)) = contents.remove_one(v) else { return };
    let Ok((value, selected)) = contents.to_immutable() else { return };
    let held = crate::interact::hand::held_mut(c, hand);
    held.set(Kind::BundleContents, value, v);
    golem_menu::bundle::set_selected(held, selected);
    super::player_drop(c, &removed);
}

/// `BundleItem.use(level, player, hand)`
fn bundle_use(c: &mut Client, hand: Hand) -> IResult {
    start_using_item(c, hand);
    IResult::SUCCESS
}

/// `BundleItem.getUseDuration(itemStack, entity)`
fn bundle_get_use_duration(_stack: &ItemStack, _v: Version) -> i32 {
    200
}

// ───────────────────────────── FireworkRocketItem ─────────────────────────────

/// `FireworkRocketItem.useOn(context)`
fn firework_rocket_use_on(c: &mut Client, _ctx: &super::UseOnCtx) -> IResult {
    if is_fall_flying(c) {
        return IResult::Pass;
    }
    // The spawn and the shrink are server side (`level instanceof ServerLevel`).
    IResult::SUCCESS
}

/// `FireworkRocketItem.use(level, player, hand)`
fn firework_rocket_use(c: &mut Client, _hand: Hand) -> IResult {
    if is_fall_flying(c) {
        // The boost (spawnProjectile, consume, stat) is server side.
        return IResult::SUCCESS;
    }
    IResult::Pass
}
