//! Port of the attribute system as far as the client's movement needs it:
//! `AttributeInstance.calculateValue`, `RangedAttribute.sanitizeValue`,
//! `AttributeMap` and the `ClientboundUpdateAttributesPacket` application.
//!
//! Modifier iteration order is observable in the floating point result
//! (`base += amount` / `result *= 1.0 + amount` in map iteration order), and vanilla
//! keeps each operation's modifiers in a fastutil `Object2ObjectOpenHashMap` keyed by
//! `Identifier`. [`ModifierTable`] reproduces that map's slot assignment and
//! iteration order exactly.

/// Attributes of a player (`Player.createAttributes`) that the sim tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Attribute {
    MovementSpeed = 0,
    StepHeight,
    Gravity,
    JumpStrength,
    SneakingSpeed,
    WaterMovementEfficiency,
    MovementEfficiency,
    SafeFallDistance,
    FallDamageMultiplier,
    Scale,
    AirDragModifier,
    FrictionModifier,
    Bounciness,
    BlockInteractionRange,
    EntityInteractionRange,
    MaxHealth,
    // Read by block breaking and combat (crates/client/src/interact).
    BlockBreakSpeed,
    MiningEfficiency,
    SubmergedMiningSpeed,
    AttackSpeed,
    AttackDamage,
    AttackKnockback,
    SweepingDamageRatio,
    // Ridden flying mounts (HappyGhast.travel).
    FlyingSpeed,
}

pub const ATTRIBUTE_COUNT: usize = 24;

impl Attribute {
    pub const ALL: [Attribute; ATTRIBUTE_COUNT] = [
        Attribute::MovementSpeed,
        Attribute::StepHeight,
        Attribute::Gravity,
        Attribute::JumpStrength,
        Attribute::SneakingSpeed,
        Attribute::WaterMovementEfficiency,
        Attribute::MovementEfficiency,
        Attribute::SafeFallDistance,
        Attribute::FallDamageMultiplier,
        Attribute::Scale,
        Attribute::AirDragModifier,
        Attribute::FrictionModifier,
        Attribute::Bounciness,
        Attribute::BlockInteractionRange,
        Attribute::EntityInteractionRange,
        Attribute::MaxHealth,
        Attribute::BlockBreakSpeed,
        Attribute::MiningEfficiency,
        Attribute::SubmergedMiningSpeed,
        Attribute::AttackSpeed,
        Attribute::AttackDamage,
        Attribute::AttackKnockback,
        Attribute::SweepingDamageRatio,
        Attribute::FlyingSpeed,
    ];

    /// Registry path (`minecraft:<path>`).
    pub fn path(self) -> &'static str {
        match self {
            Attribute::MovementSpeed => "movement_speed",
            Attribute::StepHeight => "step_height",
            Attribute::Gravity => "gravity",
            Attribute::JumpStrength => "jump_strength",
            Attribute::SneakingSpeed => "sneaking_speed",
            Attribute::WaterMovementEfficiency => "water_movement_efficiency",
            Attribute::MovementEfficiency => "movement_efficiency",
            Attribute::SafeFallDistance => "safe_fall_distance",
            Attribute::FallDamageMultiplier => "fall_damage_multiplier",
            Attribute::Scale => "scale",
            Attribute::AirDragModifier => "air_drag_modifier",
            Attribute::FrictionModifier => "friction_modifier",
            Attribute::Bounciness => "bounciness",
            Attribute::BlockInteractionRange => "block_interaction_range",
            Attribute::EntityInteractionRange => "entity_interaction_range",
            Attribute::MaxHealth => "max_health",
            Attribute::BlockBreakSpeed => "block_break_speed",
            Attribute::MiningEfficiency => "mining_efficiency",
            Attribute::SubmergedMiningSpeed => "submerged_mining_speed",
            Attribute::AttackSpeed => "attack_speed",
            Attribute::AttackDamage => "attack_damage",
            Attribute::AttackKnockback => "attack_knockback",
            Attribute::SweepingDamageRatio => "sweeping_damage_ratio",
            Attribute::FlyingSpeed => "flying_speed",
        }
    }

    pub fn from_path(path: &str) -> Option<Attribute> {
        Self::ALL.iter().copied().find(|a| a.path() == path)
    }

    /// `(player default base value, min, max)`; defaults are `RangedAttribute` defaults
    /// except where `Player.createAttributes` overrides them (movement speed `0.1F`).
    pub fn range(self) -> (f64, f64, f64) {
        match self {
            Attribute::MovementSpeed => (0.1f32 as f64, 0.0, 1024.0),
            Attribute::StepHeight => (0.6, 0.0, 10.0),
            Attribute::Gravity => (0.08, -1.0, 1.0),
            Attribute::JumpStrength => (0.42f32 as f64, 0.0, 32.0),
            Attribute::SneakingSpeed => (0.3, 0.0, 1.0),
            Attribute::WaterMovementEfficiency => (0.0, 0.0, 1.0),
            Attribute::MovementEfficiency => (0.0, 0.0, 1.0),
            Attribute::SafeFallDistance => (3.0, -1024.0, 1024.0),
            Attribute::FallDamageMultiplier => (1.0, 0.0, 100.0),
            Attribute::Scale => (1.0, 0.0625, 16.0),
            Attribute::AirDragModifier => (1.0, 0.0, 2048.0),
            Attribute::FrictionModifier => (1.0, 0.0, 2048.0),
            Attribute::Bounciness => (0.0, 0.0, 1.0),
            Attribute::BlockInteractionRange => (4.5, 0.0, 64.0),
            Attribute::EntityInteractionRange => (3.0, 0.0, 64.0),
            Attribute::MaxHealth => (20.0, 1.0, 1024.0),
            Attribute::BlockBreakSpeed => (1.0, 0.0, 1024.0),
            Attribute::MiningEfficiency => (0.0, 0.0, 1024.0),
            Attribute::SubmergedMiningSpeed => (0.2, 0.0, 20.0),
            Attribute::AttackSpeed => (4.0, 0.0, 1024.0),
            // Player.createAttributes: ATTACK_DAMAGE 1.0
            Attribute::AttackDamage => (1.0, 0.0, 2048.0),
            Attribute::AttackKnockback => (0.0, 0.0, 5.0),
            Attribute::SweepingDamageRatio => (0.0, 0.0, 1.0),
            Attribute::FlyingSpeed => (0.4, 0.0, 1024.0),
        }
    }
}

/// `AttributeModifier.Operation`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Operation {
    AddValue = 0,
    AddMultipliedBase = 1,
    AddMultipliedTotal = 2,
}

impl Operation {
    pub fn from_id(id: i32) -> Option<Operation> {
        match id {
            0 => Some(Operation::AddValue),
            1 => Some(Operation::AddMultipliedBase),
            2 => Some(Operation::AddMultipliedTotal),
            _ => None,
        }
    }
}

/// An `Identifier` reduced to what the maps need: its Java `hashCode()` (for slot
/// placement) and a collision-resistant key (for equality).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModifierId {
    /// `Identifier.hashCode()` = `31 * namespace.hashCode() + path.hashCode()`
    pub java_hash: i32,
    /// 64-bit FNV-1a of `namespace:path`.
    pub key: u64,
}

fn java_string_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for u in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(u as i32);
    }
    h
}

impl ModifierId {
    pub fn new(namespace: &str, path: &str) -> ModifierId {
        let java_hash = java_string_hash(namespace).wrapping_mul(31).wrapping_add(java_string_hash(path));
        let mut key: u64 = 0xcbf29ce484222325;
        for b in namespace.bytes().chain(std::iter::once(b':')).chain(path.bytes()) {
            key ^= b as u64;
            key = key.wrapping_mul(0x100000001b3);
        }
        ModifierId { java_hash, key }
    }

    /// `minecraft:<path>`
    pub fn minecraft(path: &str) -> ModifierId {
        Self::new("minecraft", path)
    }

    /// Parse `namespace:path` (default namespace `minecraft`).
    pub fn parse(id: &str) -> ModifierId {
        match id.split_once(':') {
            Some((ns, path)) => Self::new(ns, path),
            None => Self::new("minecraft", id),
        }
    }
}

/// `AttributeModifier`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modifier {
    pub id: ModifierId,
    pub amount: f64,
    pub operation: Operation,
}

/// `it.unimi.dsi.fastutil.HashCommon.mix(int)`
#[inline]
fn mix(x: i32) -> i32 {
    let h = x.wrapping_mul(-1640531527);
    h ^ ((h as u32) >> 16) as i32
}

/// Emulation of `Object2ObjectOpenHashMap<Identifier, AttributeModifier>` (default
/// constructor: 16 expected entries, load factor 0.75 → 32 slots) restricted to the
/// operations `AttributeInstance` performs. Iteration is by descending slot index, like
/// fastutil's `MapIterator`.
#[derive(Clone, Debug)]
pub struct ModifierTable {
    slots: Vec<Option<Modifier>>,
    size: usize,
}

impl Default for ModifierTable {
    fn default() -> Self {
        ModifierTable { slots: vec![None; 32], size: 0 }
    }
}

impl ModifierTable {
    #[inline]
    fn mask(&self) -> usize {
        self.slots.len() - 1
    }

    /// `maxFill(n, 0.75f)` = `min(ceil(n * 0.75), n - 1)`
    #[inline]
    fn max_fill(n: usize) -> usize {
        ((n as f32 * 0.75f32).ceil() as usize).min(n - 1)
    }

    fn find(&self, id: ModifierId) -> Option<usize> {
        let mask = self.mask();
        let mut pos = (mix(id.java_hash) as u32 as usize) & mask;
        loop {
            match &self.slots[pos] {
                None => return None,
                Some(m) if m.id == id => return Some(pos),
                _ => pos = (pos + 1) & mask,
            }
        }
    }

    /// `put(id, modifier)`
    pub fn put(&mut self, m: Modifier) {
        if let Some(pos) = self.find(m.id) {
            self.slots[pos] = Some(m);
            return;
        }
        let mask = self.mask();
        let mut pos = (mix(m.id.java_hash) as u32 as usize) & mask;
        while self.slots[pos].is_some() {
            pos = (pos + 1) & mask;
        }
        self.slots[pos] = Some(m);
        self.size += 1;
        if self.size > Self::max_fill(self.slots.len()) {
            // if (size++ >= maxFill) rehash(arraySize(size + 1, f))
            let needed = ((self.size + 1) as f32 / 0.75f32).ceil() as usize;
            self.rehash(needed.next_power_of_two().max(2));
        }
    }

    /// `rehash(newN)`: re-inserts by descending old slot index.
    fn rehash(&mut self, new_n: usize) {
        let old = std::mem::replace(&mut self.slots, vec![None; new_n]);
        let mask = new_n - 1;
        for m in old.into_iter().rev().flatten() {
            let mut pos = (mix(m.id.java_hash) as u32 as usize) & mask;
            while self.slots[pos].is_some() {
                pos = (pos + 1) & mask;
            }
            self.slots[pos] = Some(m);
        }
    }

    /// `remove(id)` with fastutil's `shiftKeys`.
    pub fn remove(&mut self, id: ModifierId) -> bool {
        let Some(mut pos) = self.find(id) else {
            return false;
        };
        self.size -= 1;
        let mask = self.mask();
        loop {
            let last = pos;
            pos = (pos + 1) & mask;
            loop {
                let Some(curr) = self.slots[pos] else {
                    self.slots[last] = None;
                    // fastutil would shrink when n > minN && size < maxFill / 4 && n > 16; the
                    // table never grows past its initial 32 slots in practice.
                    let n = self.slots.len();
                    if n > 32 && self.size < Self::max_fill(n) / 4 {
                        self.rehash(n / 2);
                    }
                    return true;
                };
                let slot = (mix(curr.id.java_hash) as u32 as usize) & mask;
                let stop = if last <= pos { last >= slot || slot > pos } else { last >= slot && slot > pos };
                if stop {
                    self.slots[last] = Some(curr);
                    break;
                }
                pos = (pos + 1) & mask;
            }
        }
    }

    pub fn clear(&mut self) {
        // The map object survives `removeModifiers()`; all slots end up null.
        for s in self.slots.iter_mut() {
            *s = None;
        }
        self.size = 0;
    }

    /// Iteration in fastutil order (descending slot index).
    pub fn iter(&self) -> impl Iterator<Item = &Modifier> {
        self.slots.iter().rev().flatten()
    }

    pub fn len(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }
}

/// `AttributeInstance`
#[derive(Clone, Debug)]
pub struct AttributeInstance {
    pub attribute: Attribute,
    base_value: f64,
    by_operation: [ModifierTable; 3],
    /// `modifierById` (an array map: insertion order).
    by_id: Vec<Modifier>,
    dirty: bool,
    cached_value: f64,
}

impl AttributeInstance {
    pub fn new(attribute: Attribute) -> AttributeInstance {
        AttributeInstance {
            attribute,
            base_value: attribute.range().0,
            by_operation: Default::default(),
            by_id: Vec::new(),
            dirty: true,
            cached_value: 0.0,
        }
    }

    /// `getBaseValue()`
    pub fn base_value(&self) -> f64 {
        self.base_value
    }

    /// `setBaseValue(double)`; returns whether the instance became dirty.
    pub fn set_base_value(&mut self, v: f64) -> bool {
        if v != self.base_value {
            self.base_value = v;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// `hasModifier(id)`
    pub fn has_modifier(&self, id: ModifierId) -> bool {
        self.by_id.iter().any(|m| m.id == id)
    }

    pub fn modifiers(&self) -> &[Modifier] {
        &self.by_id
    }

    /// `addTransientModifier(modifier)`; returns false where Java throws
    /// ("Modifier is already applied on this attribute!").
    pub fn add_transient_modifier(&mut self, m: Modifier) -> bool {
        if self.has_modifier(m.id) {
            return false;
        }
        self.by_id.push(m);
        self.by_operation[m.operation as usize].put(m);
        self.dirty = true;
        true
    }

    /// `removeModifier(id)`
    pub fn remove_modifier(&mut self, id: ModifierId) -> bool {
        let Some(i) = self.by_id.iter().position(|m| m.id == id) else {
            return false;
        };
        let m = self.by_id.remove(i);
        self.by_operation[m.operation as usize].remove(id);
        self.dirty = true;
        true
    }

    /// `removeModifiers()`
    pub fn remove_modifiers(&mut self) {
        if !self.by_id.is_empty() {
            self.dirty = true;
        }
        self.by_id.clear();
        for t in self.by_operation.iter_mut() {
            t.clear();
        }
    }

    /// `replaceFrom(other)`
    pub fn replace_from(&mut self, other: &AttributeInstance) {
        self.base_value = other.base_value;
        self.by_id = other.by_id.clone();
        self.by_operation = Default::default();
        for (i, t) in other.by_operation.iter().enumerate() {
            // putAll iterates the source map in its iteration order.
            for m in t.iter() {
                self.by_operation[i].put(*m);
            }
        }
        self.dirty = true;
    }

    /// `getValue()`
    #[inline]
    pub fn value(&mut self) -> f64 {
        if self.dirty {
            self.cached_value = self.calculate_value();
            self.dirty = false;
        }
        self.cached_value
    }

    /// `calculateValue()`
    fn calculate_value(&self) -> f64 {
        let mut base = self.base_value;
        for m in self.by_operation[Operation::AddValue as usize].iter() {
            base += m.amount;
        }
        let mut result = base;
        for m in self.by_operation[Operation::AddMultipliedBase as usize].iter() {
            result += base * m.amount;
        }
        for m in self.by_operation[Operation::AddMultipliedTotal as usize].iter() {
            result *= 1.0 + m.amount;
        }
        // RangedAttribute.sanitizeValue
        let (_, min, max) = self.attribute.range();
        if result.is_nan() {
            min
        } else {
            golem_math::mth::clamp(result, min, max)
        }
    }
}

/// `AttributeMap` of the local player.
#[derive(Clone, Debug)]
pub struct AttributeMap {
    instances: [AttributeInstance; ATTRIBUTE_COUNT],
    /// `attributesToUpdate` membership (drives `onAttributeUpdated` in `refreshDirtyAttributes`).
    to_update: [bool; ATTRIBUTE_COUNT],
}

impl Default for AttributeMap {
    fn default() -> Self {
        AttributeMap { instances: Attribute::ALL.map(AttributeInstance::new), to_update: [false; ATTRIBUTE_COUNT] }
    }
}

impl AttributeMap {
    /// `getValue(attribute)`
    #[inline(always)]
    pub fn value(&mut self, a: Attribute) -> f64 {
        self.instances[a as usize].value()
    }

    pub fn instance(&self, a: Attribute) -> &AttributeInstance {
        &self.instances[a as usize]
    }

    /// Mutable access; any change marks the attribute for `onAttributeUpdated`.
    pub fn instance_mut(&mut self, a: Attribute) -> &mut AttributeInstance {
        self.to_update[a as usize] = true;
        &mut self.instances[a as usize]
    }

    /// `handleUpdateAttributes` for one `AttributeSnapshot`:
    /// `setBaseValue(base); removeModifiers(); addTransientModifier(each)`.
    pub fn apply_snapshot(&mut self, a: Attribute, base: f64, modifiers: &[Modifier]) {
        let inst = &mut self.instances[a as usize];
        inst.set_base_value(base);
        inst.remove_modifiers();
        for m in modifiers {
            inst.add_transient_modifier(*m);
        }
        self.to_update[a as usize] = true;
    }

    /// `assignAllValues(other)`
    pub fn assign_all_values(&mut self, other: &AttributeMap) {
        for a in Attribute::ALL {
            self.instances[a as usize].replace_from(&other.instances[a as usize]);
            self.to_update[a as usize] = true;
        }
    }

    /// `assignBaseValues(other)`
    pub fn assign_base_values(&mut self, other: &AttributeMap) {
        for a in Attribute::ALL {
            if self.instances[a as usize].set_base_value(other.instances[a as usize].base_value()) {
                self.to_update[a as usize] = true;
            }
        }
    }

    /// Drains `getAttributesToUpdate()`; returns whether `attribute` was in it.
    pub fn take_update(&mut self, a: Attribute) -> bool {
        std::mem::replace(&mut self.to_update[a as usize], false)
    }

    pub fn clear_updates(&mut self) {
        self.to_update = [false; ATTRIBUTE_COUNT];
    }
}

/// `LivingEntity.SPEED_MODIFIER_SPRINTING`: `minecraft:sprinting`, `0.3F`, `ADD_MULTIPLIED_TOTAL`.
pub fn sprinting_modifier() -> Modifier {
    Modifier { id: ModifierId::minecraft("sprinting"), amount: 0.3f32 as f64, operation: Operation::AddMultipliedTotal }
}
