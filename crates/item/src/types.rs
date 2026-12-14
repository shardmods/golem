//! Value types of the data components: `StreamCodec` (`Wire`) and Codec (`Hv`) of each.
//! Field order in `wire_struct!` is the order of `StreamCodec.composite`; `hv` mirrors the
//! `RecordCodecBuilder` (field names, optional-field omission rules).

use crate::hash::{feq, HVal, MapB};
use crate::net::{compact_list, hlist, hstr, ident, sound_hv, sound_is, HashCx, Holder, HolderSet, Hv, SoundHolder, Wire};
use crate::reg::{En, Reg};
use crate::stack::ItemStackTemplate;
use crate::text::Text;
use crate::wire_struct;
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{BlockPos, Rd, Res, Wr};

// ---------------------------------------------------------------- simple records

wire_struct! {
    pub struct UseEffects { pub can_sprint: bool, pub interact_vibrations: bool, pub speed_multiplier: f32 }
}
impl Hv for UseEffects {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .def("can_sprint", !self.can_sprint, || HVal::Bool(true))
            .def("interact_vibrations", self.interact_vibrations, || HVal::Bool(false))
            .def("speed_multiplier", feq(self.speed_multiplier, 0.2), || HVal::Float(self.speed_multiplier))
            .build()
    }
}

wire_struct! {
    pub struct CustomModelData {
        pub floats: Vec<f32>,
        pub flags: Vec<bool>,
        pub strings: Vec<String>,
        pub colors: Vec<i32> => int_vec,
    }
}
impl Hv for CustomModelData {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .def("floats", self.floats.is_empty(), || hlist(&self.floats, |f| HVal::Float(*f)))
            .def("flags", self.flags.is_empty(), || hlist(&self.flags, |f| HVal::Bool(*f)))
            .def("strings", self.strings.is_empty(), || hlist(&self.strings, |s| hstr(s)))
            .def("colors", self.colors.is_empty(), || hlist(&self.colors, |c| HVal::Int(*c)))
            .build()
    }
}

wire_struct! {
    pub struct TooltipDisplay {
        pub hide_tooltip: bool,
        /// Component type network ids, in order.
        pub hidden_components: Vec<i32>,
    }
}
impl Hv for TooltipDisplay {
    fn hv(&self, cx: &HashCx) -> HVal {
        // The set is a ReferenceLinkedOpenHashSet: duplicates collapse, first occurrence wins.
        let mut seen: Vec<i32> = Vec::with_capacity(self.hidden_components.len());
        for c in &self.hidden_components {
            if !seen.contains(c) {
                seen.push(*c);
            }
        }
        MapB::new()
            .def("hide_tooltip", !self.hide_tooltip, || HVal::Bool(true))
            .def("hidden_components", seen.is_empty(), || hlist(&seen, |c| cx.reg(Reg::DATA_COMPONENT_TYPE, *c)))
            .build()
    }
}

wire_struct! {
    pub struct UseCooldown { pub seconds: f32, pub cooldown_group: Option<String> }
}
impl Hv for UseCooldown {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new().f("seconds", HVal::Float(self.seconds)).opt("cooldown_group", self.cooldown_group.as_deref().map(ident)).build()
    }
}

wire_struct! {
    pub struct ToolRule { pub blocks: HolderSet, pub speed: Option<f32>, pub correct_for_drops: Option<bool> }
}
impl Hv for ToolRule {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("blocks", self.blocks.hv(cx, Reg::BLOCK))
            .opt("speed", self.speed.map(HVal::Float))
            .opt("correct_for_drops", self.correct_for_drops.map(HVal::Bool))
            .build()
    }
}
wire_struct! {
    pub struct Tool {
        pub rules: Vec<ToolRule>,
        pub default_mining_speed: f32,
        pub damage_per_block: i32,
        pub can_destroy_blocks_in_creative: bool,
    }
}
impl Hv for Tool {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("rules", hlist(&self.rules, |r| r.hv(cx)))
            .def("default_mining_speed", feq(self.default_mining_speed, 1.0), || HVal::Float(self.default_mining_speed))
            .def("damage_per_block", self.damage_per_block == 1, || HVal::Int(self.damage_per_block))
            .def("can_destroy_blocks_in_creative", self.can_destroy_blocks_in_creative, || HVal::Bool(false))
            .build()
    }
}

wire_struct! {
    pub struct Weapon { pub item_damage_per_attack: i32, pub disable_blocking_for_seconds: f32 }
}
impl Hv for Weapon {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .def("item_damage_per_attack", self.item_damage_per_attack == 1, || HVal::Int(self.item_damage_per_attack))
            .def("disable_blocking_for_seconds", feq(self.disable_blocking_for_seconds, 0.0), || HVal::Float(self.disable_blocking_for_seconds))
            .build()
    }
}

wire_struct! {
    pub struct AttackRange {
        pub min_reach: f32,
        pub max_reach: f32,
        pub min_creative_reach: f32,
        pub max_creative_reach: f32,
        pub hitbox_margin: f32,
        pub mob_factor: f32,
    }
}
impl Hv for AttackRange {
    fn hv(&self, _: &HashCx) -> HVal {
        let f = |m: MapB, n: &'static str, v: f32, d: f32| m.def(n, feq(v, d), || HVal::Float(v));
        let mut m = MapB::new();
        m = f(m, "min_reach", self.min_reach, 0.0);
        m = f(m, "max_reach", self.max_reach, 3.0);
        m = f(m, "min_creative_reach", self.min_creative_reach, 0.0);
        m = f(m, "max_creative_reach", self.max_creative_reach, 5.0);
        m = f(m, "hitbox_margin", self.hitbox_margin, 0.3);
        m = f(m, "mob_factor", self.mob_factor, 1.0);
        m.build()
    }
}

wire_struct! {
    pub struct SwingAnimation { pub kind: i32, pub duration: i32 }
}
impl Hv for SwingAnimation {
    fn hv(&self, cx: &HashCx) -> HVal {
        // DEFAULT = (WHACK, 6)
        let whack = cx.regs.enum_id(En::SwingAnimationType, "whack").unwrap_or(1);
        MapB::new()
            .def("type", self.kind == whack, || cx.en(En::SwingAnimationType, self.kind))
            .def("duration", self.duration == 6, || HVal::Int(self.duration))
            .build()
    }
}

wire_struct! {
    pub struct FoodProperties { pub nutrition: i32, pub saturation: f32, pub can_always_eat: bool }
}
impl Hv for FoodProperties {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .f("nutrition", HVal::Int(self.nutrition))
            .f("saturation", HVal::Float(self.saturation))
            .def("can_always_eat", !self.can_always_eat, || HVal::Bool(true))
            .build()
    }
}

// ---------------------------------------------------------------- effects

wire_struct! {
    /// `MobEffectInstance.Details`
    pub struct EffectDetails {
        pub amplifier: i32,
        pub duration: i32,
        pub ambient: bool,
        pub show_particles: bool,
        pub show_icon: bool,
        pub hidden_effect: Option<Box<EffectDetails>>,
    }
}
impl EffectDetails {
    fn fields(&self) -> MapB {
        // The MobEffectInstance constructor clamps the amplifier to [0, 255]; UNSIGNED_BYTE then writes a byte.
        let amp = self.amplifier.clamp(0, 255);
        MapB::new()
            .def("amplifier", amp == 0, || HVal::Byte(amp as u8 as i8))
            .def("duration", self.duration == 0, || HVal::Int(self.duration))
            .def("ambient", !self.ambient, || HVal::Bool(true))
            .def("show_particles", self.show_particles, || HVal::Bool(false))
            .f("show_icon", HVal::Bool(self.show_icon))
            .opt("hidden_effect", self.hidden_effect.as_ref().map(|h| h.fields().build()))
    }
}
wire_struct! {
    pub struct MobEffectInstance { pub effect: i32, pub details: EffectDetails }
}
impl Hv for MobEffectInstance {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new().f("id", cx.reg(Reg::MOB_EFFECT, self.effect)).merge(self.details.fields()).build()
    }
}
impl MobEffectInstance {
    /// As seen through `PotionContents.customEffects()`, which hands out `new MobEffectInstance(copy)`
    /// copies: the copy constructor does not carry the hidden effect over, so the game never
    /// encodes it (neither into hashes nor back onto the wire).
    fn hv_copy(&self, cx: &HashCx) -> HVal {
        let mut f = self.details.fields();
        f.0.retain(|(k, _)| *k != HVal::str("hidden_effect"));
        MapB::new().f("id", cx.reg(Reg::MOB_EFFECT, self.effect)).merge(f).build()
    }
}

/// `ConsumeEffect` (dispatched on `minecraft:consume_effect_type`).
#[derive(Clone, Debug, PartialEq)]
pub enum ConsumeEffect {
    ApplyEffects { effects: Vec<MobEffectInstance>, probability: f32 },
    RemoveEffects { effects: HolderSet },
    ClearAllEffects,
    /// `directional_particles` exists from 26.3 (true before).
    TeleportRandomly { diameter: f32, directional_particles: bool },
    PlaySound { sound: SoundHolder },
}
impl Wire for ConsumeEffect {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        use crate::kind_gen::ConsumeEffectKind as K;
        let id = r.varint()?;
        Ok(match K::from_id(v, id).ok_or(golem::wire::WireError::Bad("unknown consume effect type"))? {
            K::ApplyEffects => ConsumeEffect::ApplyEffects { effects: Vec::dec(r, v)?, probability: r.f32()? },
            K::RemoveEffects => ConsumeEffect::RemoveEffects { effects: HolderSet::dec(r, v)? },
            K::ClearAllEffects => ConsumeEffect::ClearAllEffects,
            K::TeleportRandomly => ConsumeEffect::TeleportRandomly { diameter: r.f32()?, directional_particles: if v >= Version::V26_3 { r.bool()? } else { true } },
            K::PlaySound => ConsumeEffect::PlaySound { sound: Holder::dec(r, v)? },
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        use crate::kind_gen::ConsumeEffectKind as K;
        let id = |k: K| k.id(v).unwrap_or(0);
        match self {
            ConsumeEffect::ApplyEffects { effects, probability } => {
                w.varint(id(K::ApplyEffects));
                effects.enc(w, v);
                w.f32(*probability);
            }
            ConsumeEffect::RemoveEffects { effects } => {
                w.varint(id(K::RemoveEffects));
                effects.enc(w, v);
            }
            ConsumeEffect::ClearAllEffects => w.varint(id(K::ClearAllEffects)),
            ConsumeEffect::TeleportRandomly { diameter, directional_particles } => {
                w.varint(id(K::TeleportRandomly));
                w.f32(*diameter);
                if v >= Version::V26_3 {
                    w.bool(*directional_particles);
                }
            }
            ConsumeEffect::PlaySound { sound } => {
                w.varint(id(K::PlaySound));
                sound.enc(w, v);
            }
        }
    }
}
impl Hv for ConsumeEffect {
    fn hv(&self, cx: &HashCx) -> HVal {
        let t = |n: &'static str| MapB::new().f("type", HVal::str(n));
        match self {
            ConsumeEffect::ApplyEffects { effects, probability } => t("minecraft:apply_effects")
                .f("effects", hlist(effects, |e| e.hv(cx)))
                .def("probability", feq(*probability, 1.0), || HVal::Float(*probability)),
            ConsumeEffect::RemoveEffects { effects } => t("minecraft:remove_effects").f("effects", effects.hv(cx, Reg::MOB_EFFECT)),
            ConsumeEffect::ClearAllEffects => t("minecraft:clear_all_effects"),
            ConsumeEffect::TeleportRandomly { diameter, directional_particles } => t("minecraft:teleport_randomly")
                .def("diameter", feq(*diameter, 16.0), || HVal::Float(*diameter))
                .def("directional_particles", *directional_particles, || HVal::Bool(false)),
            ConsumeEffect::PlaySound { sound } => t("minecraft:play_sound").f("sound", sound_hv(sound, cx)),
        }
        .build()
    }
}

wire_struct! {
    pub struct Consumable {
        pub consume_seconds: f32,
        pub animation: i32,
        pub sound: SoundHolder,
        pub has_consume_particles: bool,
        pub on_consume_effects: Vec<ConsumeEffect>,
    }
}
impl Hv for Consumable {
    fn hv(&self, cx: &HashCx) -> HVal {
        let eat = cx.regs.enum_id(En::ItemUseAnimation, "eat").unwrap_or(1);
        MapB::new()
            .def("consume_seconds", feq(self.consume_seconds, 1.6), || HVal::Float(self.consume_seconds))
            .def("animation", self.animation == eat, || cx.en(En::ItemUseAnimation, self.animation))
            .def("sound", sound_is(&self.sound, cx, "minecraft:entity.generic.eat"), || sound_hv(&self.sound, cx))
            .def("has_consume_particles", self.has_consume_particles, || HVal::Bool(false))
            .def("on_consume_effects", self.on_consume_effects.is_empty(), || hlist(&self.on_consume_effects, |e| e.hv(cx)))
            .build()
    }
}

wire_struct! {
    pub struct DeathProtection { pub death_effects: Vec<ConsumeEffect> }
}
impl Hv for DeathProtection {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new().def("death_effects", self.death_effects.is_empty(), || hlist(&self.death_effects, |e| e.hv(cx))).build()
    }
}

wire_struct! {
    pub struct SuspiciousStewEffect { pub effect: i32, pub duration: i32 }
}
impl Hv for SuspiciousStewEffect {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new().f("id", cx.reg(Reg::MOB_EFFECT, self.effect)).def("duration", self.duration == 160, || HVal::Int(self.duration)).build()
    }
}

wire_struct! {
    pub struct PotionContents {
        pub potion: Option<i32>,
        pub custom_color: Option<i32> => opt_int,
        pub custom_effects: Vec<MobEffectInstance>,
        pub custom_name: Option<String>,
    }
}
impl Hv for PotionContents {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .opt("potion", self.potion.map(|p| cx.reg(Reg::POTION, p)))
            .opt("custom_color", self.custom_color.map(HVal::Int))
            .def("custom_effects", self.custom_effects.is_empty(), || hlist(&self.custom_effects, |e| e.hv_copy(cx)))
            .opt("custom_name", self.custom_name.as_deref().map(hstr))
            .build()
    }
}

// ---------------------------------------------------------------- blocking / weapons

wire_struct! {
    pub struct DamageReduction {
        pub horizontal_blocking_angle: f32,
        pub kind: Option<HolderSet>,
        pub base: f32,
        pub factor: f32,
    }
}
impl Hv for DamageReduction {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .def("horizontal_blocking_angle", feq(self.horizontal_blocking_angle, 90.0), || HVal::Float(self.horizontal_blocking_angle))
            .opt("type", self.kind.as_ref().map(|t| t.hv(cx, Reg::DAMAGE_TYPE)))
            .f("base", HVal::Float(self.base))
            .f("factor", HVal::Float(self.factor))
            .build()
    }
}
wire_struct! {
    pub struct ItemDamageFunction { pub threshold: f32, pub base: f32, pub factor: f32 }
}
wire_struct! {
    pub struct BlocksAttacks {
        pub block_delay_seconds: f32,
        pub disable_cooldown_scale: f32,
        pub damage_reductions: Vec<DamageReduction>,
        pub item_damage: ItemDamageFunction,
        pub bypassed_by: Option<HolderSet>,
        pub block_sound: Option<SoundHolder>,
        pub disable_sound: Option<SoundHolder>,
    }
}
impl Hv for BlocksAttacks {
    fn hv(&self, cx: &HashCx) -> HVal {
        // Defaults: [DamageReduction(90, empty, 0, 1)] and ItemDamageFunction(1, 0, 1); record equality on floats is bitwise.
        let dr_default = self.damage_reductions.len() == 1 && {
            let d = &self.damage_reductions[0];
            feq(d.horizontal_blocking_angle, 90.0) && d.kind.is_none() && feq(d.base, 0.0) && feq(d.factor, 1.0)
        };
        let id = &self.item_damage;
        let id_default = feq(id.threshold, 1.0) && feq(id.base, 0.0) && feq(id.factor, 1.0);
        MapB::new()
            .def("block_delay_seconds", feq(self.block_delay_seconds, 0.0), || HVal::Float(self.block_delay_seconds))
            .def("disable_cooldown_scale", feq(self.disable_cooldown_scale, 1.0), || HVal::Float(self.disable_cooldown_scale))
            .def("damage_reductions", dr_default, || hlist(&self.damage_reductions, |d| d.hv(cx)))
            .def("item_damage", id_default, || {
                MapB::new().f("threshold", HVal::Float(id.threshold)).f("base", HVal::Float(id.base)).f("factor", HVal::Float(id.factor)).build()
            })
            .opt("bypassed_by", self.bypassed_by.as_ref().map(|t| t.hv(cx, Reg::DAMAGE_TYPE)))
            .opt("block_sound", self.block_sound.as_ref().map(|s| sound_hv(s, cx)))
            .opt("disabled_sound", self.disable_sound.as_ref().map(|s| sound_hv(s, cx)))
            .build()
    }
}

wire_struct! {
    pub struct PiercingWeapon {
        pub deals_knockback: bool,
        pub dismounts: bool,
        pub sound: Option<SoundHolder>,
        pub hit_sound: Option<SoundHolder>,
    }
}
impl Hv for PiercingWeapon {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .def("deals_knockback", self.deals_knockback, || HVal::Bool(false))
            .def("dismounts", !self.dismounts, || HVal::Bool(true))
            .opt("sound", self.sound.as_ref().map(|s| sound_hv(s, cx)))
            .opt("hit_sound", self.hit_sound.as_ref().map(|s| sound_hv(s, cx)))
            .build()
    }
}

wire_struct! {
    pub struct KineticCondition { pub max_duration_ticks: i32, pub min_speed: f32, pub min_relative_speed: f32 }
}
impl Hv for KineticCondition {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .f("max_duration_ticks", HVal::Int(self.max_duration_ticks))
            .def("min_speed", feq(self.min_speed, 0.0), || HVal::Float(self.min_speed))
            .def("min_relative_speed", feq(self.min_relative_speed, 0.0), || HVal::Float(self.min_relative_speed))
            .build()
    }
}
wire_struct! {
    pub struct KineticWeapon {
        pub contact_cooldown_ticks: i32,
        pub delay_ticks: i32,
        pub dismount_conditions: Option<KineticCondition>,
        pub knockback_conditions: Option<KineticCondition>,
        pub damage_conditions: Option<KineticCondition>,
        pub forward_movement: f32,
        pub damage_multiplier: f32,
        pub sound: Option<SoundHolder>,
        pub hit_sound: Option<SoundHolder>,
    }
}
impl Hv for KineticWeapon {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .def("contact_cooldown_ticks", self.contact_cooldown_ticks == 10, || HVal::Int(self.contact_cooldown_ticks))
            .def("delay_ticks", self.delay_ticks == 0, || HVal::Int(self.delay_ticks))
            .opt("dismount_conditions", self.dismount_conditions.as_ref().map(|c| c.hv(cx)))
            .opt("knockback_conditions", self.knockback_conditions.as_ref().map(|c| c.hv(cx)))
            .opt("damage_conditions", self.damage_conditions.as_ref().map(|c| c.hv(cx)))
            .def("forward_movement", feq(self.forward_movement, 0.0), || HVal::Float(self.forward_movement))
            .def("damage_multiplier", feq(self.damage_multiplier, 1.0), || HVal::Float(self.damage_multiplier))
            .opt("sound", self.sound.as_ref().map(|s| sound_hv(s, cx)))
            .opt("hit_sound", self.hit_sound.as_ref().map(|s| sound_hv(s, cx)))
            .build()
    }
}

// ---------------------------------------------------------------- equipment

wire_struct! {
    pub struct Equippable {
        pub slot: i32,
        pub equip_sound: SoundHolder,
        pub asset_id: Option<String>,
        pub camera_overlay: Option<String>,
        pub allowed_entities: Option<HolderSet>,
        pub dispensable: bool,
        pub swappable: bool,
        pub damage_on_hurt: bool,
        pub equip_on_interact: bool,
        pub can_be_sheared: bool,
        pub shearing_sound: SoundHolder,
    }
}
impl Hv for Equippable {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("slot", cx.en(En::EquipmentSlot, self.slot))
            .def("equip_sound", sound_is(&self.equip_sound, cx, "minecraft:item.armor.equip_generic"), || sound_hv(&self.equip_sound, cx))
            .opt("asset_id", self.asset_id.as_deref().map(ident))
            .opt("camera_overlay", self.camera_overlay.as_deref().map(ident))
            .opt("allowed_entities", self.allowed_entities.as_ref().map(|s| s.hv(cx, Reg::ENTITY_TYPE)))
            .def("dispensable", self.dispensable, || HVal::Bool(false))
            .def("swappable", self.swappable, || HVal::Bool(false))
            .def("damage_on_hurt", self.damage_on_hurt, || HVal::Bool(false))
            .def("equip_on_interact", !self.equip_on_interact, || HVal::Bool(true))
            .def("can_be_sheared", !self.can_be_sheared, || HVal::Bool(true))
            .def("shearing_sound", sound_is(&self.shearing_sound, cx, "minecraft:item.shears.snip"), || sound_hv(&self.shearing_sound, cx))
            .build()
    }
}

/// `AttributeModifier` + slot + display.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeEntry {
    pub attribute: i32,
    pub id: String,
    pub amount: f64,
    pub operation: i32,
    pub slot: i32,
    pub display: AttributeDisplay,
}
#[derive(Clone, Debug, PartialEq)]
pub enum AttributeDisplay {
    Default,
    Hidden,
    Override(Text),
}
impl Wire for AttributeEntry {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(AttributeEntry {
            attribute: r.varint()?,
            id: r.string()?,
            amount: r.f64()?,
            operation: r.varint()?,
            slot: r.varint()?,
            display: match r.varint()? {
                0 => AttributeDisplay::Default,
                1 => AttributeDisplay::Hidden,
                2 => AttributeDisplay::Override(Text::dec(r, v)?),
                _ => return Err(golem::wire::WireError::Bad("unknown attribute display type")),
            },
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.attribute);
        w.str(&self.id);
        w.f64(self.amount);
        w.varint(self.operation);
        w.varint(self.slot);
        match &self.display {
            AttributeDisplay::Default => w.varint(0),
            AttributeDisplay::Hidden => w.varint(1),
            AttributeDisplay::Override(t) => {
                w.varint(2);
                t.enc(w, v)
            }
        }
    }
}
impl Hv for AttributeEntry {
    fn hv(&self, cx: &HashCx) -> HVal {
        let any = cx.regs.enum_id(En::EquipmentSlotGroup, "any").unwrap_or(0);
        MapB::new()
            .f("type", cx.reg(Reg::ATTRIBUTE, self.attribute))
            .f("id", ident(&self.id))
            .f("amount", HVal::Double(self.amount))
            .f("operation", cx.en(En::AttributeOperation, self.operation))
            .def("slot", self.slot == any, || cx.en(En::EquipmentSlotGroup, self.slot))
            .opt("display", match &self.display {
                AttributeDisplay::Default => None,
                AttributeDisplay::Hidden => Some(MapB::new().f("type", HVal::str("hidden")).build()),
                AttributeDisplay::Override(t) => Some(MapB::new().f("type", HVal::str("override")).f("value", t.hv(cx)).build()),
            })
            .build()
    }
}

// ---------------------------------------------------------------- inline-or-reference registry values

/// `TrimMaterial` (direct form).
#[derive(Clone, Debug, PartialEq)]
pub struct TrimMaterial {
    /// `asset_name` (<= 26.2) or `palette_id` (26.3).
    pub asset: String,
    /// `override_armor_assets` (<= 26.2 only).
    pub override_armor_assets: Vec<(String, String)>,
    pub description: Text,
}
impl Wire for TrimMaterial {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let asset = r.string()?;
        let override_armor_assets = if v >= Version::V26_3 { Vec::new() } else { Vec::dec(r, v)? };
        Ok(TrimMaterial { asset, override_armor_assets, description: Text::dec(r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.str(&self.asset);
        if v < Version::V26_3 {
            self.override_armor_assets.enc(w, v);
        }
        self.description.enc(w, v);
    }
}
impl Hv for TrimMaterial {
    fn hv(&self, cx: &HashCx) -> HVal {
        if cx.v >= Version::V26_3 {
            return MapB::new().f("palette_id", ident(&self.asset)).f("description", self.description.hv(cx)).build();
        }
        MapB::new()
            .f("asset_name", hstr(&self.asset))
            .def("override_armor_assets", self.override_armor_assets.is_empty(), || {
                HVal::Map(crate::net::dedup_last(&self.override_armor_assets).iter().map(|(k, v)| (ident(k), hstr(v))).collect())
            })
            .f("description", self.description.hv(cx))
            .build()
    }
}
wire_struct! {
    /// `TrimPattern` (direct form).
    pub struct TrimPattern { pub asset_id: String, pub description: Text, pub decal: bool }
}
impl Hv for TrimPattern {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new().f("asset_id", ident(&self.asset_id)).f("description", self.description.hv(cx)).f("decal", HVal::Bool(self.decal)).build()
    }
}
wire_struct! {
    pub struct ArmorTrim { pub material: Holder<TrimMaterial>, pub pattern: Holder<TrimPattern> }
}
impl Hv for ArmorTrim {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("material", self.material.hv_file(cx, Reg::TRIM_MATERIAL, |d| d.hv(cx)))
            .f("pattern", self.pattern.hv_file(cx, Reg::TRIM_PATTERN, |d| d.hv(cx)))
            .build()
    }
}

/// `Instrument` (direct form).
#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub sound_event: SoundHolder,
    pub use_duration: f32,
    pub range: f32,
    /// 26.3+ (0 before).
    pub durability_damage: i32,
    pub description: Text,
}
impl Wire for Instrument {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(Instrument {
            sound_event: Holder::dec(r, v)?,
            use_duration: r.f32()?,
            range: r.f32()?,
            durability_damage: if v >= Version::V26_3 { r.varint()? } else { 0 },
            description: Text::dec(r, v)?,
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        self.sound_event.enc(w, v);
        w.f32(self.use_duration);
        w.f32(self.range);
        if v >= Version::V26_3 {
            w.varint(self.durability_damage);
        }
        self.description.enc(w, v);
    }
}
impl Hv for Instrument {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("sound_event", sound_hv(&self.sound_event, cx))
            .f("use_duration", HVal::Float(self.use_duration))
            .f("range", HVal::Float(self.range))
            .def("durability_damage", self.durability_damage == 0, || HVal::Int(self.durability_damage))
            .f("description", self.description.hv(cx))
            .build()
    }
}

wire_struct! {
    /// `JukeboxSong` (direct form; its Codec is registry-fixed, so a direct holder cannot be hashed).
    pub struct JukeboxSong { pub sound_event: SoundHolder, pub description: Text, pub length_in_seconds: f32, pub comparator_output: i32 }
}

wire_struct! {
    /// `BannerPattern` (direct form).
    pub struct BannerPattern { pub asset_id: String, pub translation_key: String }
}
impl Hv for BannerPattern {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new().f("asset_id", ident(&self.asset_id)).f("translation_key", hstr(&self.translation_key)).build()
    }
}
wire_struct! {
    pub struct BannerLayer { pub pattern: Holder<BannerPattern>, pub color: i32 }
}
impl Hv for BannerLayer {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("pattern", self.pattern.hv_file(cx, Reg::BANNER_PATTERN, |d| d.hv(cx)))
            .f("color", cx.en(En::DyeColor, self.color))
            .build()
    }
}

wire_struct! {
    /// `PaintingVariant` (direct form; registry-fixed Codec).
    pub struct PaintingVariant { pub width: i32, pub height: i32, pub asset_id: String, pub title: Option<Text>, pub author: Option<Text> }
}

// ---------------------------------------------------------------- books

/// `Filterable<T>`
#[derive(Clone, Debug, PartialEq)]
pub struct Filterable<T> {
    pub raw: T,
    pub filtered: Option<T>,
}
impl<T: Wire> Wire for Filterable<T> {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(Filterable { raw: T::dec(r, v)?, filtered: Option::dec(r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        self.raw.enc(w, v);
        self.filtered.enc(w, v);
    }
}
impl<T> Filterable<T> {
    /// `Filterable.codec`: always the full `{raw, filtered?}` form.
    pub fn hv(&self, f: impl Fn(&T) -> HVal) -> HVal {
        MapB::new().f("raw", f(&self.raw)).opt("filtered", self.filtered.as_ref().map(&f)).build()
    }
}

wire_struct! {
    pub struct WritableBookContent { pub pages: Vec<Filterable<String>> }
}
impl Hv for WritableBookContent {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new().def("pages", self.pages.is_empty(), || hlist(&self.pages, |p| p.hv(|s| hstr(s)))).build()
    }
}
wire_struct! {
    pub struct WrittenBookContent {
        pub title: Filterable<String>,
        pub author: String,
        pub generation: i32,
        pub pages: Vec<Filterable<Text>>,
        pub resolved: bool,
    }
}
impl Hv for WrittenBookContent {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("title", self.title.hv(|s| hstr(s)))
            .f("author", hstr(&self.author))
            .def("generation", self.generation == 0, || HVal::Int(self.generation))
            .def("pages", self.pages.is_empty(), || hlist(&self.pages, |p| p.hv(|t| t.hv(cx))))
            .def("resolved", !self.resolved, || HVal::Bool(true))
            .build()
    }
}

// ---------------------------------------------------------------- fireworks

wire_struct! {
    pub struct FireworkExplosion {
        pub shape: i32,
        pub colors: Vec<i32> => int_vec,
        pub fade_colors: Vec<i32> => int_vec,
        pub has_trail: bool,
        pub has_twinkle: bool,
    }
}
impl Hv for FireworkExplosion {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("shape", cx.en(En::FireworkShape, self.shape))
            .def("colors", self.colors.is_empty(), || hlist(&self.colors, |c| HVal::Int(*c)))
            .def("fade_colors", self.fade_colors.is_empty(), || hlist(&self.fade_colors, |c| HVal::Int(*c)))
            .def("has_trail", !self.has_trail, || HVal::Bool(true))
            .def("has_twinkle", !self.has_twinkle, || HVal::Bool(true))
            .build()
    }
}
wire_struct! {
    pub struct Fireworks { pub flight_duration: i32, pub explosions: Vec<FireworkExplosion> }
}
impl Hv for Fireworks {
    fn hv(&self, cx: &HashCx) -> HVal {
        if !(0..=255).contains(&self.flight_duration) && self.flight_duration > 255 {
            return cx.fail("Unsigned byte was too large");
        }
        MapB::new()
            // ExtraCodecs.UNSIGNED_BYTE writes `(byte)value`
            .def("flight_duration", self.flight_duration == 0, || HVal::Byte(self.flight_duration as i8))
            .def("explosions", self.explosions.is_empty(), || hlist(&self.explosions, |e| e.hv(cx)))
            .build()
    }
}

// ---------------------------------------------------------------- misc

wire_struct! {
    pub struct GlobalPos { pub dimension: String, pub pos: BlockPos => block_pos }
}
wire_struct! {
    pub struct LodestoneTracker { pub target: Option<GlobalPos>, pub tracked: bool }
}
impl Hv for LodestoneTracker {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new()
            .opt("target", self.target.as_ref().map(|t| {
                MapB::new().f("dimension", ident(&t.dimension)).f("pos", HVal::IntArr(vec![t.pos.x, t.pos.y, t.pos.z])).build()
            }))
            .def("tracked", self.tracked, || HVal::Bool(false))
            .build()
    }
}

/// `TypedEntityData<T>`: a registry id plus the rest of the NBT.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedEntityData {
    pub kind: i32,
    pub tag: Tag,
}
impl Wire for TypedEntityData {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(TypedEntityData { kind: r.varint()?, tag: Tag::dec(r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.kind);
        self.tag.enc(w, v);
    }
}
impl TypedEntityData {
    /// The Codec writes the tag with `id` (re)placed by the type key.
    pub fn hv(&self, cx: &HashCx, reg: Reg) -> HVal {
        let mut m = MapB::new();
        if let Tag::Compound(entries) = &self.tag {
            for (k, v) in entries {
                if k != "id" {
                    m = m.kv(hstr(k), HVal::from_nbt(v));
                }
            }
        }
        m.f("id", cx.reg(reg, self.kind)).build()
    }
}

wire_struct! {
    /// `BeehiveBlockEntity.Occupant`
    pub struct BeeOccupant { pub entity_data: TypedEntityData, pub ticks_in_hive: i32, pub min_ticks_in_hive: i32 }
}
impl Hv for BeeOccupant {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .f("entity_data", self.entity_data.hv(cx, Reg::ENTITY_TYPE))
            .f("ticks_in_hive", HVal::Int(self.ticks_in_hive))
            .f("min_ticks_in_hive", HVal::Int(self.min_ticks_in_hive))
            .build()
    }
}

/// `ItemContainerContents`: slots, `None` = empty slot.
pub type ContainerContents = Vec<Option<ItemStackTemplate>>;

pub fn container_hv(items: &ContainerContents, cx: &HashCx) -> HVal {
    HVal::List(
        items
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| MapB::new().f("slot", HVal::Int(i as i32)).f("item", s.hv(cx)).build()))
            .collect(),
    )
}

// ---------------------------------------------------------------- adventure-mode predicates

/// `StatePropertiesPredicate.PropertyMatcher`
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyMatcher {
    pub name: String,
    pub matcher: ValueMatcher,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ValueMatcher {
    Exact(String),
    Range { min: Option<String>, max: Option<String> },
}
impl Wire for PropertyMatcher {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let name = r.string()?;
        let matcher = if r.bool()? {
            ValueMatcher::Exact(r.string()?)
        } else {
            ValueMatcher::Range { min: Option::dec(r, v)?, max: Option::dec(r, v)? }
        };
        Ok(PropertyMatcher { name, matcher })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.str(&self.name);
        match &self.matcher {
            ValueMatcher::Exact(s) => {
                w.bool(true);
                w.str(s)
            }
            ValueMatcher::Range { min, max } => {
                w.bool(false);
                min.enc(w, v);
                max.enc(w, v);
            }
        }
    }
}

/// One entry of `DataComponentPredicate.STREAM_CODEC`: a predicate type (or a bare component
/// type, meaning "has any value") and its Codec-encoded NBT.
#[derive(Clone, Debug, PartialEq)]
pub struct PartialPredicate {
    /// `Ok(id)` in `data_component_predicate_type`, `Err(id)` in `data_component_type`.
    pub kind: Result<i32, i32>,
    pub value: Tag,
}
impl Wire for PartialPredicate {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let kind = if r.bool()? { Ok(r.varint()?) } else { Err(r.varint()?) };
        Ok(PartialPredicate { kind, value: Tag::dec(r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        match self.kind {
            Ok(id) => {
                w.bool(true);
                w.varint(id)
            }
            Err(id) => {
                w.bool(false);
                w.varint(id)
            }
        }
        self.value.enc(w, v);
    }
}

wire_struct! {
    /// `DataComponentMatchers`
    pub struct ComponentMatchers {
        pub exact: Vec<crate::component::Component>,
        pub partial: Vec<PartialPredicate>,
    }
}
impl ComponentMatchers {
    pub fn fields(&self, cx: &HashCx) -> MapB {
        let mut exact = Vec::new();
        for c in &self.exact {
            if !c.kind.is_transient() {
                exact.push((HVal::str(format!("minecraft:{}", c.kind.name())), c.hv(cx)));
            }
        }
        MapB::new().def("components", self.exact.is_empty(), || HVal::Map(exact)).def("predicates", self.partial.is_empty(), || {
            HVal::Map(
                self.partial
                    .iter()
                    .map(|p| match p.kind {
                        Ok(id) => {
                            let name = cx.regs.name(Reg::DATA_COMPONENT_PREDICATE_TYPE, id).unwrap_or("").to_owned();
                            let v = crate::nbtcodec::predicate_value(&name, &p.value, cx);
                            (if name.is_empty() { cx.fail("unknown predicate type") } else { HVal::str(name) }, v)
                        }
                        Err(id) => (cx.reg(Reg::DATA_COMPONENT_TYPE, id), HVal::empty_map()),
                    })
                    .collect(),
            )
        })
    }
}

wire_struct! {
    /// `net.minecraft.advancements.predicates.BlockPredicate`
    pub struct BlockPredicate {
        pub blocks: Option<HolderSet>,
        pub properties: Option<Vec<PropertyMatcher>>,
        pub nbt: Option<Tag>,
        pub components: ComponentMatchers,
    }
}
impl Hv for BlockPredicate {
    fn hv(&self, cx: &HashCx) -> HVal {
        MapB::new()
            .opt("blocks", self.blocks.as_ref().map(|b| b.hv(cx, Reg::BLOCK)))
            .opt("state", self.properties.as_ref().map(|props| {
                HVal::Map(
                    props
                        .iter()
                        .map(|p| {
                            (hstr(&p.name), match &p.matcher {
                                ValueMatcher::Exact(s) => hstr(s),
                                ValueMatcher::Range { min, max } => {
                                    MapB::new().opt("min", min.as_deref().map(hstr)).opt("max", max.as_deref().map(hstr)).build()
                                }
                            })
                        })
                        .collect(),
                )
            }))
            // NbtPredicate.CODEC is TagParser.LENIENT_CODEC: encodes as flattened SNBT.
            .opt("nbt", self.nbt.as_ref().map(|t| HVal::str(crate::snbt::to_snbt(t))))
            .merge(self.components.fields(cx))
            .build()
    }
}

/// `AdventureModePredicate`
pub fn adventure_hv(preds: &[BlockPredicate], cx: &HashCx) -> HVal {
    compact_list(preds.iter().map(|p| p.hv(cx)).collect())
}
