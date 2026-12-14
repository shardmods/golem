//! Item-related wire types: glue over `golem-item` (stacks, components), plus the particle
//! and recipe-display codecs, which that crate did not provide when this was written.

use crate::codec::*;
use crate::pk;
use golem::version::Version;
use golem::wire::{Rd, Res, Wr};

pk!(
    /// `HashedPatchMap`: component type id → CRC32C hash of the value, plus removed types.
    HashedPatch { added: Map<VarInt, I32>, removed: List<VarInt> }
);
pk!(
    /// `HashedStack.ActualItem`.
    HashedItem { item: VarInt, count: VarInt, components: HashedPatch }
);
/// `HashedStack`: `None` is the empty stack.
pub type HashedStack = Opt<HashedItem>;

pub use golem_item::{Component as DataComponent, ItemStack, ItemStackTemplate};
use golem_item::Wire;

/// `ItemStack.OPTIONAL_STREAM_CODEC` (count 0 = empty).
pub struct OptStack;
impl C for OptStack {
    type T = ItemStack;
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<ItemStack> {
        ItemStack::decode(r, v)
    }
    #[inline]
    fn enc(t: &ItemStack, w: &mut Wr, v: Version) {
        t.encode(w, v)
    }
}
/// `ItemStack.STREAM_CODEC`: never empty.
pub struct Stack;
impl C for Stack {
    type T = ItemStack;
    fn dec(r: &mut Rd, v: Version) -> Res<ItemStack> {
        ItemStack::decode_non_empty(r, v)
    }
    fn enc(t: &ItemStack, w: &mut Wr, v: Version) {
        t.encode(w, v)
    }
}
/// `ItemStack.OPTIONAL_UNTRUSTED_STREAM_CODEC`: each component value is length-prefixed
/// (what the client sends for creative-mode slots).
pub struct UntrustedOptStack;
impl C for UntrustedOptStack {
    type T = ItemStack;
    fn dec(r: &mut Rd, v: Version) -> Res<ItemStack> {
        ItemStack::decode_untrusted(r, v)
    }
    fn enc(t: &ItemStack, w: &mut Wr, v: Version) {
        t.encode_untrusted(w, v)
    }
}
/// Adapter: any `golem_item::Wire` value as a codec.
pub struct W<X>(std::marker::PhantomData<X>);
impl<X: Wire> C for W<X> {
    type T = X;
    #[inline]
    fn dec(r: &mut Rd, v: Version) -> Res<X> {
        X::dec(r, v)
    }
    #[inline]
    fn enc(t: &X, w: &mut Wr, v: Version) {
        t.enc(w, v)
    }
}
/// `ItemStackTemplate.STREAM_CODEC` (advancement icons).
pub type StackTemplate = W<ItemStackTemplate>;
pk!(
    /// `ItemCost`: item id, count and the exact components the offered stack must carry.
    ItemCostValue { item: VarInt, count: VarInt, components: List<W<DataComponent>> }
);
pub type ItemCost = ItemCostValue;

/// `PositionSource` (vibration particles).
#[derive(Clone, Debug, PartialEq)]
pub enum PositionSource {
    Block(golem::wire::BlockPos),
    Entity { id: i32, y_offset: f32 },
}

/// Parameters of a particle, by wire shape.
#[derive(Clone, Debug, PartialEq)]
pub enum ParticleData {
    /// `SimpleParticleType`: no parameters.
    None,
    /// block, block_marker, falling_dust, dust_pillar, block_crumble: block state id.
    BlockState(i32),
    /// dust: RGB color and scale.
    Dust { color: i32, scale: f32 },
    DustColorTransition { from_color: i32, to_color: i32, scale: f32 },
    /// effect, instant_effect.
    Spell { color: i32, power: f32 },
    /// entity_effect, tinted_leaves, flash: ARGB color.
    Color(i32),
    /// dragon_breath.
    Power(f32),
    SculkCharge { roll: f32 },
    Item(ItemStackTemplate),
    Vibration { destination: PositionSource, arrival_in_ticks: i32 },
    Trail { target: [f64; 3], color: i32, duration: i32 },
    Shriek { delay: i32 },
    /// geyser, geyser_plume (26.2+).
    Geyser { water_blocks: i32 },
    /// geyser_base, geyser_poof (26.2+).
    GeyserBase { water_blocks: i32, burst_impulse_base: f32 },
}

/// `ParticleOptions` as sent by `ParticleTypes.STREAM_CODEC`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleValue {
    /// Id into `minecraft:particle_type`.
    pub kind: i32,
    pub data: ParticleData,
}
impl ParticleValue {
    /// Registry name (`minecraft:flame`, ...).
    pub fn name(&self, v: Version) -> Option<&'static str> {
        crate::gen::PARTICLE_TYPE[v.idx()].get(usize::try_from(self.kind).ok()?).copied()
    }
}

/// `ParticleTypes.STREAM_CODEC`.
pub struct Particle;
impl C for Particle {
    type T = ParticleValue;
    fn dec(r: &mut Rd, v: Version) -> Res<ParticleValue> {
        let kind = r.varint()?;
        let name = usize::try_from(kind)
            .ok()
            .and_then(|i| crate::gen::PARTICLE_TYPE[v.idx()].get(i))
            .ok_or_else(|| golem::wire::WireError::BadOwned(format!("unknown particle type {kind}")))?;
        let data = match name.trim_start_matches("minecraft:") {
            "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => ParticleData::BlockState(r.varint()?),
            "dust" => ParticleData::Dust { color: r.i32()?, scale: r.f32()? },
            "dust_color_transition" => ParticleData::DustColorTransition { from_color: r.i32()?, to_color: r.i32()?, scale: r.f32()? },
            "effect" | "instant_effect" => ParticleData::Spell { color: r.i32()?, power: r.f32()? },
            "entity_effect" | "tinted_leaves" | "flash" => ParticleData::Color(r.i32()?),
            "dragon_breath" => ParticleData::Power(r.f32()?),
            "sculk_charge" => ParticleData::SculkCharge { roll: r.f32()? },
            "item" => ParticleData::Item(ItemStackTemplate::dec(r, v)?),
            "vibration" => {
                let destination = match r.varint()? {
                    0 => PositionSource::Block(r.block_pos()?),
                    1 => PositionSource::Entity { id: r.varint()?, y_offset: r.f32()? },
                    _ => return bad("bad position source type"),
                };
                ParticleData::Vibration { destination, arrival_in_ticks: r.varint()? }
            }
            "trail" => ParticleData::Trail { target: [r.f64()?, r.f64()?, r.f64()?], color: r.i32()?, duration: r.varint()? },
            "shriek" => ParticleData::Shriek { delay: r.varint()? },
            "geyser" | "geyser_plume" => ParticleData::Geyser { water_blocks: r.i32()? },
            "geyser_base" | "geyser_poof" => ParticleData::GeyserBase { water_blocks: r.i32()?, burst_impulse_base: r.f32()? },
            _ => ParticleData::None,
        };
        Ok(ParticleValue { kind, data })
    }
    fn enc(t: &ParticleValue, w: &mut Wr, v: Version) {
        w.varint(t.kind);
        match &t.data {
            ParticleData::None => {}
            ParticleData::BlockState(s) => w.varint(*s),
            ParticleData::Dust { color, scale } => {
                w.i32(*color);
                w.f32(*scale)
            }
            ParticleData::DustColorTransition { from_color, to_color, scale } => {
                w.i32(*from_color);
                w.i32(*to_color);
                w.f32(*scale)
            }
            ParticleData::Spell { color, power } => {
                w.i32(*color);
                w.f32(*power)
            }
            ParticleData::Color(c) => w.i32(*c),
            ParticleData::Power(p) => w.f32(*p),
            ParticleData::SculkCharge { roll } => w.f32(*roll),
            ParticleData::Item(s) => s.enc(w, v),
            ParticleData::Vibration { destination, arrival_in_ticks } => {
                match destination {
                    PositionSource::Block(p) => {
                        w.varint(0);
                        w.block_pos(*p)
                    }
                    PositionSource::Entity { id, y_offset } => {
                        w.varint(1);
                        w.varint(*id);
                        w.f32(*y_offset)
                    }
                }
                w.varint(*arrival_in_ticks)
            }
            ParticleData::Trail { target, color, duration } => {
                for c in target {
                    w.f64(*c);
                }
                w.i32(*color);
                w.varint(*duration)
            }
            ParticleData::Shriek { delay } => w.varint(*delay),
            ParticleData::Geyser { water_blocks } => w.i32(*water_blocks),
            ParticleData::GeyserBase { water_blocks, burst_impulse_base } => {
                w.i32(*water_blocks);
                w.f32(*burst_impulse_base)
            }
        }
    }
}

pk!(
    /// `TrimPattern.DIRECT_STREAM_CODEC`.
    TrimPatternDirect { asset_id: String, description: golem::nbt::Tag, decal: bool }
);

/// `SlotDisplay` (`minecraft:slot_display`): what a recipe-book slot shows.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotDisplayValue {
    Empty,
    AnyFuel,
    WithAnyPotion(Box<SlotDisplayValue>),
    /// Source display and a data component type id.
    OnlyWithComponent(Box<SlotDisplayValue>, i32),
    /// Item id.
    Item(i32),
    ItemStack(ItemStackTemplate),
    /// An item tag: a tag name up to 26.2, a holder set (tag name or item ids) in 26.3.
    Tag(HolderSet),
    Dyed { dye: Box<SlotDisplayValue>, target: Box<SlotDisplayValue> },
    SmithingTrim { base: Box<SlotDisplayValue>, material: Box<SlotDisplayValue>, pattern: Holder<TrimPatternDirect> },
    WithRemainder { input: Box<SlotDisplayValue>, remainder: Box<SlotDisplayValue> },
    Composite(Vec<SlotDisplayValue>),
}
/// `SlotDisplay.STREAM_CODEC`.
pub struct SlotDisplay;
impl SlotDisplay {
    fn boxed(r: &mut Rd, v: Version, depth: u32) -> Res<Box<SlotDisplayValue>> {
        Ok(Box::new(Self::dec_depth(r, v, depth + 1)?))
    }
    fn dec_depth(r: &mut Rd, v: Version, depth: u32) -> Res<SlotDisplayValue> {
        if depth > 64 {
            return bad("slot display nested too deeply");
        }
        Ok(match r.varint()? {
            0 => SlotDisplayValue::Empty,
            1 => SlotDisplayValue::AnyFuel,
            2 => SlotDisplayValue::WithAnyPotion(Self::boxed(r, v, depth)?),
            3 => SlotDisplayValue::OnlyWithComponent(Self::boxed(r, v, depth)?, r.varint()?),
            4 => SlotDisplayValue::Item(r.varint()?),
            5 => SlotDisplayValue::ItemStack(ItemStackTemplate::dec(r, v)?),
            6 => SlotDisplayValue::Tag(if v >= Version::V26_3 { HolderSet::dec(r, v)? } else { HolderSet::Tag(r.str()?.to_owned()) }),
            7 => SlotDisplayValue::Dyed { dye: Self::boxed(r, v, depth)?, target: Self::boxed(r, v, depth)? },
            8 => SlotDisplayValue::SmithingTrim {
                base: Self::boxed(r, v, depth)?,
                material: Self::boxed(r, v, depth)?,
                pattern: <HolderC<TrimPatternDirect>>::dec(r, v)?,
            },
            9 => SlotDisplayValue::WithRemainder { input: Self::boxed(r, v, depth)?, remainder: Self::boxed(r, v, depth)? },
            10 => {
                let n = r.len()?;
                let mut out = Vec::with_capacity(n.min(r.remaining()));
                for _ in 0..n {
                    out.push(Self::dec_depth(r, v, depth + 1)?);
                }
                SlotDisplayValue::Composite(out)
            }
            _ => return bad("unknown slot display type"),
        })
    }
}
impl C for SlotDisplay {
    type T = SlotDisplayValue;
    fn dec(r: &mut Rd, v: Version) -> Res<SlotDisplayValue> {
        Self::dec_depth(r, v, 0)
    }
    fn enc(t: &SlotDisplayValue, w: &mut Wr, v: Version) {
        match t {
            SlotDisplayValue::Empty => w.varint(0),
            SlotDisplayValue::AnyFuel => w.varint(1),
            SlotDisplayValue::WithAnyPotion(d) => {
                w.varint(2);
                Self::enc(d, w, v)
            }
            SlotDisplayValue::OnlyWithComponent(d, c) => {
                w.varint(3);
                Self::enc(d, w, v);
                w.varint(*c)
            }
            SlotDisplayValue::Item(i) => {
                w.varint(4);
                w.varint(*i)
            }
            SlotDisplayValue::ItemStack(s) => {
                w.varint(5);
                s.enc(w, v)
            }
            SlotDisplayValue::Tag(set) => {
                w.varint(6);
                match set {
                    HolderSet::Tag(name) if v < Version::V26_3 => w.str(name),
                    _ => HolderSet::enc(set, w, v),
                }
            }
            SlotDisplayValue::Dyed { dye, target } => {
                w.varint(7);
                Self::enc(dye, w, v);
                Self::enc(target, w, v)
            }
            SlotDisplayValue::SmithingTrim { base, material, pattern } => {
                w.varint(8);
                Self::enc(base, w, v);
                Self::enc(material, w, v);
                <HolderC<TrimPatternDirect>>::enc(pattern, w, v)
            }
            SlotDisplayValue::WithRemainder { input, remainder } => {
                w.varint(9);
                Self::enc(input, w, v);
                Self::enc(remainder, w, v)
            }
            SlotDisplayValue::Composite(list) => {
                w.varint(10);
                w.varint(list.len() as i32);
                for d in list {
                    Self::enc(d, w, v);
                }
            }
        }
    }
}

/// `RecipeDisplay` (`minecraft:recipe_display`).
#[derive(Clone, Debug, PartialEq)]
pub enum RecipeDisplayValue {
    CraftingShapeless { ingredients: Vec<SlotDisplayValue>, result: SlotDisplayValue, crafting_station: SlotDisplayValue },
    CraftingShaped { width: i32, height: i32, ingredients: Vec<SlotDisplayValue>, result: SlotDisplayValue, crafting_station: SlotDisplayValue },
    Furnace { ingredient: SlotDisplayValue, fuel: SlotDisplayValue, result: SlotDisplayValue, crafting_station: SlotDisplayValue, duration: i32, experience: f32 },
    Stonecutter { input: SlotDisplayValue, result: SlotDisplayValue, crafting_station: SlotDisplayValue },
    Smithing { template: SlotDisplayValue, base: SlotDisplayValue, addition: SlotDisplayValue, result: SlotDisplayValue, crafting_station: SlotDisplayValue },
}
/// `RecipeDisplay.STREAM_CODEC`.
pub struct RecipeDisplay;
impl C for RecipeDisplay {
    type T = RecipeDisplayValue;
    fn dec(r: &mut Rd, v: Version) -> Res<RecipeDisplayValue> {
        type S = SlotDisplay;
        Ok(match r.varint()? {
            0 => RecipeDisplayValue::CraftingShapeless { ingredients: <List<S>>::dec(r, v)?, result: S::dec(r, v)?, crafting_station: S::dec(r, v)? },
            1 => RecipeDisplayValue::CraftingShaped {
                width: r.varint()?,
                height: r.varint()?,
                ingredients: <List<S>>::dec(r, v)?,
                result: S::dec(r, v)?,
                crafting_station: S::dec(r, v)?,
            },
            2 => RecipeDisplayValue::Furnace {
                ingredient: S::dec(r, v)?,
                fuel: S::dec(r, v)?,
                result: S::dec(r, v)?,
                crafting_station: S::dec(r, v)?,
                duration: r.varint()?,
                experience: r.f32()?,
            },
            3 => RecipeDisplayValue::Stonecutter { input: S::dec(r, v)?, result: S::dec(r, v)?, crafting_station: S::dec(r, v)? },
            4 => RecipeDisplayValue::Smithing {
                template: S::dec(r, v)?,
                base: S::dec(r, v)?,
                addition: S::dec(r, v)?,
                result: S::dec(r, v)?,
                crafting_station: S::dec(r, v)?,
            },
            _ => return bad("unknown recipe display type"),
        })
    }
    fn enc(t: &RecipeDisplayValue, w: &mut Wr, v: Version) {
        type S = SlotDisplay;
        match t {
            RecipeDisplayValue::CraftingShapeless { ingredients, result, crafting_station } => {
                w.varint(0);
                <List<S>>::enc(ingredients, w, v);
                S::enc(result, w, v);
                S::enc(crafting_station, w, v);
            }
            RecipeDisplayValue::CraftingShaped { width, height, ingredients, result, crafting_station } => {
                w.varint(1);
                w.varint(*width);
                w.varint(*height);
                <List<S>>::enc(ingredients, w, v);
                S::enc(result, w, v);
                S::enc(crafting_station, w, v);
            }
            RecipeDisplayValue::Furnace { ingredient, fuel, result, crafting_station, duration, experience } => {
                w.varint(2);
                S::enc(ingredient, w, v);
                S::enc(fuel, w, v);
                S::enc(result, w, v);
                S::enc(crafting_station, w, v);
                w.varint(*duration);
                w.f32(*experience);
            }
            RecipeDisplayValue::Stonecutter { input, result, crafting_station } => {
                w.varint(3);
                S::enc(input, w, v);
                S::enc(result, w, v);
                S::enc(crafting_station, w, v);
            }
            RecipeDisplayValue::Smithing { template, base, addition, result, crafting_station } => {
                w.varint(4);
                S::enc(template, w, v);
                S::enc(base, w, v);
                S::enc(addition, w, v);
                S::enc(result, w, v);
                S::enc(crafting_station, w, v);
            }
        }
    }
}

/// `Ingredient.CONTENTS_STREAM_CODEC`: a holder set of items.
pub type Ingredient = HolderSet;
