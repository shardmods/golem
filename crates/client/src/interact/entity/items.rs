//! The item side of right-clicking a living entity: `ItemStack.interactLivingEntity`
//! (`Equippable.equipOnTarget`, then `Item.interactLivingEntity` of the item's class:
//! `NameTagItem`, `DyeItem`), and the equipment rules it asks the entity
//! (`isEquippableInSlot`, `canUseSlot`, shearing equipment).

use super::{slot, T, U};
use crate::interact::result::IResult;
use golem_item::{Kind, Value};
use golem_proto::item::ItemStack;

/// `EquipmentSlot` ordinal → `EquipmentSlot.id` (`Equippable.slot` is written as the id).
fn slot_id(ordinal: i32) -> i32 {
    crate::entities::equipment::slot_id(ordinal)
}

/// `EquipmentSlot.id` → ordinal.
fn slot_ordinal(id: i32) -> i32 {
    (0..8).find(|o| slot_id(*o) == id).unwrap_or(0)
}

/// The `EQUIPPABLE` component: (slot ordinal, equipOnInteract, canBeSheared, allowed entities).
fn equippable(u: &U, s: &ItemStack) -> Option<(i32, bool, bool, Option<golem_item::HolderSet>)> {
    if s.is_empty() {
        return None;
    }
    match s.get(Kind::Equippable, u.v()) {
        Some(Value::Equippable(eq)) => Some((slot_ordinal(eq.slot), eq.equip_on_interact, eq.can_be_sheared, eq.allowed_entities.clone())),
        _ => None,
    }
}

/// `ItemStack.interactLivingEntity(player, target, hand)` on the stack the code holds.
pub(super) fn interact_living_entity(u: &mut U, t: &T) -> IResult {
    let stack = u.stack().clone();
    if let Some((slot, true, _, _)) = equippable(u, &stack) {
        let r = equip_on_target(u, t, &stack, slot);
        if r != IResult::Pass {
            return r;
        }
    }
    if u.item_instance_of(&stack, "NameTagItem") {
        return name_tag(u, t, &stack);
    }
    if u.item_instance_of(&stack, "DyeItem") {
        return dye(u, t, &stack);
    }
    IResult::Pass
}

/// `Equippable.equipOnTarget(player, target, itemStack)`: the server equips it.
fn equip_on_target(u: &mut U, t: &T, s: &ItemStack, slot: i32) -> IResult {
    if is_equippable_in_slot(u, t, s, slot) && !t.has_item_in_slot(slot) && t.alive {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `NameTagItem.interactLivingEntity`: a named tag on a type that can be saved (every living
/// type but players); the server names the entity and takes the tag.
fn name_tag(u: &mut U, t: &T, s: &ItemStack) -> IResult {
    let named = s.get(Kind::CustomName, u.v()).is_some();
    if named && !t.is("Player") {
        IResult::SUCCESS
    } else {
        IResult::Pass
    }
}

/// `DyeItem.interactLivingEntity`: a sheep that is not sheared and has another colour.
fn dye(u: &mut U, t: &T, s: &ItemStack) -> IResult {
    if t.is("Sheep") && t.alive {
        let wool = t.byte("Sheep", "DATA_WOOL_ID");
        let sheared = wool & 16 != 0;
        if !sheared {
            if let Some(color) = dye_color(u, s) {
                if (wool & 15) as i32 != color {
                    // the server recolours the sheep and takes the dye
                    return IResult::SUCCESS;
                }
            }
        }
    }
    IResult::Pass
}

/// `itemStack.get(DataComponents.DYE)` as a `DyeColor` id.
pub(super) fn dye_color(u: &U, s: &ItemStack) -> Option<i32> {
    if s.is_empty() {
        return None;
    }
    match s.get(Kind::Dye, u.v()) {
        Some(Value::Id(c) | Value::Int(c)) => Some(*c),
        _ => None,
    }
}

/// `LivingEntity.isEquippableInSlot(itemStack, slot)` (ordinal; `SulfurCube`: its body takes
/// swallowable items).
pub(super) fn is_equippable_in_slot(u: &U, t: &T, s: &ItemStack, slot: i32) -> bool {
    if t.is("SulfurCube") && slot == slot::BODY {
        return u.in_tag(s, "sulfur_cube_swallowable");
    }
    match equippable(u, s) {
        None => slot == slot::MAINHAND && can_use_slot(t, slot::MAINHAND),
        Some((eq_slot, _, _, allowed)) => slot == eq_slot && can_use_slot(t, eq_slot) && can_be_equipped_by(u, t, &allowed),
    }
}

/// `Equippable.canBeEquippedBy(entityType)`
fn can_be_equipped_by(u: &U, t: &T, allowed: &Option<golem_item::HolderSet>) -> bool {
    match allowed {
        None => true,
        Some(golem_item::HolderSet::Tag(tag)) => u.c.tags.contains(u.v(), "entity_type", tag, t.type_id as u32),
        Some(golem_item::HolderSet::Ids(ids)) => ids.contains(&t.type_id),
    }
}

/// `LivingEntity.canUseSlot(slot)` and its overrides along the chain.
pub(super) fn can_use_slot(t: &T, slot: i32) -> bool {
    for class in &t.info.classes {
        match *class {
            "Pig" | "Strider" if slot == slot::SADDLE => return t.alive && !t.is_baby(),
            "HappyGhast" | "SulfurCube" if slot == slot::BODY => return t.alive && !t.is_baby(),
            "AbstractNautilus" if slot == slot::SADDLE || slot == slot::BODY => return t.alive && !t.is_baby() && t.is_tame(),
            "Horse" | "SkeletonHorse" | "ZombieHorse" | "Llama" => return true,
            "AbstractHorse" if slot == slot::SADDLE => return t.alive && !t.is_baby() && t.is_tamed(),
            "ArmorStand" => {
                // isDisabled(slot): disabledSlots is not synced (0); hands need the arms shown
                let show_arms = t.byte("ArmorStand", "DATA_CLIENT_FLAGS") & 4 != 0;
                let hand = slot == slot::MAINHAND || slot == slot::OFFHAND;
                return slot != slot::BODY && slot != slot::SADDLE && !(hand && !show_arms);
            }
            _ => {}
        }
    }
    true
}

/// `Mob.hasValidEquippableItemForSlot(slot)` (`isSaddled` / `isWearingBodyArmor`)
pub(super) fn has_valid_equippable_item_for_slot(u: &U, t: &T, slot: i32) -> bool {
    t.has_item_in_slot(slot) && is_equippable_in_slot(u, t, t.item_by_slot(slot), slot)
}

/// `Mob.isSaddled()`
pub(super) fn is_saddled(u: &U, t: &T) -> bool {
    has_valid_equippable_item_for_slot(u, t, slot::SADDLE)
}

/// `Mob.canShearEquipment(player)` (`Wolf`: only its owner)
pub(super) fn can_shear_equipment(u: &U, t: &T) -> bool {
    if t.is("Wolf") {
        return t.is_owned_by(&u.pl);
    }
    !t.is_vehicle()
}

/// `Mob.attemptToShearEquipment(player, hand, heldItem)`: some equipment slot (in
/// `EquipmentSlot.VALUES` order) holds a shearable item not cursed with binding (creative
/// players may shear those too). Taking it off happens on the server.
pub(super) fn attempt_to_shear_equipment(u: &mut U, t: &T) -> bool {
    let binding = golem::data::get(u.v()).registry_id("enchantment", "minecraft:binding_curse").map(|i| i as i32);
    for slot in 0..8 {
        let s = t.item_by_slot(slot);
        if let Some((_, _, true, _)) = equippable(u, s) {
            // EnchantmentHelper.has(itemStack, PREVENT_ARMOR_CHANGE): curse of binding
            let prevented = binding.is_some_and(|b| s.enchantment_level(b, u.v()) > 0);
            if !prevented || u.pl.creative {
                return true;
            }
        }
    }
    false
}

/// `itemStack.isValidRepairItem(repairItem)`: the `REPAIRABLE` component lists it.
pub(super) fn is_valid_repair_item(u: &U, s: &ItemStack, repair: &ItemStack) -> bool {
    if repair.is_empty() {
        return false;
    }
    match s.get(Kind::Repairable, u.v()) {
        Some(Value::HolderSet(golem_item::HolderSet::Tag(tag))) => u.in_tag(repair, tag),
        Some(Value::HolderSet(golem_item::HolderSet::Ids(ids))) => ids.contains(&repair.item),
        _ => false,
    }
}

/// `SuspiciousEffectHolder.tryGet(item) != null`: a block item whose block is a flower (or the
/// item itself holds effects).
pub(super) fn is_suspicious_effect_holder(u: &U, s: &ItemStack) -> bool {
    block_class_is(u, s, &["FlowerBlock", "FlowerBedBlock"]) || u.item_instance_of(s, "SuspiciousEffectHolder")
}

/// `heldItem.getItem() instanceof BlockItem blockItem && blockItem.getBlock() instanceof FlowerBlock
/// flower && flower.getBeeInteractionEffect() != null` (wither rose, eyeblossoms).
pub(super) fn flower_with_bee_effect(u: &U, s: &ItemStack) -> bool {
    block_class_is(u, s, &["WitherRoseBlock", "EyeblossomBlock"])
}

/// The held block item's block is an instance of one of `classes`.
fn block_class_is(u: &U, s: &ItemStack, classes: &[&str]) -> bool {
    if s.is_empty() || !u.item_instance_of(s, "BlockItem") {
        return false;
    }
    let d = golem::data::get(u.v());
    let Some(b) = d.item(s.item as u32).block else { return false };
    let mut cl = Some(d.block(b).class);
    while let Some(k) = cl {
        if classes.contains(&d.class_name(k)) {
            return true;
        }
        cl = d.class_parent(k);
    }
    false
}
