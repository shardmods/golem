//! Ranged and melee weapons (ref/src/26.2/net/minecraft/world/item/{BowItem,ProjectileWeaponItem}.java).

use super::{has_infinite_materials, item_in_tag, start_using_item, ItemClass};
use crate::client::Client;
use crate::interact::hand::Hand;
use crate::interact::result::IResult;
use golem_proto::item::ItemStack;
use golem_proto::Version;

pub(super) const CLASSES: &[ItemClass] = &[ItemClass { name: "BowItem", use_: Some(bow_use), get_use_duration: Some(use_duration_72000), release_using: Some(bow_release_using), ..ItemClass::EMPTY }];

/// `BowItem.releaseUsing(itemStack, level, entity, remainingTime)`: the arrow is drawn
/// (`draw` takes no ammo on the client) and shot on the server; the client only answers
/// whether the shot happened.
fn bow_release_using(c: &mut Client, hand: Hand, remaining_time: i32) -> bool {
    // player.getProjectile(itemStack).isEmpty() → false
    if !has_projectile(c, arrow_only, arrow_only) {
        return false;
    }
    let stack = crate::interact::hand::held(c, hand).clone();
    let time_held = use_duration_72000(&stack, c.v) - remaining_time;
    // getPowerForTime(timeHeld): pow = timeHeld / 20; pow = (pow * pow + pow * 2) / 3; min 1
    let mut pow = time_held as f32 / 20.0f32;
    pow = (pow * pow + pow * 2.0f32) / 3.0f32;
    if pow > 1.0 {
        pow = 1.0;
    }
    (pow as f64) >= 0.1
}

/// `getUseDuration` = 72000 (BowItem, TridentItem, ...)
pub(super) fn use_duration_72000(_stack: &ItemStack, _v: Version) -> i32 {
    72000
}

/// `ProjectileWeaponItem.ARROW_ONLY`: `itemStack.is(ItemTags.ARROWS)`
pub(super) fn arrow_only(c: &Client, stack: &ItemStack) -> bool {
    item_in_tag(c, stack, "arrows")
}

/// `Player.getProjectile(heldWeapon)` is not empty, for a weapon whose
/// `getSupportedHeldProjectiles` / `getAllSupportedProjectiles` are `held` / `all`.
pub(super) fn has_projectile(c: &Client, held: fn(&Client, &ItemStack) -> bool, all: fn(&Client, &ItemStack) -> bool) -> bool {
    // ProjectileWeaponItem.getHeldProjectile(player, supported): off hand, then main hand
    if held(c, crate::interact::hand::held(c, Hand::Off)) || held(c, crate::interact::hand::held(c, Hand::Main)) {
        return true;
    }
    // every inventory slot (Inventory.getContainerSize: 36 + equipment)
    if (0..golem_menu::Inventory::SIZE).any(|i| all(c, crate::interact::hand::slot(c, i))) {
        return true;
    }
    has_infinite_materials(c)
}

/// `BowItem.use(level, player, hand)`
fn bow_use(c: &mut Client, hand: Hand) -> IResult {
    let found_projectile = has_projectile(c, arrow_only, arrow_only);
    if !has_infinite_materials(c) && !found_projectile {
        return IResult::Fail;
    }
    start_using_item(c, hand);
    IResult::CONSUME
}
