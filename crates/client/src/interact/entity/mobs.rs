//! The per-class overrides of `Entity.interact` and `Mob.mobInteract`, client side only, keyed by
//! the Java simple class name. `super.interact(...)` / `super.mobInteract(...)` continue along the
//! entity's class chain from the next class (`interact_from` / `mob_interact_from` with `k + 1`).
//!
//! Left out on purpose (the server does it, or it only changes what the client shows): sounds,
//! particles, game events, `setPersistenceRequired`, taming / breeding / AI state, and entity
//! state changes that nothing on the client reads back before the next server update.

use super::items;
use super::{entity_interact, interact_from, mob_interact_entry, mob_interact_from, slot, T, U};
use crate::interact::hand::Hand;
use crate::interact::result::IResult;
use golem_proto::Version;

/// `<class>.interact(player, hand, location)`; `None`: the class does not override it.
pub(super) fn interact(class: &str, u: &mut U, t: &T, k: usize) -> Option<IResult> {
    let sup = |u: &mut U| interact_from(u, t, k + 1);
    Some(match class {
        "Entity" => entity_interact(u, t),
        "Mob" => mob_interact_entry(u, t, k),
        // Interaction.interact: the client answers from the synced response flag
        "Interaction" => {
            if t.flag("Interaction", "DATA_RESPONSE_ID") {
                IResult::SUCCESS
            } else {
                IResult::CONSUME
            }
        }
        "AbstractBoat" => {
            let r = sup(u);
            if r != IResult::Pass {
                return Some(r);
            }
            // !level.isClientSide() && !player.startRiding(this): server only
            if u.pl.secondary_use || !(t.boat_out_of_control < 60.0) {
                IResult::Pass
            } else {
                IResult::SUCCESS
            }
        }
        "AbstractChestBoat" => {
            let r = sup(u);
            if r != IResult::Pass {
                return Some(r);
            }
            if boat_can_add_passenger(t) && !u.pl.secondary_use {
                return Some(IResult::Pass);
            }
            // interactWithContainerVehicle: player.openMenu(this) (nothing on the client)
            IResult::SUCCESS
        }
        // ContainerEntity.interactWithContainerVehicle: openMenu, SUCCESS
        "AbstractMinecartContainer" | "MinecartChest" => IResult::SUCCESS,
        "Minecart" => {
            if u.pl.secondary_use || t.is_vehicle() {
                IResult::Pass
            } else if u.v() >= Version::V26_3 {
                IResult::CONSUME
            } else {
                IResult::SUCCESS
            }
        }
        "MinecartCommandBlock" => {
            if !crate::interact::destroy::can_use_game_master_blocks(u.c) {
                return Some(IResult::Pass);
            }
            // player.openMinecartCommandBlock(this): the edit screen
            IResult::SUCCESS
        }
        "MinecartFurnace" => {
            // addFuel(player.position(), itemStack): fuel item and room for it (the client's fuel
            // counter starts at 0 and is not synced)
            if u.in_tag(u.held(), "furnace_minecart_fuel") {
                u.consume(1);
            }
            IResult::SUCCESS
        }
        "ArmorStand" => {
            if t.byte("ArmorStand", "DATA_CLIENT_FLAGS") & 16 != 0 || u.is(u.held(), "name_tag") {
                return Some(sup(u));
            }
            // (player.isSpectator(): never reached, interactOn answers spectators first)
            IResult::SUCCESS_SERVER
        }
        "ItemFrame" => {
            // `fixed` is not synced: false on the client
            let frame_has_item = !t.item_data("ItemFrame", "DATA_ITEM").is_empty();
            let has_held_item = !u.held().is_empty();
            if !frame_has_item && !has_held_item {
                IResult::Pass
            } else {
                IResult::SUCCESS
            }
        }
        "LeashFenceKnotEntity" => IResult::SUCCESS,
        // setPersistenceRequired(); super.interact(...)
        "CamelHusk" | "ZombieHorse" | "AbstractNautilus" => sup(u),
        "Cushion" => {
            if u.pl.secondary_use || t.is_vehicle() {
                IResult::Pass
            } else {
                IResult::CONSUME
            }
        }
        _ => return None,
    })
}

/// `AbstractBoat.canAddPassenger(player)` (`isEyeInFluid(WATER)` is not modelled: false).
fn boat_can_add_passenger(t: &T) -> bool {
    // getMaxPassengers(): AbstractChestBoat 1, AbstractBoat 2
    let max = if t.is("AbstractChestBoat") { 1 } else { 2 };
    t.passengers.len() < max
}

/// `Animal.isFood(stack)` and the other `isFood` overrides along the chain.
pub(super) fn is_food(u: &U, t: &T, s: &golem_proto::item::ItemStack) -> bool {
    for class in &t.info.classes {
        let tag = match *class {
            "Strider" => "strider_food",
            "Hoglin" => "hoglin_food",
            "Pig" => "pig_food",
            "Fox" => "fox_food",
            "HappyGhast" => "happy_ghast_food",
            "Sheep" => "sheep_food",
            "Rabbit" => "rabbit_food",
            "Sniffer" => "sniffer_food",
            "Cat" => "cat_food",
            "Ocelot" => "ocelot_food",
            "PolarBear" | "Parrot" => return false,
            "AbstractCow" => "cow_food",
            "Bee" => "bee_food",
            "Axolotl" => "axolotl_food",
            "Camel" => "camel_food",
            "CamelHusk" => "camel_husk_food",
            "AbstractNautilus" => {
                if !t.is_tame() && !t.is_baby() {
                    "nautilus_taming_items"
                } else {
                    "nautilus_food"
                }
            }
            "Turtle" => "turtle_food",
            "Armadillo" => "armadillo_food",
            "Chicken" => "chicken_food",
            "Wolf" => "wolf_food",
            "Frog" | "Tadpole" => "frog_food",
            "Goat" => "goat_food",
            "Panda" => "panda_food",
            "Llama" => "llama_food",
            "ZombieHorse" => "zombie_horse_food",
            "AbstractHorse" => "horse_food",
            "SulfurCube" => "sulfur_cube_food",
            _ => continue,
        };
        return u.in_tag(s, tag);
    }
    false
}

/// `<class>.mobInteract(player, hand)`; `None`: the class does not override it.
pub(super) fn mob_interact(class: &str, u: &mut U, t: &T, k: usize) -> Option<IResult> {
    let sup = |u: &mut U| mob_interact_from(u, t, k + 1);
    Some(match class {
        "Mob" => IResult::Pass,
        "AgeableMob" => {
            if can_use_golden_dandelion(u, t, t.is_baby()) {
                // setAgeLocked(...): toggles AGE_LOCKED (entity state), consumes one
                u.consume(1);
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "Animal" => {
            if is_food(u, t, &u.held().clone()) {
                // the breeding branch needs a ServerPlayer
                if t.can_age_up() {
                    use_player_item(u, t);
                    return Some(IResult::SUCCESS);
                }
                return Some(IResult::CONSUME);
            }
            sup(u)
        }
        "Pig" | "Strider" => {
            let has_food = is_food(u, t, &u.held().clone());
            if !has_food && items::is_saddled(u, t) && !t.is_vehicle() && !u.pl.secondary_use {
                return Some(IResult::SUCCESS);
            }
            let r = sup(u);
            if !r.consumes_action() {
                let s = u.held().clone();
                return Some(if items::is_equippable_in_slot(u, t, &s, slot::SADDLE) { items::interact_living_entity(u, t) } else { IResult::Pass });
            }
            r
        }
        "HappyGhast" => {
            if t.is_baby() {
                return Some(sup(u));
            }
            if !u.held().is_empty() {
                let r = items::interact_living_entity(u, t);
                if r.consumes_action() {
                    return Some(r);
                }
            }
            if items::has_valid_equippable_item_for_slot(u, t, slot::BODY) && !u.pl.secondary_use {
                // doPlayerRide: server only
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "Sheep" => {
            if u.is(u.held(), "shears") {
                // shearing happens on the server
                IResult::CONSUME
            } else {
                sup(u)
            }
        }
        "AbstractFish" | "Axolotl" => {
            // Bucketable.bucketMobPickup(...).orElse(super.mobInteract(...)): both are evaluated
            let pickup = bucket_mob_pickup(u, t);
            let r = sup(u);
            pickup.unwrap_or(r)
        }
        "Sniffer" | "Hoglin" => sup(u),
        "CopperGolem" => {
            if u.held().is_empty() && !t.item_by_slot(slot::MAINHAND).is_empty() {
                // BehaviorUtils.throwItem; setItemInHand(MAIN_HAND, EMPTY)
                return Some(IResult::SUCCESS);
            }
            // readyForShearing(): the antenna slot (SADDLE) holds an item of shearable_from_copper_golem
            let ready = u.in_tag(t.item_by_slot(slot::SADDLE), "shearable_from_copper_golem") && (u.v() != Version::V26_1 || t.alive);
            if u.is(u.held(), "shears") && ready {
                return Some(IResult::SUCCESS);
            }
            IResult::Pass
        }
        "IronGolem" => {
            if !u.is(u.held(), "iron_ingot") {
                return Some(IResult::Pass);
            }
            // heal(25.0F): setHealth(health + 25) clamped to the maximum, when alive
            let before = t.health;
            let after = if before > 0.0 { (before + 25.0).clamp(0.0, t.max_health) } else { before };
            if after == before {
                return Some(IResult::Pass);
            }
            u.consume(1);
            IResult::SUCCESS
        }
        "SnowGolem" => {
            // DATA_PUMPKIN_ID is defined as 16 (with pumpkin)
            let has_pumpkin = t.byte_or("SnowGolem", "DATA_PUMPKIN_ID", 16) & 16 != 0;
            if u.is(u.held(), "shears") && has_pumpkin && (u.v() != Version::V26_1 || t.alive) {
                IResult::SUCCESS
            } else {
                IResult::Pass
            }
        }
        "Cat" => {
            let held = u.held().clone();
            if t.is_tame() {
                if t.is_owned_by(&u.pl) {
                    if u.in_tag(&held, "cat_collar_dyes") {
                        let color = items::dye_color(u, &held);
                        if color.is_some() && color != Some(t.int("Cat", "DATA_COLLAR_COLOR", 14)) {
                            return Some(IResult::SUCCESS);
                        }
                    } else if is_food(u, t, &held) && t.health < t.max_health {
                        return Some(IResult::SUCCESS);
                    }
                    let parent = sup(u);
                    if !parent.consumes_action() {
                        // setOrderedToSit(!isOrderedToSit())
                        return Some(IResult::SUCCESS);
                    }
                    return Some(parent);
                }
            } else if is_food(u, t, &held) {
                return Some(IResult::SUCCESS);
            }
            sup(u)
        }
        "Ocelot" => {
            // (temptGoal == null on the client) && !isTrusting() && isFood && distanceToSqr < 9
            let trusting = t.flag("Ocelot", "DATA_TRUSTING");
            let d = u.pl.position.distance_to_sqr(t.position);
            if !trusting && is_food(u, t, &u.held().clone()) && d < 9.0 {
                use_player_item(u, t);
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "AbstractCow" => {
            if u.is(u.held(), "bucket") && !t.is_baby() {
                let milk = u.new_stack("milk_bucket");
                u.set_filled_result(milk, true);
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "MushroomCow" => {
            let held = u.held().clone();
            if u.is(&held, "bowl") && !t.is_baby() {
                // stewEffects is not synced: a plain mushroom stew
                let stew = u.new_stack("mushroom_stew");
                u.set_filled_result(stew, false);
                IResult::SUCCESS
            } else if u.is(&held, "shears") && !t.is_baby() {
                IResult::SUCCESS
            } else if t.int("MushroomCow", "DATA_TYPE", 0) == 1 && !t.is_baby() {
                // BROWN: feeding a suspicious-effect flower
                if !items::is_suspicious_effect_holder(u, &held) {
                    return Some(sup(u));
                }
                // the client's stewEffects is null until it is fed once: consume
                u.consume(1);
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "Allay" => {
            let interaction = u.held().clone();
            let allay_item = t.item_by_slot(slot::MAINHAND).clone();
            let dancing = t.flag("Allay", "DATA_DANCING");
            if dancing && u.in_tag(&interaction, "duplicates_allays") && t.flag("Allay", "DATA_CAN_DUPLICATE") {
                u.consume(1);
                return Some(IResult::SUCCESS);
            }
            if allay_item.is_empty() && !interaction.is_empty() {
                u.consume(1);
                return Some(IResult::SUCCESS);
            }
            if !allay_item.is_empty() && u.hand == Hand::Main && interaction.is_empty() {
                // the allay's inventory is server state; player.addItem(itemInHand)
                let mut s = allay_item;
                crate::interact::hand::inventory_add(u.c, &mut s);
                return Some(IResult::SUCCESS);
            }
            sup(u)
        }
        "Bee" => {
            let held = u.held().clone();
            if is_food(u, t, &held) && items::flower_with_bee_effect(u, &held) {
                use_player_item(u, t);
                return Some(IResult::SUCCESS);
            }
            sup(u)
        }
        "Parrot" => {
            let held = u.held().clone();
            if !t.is_tame() && u.in_tag(&held, "parrot_food") {
                use_player_item(u, t);
                IResult::SUCCESS
            } else if !u.in_tag(&held, "parrot_poisonous_food") {
                // isFlying(): !onGround()
                if t.on_ground && t.is_tame() && t.is_owned_by(&u.pl) {
                    IResult::SUCCESS
                } else {
                    sup(u)
                }
            } else {
                use_player_item(u, t);
                IResult::SUCCESS
            }
        }
        "Dolphin" => {
            let held = u.held().clone();
            if !held.is_empty() && u.in_tag(&held, "fishes") {
                u.consume(1);
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "Camel" => {
            let held = u.held().clone();
            if u.pl.secondary_use && !t.is_baby() {
                return Some(IResult::SUCCESS);
            }
            let r = items::interact_living_entity(u, t);
            if r.consumes_action() {
                return Some(r);
            }
            if is_food(u, t, &held) {
                return Some(fed_food(u, t));
            }
            let room = t.passengers.len() < 2 && !t.is_baby();
            let dandelion = t.is_baby() && u.holding("golden_dandelion");
            if u.v() >= Version::V26_3 {
                if room {
                    return Some(IResult::CONSUME);
                }
                return Some(if dandelion { sup(u) } else { IResult::Fail });
            }
            if dandelion {
                sup(u)
            } else {
                IResult::CONSUME
            }
        }
        "AbstractNautilus" => {
            let held = u.held().clone();
            if t.is_baby() {
                return Some(sup(u));
            }
            if t.is_tame() && u.pl.secondary_use {
                return Some(IResult::SUCCESS);
            }
            if !held.is_empty() {
                // taming runs on the server
                if is_food(u, t, &held) && t.health < t.max_health {
                    // feed: usePlayerItem (AbstractNautilus: bucket food leaves a water bucket)
                    use_player_item(u, t);
                    return Some(IResult::SUCCESS);
                }
                let r = items::interact_living_entity(u, t);
                if r.consumes_action() {
                    return Some(r);
                }
            }
            let held = u.held().clone();
            if t.is_tame() && !u.pl.secondary_use && !is_food(u, t, &held) {
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "Armadillo" => {
            // brushOffScute: false for babies; the loot is dropped by the server
            if u.is(u.held(), "brush") && !t.is_baby() {
                return Some(IResult::SUCCESS);
            }
            // isScared(): ARMADILLO_STATE != IDLE
            if t.int("Armadillo", "ARMADILLO_STATE", 0) != 0 {
                IResult::Fail
            } else {
                sup(u)
            }
        }
        "Wolf" => {
            let held = u.held().clone();
            if t.is_tame() {
                if is_food(u, t, &held) && t.health < t.max_health {
                    use_player_item(u, t);
                    return Some(IResult::SUCCESS);
                }
                let owned = t.is_owned_by(&u.pl);
                if !u.in_tag(&held, "wolf_collar_dyes") || !owned {
                    let wearing = items::has_valid_equippable_item_for_slot(u, t, slot::BODY);
                    if items::is_equippable_in_slot(u, t, &held, slot::BODY) && !wearing && owned && !t.is_baby() {
                        u.consume(1);
                        return Some(IResult::SUCCESS);
                    }
                    let armor = t.item_by_slot(slot::BODY);
                    if t.is_in_sitting_pose() && wearing && owned && armor.is_damaged(u.v()) && items::is_valid_repair_item(u, armor, &held) {
                        u.stack_mut().shrink(1);
                        return Some(IResult::SUCCESS);
                    }
                    let r = sup(u);
                    if !r.consumes_action() && owned {
                        return Some(IResult::SUCCESS.without_item());
                    }
                    return Some(r);
                }
                let color = items::dye_color(u, &held);
                if color.is_some() && color != Some(t.int("Wolf", "DATA_COLLAR_COLOR", 14)) {
                    u.consume(1);
                    return Some(IResult::SUCCESS);
                }
            }
            sup(u)
        }
        "Tadpole" => {
            let held = u.held().clone();
            if is_food(u, t, &held) && !t.is_age_locked() {
                u.consume(1);
                return Some(IResult::SUCCESS);
            }
            if can_use_golden_dandelion(u, t, true) {
                u.consume(1);
                return Some(IResult::SUCCESS);
            }
            let pickup = bucket_mob_pickup(u, t);
            let r = sup(u);
            pickup.unwrap_or(r)
        }
        "Goat" => {
            if u.is(u.held(), "bucket") && !t.is_baby() {
                let milk = u.new_stack("milk_bucket");
                u.set_filled_result(milk, true);
                return Some(IResult::SUCCESS);
            }
            sup(u)
        }
        "Panda" => {
            // isScared(): worried and thundering (the client level's thunder is not modelled)
            let flags = t.byte("Panda", "DATA_ID_FLAGS");
            if flags & 16 != 0 {
                // setOnBack(false)
                return Some(IResult::SUCCESS);
            }
            let held = u.held().clone();
            if is_food(u, t, &held) {
                if t.can_age_up() {
                    use_player_item(u, t);
                } else if t.is_baby() {
                    return Some(IResult::Pass);
                } else {
                    // breeding / eating run on the server
                    return Some(IResult::Pass);
                }
                return Some(IResult::SUCCESS_SERVER);
            }
            if t.is_baby() && u.holding("golden_dandelion") {
                sup(u)
            } else {
                IResult::Pass
            }
        }
        "AbstractChestedHorse" | "Horse" | "ZombieHorse" => {
            let should_open_inventory = !t.is_baby() && t.is_tamed() && u.pl.secondary_use;
            let dandelion_check = class == "ZombieHorse" || !t.is_baby() || !u.holding("golden_dandelion");
            if !t.is_vehicle() && !should_open_inventory && dandelion_check {
                let held = u.held().clone();
                if !held.is_empty() {
                    if is_food(u, t, &held) {
                        return Some(fed_food(u, t));
                    }
                    if !t.is_tamed() {
                        // makeMad(): server only
                        return Some(IResult::SUCCESS);
                    }
                    if class == "AbstractChestedHorse" && !t.flag("AbstractChestedHorse", "DATA_ID_CHEST") && u.is(&held, "chest") {
                        // equipChest: setChest(true), consume one
                        u.consume(1);
                        return Some(IResult::SUCCESS);
                    }
                }
            }
            sup(u)
        }
        "SkeletonHorse" => {
            if !t.is_tamed() {
                IResult::Pass
            } else {
                sup(u)
            }
        }
        "AbstractHorse" => {
            if t.is_vehicle() || t.is_baby() {
                return Some(sup(u));
            }
            if t.is_tamed() && u.pl.secondary_use {
                return Some(IResult::SUCCESS);
            }
            let held = u.held().clone();
            if !held.is_empty() {
                let r = items::interact_living_entity(u, t);
                if r.consumes_action() {
                    return Some(r);
                }
                let held = u.held().clone();
                if items::is_equippable_in_slot(u, t, &held, slot::BODY) && !items::has_valid_equippable_item_for_slot(u, t, slot::BODY) {
                    // equipBodyArmor: consumeAndReturn(1, player)
                    if items::is_equippable_in_slot(u, t, &held, slot::BODY) {
                        u.consume(1);
                    }
                    return Some(IResult::SUCCESS);
                }
            }
            // doPlayerRide(player): setEating(false); clearStanding() on both sides, startRiding on
            // the server. TraderLlama.doPlayerRide: not while a wandering trader holds its leash.
            let led_by_trader = t.info.is("TraderLlama")
                && u.c.entities.leash_holder(t.id).and_then(|h| u.c.entities.entity(h)).is_some_and(|e| e.info.is("WanderingTrader"));
            if !led_by_trader {
                u.c.entities.horse_do_player_ride(t.id);
            }
            IResult::SUCCESS
        }
        "WanderingTrader" => {
            let held = u.held().clone();
            // isTrading(): the client never has a trading player
            if !u.is(&held, "villager_spawn_egg") && t.alive && !t.is_baby() {
                if u.v() >= Version::V26_3 {
                    IResult::SUCCESS_SERVER
                } else {
                    IResult::SUCCESS
                }
            } else {
                sup(u)
            }
        }
        "Villager" => {
            let held = u.held().clone();
            if u.is(&held, "villager_spawn_egg") || !t.alive || t.is_sleeping() {
                return Some(sup(u));
            }
            // baby: setUnhappy(); otherwise the trading screen comes from the server
            IResult::SUCCESS
        }
        "Creeper" => {
            if u.in_tag(u.held(), "creeper_igniters") {
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "ZombieVillager" => {
            if u.is(u.held(), "golden_apple") {
                // hasEffect(WEAKNESS): the client's copy of the effects (not modelled: none)
                IResult::CONSUME
            } else {
                sup(u)
            }
        }
        "Piglin" => {
            let r = sup(u);
            if r.consumes_action() {
                return Some(r);
            }
            // PiglinAi.canAdmire: no admiring memories on the client; adult; gold ingot
            let can_admire = !t.is_baby() && u.is(u.held(), "gold_ingot");
            // getArmPose() != ADMIRING_ITEM: dancing comes first, then a loved item in the off hand
            let admiring = !t.flag("Piglin", "DATA_IS_DANCING") && u.in_tag(t.item_by_slot(slot::OFFHAND), "piglin_loved");
            if can_admire && !admiring {
                IResult::SUCCESS
            } else {
                IResult::Pass
            }
        }
        "Bogged" => {
            let sheared = t.flag("Bogged", "DATA_SHEARED");
            if u.is(u.held(), "shears") && !sheared && (u.v() != Version::V26_1 || t.alive) {
                IResult::SUCCESS
            } else {
                sup(u)
            }
        }
        "SulfurCube" => {
            let held = u.held().clone();
            if t.is_baby() {
                if is_food(u, t, &held) && t.can_age_up() {
                    use_player_item(u, t);
                    return Some(IResult::SUCCESS);
                }
                return Some(sup(u));
            }
            // isPrimed(): fuse (MAX_FUSE as synced, -1 by default) >= 0
            if t.int("SulfurCube", "MAX_FUSE", -1) >= 0 {
                return Some(IResult::Pass);
            }
            // canExplode(): needs an explosive archetype from the swallowed item (the archetype
            // registry is not modelled: none), so the igniting branch is never taken
            let body = t.item_by_slot(slot::BODY).clone();
            if u.is(&held, "shears") && !body.is_empty() {
                return Some(IResult::SUCCESS);
            }
            if u.in_tag(&held, "sulfur_cube_swallowable") {
                // equipItem: not when it already holds the same item; the server swallows it
                let worked = body.is_empty() || held.item != body.item;
                if worked {
                    u.consume(1);
                    return Some(IResult::SUCCESS_SERVER);
                }
                return Some(IResult::Pass);
            }
            let pickup = bucket_mob_pickup(u, t);
            let r = sup(u);
            pickup.unwrap_or(r)
        }
        _ => return None,
    })
}

/// `AgeableMob.canUseGoldenDandelion(itemInHand, isBaby, ageLockParticleTimer, mob)` (the
/// client's particle timer starts at 0).
fn can_use_golden_dandelion(u: &U, t: &T, is_baby: bool) -> bool {
    u.is(u.held(), "golden_dandelion") && is_baby && !u.type_in_tag(t, "cannot_be_age_locked")
}

/// `Bucketable.bucketMobPickup(player, hand, this)`
fn bucket_mob_pickup(u: &mut U, t: &T) -> Option<IResult> {
    let held = u.held().clone();
    // canBePickedUpWithBucket: a water bucket (SulfurCube: an empty bucket)
    let fits = if t.is("SulfurCube") { u.is(&held, "bucket") } else { u.is(&held, "water_bucket") };
    if !(fits && t.alive) {
        return None;
    }
    let bucket = match t.info.classes.first().copied().unwrap_or("") {
        "Cod" => "cod_bucket",
        "Salmon" => "salmon_bucket",
        "TropicalFish" => "tropical_fish_bucket",
        "Pufferfish" => "pufferfish_bucket",
        "Axolotl" => "axolotl_bucket",
        "Tadpole" => "tadpole_bucket",
        "SulfurCube" => "sulfur_cube_bucket",
        _ => return None,
    };
    // saveToBucketTag writes the entity's data into the bucket (components not modelled)
    let bucket = u.new_stack(bucket);
    u.set_filled_result(bucket, false);
    // (26.2+: a leashed one drops its leash) pickupEntity.discard()
    crate::entities::discard(u.c, t.id);
    Some(IResult::SUCCESS)
}

/// `Mob.usePlayerItem(player, hand, itemStack)` with the `Axolotl` / `AbstractNautilus`
/// overrides: their bucket food leaves a water bucket.
fn use_player_item(u: &mut U, t: &T) {
    let held = u.held().clone();
    let bucket_food = (t.is("Axolotl") && u.is(&held, "tropical_fish_bucket")) || (t.is("AbstractNautilus") && u.in_tag(&held, "nautilus_bucket_food"));
    if bucket_food {
        let water = u.new_stack("water_bucket");
        u.set_filled_result(water, true);
    } else {
        u.use_player_item();
    }
}

/// `AbstractHorse.fedFood(player, itemStack)` with the class's `handleEating`, client side.
fn fed_food(u: &mut U, t: &T) -> IResult {
    let held = u.held().clone();
    let ate = if t.is("Camel") {
        // Camel.handleEating: heal when hurt; setInLove needs getAge() == 0 (never on the
        // client); a baby that can age up counts
        is_food(u, t, &held) && (t.health < t.max_health || t.can_age_up())
    } else {
        let heal = if t.is("Llama") {
            if u.is(&held, "wheat") {
                2.0
            } else if u.is(&held, "hay_block") {
                10.0
            } else {
                0.0
            }
        } else {
            [("wheat", 2.0), ("sugar", 1.0), ("hay_block", 20.0), ("apple", 3.0), ("red_mushroom", 3.0), ("carrot", 3.0), ("golden_carrot", 4.0), ("golden_apple", 10.0), ("enchanted_golden_apple", 10.0)]
                .iter()
                .find(|(n, _)| u.is(&held, n))
                .map(|x| x.1)
                .unwrap_or(0.0f32)
        };
        // ageing up, temper and love are server side
        t.health < t.max_health && heal > 0.0
    };
    if ate {
        u.consume(1);
    }
    IResult::SUCCESS_SERVER
}
