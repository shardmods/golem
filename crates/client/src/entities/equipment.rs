//! Equipment: what worn items change about movement and riding.
//!
//! * The local player: `LivingEntity.getItemBySlot(FEET).is(Items.LEATHER_BOOTS)` (walking on
//!   powder snow, climbing in it) and `LivingEntity.canGlideUsing` (elytra). The inventory
//!   module calls [`apply_worn_equipment`] whenever the armor slots change.
//! * Other entities: `ClientboundSetEquipmentPacket`, of which the client-side rules only need
//!   the saddle (`Mob.isSaddled()` decides who controls a mount).
//! * What `Player.attack` needs to know about its target; the equipment and leash state that
//!   right-clicking an entity reads (crates/client/src/interact/entity.rs).

use super::entity::Entity;
use super::kinds::Kind;
use super::State;
use crate::client::Client;
use golem::version::Version;
use golem_item::{Kind as C, Value};
use golem_proto::item::ItemStack;
use golem_sim::LocalPlayer;

/// `EquipmentSlot` ordinals (how `ClientboundSetEquipmentPacket` numbers them; the
/// `Equippable` component uses [`slot_id`] instead).
pub mod slot {
    pub const MAINHAND: i32 = 0;
    pub const OFFHAND: i32 = 1;
    pub const FEET: i32 = 2;
    pub const LEGS: i32 = 3;
    pub const CHEST: i32 = 4;
    pub const HEAD: i32 = 5;
    pub const BODY: i32 = 6;
    pub const SADDLE: i32 = 7;
}

/// `EquipmentSlot.id` of an ordinal (`EquipmentSlot.STREAM_CODEC`, e.g. `Equippable.slot`).
pub fn slot_id(ordinal: i32) -> i32 {
    const IDS: [i32; 8] = [0, 5, 1, 2, 3, 4, 6, 7];
    IDS.get(ordinal as usize).copied().unwrap_or(0)
}

/// `LivingEntity.canGlideUsing(stack, slot)`
fn can_glide_using(v: Version, stack: &ItemStack, slot: i32) -> bool {
    if stack.is_empty() || !stack.has(C::Glider, v) {
        return false;
    }
    let Some(Value::Equippable(eq)) = stack.get(C::Equippable, v) else { return false };
    // equippable.slot() == slot && !stack.nextDamageWillBreak()
    eq.slot as i32 == slot_id(slot) && !(stack.is_damageable_item(v) && stack.damage_value(v) >= stack.max_damage(v) - 1)
}

/// The hook for whoever owns the player's inventory: tell the movement simulation what the
/// player wears. `worn` lists `(EquipmentSlot id, stack)` for every equipment slot that holds
/// something (hands included).
pub fn apply_worn_equipment(player: &mut LocalPlayer, v: Version, worn: &[(i32, &ItemStack)]) {
    let boots = golem::data::get(v).item_id("minecraft:leather_boots").or_else(|| golem::data::get(v).item_id("leather_boots"));
    player.leather_boots = worn.iter().any(|(s, st)| *s == slot::FEET && !st.is_empty() && Some(st.item as u32) == boots);
    player.can_glide_equipment = worn.iter().any(|(s, st)| can_glide_using(v, st, *s));
}

/// `Player.isHolding(CARROT_ON_A_STICK / WARPED_FUNGUS_ON_A_STICK)` for the local player (pig and
/// strider steering), read from the inventory module at the start of every `tickEntities`.
/// (Worn equipment reaches the simulation from the inventory module, `apply_worn_equipment`.)
pub(crate) fn sync_held_sticks(c: &mut Client) {
    use golem_proto::types::Hand;
    let data = golem::data::get(c.v);
    let id = |n: &str| data.item_id(n).or_else(|| data.item_id(&format!("minecraft:{n}")));
    let hands = [c.inventory.held(Hand::MainHand), c.inventory.held(Hand::OffHand)];
    let holds = |item: Option<u32>| item.is_some_and(|i| hands.iter().any(|st| !st.is_empty() && st.item as u32 == i));
    let sticks = [holds(id("carrot_on_a_stick")), holds(id("warped_fungus_on_a_stick"))];
    c.entities.holding_sticks = sticks;
}

/// Default attribute base values of every living entity type (`DefaultAttributes`), dumped from
/// the real game by `crates/client/golden` (`GenEntityDefaults`).
const DEFAULTS: [&str; 3] = [
    include_str!("../../data/interact_entity_defaults_26.1.2.txt"),
    include_str!("../../data/interact_entity_defaults_26.2.txt"),
    include_str!("../../data/interact_entity_defaults_26.3.txt"),
];

/// The default base value of `attribute` (registry path) for entity type `type_id`.
pub fn default_attribute(v: Version, type_id: i32, attribute: &str) -> Option<f64> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static TABLES: [OnceLock<HashMap<(i32, &'static str), f64>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let i = match v {
        Version::V26_1 => 0,
        Version::V26_2 => 1,
        _ => 2,
    };
    let table = TABLES[i].get_or_init(|| {
        let mut m = HashMap::new();
        for line in DEFAULTS[i].lines() {
            let f: Vec<&'static str> = line.split(' ').collect();
            if f.len() == 5 && f[0] == "attr" {
                if let (Ok(id), Ok(bits)) = (f[1].parse::<i32>(), u64::from_str_radix(f[4], 16)) {
                    m.insert((id, f[3]), f64::from_bits(bits));
                }
            }
        }
        m
    });
    table.get(&(type_id, attribute)).copied()
}

/// What `Player.attack(entity)` needs to know about its target.
#[derive(Clone, Copy, Debug)]
pub struct AttackInfo {
    /// `entity.isAttackable() && !entity.skipAttackInteraction(player)`
    pub can_attack: bool,
    /// `entity.hurtOrSimulate(source, damage)` on the client (`hurtClient`)
    pub hurt_client: bool,
}

impl Entity {
    /// `Mob.isSaddled()`
    pub fn is_saddled(&self) -> bool {
        self.saddled
    }

    /// `LivingEntity.getItemBySlot(slot)` by `EquipmentSlot` ordinal.
    pub fn item_by_slot(&self, slot: i32) -> &ItemStack {
        static EMPTY: ItemStack = ItemStack::EMPTY;
        match &self.equipment {
            Some(eq) => eq.get(slot as usize).unwrap_or(&EMPTY),
            None => &EMPTY,
        }
    }

    /// `this instanceof Leashable` (`Mob`, `AbstractBoat`).
    pub fn is_leashable(&self) -> bool {
        self.info.is("Mob") || self.info.is("AbstractBoat")
    }

    /// `LivingEntity.getMaxHealth()`: the `max_health` attribute as last synced, else the type's
    /// default (`DefaultAttributes`; a server only sends attributes that changed).
    pub fn max_health(&self, v: Version) -> f32 {
        use golem_sim::Attribute;
        let mut inst = golem_sim::attributes::AttributeInstance::new(Attribute::MaxHealth);
        match self.attribute_snapshots.iter().find(|s| s.0 == Attribute::MaxHealth) {
            Some((_, base, mods)) => {
                inst.set_base_value(*base);
                for m in mods {
                    inst.add_transient_modifier(m.clone());
                }
            }
            None => {
                if let Some(base) = default_attribute(v, self.type_id, "max_health") {
                    inst.set_base_value(base);
                }
            }
        }
        inst.value() as f32
    }

    /// `AbstractHorse.getFlag(flag)` (`DATA_ID_FLAGS`)
    pub fn horse_flag(&self, flag: i8) -> bool {
        match self.info.acc("AbstractHorse", "DATA_ID_FLAGS") {
            Some(id) => self.data_byte(id) & flag != 0,
            None => false,
        }
    }
}

impl State {
    /// `ClientPacketListener.handleSetEquipment` for a remote entity.
    pub(super) fn handle_set_equipment(&mut self, v: Version, p: &golem_proto::cb::SetEquipment) {
        let Some(h) = self.store.by_id(p.entity) else { return };
        if Some(h) == self.player {
            return;
        }
        let e = self.store.e_mut(h);
        if !e.info.living {
            return;
        }
        for (s, stack) in &p.slots {
            // livingEntity.setItemSlot(slot, stack)
            if (*s as usize) < 8 {
                e.equipment.get_or_insert_with(Default::default)[*s as usize] = stack.clone();
            }
            if *s as i32 == slot::SADDLE {
                // hasValidEquippableItemForSlot(SADDLE)
                e.saddled = !stack.is_empty() && matches!(stack.get(C::Equippable, v), Some(Value::Equippable(eq)) if eq.slot as i32 == slot_id(slot::SADDLE));
            }
        }
    }

    /// `ClientPacketListener.handleEntityLinkPacket`: `leashable.setDelayedLeashHolderId(destId)`
    /// (a new `LeashData(destId)`; the following `dropLeash` finds no holder to drop).
    pub(super) fn handle_entity_link(&mut self, p: &golem_proto::cb::SetEntityLink) {
        let Some(h) = self.store.by_id(p.source_id) else { return };
        let e = self.store.e_mut(h);
        if e.is_leashable() {
            e.leash = Some(super::entity::LeashData { delayed_id: p.dest_id, holder: None });
        }
    }

    /// `Leashable.getLeashHolder()` on the client: a delayed holder id that is in the level now
    /// becomes the holder (`LeashData.setLeashHolder`), and stays it.
    pub fn leash_holder(&mut self, id: i32) -> Option<i32> {
        let h = self.store.by_id(id)?;
        let leash = self.store.e(h).leash?;
        if leash.delayed_id != 0 && self.store.by_id(leash.delayed_id).is_some() {
            self.store.e_mut(h).leash = Some(super::entity::LeashData { delayed_id: 0, holder: Some(leash.delayed_id) });
            return Some(leash.delayed_id);
        }
        leash.holder
    }

    /// `Leashable.isLeashed()`: a resolved holder (`leashData.leashHolder != null`).
    pub fn is_leashed(&self, id: i32) -> bool {
        self.entity(id).and_then(|e| e.leash).is_some_and(|l| l.holder.is_some())
    }

    /// `Leashable.dropLeash()` on the client: forgets the leash when it has a holder.
    pub fn drop_leash(&mut self, id: i32) {
        let Some(h) = self.store.by_id(id) else { return };
        let e = self.store.e_mut(h);
        if e.leash.is_some_and(|l| l.holder.is_some()) {
            e.leash = None;
        }
    }

    /// What a rendered frame does to leashes: `EntityRenderer.shouldRender` asks every leashable
    /// entity for `getLeashHolder()`, which resolves delayed holders.
    pub fn resolve_leashes(&mut self) {
        let ids: Vec<i32> = self.store.all().filter(|(_, e)| e.leash.is_some_and(|l| l.delayed_id != 0)).map(|(_, e)| e.id).collect();
        for id in ids {
            self.leash_holder(id);
        }
    }

    /// Ids of the leashable entities whose bounding box intersects `area`, in `getEntities` order.
    pub fn leashables_in(&self, area: &golem_math::AABB) -> Vec<i32> {
        let mut out = Vec::new();
        self.store.for_each_in(area, |_, e| e.bb, |_, e| {
            if e.is_leashable() {
                out.push(e.id);
            }
            true
        });
        out
    }

    /// The client half of `AbstractHorse.doPlayerRide(player)` (also `TraderLlama`'s when it is not
    /// led by a wandering trader): `setEating(false); clearStanding()` run on both sides, before
    /// the server-only `startRiding`. A horse that was rearing stops at once, so its `standAnim`
    /// (which moves the rider) never rises.
    pub fn horse_do_player_ride(&mut self, id: i32) {
        use golem_proto::cb::entity_data::EntityData;
        let Some(h) = self.store.by_id(id) else { return };
        let e = self.store.e_mut(h);
        let Some(acc) = e.info.acc("AbstractHorse", "DATA_ID_FLAGS") else { return };
        let mut flags = e.data_byte(acc) as u8;
        // setEating(false): setFlag(16, false)
        flags &= !16;
        // clearStanding(): setFlag(32, false); standCounter = 0
        e.horse.clear_standing(&mut flags);
        e.set_data(acc, EntityData::Byte(flags as i8));
    }

    /// `entity.position()` by id.
    pub fn position_of(&self, id: i32) -> Option<golem_math::Vec3> {
        self.entity(id).map(|e| e.position)
    }

    /// What `Player.attack(entity)` needs to know about entity `id`.
    pub fn attack_info(&self, id: i32) -> Option<AttackInfo> {
        let e = self.entity(id)?;
        // skipAttackInteraction: BlockAttachedEntity answers with hurtOrSimulate (true on the
        // client unless invulnerable); Interaction records the attack and skips unless it has a
        // response; ArmorStand only when the player may not interact with the position.
        let skips = e.info.is("BlockAttachedEntity") || e.info.is("Interaction");
        let hurt_client = match e.kind {
            Kind::RemotePlayer | Kind::Boat | Kind::Minecart => true,
            _ => false,
        };
        Some(AttackInfo { can_attack: e.info.attackable && !skips, hurt_client })
    }
}
