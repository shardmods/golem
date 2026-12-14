//! `TypedDataComponent`: one data component value with its type, and the per-type dispatch of
//! the network codec (`DataComponentType.streamCodec()`) and the Codec side (for hashing).

use crate::hash::{HVal, MapB};
use crate::kind_gen::Kind;
use crate::net::{hlist, hstr, ident, sound_hv, HashCx, Holder, HolderSet, Hv, SoundHolder, Wire};
use crate::profile::Profile;
use crate::reg::{En, Reg};
use crate::stack::ItemStackTemplate;
use crate::text::Text;
use crate::types::*;
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

/// `ResolvableInt` (26.3): a constant or a reference to a context provider.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvableInt {
    Constant(i32),
    Reference(String),
}
/// `ResolvableFloat` (26.3).
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvableFloat {
    Constant(f32),
    Reference(String),
}
impl Wire for ResolvableInt {
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        Ok(if r.bool()? { ResolvableInt::Constant(r.i32()?) } else { ResolvableInt::Reference(r.string()?) })
    }
    fn enc(&self, w: &mut Wr, _: Version) {
        match self {
            ResolvableInt::Constant(v) => {
                w.bool(true);
                w.i32(*v)
            }
            ResolvableInt::Reference(k) => {
                w.bool(false);
                w.str(k)
            }
        }
    }
}
impl Wire for ResolvableFloat {
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        Ok(if r.bool()? { ResolvableFloat::Constant(r.f32()?) } else { ResolvableFloat::Reference(r.string()?) })
    }
    fn enc(&self, w: &mut Wr, _: Version) {
        match self {
            ResolvableFloat::Constant(v) => {
                w.bool(true);
                w.f32(*v)
            }
            ResolvableFloat::Reference(k) => {
                w.bool(false);
                w.str(k)
            }
        }
    }
}
impl ResolvableInt {
    fn hv(&self) -> HVal {
        match self {
            ResolvableInt::Constant(v) => HVal::Int(*v),
            ResolvableInt::Reference(k) => ident(k),
        }
    }
}
impl ResolvableFloat {
    fn hv(&self) -> HVal {
        match self {
            ResolvableFloat::Constant(v) => HVal::Float(*v),
            ResolvableFloat::Reference(k) => ident(k),
        }
    }
}

/// `SignText` (26.3 `sign_text_front` / `sign_text_back`).
#[derive(Clone, Debug, PartialEq)]
pub struct SignText {
    pub messages: [Text; 4],
    pub filtered_messages: Option<[Text; 4]>,
    pub color: i32,
    pub has_glowing_text: bool,
}
fn four_texts(r: &mut Rd, v: Version) -> Res<[Text; 4]> {
    Ok([Text::dec(r, v)?, Text::dec(r, v)?, Text::dec(r, v)?, Text::dec(r, v)?])
}
impl Wire for SignText {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(SignText {
            messages: four_texts(r, v)?,
            filtered_messages: if r.bool()? { Some(four_texts(r, v)?) } else { None },
            color: r.varint()?,
            has_glowing_text: r.bool()?,
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        self.messages.iter().for_each(|t| t.enc(w, v));
        match &self.filtered_messages {
            Some(f) => {
                w.bool(true);
                f.iter().for_each(|t| t.enc(w, v));
            }
            None => w.bool(false),
        }
        w.varint(self.color);
        w.bool(self.has_glowing_text);
    }
}
impl Hv for SignText {
    fn hv(&self, cx: &HashCx) -> HVal {
        let msgs: Vec<HVal> = self.messages.iter().map(|t| t.hv(cx)).collect();
        // SignText.load folds an absent filter into the raw lines; an equal one is not written.
        let filtered = self.filtered_messages.as_ref().map(|f| f.iter().map(|t| t.hv(cx)).collect::<Vec<_>>()).filter(|f| *f != msgs);
        MapB::new()
            .f("messages", HVal::List(msgs))
            .opt("filtered_messages", filtered.map(HVal::List))
            .f("color", cx.en(En::DyeColor, self.color))
            .f("has_glowing_text", HVal::Bool(self.has_glowing_text))
            .build()
    }
}

/// The value of a data component, by wire shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `Unit`
    Unit,
    /// `VAR_INT` integer.
    Int(i32),
    /// Fixed 4-byte integer (colours).
    IntFixed(i32),
    Float(f32),
    Bool(bool),
    Text(Text),
    Lore(Vec<Text>),
    /// An `Identifier`.
    Ident(String),
    /// Raw NBT: custom data, and every component without a dedicated stream codec (those travel
    /// as the NBT their Codec produces).
    Nbt(Tag),
    /// A `VAR_INT` id: an enum constant or a registry element, depending on the component type.
    Id(i32),
    /// `(enchantment id, level)` in wire order.
    Enchantments(Vec<(i32, i32)>),
    Adventure(Vec<BlockPredicate>),
    AttributeModifiers(Vec<AttributeEntry>),
    CustomModelData(Box<CustomModelData>),
    TooltipDisplay(TooltipDisplay),
    UseEffects(UseEffects),
    Food(FoodProperties),
    Consumable(Box<Consumable>),
    Stack(Box<ItemStackTemplate>),
    Stacks(Vec<ItemStackTemplate>),
    UseCooldown(UseCooldown),
    HolderSet(HolderSet),
    Tool(Tool),
    Weapon(Weapon),
    AttackRange(AttackRange),
    Equippable(Box<Equippable>),
    DeathProtection(DeathProtection),
    BlocksAttacks(Box<BlocksAttacks>),
    PiercingWeapon(Box<PiercingWeapon>),
    KineticWeapon(Box<KineticWeapon>),
    SwingAnimation(SwingAnimation),
    PotionContents(Box<PotionContents>),
    StewEffects(Vec<SuspiciousStewEffect>),
    WritableBook(WritableBookContent),
    WrittenBook(Box<WrittenBookContent>),
    Trim(Box<ArmorTrim>),
    EntityData(TypedEntityData),
    Instrument(Holder<Instrument>),
    TrimMaterial(Holder<TrimMaterial>),
    JukeboxSong(Holder<JukeboxSong>),
    Lodestone(Box<LodestoneTracker>),
    FireworkExplosion(Box<FireworkExplosion>),
    Fireworks(Fireworks),
    Profile(Box<Profile>),
    BannerPatterns(Vec<BannerLayer>),
    /// Item ids (<= 26.2).
    PotDecorations(Vec<i32>),
    /// back, left, right, front (26.3).
    PotStacks(Box<[Option<ItemStackTemplate>; 4]>),
    Container(ContainerContents),
    BlockState(Vec<(String, String)>),
    Bees(Vec<BeeOccupant>),
    Sound(SoundHolder),
    Painting(Holder<PaintingVariant>),
    ResInt(ResolvableInt),
    Fuel(ResolvableInt, ResolvableFloat),
    MobVisibility(HolderSet, f32),
    SignText(Box<SignText>),
}

/// A typed component value.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub kind: Kind,
    pub value: Value,
}

impl Kind {
    /// Components without a persistent Codec: never part of a Codec-encoded patch, and hashing
    /// them fails on the real client.
    pub fn is_transient(self) -> bool {
        matches!(self, Kind::CreativeSlotLock | Kind::AdditionalTradeCost | Kind::MapPostProcessing)
    }
    /// `minecraft:<path>`
    pub fn key(self) -> String {
        format!("minecraft:{}", self.name())
    }
    /// The enum behind an id-valued component, if it is an enum.
    fn id_enum(self) -> Option<En> {
        Some(match self {
            Kind::Rarity => En::Rarity,
            Kind::Dye | Kind::BaseColor | Kind::WolfCollar | Kind::TropicalFishBaseColor | Kind::TropicalFishPatternColor | Kind::CatCollar | Kind::SheepColor | Kind::ShulkerColor | Kind::CushionColor => {
                En::DyeColor
            }
            Kind::FoxVariant => En::FoxVariant,
            Kind::SalmonSize => En::SalmonVariant,
            Kind::ParrotVariant => En::ParrotVariant,
            Kind::TropicalFishPattern => En::TropicalFishPattern,
            Kind::MooshroomVariant => En::MooshroomVariant,
            Kind::RabbitVariant => En::RabbitVariant,
            Kind::HorseVariant => En::HorseVariant,
            Kind::LlamaVariant => En::LlamaVariant,
            Kind::AxolotlVariant => En::AxolotlVariant,
            Kind::MapPostProcessing => En::MapPostProcessing,
            _ => return None,
        })
    }
    /// The registry behind an id-valued component, if it is a registry holder.
    fn id_registry(self) -> Option<Reg> {
        Some(match self {
            Kind::DamageType => Reg::DAMAGE_TYPE,
            Kind::VillagerVariant => Reg::VILLAGER_TYPE,
            Kind::WolfVariant => Reg::WOLF_VARIANT,
            Kind::WolfSoundVariant => Reg::WOLF_SOUND_VARIANT,
            Kind::PigVariant => Reg::PIG_VARIANT,
            Kind::PigSoundVariant => Reg::PIG_SOUND_VARIANT,
            Kind::CowVariant => Reg::COW_VARIANT,
            Kind::CowSoundVariant => Reg::COW_SOUND_VARIANT,
            Kind::ChickenVariant => Reg::CHICKEN_VARIANT,
            Kind::ChickenSoundVariant => Reg::CHICKEN_SOUND_VARIANT,
            Kind::ZombieNautilusVariant => Reg::ZOMBIE_NAUTILUS_VARIANT,
            Kind::FrogVariant => Reg::FROG_VARIANT,
            Kind::CatVariant => Reg::CAT_VARIANT,
            Kind::CatSoundVariant => Reg::CAT_SOUND_VARIANT,
            Kind::BlockTransformer => Reg::BLOCK_TRANSFORMER,
            Kind::ProvidesPotteryPattern => Reg::DECORATED_POT_PATTERN,
            _ => return None,
        })
    }
}

fn dec_instrument(r: &mut Rd, v: Version) -> Res<Holder<Instrument>> {
    Holder::dec(r, v)
}

impl Component {
    /// `type.streamCodec().decode` for a component whose type id has already been read.
    pub fn decode_value(kind: Kind, r: &mut Rd, v: Version) -> Res<Value> {
        use Kind as K;
        Ok(match kind {
            K::CustomData | K::BucketEntityData => Value::Nbt(Tag::dec(r, v)?),
            // No dedicated stream codec: `ByteBufCodecs.fromCodecWithRegistries(codec)`.
            K::IntangibleProjectile | K::MapDecorations | K::DebugStickState | K::Recipes | K::Lock | K::ContainerLoot => Value::Nbt(Tag::dec(r, v)?),
            K::MaxStackSize | K::MaxDamage | K::Damage | K::RepairCost | K::AdditionalTradeCost | K::MapId | K::OminousBottleAmplifier | K::Enchantable | K::VillagerFood => {
                Value::Int(r.varint()?)
            }
            K::Unbreakable | K::CreativeSlotLock | K::Glider | K::Waxed => Value::Unit,
            K::UseEffects => Value::UseEffects(UseEffects::dec(r, v)?),
            K::CustomName | K::ItemName => Value::Text(Text::dec(r, v)?),
            K::MinimumAttackCharge | K::PotionDurationScale => Value::Float(r.f32()?),
            K::ItemModel | K::TooltipStyle | K::NoteBlockSound => Value::Ident(r.string()?),
            K::Lore => Value::Lore(Vec::dec(r, v)?),
            K::Enchantments | K::StoredEnchantments => Value::Enchantments(Vec::dec(r, v)?),
            K::CanPlaceOn | K::CanBreak => Value::Adventure(Vec::dec(r, v)?),
            K::AttributeModifiers => Value::AttributeModifiers(Vec::dec(r, v)?),
            K::CustomModelData => Value::CustomModelData(Box::dec(r, v)?),
            K::TooltipDisplay => Value::TooltipDisplay(TooltipDisplay::dec(r, v)?),
            K::EnchantmentGlintOverride => Value::Bool(r.bool()?),
            K::Food => Value::Food(FoodProperties::dec(r, v)?),
            K::Consumable => Value::Consumable(Box::dec(r, v)?),
            K::UseRemainder | K::SulfurCubeContent => Value::Stack(Box::dec(r, v)?),
            K::UseCooldown => Value::UseCooldown(UseCooldown::dec(r, v)?),
            K::DamageResistant | K::Repairable | K::ProvidesBannerPatterns => Value::HolderSet(HolderSet::dec(r, v)?),
            K::Tool => Value::Tool(Tool::dec(r, v)?),
            K::Weapon => Value::Weapon(Weapon::dec(r, v)?),
            K::AttackRange => Value::AttackRange(AttackRange::dec(r, v)?),
            K::Equippable => Value::Equippable(Box::dec(r, v)?),
            K::DeathProtection => Value::DeathProtection(DeathProtection::dec(r, v)?),
            K::BlocksAttacks => Value::BlocksAttacks(Box::dec(r, v)?),
            K::PiercingWeapon => Value::PiercingWeapon(Box::dec(r, v)?),
            K::KineticWeapon => Value::KineticWeapon(Box::dec(r, v)?),
            K::SwingAnimation | K::AttackAnimation | K::InteractAnimation => Value::SwingAnimation(SwingAnimation::dec(r, v)?),
            K::DyedColor | K::MapColor => Value::IntFixed(r.i32()?),
            K::ChargedProjectiles | K::BundleContents => Value::Stacks(Vec::dec(r, v)?),
            K::PotionContents => Value::PotionContents(Box::dec(r, v)?),
            K::SuspiciousStewEffects => Value::StewEffects(Vec::dec(r, v)?),
            K::WritableBookContent => Value::WritableBook(WritableBookContent::dec(r, v)?),
            K::WrittenBookContent => Value::WrittenBook(Box::dec(r, v)?),
            K::Trim => Value::Trim(Box::dec(r, v)?),
            K::EntityData | K::BlockEntityData => Value::EntityData(TypedEntityData::dec(r, v)?),
            K::Instrument => Value::Instrument(dec_instrument(r, v)?),
            K::ProvidesTrimMaterial => Value::TrimMaterial(Holder::dec(r, v)?),
            K::JukeboxPlayable => Value::JukeboxSong(Holder::dec(r, v)?),
            K::LodestoneTracker => Value::Lodestone(Box::dec(r, v)?),
            K::FireworkExplosion => Value::FireworkExplosion(Box::dec(r, v)?),
            K::Fireworks => Value::Fireworks(Fireworks::dec(r, v)?),
            K::Profile => Value::Profile(Box::dec(r, v)?),
            K::BannerPatterns => Value::BannerPatterns(Vec::dec(r, v)?),
            K::PotDecorations => {
                if v >= Version::V26_3 {
                    Value::PotStacks(Box::new([Option::dec(r, v)?, Option::dec(r, v)?, Option::dec(r, v)?, Option::dec(r, v)?]))
                } else {
                    Value::PotDecorations(Vec::dec(r, v)?)
                }
            }
            K::Container => Value::Container(Vec::dec(r, v)?),
            K::BlockState => Value::BlockState(Vec::dec(r, v)?),
            K::Bees => Value::Bees(Vec::dec(r, v)?),
            K::BreakSound => Value::Sound(Holder::dec(r, v)?),
            K::PaintingVariant => Value::Painting(Holder::dec(r, v)?),
            K::Compostable => Value::ResInt(ResolvableInt::dec(r, v)?),
            K::CookingFuel | K::BrewingFuel => Value::Fuel(ResolvableInt::dec(r, v)?, ResolvableFloat::dec(r, v)?),
            K::MobVisibility => Value::MobVisibility(HolderSet::dec(r, v)?, r.f32()?),
            K::SignTextFront | K::SignTextBack => Value::SignText(Box::dec(r, v)?),
            // Everything else is a single VAR_INT id (enum constant or registry holder).
            k if k.id_enum().is_some() || k.id_registry().is_some() => Value::Id(r.varint()?),
            _ => return Err(WireError::BadOwned(format!("no stream codec for component {}", kind.name()))),
        })
    }

    pub fn encode_value(&self, w: &mut Wr, v: Version) {
        match &self.value {
            Value::Unit => {}
            Value::Int(x) | Value::Id(x) => w.varint(*x),
            Value::IntFixed(x) => w.i32(*x),
            Value::Float(x) => w.f32(*x),
            Value::Bool(x) => w.bool(*x),
            Value::Text(x) => x.enc(w, v),
            Value::Lore(x) => x.enc(w, v),
            Value::Ident(x) => w.str(x),
            Value::Nbt(x) => x.enc(w, v),
            Value::Enchantments(x) => x.enc(w, v),
            Value::Adventure(x) => x.enc(w, v),
            Value::AttributeModifiers(x) => x.enc(w, v),
            Value::CustomModelData(x) => x.enc(w, v),
            Value::TooltipDisplay(x) => x.enc(w, v),
            Value::UseEffects(x) => x.enc(w, v),
            Value::Food(x) => x.enc(w, v),
            Value::Consumable(x) => x.enc(w, v),
            Value::Stack(x) => x.enc(w, v),
            Value::Stacks(x) => x.enc(w, v),
            Value::UseCooldown(x) => x.enc(w, v),
            Value::HolderSet(x) => x.enc(w, v),
            Value::Tool(x) => x.enc(w, v),
            Value::Weapon(x) => x.enc(w, v),
            Value::AttackRange(x) => x.enc(w, v),
            Value::Equippable(x) => x.enc(w, v),
            Value::DeathProtection(x) => x.enc(w, v),
            Value::BlocksAttacks(x) => x.enc(w, v),
            Value::PiercingWeapon(x) => x.enc(w, v),
            Value::KineticWeapon(x) => x.enc(w, v),
            Value::SwingAnimation(x) => x.enc(w, v),
            Value::PotionContents(x) => x.enc(w, v),
            Value::StewEffects(x) => x.enc(w, v),
            Value::WritableBook(x) => x.enc(w, v),
            Value::WrittenBook(x) => x.enc(w, v),
            Value::Trim(x) => x.enc(w, v),
            Value::EntityData(x) => x.enc(w, v),
            Value::Instrument(x) => x.enc(w, v),
            Value::TrimMaterial(x) => x.enc(w, v),
            Value::JukeboxSong(x) => x.enc(w, v),
            Value::Lodestone(x) => x.enc(w, v),
            Value::FireworkExplosion(x) => x.enc(w, v),
            Value::Fireworks(x) => x.enc(w, v),
            Value::Profile(x) => x.enc(w, v),
            Value::BannerPatterns(x) => x.enc(w, v),
            Value::PotDecorations(x) => x.enc(w, v),
            Value::PotStacks(x) => x.iter().for_each(|s| s.enc(w, v)),
            Value::Container(x) => x.enc(w, v),
            Value::BlockState(x) => x.enc(w, v),
            Value::Bees(x) => x.enc(w, v),
            Value::Sound(x) => x.enc(w, v),
            Value::Painting(x) => x.enc(w, v),
            Value::ResInt(x) => x.enc(w, v),
            Value::Fuel(a, b) => {
                a.enc(w, v);
                b.enc(w, v)
            }
            Value::MobVisibility(a, b) => {
                a.enc(w, v);
                w.f32(*b)
            }
            Value::SignText(x) => x.enc(w, v),
        }
    }
}

/// `TypedDataComponent.STREAM_CODEC`
impl Wire for Component {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()?;
        let kind = Kind::from_id(v, id).ok_or_else(|| WireError::BadOwned(format!("unknown data component type id {id}")))?;
        Ok(Component { kind, value: Component::decode_value(kind, r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.kind.id(v).unwrap_or(-1));
        self.encode_value(w, v);
    }
}

impl Hv for Component {
    /// `type.codec().encodeStart(ops, value)`
    fn hv(&self, cx: &HashCx) -> HVal {
        use Kind as K;
        let kind = self.kind;
        if kind.is_transient() {
            return cx.fail(format!("Component of type minecraft:{} is not encodable", kind.name()));
        }
        match (&self.value, kind) {
            (Value::Unit, _) => HVal::empty_map(),
            (Value::Nbt(t), K::CustomData | K::BucketEntityData) => HVal::from_nbt(t),
            (Value::Nbt(t), _) => crate::nbtcodec::component_value(kind, t, cx),
            (Value::Int(x), K::Enchantable) => MapB::new().f("value", HVal::Int(*x)).build(),
            (Value::Int(x), K::VillagerFood) => MapB::new().f("nutrition", HVal::Int(*x)).build(),
            (Value::Int(x), _) | (Value::IntFixed(x), _) => HVal::Int(*x),
            (Value::Float(x), _) => HVal::Float(*x),
            (Value::Bool(x), _) => HVal::Bool(*x),
            (Value::Text(x), _) => x.hv(cx),
            (Value::Lore(x), _) => hlist(x, |t| t.hv(cx)),
            (Value::Ident(x), _) => ident(x),
            (Value::Id(x), k) => match (k.id_enum(), k.id_registry()) {
                (Some(e), _) => cx.en(e, *x),
                (_, Some(r)) => cx.reg(r, *x),
                _ => cx.fail("id component without table"),
            },
            (Value::Enchantments(x), _) => HVal::Map(crate::net::dedup_last(x).iter().map(|(e, l)| (cx.reg(Reg::ENCHANTMENT, *e), HVal::Int(*l))).collect()),
            (Value::Adventure(x), _) => adventure_hv(x, cx),
            (Value::AttributeModifiers(x), _) => hlist(x, |e| e.hv(cx)),
            (Value::CustomModelData(x), _) => x.hv(cx),
            (Value::TooltipDisplay(x), _) => x.hv(cx),
            (Value::UseEffects(x), _) => x.hv(cx),
            (Value::Food(x), _) => x.hv(cx),
            (Value::Consumable(x), _) => x.hv(cx),
            (Value::Stack(x), _) => x.hv(cx),
            (Value::Stacks(x), _) => hlist(x, |s| s.hv(cx)),
            (Value::UseCooldown(x), _) => x.hv(cx),
            (Value::HolderSet(x), K::DamageResistant) => MapB::new().f("types", x.hv(cx, Reg::DAMAGE_TYPE)).build(),
            (Value::HolderSet(x), K::Repairable) => MapB::new().f("items", x.hv(cx, Reg::ITEM)).build(),
            (Value::HolderSet(x), _) => x.hv(cx, Reg::BANNER_PATTERN),
            (Value::Tool(x), _) => x.hv(cx),
            (Value::Weapon(x), _) => x.hv(cx),
            (Value::AttackRange(x), _) => x.hv(cx),
            (Value::Equippable(x), _) => x.hv(cx),
            (Value::DeathProtection(x), _) => x.hv(cx),
            (Value::BlocksAttacks(x), _) => x.hv(cx),
            (Value::PiercingWeapon(x), _) => x.hv(cx),
            (Value::KineticWeapon(x), _) => x.hv(cx),
            (Value::SwingAnimation(x), _) => x.hv(cx),
            (Value::PotionContents(x), _) => x.hv(cx),
            (Value::StewEffects(x), _) => hlist(x, |e| e.hv(cx)),
            (Value::WritableBook(x), _) => x.hv(cx),
            (Value::WrittenBook(x), _) => x.hv(cx),
            (Value::Trim(x), _) => x.hv(cx),
            (Value::EntityData(x), K::BlockEntityData) => x.hv(cx, Reg::BLOCK_ENTITY_TYPE),
            (Value::EntityData(x), _) => x.hv(cx, Reg::ENTITY_TYPE),
            (Value::Instrument(x), _) => x.hv_file(cx, Reg::INSTRUMENT, |d| d.hv(cx)),
            (Value::TrimMaterial(x), _) => x.hv_file(cx, Reg::TRIM_MATERIAL, |d| d.hv(cx)),
            (Value::JukeboxSong(x), _) => x.hv_fixed(cx, Reg::JUKEBOX_SONG),
            (Value::Lodestone(x), _) => x.hv(cx),
            (Value::FireworkExplosion(x), _) => x.hv(cx),
            (Value::Fireworks(x), _) => x.hv(cx),
            (Value::Profile(x), _) => x.hv(cx),
            (Value::BannerPatterns(x), _) => hlist(x, |l| l.hv(cx)),
            (Value::PotDecorations(x), _) => {
                // PotDecorations keeps exactly four sides; missing ones (and bricks) are "empty" and written as brick.
                HVal::List((0..4).map(|i| x.get(i).map(|id| cx.reg(Reg::ITEM, *id)).unwrap_or_else(|| HVal::str("minecraft:brick"))).collect())
            }
            (Value::PotStacks(x), _) => {
                let mut m = MapB::new();
                for (name, s) in ["back", "left", "right", "front"].into_iter().zip(x.iter()) {
                    m = m.opt(name, s.as_ref().map(|s| s.hv(cx)));
                }
                m.build()
            }
            (Value::Container(x), _) => container_hv(x, cx),
            (Value::BlockState(x), _) => HVal::Map(crate::net::dedup_last(x).iter().map(|(k, v)| (hstr(k), hstr(v))).collect()),
            (Value::Bees(x), _) => hlist(x, |b| b.hv(cx)),
            (Value::Sound(x), _) => sound_hv(x, cx),
            (Value::Painting(x), _) => x.hv_fixed(cx, Reg::PAINTING_VARIANT),
            (Value::ResInt(x), _) => MapB::new().f("layers", x.hv()).build(),
            (Value::Fuel(a, b), K::BrewingFuel) => MapB::new().f("uses", a.hv()).f("speed_multiplier", b.hv()).build(),
            (Value::Fuel(a, b), _) => MapB::new().f("burn_time", a.hv()).f("speed_multiplier", b.hv()).build(),
            (Value::MobVisibility(a, b), _) => MapB::new().f("targeting_entity_types", a.hv(cx, Reg::ENTITY_TYPE)).f("visibility", HVal::Float(*b)).build(),
            (Value::SignText(x), _) => x.hv(cx),
        }
    }
}

impl Value {
    pub fn as_int(&self) -> Option<i32> {
        match self {
            Value::Int(x) | Value::IntFixed(x) | Value::Id(x) => Some(*x),
            _ => None,
        }
    }
    pub fn as_text(&self) -> Option<&Text> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }
}
