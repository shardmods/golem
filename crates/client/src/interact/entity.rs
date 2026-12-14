//! Entity side of interaction: attack, interact, spectate.
//!
//! Right-clicking an entity is `Player.interactOn` → `entity.interact(player, hand, location)`
//! (dispatched along the entity's Java class chain: `Entity.interact`, `Mob.interact` →
//! `mobInteract`, and every class that overrides either, in `entity/mobs.rs`) → the held stack's
//! `ItemStack.interactLivingEntity` (`entity/items.rs`). Only what the client does: server-side
//! branches (`!level.isClientSide()`, `instanceof ServerLevel`), sounds, particles and game events
//! are left out. What the entity is comes from the entity store (`crate::entities`), built from
//! the server's packets.

use super::hand::Hand;
use super::result::IResult;
use crate::client::Client;
use golem_math::Vec3;
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::{Serverbound, Version};

/// `entity.position()`, from the entity store.
pub(crate) fn position(c: &Client, entity_id: i32) -> Option<Vec3> {
    c.entities.position_of(entity_id)
}

/// Bounding boxes of the other entities that block building in `area` (`EntityGetter.isUnobstructed`:
/// not removed, `blocksBuilding`, not a spectator). `blocksBuilding` is set by `LivingEntity`,
/// boats, minecarts, end crystals, primed TNT, falling blocks (armor stand markers excepted:
/// not modelled, every armor stand counts).
pub(crate) fn building_blockers(c: &Client, area: &golem_math::AABB) -> Vec<golem_math::AABB> {
    let me = c.play.as_ref().map(|p| p.player_id);
    let mut out = Vec::new();
    for id in c.entities.entities_intersecting(me, area) {
        let Some(e) = c.entities.entity(id) else { continue };
        let blocks = ["LivingEntity", "AbstractBoat", "AbstractMinecart", "EndCrystal", "PrimedTnt", "FallingBlockEntity"].iter().any(|k| e.info.is(k));
        if blocks && !c.entities.is_spectator(e, None) {
            out.push(e.bb);
        }
    }
    out
}

/// SEAM (entities.rs): what `Player.attack(entity)` needs to know about its target.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AttackTarget {
    /// `entity.isAttackable() && !entity.skipAttackInteraction(player)`
    pub can_attack: bool,
    /// `entity.hurtOrSimulate(source, damage)` on the client (`hurtClient`).
    pub hurt_client: bool,
}

/// From the entity store (`entities::State::attack_info`).
pub(crate) fn attack_target(c: &Client, entity_id: i32) -> Option<AttackTarget> {
    c.entities.attack_info(entity_id).map(|a| AttackTarget { can_attack: a.can_attack, hurt_client: a.hurt_client })
}

/// `ServerboundInteractPacket(entity.getId(), hand, location, player.isShiftKeyDown())`
pub(crate) fn send_interact(c: &mut Client, entity_id: i32, hand: Hand, location: Vec3, using_secondary_action: bool) {
    c.send(Serverbound::Play(SP::Interact(sb::Interact {
        entity_id,
        hand: hand.proto(),
        location: golem_proto::types::Vec3 { x: location.x, y: location.y, z: location.z },
        using_secondary_action,
    })));
}

/// `ServerboundSpectatorActionPacket(OptionalInt)` (26.2+); 26.1 only has
/// `ServerboundSpectateEntityPacket(entity)` and sends nothing when no entity is targeted.
pub(crate) fn send_spectator_action(c: &mut Client, entity_id: Option<i32>) {
    match c.v {
        Version::V26_1 => {
            if let Some(id) = entity_id {
                c.send(Serverbound::Play(SP::SpectateEntity(sb::SpectateEntity { entity_id: id })));
            }
        }
        _ => c.send(Serverbound::Play(SP::SpectatorAction(sb::SpectatorAction { spectate_entity_id: entity_id }))),
    }
}

/// `Player.attack(entity)` on the client: the part that changes the local player.
pub(crate) fn player_attack(c: &mut Client, entity_id: i32) {
    let Some(target) = attack_target(c, entity_id) else { return };
    // cannotAttack(entity)
    if !target.can_attack {
        return;
    }
    let attack_strength_scale = c.interact.get_attack_strength_scale(c, 0.5);
    // onAttack(): resetOnlyAttackStrengthTicker()
    c.interact.attack_strength_ticker = 0;
    let Some(pl) = c.play.as_mut() else { return };
    // baseDamage > 0 for a player (ATTACK_DAMAGE base 1.0); enchantment damage is server data.
    let full_strength_attack = attack_strength_scale > 0.9;
    let knockback_attack = pl.player.is_sprinting() && full_strength_attack;
    if target.hurt_client {
        // causeExtraKnockback(entity, getKnockback(entity, source) + (knockbackAttack ? 0.5F : 0.0F), ...):
        // if (knockback > 0) { ...; setDeltaMovement(getDeltaMovement().multiply(0.6, 1.0, 0.6)); setSprinting(false); }
        // getKnockback = ATTACK_KNOCKBACK attribute (+ enchantment effects on the server only).
        let knockback = pl.player.get_attribute_value(golem_sim::Attribute::AttackKnockback) as f32 + if knockback_attack { 0.5 } else { 0.0 };
        if knockback > 0.0 {
            pl.player.apply_attack_knockback_slowdown();
        }
    }
}


mod items;
mod mobs;

use crate::entities::kinds::TypeInfo;
use golem_proto::cb::entity_data::EntityData;
use golem_proto::item::ItemStack;

/// `EquipmentSlot` ordinals (`crate::entities::equipment::slot`).
pub(super) use crate::entities::equipment::slot;

/// The local player as the interaction code reads it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pl {
    pub id: i32,
    pub uuid: u128,
    /// `player.isSecondaryUseActive()` (`isShiftKeyDown()`)
    pub secondary_use: bool,
    /// `player.hasInfiniteMaterials()` (`abilities.instabuild`)
    pub infinite: bool,
    /// `player.isCreative()`
    pub creative: bool,
    pub position: Vec3,
}

/// The entity being right-clicked, as the client knows it (read from the store for every hand).
pub(super) struct T {
    pub id: i32,
    pub type_id: i32,
    pub info: &'static TypeInfo,
    data: Vec<(u8, EntityData)>,
    equipment: [ItemStack; 8],
    pub alive: bool,
    pub health: f32,
    pub max_health: f32,
    /// passenger ids, first first
    pub passengers: Vec<i32>,
    pub on_ground: bool,
    pub position: Vec3,
    /// `AbstractBoat.outOfControlTicks`
    pub boat_out_of_control: f32,
}

impl T {
    fn of(c: &Client, id: i32) -> Option<T> {
        let e = c.entities.entity(id)?;
        let mut equipment: [ItemStack; 8] = Default::default();
        for (i, s) in equipment.iter_mut().enumerate() {
            *s = e.item_by_slot(i as i32).clone();
        }
        let passengers = e.passengers.iter().filter_map(|h| c.entities.store.get(*h)).map(|p| p.id).collect();
        Some(T {
            id,
            type_id: e.type_id,
            info: e.info,
            data: e.data.clone(),
            equipment,
            alive: e.is_alive(),
            health: if e.info.living { e.health() } else { 0.0 },
            max_health: e.max_health(c.v),
            passengers,
            on_ground: e.on_ground,
            position: e.position,
            boat_out_of_control: e.boat.out_of_control_ticks,
        })
    }

    /// `this instanceof <class>`
    pub fn is(&self, class: &str) -> bool {
        self.info.is(class)
    }
    fn data(&self, owner: &str, field: &str) -> Option<&EntityData> {
        let id = self.info.acc(owner, field)?;
        self.data.iter().find(|(k, _)| *k == id).map(|(_, v)| v)
    }
    /// A `Byte` data value whose definition default is 0.
    pub fn byte(&self, owner: &str, field: &str) -> i8 {
        self.byte_or(owner, field, 0)
    }
    /// A `Byte` data value (`default`: the value the accessor is defined with).
    pub fn byte_or(&self, owner: &str, field: &str, default: i8) -> i8 {
        match self.data(owner, field) {
            Some(EntityData::Byte(b)) => *b,
            _ => default,
        }
    }
    /// A `Boolean` data value (false when unset).
    pub fn flag(&self, owner: &str, field: &str) -> bool {
        matches!(self.data(owner, field), Some(EntityData::Boolean(true)))
    }
    /// An `Int` / registry-id data value.
    pub fn int(&self, owner: &str, field: &str, default: i32) -> i32 {
        match self.data(owner, field) {
            Some(EntityData::Int(v)) => *v,
            Some(
                EntityData::ArmadilloState(v)
                | EntityData::SnifferState(v)
                | EntityData::CopperGolemState(v)
                | EntityData::WeatheringCopperState(v),
            ) => *v,
            _ => default,
        }
    }
    /// An `ItemStack` data value (`ItemFrame.DATA_ITEM`).
    pub fn item_data(&self, owner: &str, field: &str) -> ItemStack {
        match self.data(owner, field) {
            Some(EntityData::ItemStack(s)) => s.clone(),
            _ => ItemStack::default(),
        }
    }
    /// `TamableAnimal.DATA_OWNERUUID_ID`
    pub fn owner_uuid(&self) -> Option<u128> {
        match self.data("TamableAnimal", "DATA_OWNERUUID_ID") {
            Some(EntityData::OptionalLivingEntityReference(Some(u))) => Some(*u),
            _ => None,
        }
    }
    /// `LivingEntity.getItemBySlot(slot)` (ordinal)
    pub fn item_by_slot(&self, slot: i32) -> &ItemStack {
        &self.equipment[slot as usize]
    }
    /// `LivingEntity.hasItemInSlot(slot)`
    pub fn has_item_in_slot(&self, slot: i32) -> bool {
        !self.item_by_slot(slot).is_empty()
    }
    /// `LivingEntity.isBaby()`
    pub fn is_baby(&self) -> bool {
        for class in &self.info.classes {
            match *class {
                // AgeableMob.isBaby(): canBeABaby() && getAge() < 0 (the client's age is DATA_BABY_ID ? -1 : 1)
                "AgeableMob" => return self.can_be_a_baby() && self.flag("AgeableMob", "DATA_BABY_ID"),
                "Zombie" | "Piglin" | "Zoglin" => return self.flag(class, "DATA_BABY_ID"),
                // ArmorStand.isBaby(): isSmall()
                "ArmorStand" => return self.byte("ArmorStand", "DATA_CLIENT_FLAGS") & 1 != 0,
                _ => {}
            }
        }
        false
    }
    /// `AgeableMob.canBeABaby()`
    fn can_be_a_baby(&self) -> bool {
        !["MagmaCube", "Slime", "CamelHusk", "Parrot", "ZombieNautilus", "Frog"].iter().any(|c| self.is(c))
    }
    /// `AgeableMob.isAgeLocked()` / `Tadpole.isAgeLocked()`
    pub fn is_age_locked(&self) -> bool {
        self.flag("AgeableMob", "AGE_LOCKED") || self.flag("Tadpole", "AGE_LOCKED")
    }
    /// `AgeableMob.canAgeUp()` (`SkeletonHorse` / `ZombieHorse`: never)
    pub fn can_age_up(&self) -> bool {
        if self.is("SkeletonHorse") || self.is("ZombieHorse") {
            return false;
        }
        self.is_baby() && !self.is_age_locked()
    }
    /// `isVehicle()`
    pub fn is_vehicle(&self) -> bool {
        !self.passengers.is_empty()
    }
    /// `TamableAnimal.isTame()`
    pub fn is_tame(&self) -> bool {
        self.byte("TamableAnimal", "DATA_FLAGS_ID") & 4 != 0
    }
    /// `TamableAnimal.isInSittingPose()`
    pub fn is_in_sitting_pose(&self) -> bool {
        self.byte("TamableAnimal", "DATA_FLAGS_ID") & 1 != 0
    }
    /// `TamableAnimal.isOwnedBy(player)`: the owner reference resolves to the local player.
    pub fn is_owned_by(&self, p: &Pl) -> bool {
        self.owner_uuid() == Some(p.uuid)
    }
    /// `AbstractHorse.isTamed()` (`Camel`: always)
    pub fn is_tamed(&self) -> bool {
        if self.is("Camel") {
            return true;
        }
        self.byte("AbstractHorse", "DATA_ID_FLAGS") & 2 != 0
    }
    /// `LivingEntity.isSleeping()`
    pub fn is_sleeping(&self) -> bool {
        matches!(self.data("LivingEntity", "SLEEPING_POS_ID"), Some(EntityData::OptionalBlockPos(Some(_))))
    }
}

/// One `Player.interactOn` call: the hand and the stack the Java code holds as `itemStack`.
pub(super) struct U<'a> {
    pub c: &'a mut Client,
    pub hand: Hand,
    pub pl: Pl,
    /// The creative player's copy `itemInteractLivingEntity` works on (`itemStack = itemStackClone`).
    detached: Option<ItemStack>,
    /// `player.setItemInHand(hand, ...)` replaced the stack object (`itemStack` is no longer the held one).
    replaced: bool,
}

impl U<'_> {
    pub fn v(&self) -> golem_proto::Version {
        self.c.v
    }
    /// `player.getItemInHand(hand)`
    pub fn held(&self) -> &ItemStack {
        crate::interact::hand::held(self.c, self.hand)
    }
    /// The `itemStack` the code captured: the held stack (or the creative copy).
    pub fn stack(&self) -> &ItemStack {
        match &self.detached {
            Some(s) => s,
            None => self.held(),
        }
    }
    pub fn stack_mut(&mut self) -> &mut ItemStack {
        match &mut self.detached {
            Some(s) => s,
            None => crate::interact::hand::held_mut(self.c, self.hand),
        }
    }
    /// `itemStack.consume(amount, player)`
    pub fn consume(&mut self, amount: i32) {
        if !self.pl.infinite {
            self.stack_mut().shrink(amount);
        }
    }
    /// `player.setItemInHand(hand, stack)`
    pub fn set_item_in_hand(&mut self, stack: ItemStack) {
        crate::interact::hand::set_held(self.c, self.hand, stack);
        self.replaced = true;
    }
    /// `stack.is(Items.<name>)`
    pub fn is(&self, s: &ItemStack, name: &str) -> bool {
        !s.is_empty() && golem::data::get(self.c.v).item_id(&format!("minecraft:{name}")) == Some(s.item as u32)
    }
    /// `stack.is(ItemTags.<tag>)`
    pub fn in_tag(&self, s: &ItemStack, tag: &str) -> bool {
        !s.is_empty() && self.c.tags.contains(self.c.v, "item", tag, s.item as u32)
    }
    /// `player.isHolding(Items.<name>)`
    pub fn holding(&self, name: &str) -> bool {
        let main = crate::interact::hand::held(self.c, Hand::Main);
        let off = crate::interact::hand::held(self.c, Hand::Off);
        self.is(main, name) || self.is(off, name)
    }
    /// `stack.getItem() instanceof <class>`
    pub fn item_instance_of(&self, s: &ItemStack, class: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        let d = golem::data::get(self.c.v);
        let mut cl = Some(d.item(s.item as u32).class);
        while let Some(k) = cl {
            if d.class_name(k) == class {
                return true;
            }
            cl = d.class_parent(k);
        }
        false
    }
    /// `entity.getType().is(EntityTypeTags.<tag>)`
    pub fn type_in_tag(&self, t: &T, tag: &str) -> bool {
        self.c.tags.contains(self.c.v, "entity_type", tag, t.type_id as u32)
    }
    /// `Mob.usePlayerItem(player, hand, itemStack)`: consume one, and hold its use remainder.
    pub fn use_player_item(&mut self) {
        let v = self.v();
        let before = self.stack().count;
        let remainder = match self.stack().get(golem_item::Kind::UseRemainder, v) {
            Some(golem_item::Value::Stack(r)) => Some(r.clone()),
            _ => None,
        };
        self.consume(1);
        if let Some(r) = remainder {
            // UseRemainder.convertIntoRemainder(itemStack, beforeUseCount, infinite, handleExtraItemsCreatedOnUse)
            // (player.setItemInHand(hand, usedStack) puts the same object back: nothing changes)
            if self.pl.infinite || self.stack().count >= before {
                return;
            }
            let r = r.to_stack();
            if self.stack().is_empty() {
                self.set_item_in_hand(r);
            } else {
                let mut extra = r;
                // handleExtraItemsCreatedOnUse: Inventory.add, else drop (a swing on the client)
                if !crate::interact::hand::inventory_add(self.c, &mut extra) {
                    crate::interact::swing(self.c, Hand::Main);
                }
            }
        }
    }
    /// `player.setItemInHand(hand, ItemUtils.createFilledResult(itemStack, player, newItemStack,
    /// limitCreativeStackSize))`. When the result is `itemStack` itself the hand keeps that object.
    pub fn set_filled_result(&mut self, new_stack: ItemStack, limit_creative_stack_size: bool) {
        if limit_creative_stack_size && self.pl.infinite {
            if !crate::interact::hand::inventory(self.c).is_some_and(|i| i.contains(&new_stack)) {
                let mut n = new_stack;
                crate::interact::hand::inventory_add(self.c, &mut n);
            }
            return;
        }
        self.consume(1);
        if self.stack().is_empty() {
            self.set_item_in_hand(new_stack);
            return;
        }
        let mut n = new_stack;
        if !crate::interact::hand::inventory_add(self.c, &mut n) {
            // player.drop(newItemStack, false): on the client only the arm swings
            crate::interact::swing(self.c, Hand::Main);
        }
    }
    /// A new stack of `Items.<name>` with its default components.
    pub fn new_stack(&self, name: &str) -> ItemStack {
        match golem::data::get(self.c.v).item_id(&format!("minecraft:{name}")) {
            Some(id) => ItemStack::new(id as i32, 1),
            None => ItemStack::default(),
        }
    }
}

/// `Player.interactOn(entity, hand, location)` on the client.
pub(crate) fn player_interact_on(c: &mut Client, entity_id: i32, hand: Hand, _location: Vec3) -> IResult {
    let Some(play) = c.play.as_ref() else { return IResult::Pass };
    let p = &play.player;
    let pl = Pl {
        id: play.player_id,
        uuid: c.cfg.uuid,
        secondary_use: p.is_shift_key_down(),
        infinite: p.abilities().instabuild,
        creative: p.game_mode() == golem_sim::GameMode::Creative,
        position: p.position(),
    };
    if p.game_mode() == golem_sim::GameMode::Spectator {
        // MenuProvider: openMenu does nothing on the client
        return IResult::Pass;
    }
    let item_stack_clone = crate::interact::hand::held(c, hand).clone();
    let Some(t) = T::of(c, entity_id) else { return IResult::Pass };
    let mut u = U { c, hand, pl, detached: None, replaced: false };
    let interact = interact_from(&mut u, &t, 0);
    if interact.consumes_action() {
        // hasInfiniteMaterials() && itemStack == getItemInHand(hand) && itemStack.getCount() < clone.getCount()
        if u.pl.infinite && !u.replaced && u.held().count < item_stack_clone.count {
            crate::interact::hand::held_mut(u.c, hand).count = item_stack_clone.count;
        }
        return interact;
    }
    if !u.held().is_empty() && t.info.living {
        if u.pl.infinite {
            u.detached = Some(item_stack_clone);
        }
        let Some(t) = T::of(u.c, entity_id) else { return IResult::Pass };
        let r = items::interact_living_entity(&mut u, &t);
        if r.consumes_action() {
            if u.stack().is_empty() && !u.pl.infinite {
                crate::interact::hand::set_held(u.c, hand, ItemStack::default());
            }
            return r;
        }
    }
    IResult::Pass
}

/// `entity.interact(player, hand, location)` from class `i` of the entity's class chain (most
/// derived first) on: the first class that overrides `interact` answers; `super.interact` is
/// `interact_from(.., k + 1)`.
pub(super) fn interact_from(u: &mut U, t: &T, i: usize) -> IResult {
    for (k, class) in t.info.classes.iter().enumerate().skip(i) {
        if let Some(r) = mobs::interact(class, u, t, k) {
            return r;
        }
    }
    IResult::Pass
}

/// `mobInteract(player, hand)` from class `i` of the chain on (`Mob.mobInteract`: PASS).
pub(super) fn mob_interact_from(u: &mut U, t: &T, i: usize) -> IResult {
    for (k, class) in t.info.classes.iter().enumerate().skip(i) {
        if let Some(r) = mobs::mob_interact(class, u, t, k) {
            return r;
        }
    }
    IResult::Pass
}

/// `Entity.interact(player, hand, location)` on the client.
pub(super) fn entity_interact(u: &mut U, t: &T) -> IResult {
    // the leash-to-this branch runs on the server only
    if u.is(u.held(), "shears") && shear_off_all_leash_connections(u, t) {
        // heldItem.hurtAndBreak(1, player, hand): server only
        return IResult::SUCCESS;
    }
    if t.is("Mob") && u.is(u.held(), "shears") && items::can_shear_equipment(u, t) && !u.pl.secondary_use && items::attempt_to_shear_equipment(u, t) {
        return IResult::SUCCESS;
    }
    if t.alive && is_leashable(t) {
        let holder = u.c.entities.leash_holder(t.id);
        if holder == Some(u.pl.id) {
            return IResult::SUCCESS.without_item();
        }
        // itemStack.is(LEAD) && !(leashable.getLeashHolder() instanceof Player)
        let holder = u.c.entities.leash_holder(t.id);
        let holder_is_player = holder.and_then(|h| u.c.entities.entity(h)).is_some_and(|e| e.info.is("Player"));
        if u.is(u.held(), "lead") && !holder_is_player {
            return IResult::CONSUME;
        }
    }
    IResult::Pass
}

/// `this instanceof Leashable`
fn is_leashable(t: &T) -> bool {
    t.is("Mob") || t.is("AbstractBoat")
}

/// `Entity.shearOffAllLeashConnections(player)` → `dropAllLeashConnections(player)` on the client.
fn shear_off_all_leash_connections(u: &mut U, t: &T) -> bool {
    // Leashable.leashableLeashedTo(this): getLeashHolder() == this for every leashable in the
    // 32-block box around the bounding box centre (each getLeashHolder() call resolves)
    let Some(bb) = u.c.entities.bounding_box(t.id) else { return false };
    let centre = bb.center();
    let area = golem_math::AABB::of_size(centre, 32.0, 32.0, 32.0);
    let mut leashed_to_this = Vec::new();
    for id in u.c.entities.leashables_in(&area) {
        if u.c.entities.leash_holder(id) == Some(t.id) {
            leashed_to_this.push(id);
        }
    }
    let mut dropped = !leashed_to_this.is_empty();
    if is_leashable(t) && u.c.entities.is_leashed(t.id) {
        u.c.entities.drop_leash(t.id);
        dropped = true;
    }
    for id in leashed_to_this {
        u.c.entities.drop_leash(id);
    }
    dropped
}

/// `Mob.interact(player, hand, location)` (`k`: the position of `Mob` in the chain).
pub(super) fn mob_interact_entry(u: &mut U, t: &T, k: usize) -> IResult {
    if !t.alive {
        return IResult::Pass;
    }
    let r = check_and_handle_important_interactions(u, t);
    if r.consumes_action() {
        return r;
    }
    let sup = interact_from(u, t, k + 1);
    if sup != IResult::Pass {
        return sup;
    }
    let r = mob_interact_from(u, t, 0);
    if r.consumes_action() {
        r
    } else {
        IResult::Pass
    }
}

/// `Mob.checkAndHandleImportantInteractions(player, hand)` on the client.
fn check_and_handle_important_interactions(u: &mut U, t: &T) -> IResult {
    if u.is(u.held(), "name_tag") {
        let r = items::interact_living_entity(u, t);
        if r.consumes_action() {
            return r;
        }
    }
    if u.item_instance_of(u.held(), "SpawnEggItem") {
        // the offspring is spawned by the server
        return IResult::SUCCESS_SERVER;
    }
    IResult::Pass
}
