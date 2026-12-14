//! Recipe book network types: `SlotDisplay`, `RecipeDisplay`, `Ingredient`, `RecipeDisplayEntry`.

use crate::kind_gen::{RecipeDisplayKind, SlotDisplayKind};
use crate::net::{Holder, HolderSet, Wire};
use crate::stack::ItemStackTemplate;
use crate::types::TrimPattern;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

/// `SlotDisplay`
#[derive(Clone, Debug, PartialEq)]
pub enum SlotDisplay {
    Empty,
    AnyFuel,
    WithAnyPotion(Box<SlotDisplay>),
    /// Source and a data component type network id.
    OnlyWithComponent(Box<SlotDisplay>, i32),
    /// Item network id.
    Item(i32),
    ItemStack(Box<ItemStackTemplate>),
    /// An item tag: a bare tag id (<= 26.2) or a full holder set (26.3).
    Tag(HolderSet),
    Dyed { dye: Box<SlotDisplay>, target: Box<SlotDisplay> },
    SmithingTrim { base: Box<SlotDisplay>, material: Box<SlotDisplay>, pattern: Holder<TrimPattern> },
    WithRemainder { input: Box<SlotDisplay>, remainder: Box<SlotDisplay> },
    Composite(Vec<SlotDisplay>),
}

impl Wire for SlotDisplay {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        use SlotDisplayKind as K;
        let _depth = crate::net::DepthGuard::enter()?;
        let id = r.varint()?;
        Ok(match K::from_id(v, id).ok_or_else(|| WireError::BadOwned(format!("unknown slot display type {id}")))? {
            K::Empty => SlotDisplay::Empty,
            K::AnyFuel => SlotDisplay::AnyFuel,
            K::WithAnyPotion => SlotDisplay::WithAnyPotion(Box::dec(r, v)?),
            K::OnlyWithComponent => SlotDisplay::OnlyWithComponent(Box::dec(r, v)?, r.varint()?),
            K::Item => SlotDisplay::Item(r.varint()?),
            K::ItemStack => SlotDisplay::ItemStack(Box::dec(r, v)?),
            K::Tag => SlotDisplay::Tag(if v >= Version::V26_3 { HolderSet::dec(r, v)? } else { HolderSet::Tag(r.string()?) }),
            K::Dyed => SlotDisplay::Dyed { dye: Box::dec(r, v)?, target: Box::dec(r, v)? },
            K::SmithingTrim => SlotDisplay::SmithingTrim { base: Box::dec(r, v)?, material: Box::dec(r, v)?, pattern: Holder::dec(r, v)? },
            K::WithRemainder => SlotDisplay::WithRemainder { input: Box::dec(r, v)?, remainder: Box::dec(r, v)? },
            K::Composite => SlotDisplay::Composite(Vec::dec(r, v)?),
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        use SlotDisplayKind as K;
        let id = |w: &mut Wr, k: K| w.varint(k.id(v).unwrap_or(-1));
        match self {
            SlotDisplay::Empty => id(w, K::Empty),
            SlotDisplay::AnyFuel => id(w, K::AnyFuel),
            SlotDisplay::WithAnyPotion(d) => {
                id(w, K::WithAnyPotion);
                d.enc(w, v)
            }
            SlotDisplay::OnlyWithComponent(d, c) => {
                id(w, K::OnlyWithComponent);
                d.enc(w, v);
                w.varint(*c)
            }
            SlotDisplay::Item(i) => {
                id(w, K::Item);
                w.varint(*i)
            }
            SlotDisplay::ItemStack(s) => {
                id(w, K::ItemStack);
                s.enc(w, v)
            }
            SlotDisplay::Tag(t) => {
                id(w, K::Tag);
                match (t, v >= Version::V26_3) {
                    (_, true) => t.enc(w, v),
                    (HolderSet::Tag(name), false) => w.str(name),
                    // not representable before 26.3
                    (HolderSet::Ids(_), false) => w.str(""),
                }
            }
            SlotDisplay::Dyed { dye, target } => {
                id(w, K::Dyed);
                dye.enc(w, v);
                target.enc(w, v)
            }
            SlotDisplay::SmithingTrim { base, material, pattern } => {
                id(w, K::SmithingTrim);
                base.enc(w, v);
                material.enc(w, v);
                pattern.enc(w, v)
            }
            SlotDisplay::WithRemainder { input, remainder } => {
                id(w, K::WithRemainder);
                input.enc(w, v);
                remainder.enc(w, v)
            }
            SlotDisplay::Composite(c) => {
                id(w, K::Composite);
                c.enc(w, v)
            }
        }
    }
}

/// `RecipeDisplay`
#[derive(Clone, Debug, PartialEq)]
pub enum RecipeDisplay {
    CraftingShapeless { ingredients: Vec<SlotDisplay>, result: SlotDisplay, crafting_station: SlotDisplay },
    CraftingShaped { width: i32, height: i32, ingredients: Vec<SlotDisplay>, result: SlotDisplay, crafting_station: SlotDisplay },
    Furnace { ingredient: SlotDisplay, fuel: SlotDisplay, result: SlotDisplay, crafting_station: SlotDisplay, duration: i32, experience: f32 },
    Stonecutter { input: SlotDisplay, result: SlotDisplay, crafting_station: SlotDisplay },
    Smithing { template: SlotDisplay, base: SlotDisplay, addition: SlotDisplay, result: SlotDisplay, crafting_station: SlotDisplay },
}

impl Wire for RecipeDisplay {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        use RecipeDisplayKind as K;
        let id = r.varint()?;
        let s = |r: &mut Rd| SlotDisplay::dec(r, v);
        Ok(match K::from_id(v, id).ok_or_else(|| WireError::BadOwned(format!("unknown recipe display type {id}")))? {
            K::CraftingShapeless => RecipeDisplay::CraftingShapeless { ingredients: Vec::dec(r, v)?, result: s(r)?, crafting_station: s(r)? },
            K::CraftingShaped => {
                RecipeDisplay::CraftingShaped { width: r.varint()?, height: r.varint()?, ingredients: Vec::dec(r, v)?, result: s(r)?, crafting_station: s(r)? }
            }
            K::Furnace => RecipeDisplay::Furnace { ingredient: s(r)?, fuel: s(r)?, result: s(r)?, crafting_station: s(r)?, duration: r.varint()?, experience: r.f32()? },
            K::Stonecutter => RecipeDisplay::Stonecutter { input: s(r)?, result: s(r)?, crafting_station: s(r)? },
            K::Smithing => RecipeDisplay::Smithing { template: s(r)?, base: s(r)?, addition: s(r)?, result: s(r)?, crafting_station: s(r)? },
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        use RecipeDisplayKind as K;
        let id = |k: K| k.id(v).unwrap_or(-1);
        match self {
            RecipeDisplay::CraftingShapeless { ingredients, result, crafting_station } => {
                w.varint(id(K::CraftingShapeless));
                ingredients.enc(w, v);
                result.enc(w, v);
                crafting_station.enc(w, v);
            }
            RecipeDisplay::CraftingShaped { width, height, ingredients, result, crafting_station } => {
                w.varint(id(K::CraftingShaped));
                w.varint(*width);
                w.varint(*height);
                ingredients.enc(w, v);
                result.enc(w, v);
                crafting_station.enc(w, v);
            }
            RecipeDisplay::Furnace { ingredient, fuel, result, crafting_station, duration, experience } => {
                w.varint(id(K::Furnace));
                ingredient.enc(w, v);
                fuel.enc(w, v);
                result.enc(w, v);
                crafting_station.enc(w, v);
                w.varint(*duration);
                w.f32(*experience);
            }
            RecipeDisplay::Stonecutter { input, result, crafting_station } => {
                w.varint(id(K::Stonecutter));
                input.enc(w, v);
                result.enc(w, v);
                crafting_station.enc(w, v);
            }
            RecipeDisplay::Smithing { template, base, addition, result, crafting_station } => {
                w.varint(id(K::Smithing));
                template.enc(w, v);
                base.enc(w, v);
                addition.enc(w, v);
                result.enc(w, v);
                crafting_station.enc(w, v);
            }
        }
    }
}

/// `Ingredient.CONTENTS_STREAM_CODEC`: a holder set of items. (`OPTIONAL_CONTENTS_STREAM_CODEC`
/// is the same bytes, with an empty id list meaning "no ingredient".)
pub type Ingredient = HolderSet;

/// `RecipeDisplayEntry`
#[derive(Clone, Debug, PartialEq)]
pub struct RecipeDisplayEntry {
    /// `RecipeDisplayId`
    pub id: i32,
    pub display: RecipeDisplay,
    /// `OptionalInt` (wire: 0 = absent, else value + 1).
    pub group: Option<i32>,
    /// Network id in `minecraft:recipe_book_category`.
    pub category: i32,
    pub crafting_requirements: Option<Vec<Ingredient>>,
}

impl Wire for RecipeDisplayEntry {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(RecipeDisplayEntry {
            id: r.varint()?,
            display: RecipeDisplay::dec(r, v)?,
            group: match r.varint()? {
                0 => None,
                g => Some(g - 1),
            },
            category: r.varint()?,
            crafting_requirements: Option::dec(r, v)?,
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.id);
        self.display.enc(w, v);
        w.varint(self.group.map(|g| g + 1).unwrap_or(0));
        w.varint(self.category);
        self.crafting_requirements.enc(w, v);
    }
}
