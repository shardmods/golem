//! Everything the client-side prediction needs that is *not* part of the menu itself: registries,
//! tags, the recipe data the server syncs (`ClientboundUpdateRecipesPacket`), enchantment
//! definitions, per-item class facts and enabled features.
//!
//! [`Env::vanilla`] loads what an unmodified server of that version produces (dumped from the
//! real game by `golden/run.sh` into `data/<ver>/env.txt`). A live connection should overwrite
//! the synced parts ([`Env::set_tag`], [`Env::property_sets`], [`Env::stonecutter`],
//! [`Env::enchantments`], [`Env::disabled`]) with what the server actually sent.

use golem::version::Version;
use golem::wire::Rd;
use golem_item::{HolderSet, ItemStack, Registries};
use std::collections::HashMap;
use std::sync::OnceLock;

/// A set of small non-negative ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdSet(Vec<u64>);

impl IdSet {
    pub fn from_ids(ids: impl IntoIterator<Item = i32>) -> IdSet {
        let mut s = IdSet::default();
        for i in ids {
            s.insert(i);
        }
        s
    }
    pub fn insert(&mut self, id: i32) {
        if id < 0 {
            return;
        }
        let w = id as usize / 64;
        if self.0.len() <= w {
            self.0.resize(w + 1, 0);
        }
        self.0[w] |= 1 << (id as usize % 64);
    }
    #[inline]
    pub fn contains(&self, id: i32) -> bool {
        id >= 0 && self.0.get(id as usize / 64).is_some_and(|w| w >> (id as usize % 64) & 1 != 0)
    }
}

/// A tag: members in the order the server sent them (order matters for e.g. loom patterns).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub ids: Vec<i32>,
    set: IdSet,
}

impl Tag {
    pub fn new(ids: Vec<i32>) -> Tag {
        let set = IdSet::from_ids(ids.iter().copied());
        Tag { ids, set }
    }
    #[inline]
    pub fn contains(&self, id: i32) -> bool {
        self.set.contains(id)
    }
}

/// One enchantment as synced in the `minecraft:enchantment` registry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnchantmentDef {
    pub name: String,
    pub max_level: i32,
    pub anvil_cost: i32,
    pub min_cost_base: i32,
    pub min_cost_per_level: i32,
    /// Has the `minecraft:prevent_armor_change` effect component (binding curse).
    pub prevent_armor_change: bool,
    /// `supported_items`, resolved.
    pub supported: IdSet,
    /// `exclusive_set`, resolved to enchantment ids.
    pub exclusive: IdSet,
}

#[derive(Clone)]
pub struct Env {
    pub version: Version,
    /// Registries used for hashing stacks (`HashedStack`).
    pub regs: Registries,
    /// Network id of `minecraft:player` in `minecraft:entity_type`.
    pub player_type: i32,
    /// `"<registry>/<tag id>"` -> members, e.g. `"item/minecraft:bundles"`.
    pub tags: HashMap<String, Tag>,
    /// `RecipePropertySet`s by key (`minecraft:furnace_input`, ...), as synced by the server.
    pub property_sets: HashMap<String, IdSet>,
    /// Stonecutter recipes as synced: the ingredient (item ids) of every entry, in order.
    pub stonecutter: Vec<IdSet>,
    /// Enchantment registry, by network id.
    pub enchantments: Vec<EnchantmentDef>,
    /// `!Item.canFitInsideContainerItems()` (shulker boxes).
    pub no_fit: IdSet,
    /// `instanceof BannerItem`
    pub banner_items: IdSet,
    /// `instanceof BundleItem`
    pub bundle_items: IdSet,
    /// `instanceof MapItem`
    pub map_items: IdSet,
    /// Items whose required features are not enabled.
    pub disabled: IdSet,
    /// `Item.requiredFeatures()` of the items that need more than `minecraft:vanilla`
    /// (`data/<ver>/features.txt`): with the server's enabled set they give [`Env::disabled`].
    pub required_features: Vec<(i32, Vec<String>)>,
    /// <= 26.2: `level.fuelValues().isFuel` (built client-side from tags and items).
    pub fuel: IdSet,
    /// <= 26.2: `PotionBrewing.isIngredient` (built client-side).
    pub brewing_ingredients: IdSet,
    /// `Item.getCraftingRemainder()`
    pub remainders: HashMap<i32, ItemStack>,
    /// `ItemStack.getHoverName().getString()` for the anvil's rename comparison (default: en_us,
    /// `crate::lang`).
    pub hover_name: fn(&ItemStack, Version) -> String,
    pub items: ItemIds,
}

/// Network ids of the items the menu code names explicitly.
#[derive(Clone, Copy, Debug, Default)]
pub struct ItemIds {
    pub bucket: i32,
    pub lapis_lazuli: i32,
    pub paper: i32,
    pub map: i32,
    pub glass_pane: i32,
    pub book: i32,
    pub enchanted_book: i32,
    pub potion: i32,
    pub splash_potion: i32,
    pub lingering_potion: i32,
    pub glass_bottle: i32,
}

/// `ItemStack.getHoverName().getString()` in en_us (crate::lang).
fn default_hover_name(s: &ItemStack, v: Version) -> String {
    crate::lang::hover_name(s, v)
}

static VANILLA: [OnceLock<Env>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

fn nums(s: &str) -> impl Iterator<Item = i32> + '_ {
    s.split_ascii_whitespace().filter_map(|x| x.parse().ok())
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

fn parse(v: Version) -> Env {
    let src = match v {
        Version::V26_1 => include_str!("../data/26.1.2/env.txt"),
        Version::V26_2 => include_str!("../data/26.2/env.txt"),
        Version::V26_3 => include_str!("../data/26.3/env.txt"),
    };
    let regs = Registries::vanilla(v).clone();
    let item = |n: &str| regs.id(golem_item::Reg::ITEM, n).unwrap_or(-1);
    let items = ItemIds {
        bucket: item("bucket"),
        lapis_lazuli: item("lapis_lazuli"),
        paper: item("paper"),
        map: item("map"),
        glass_pane: item("glass_pane"),
        book: item("book"),
        enchanted_book: item("enchanted_book"),
        potion: item("potion"),
        splash_potion: item("splash_potion"),
        lingering_potion: item("lingering_potion"),
        glass_bottle: item("glass_bottle"),
    };
    let mut e = Env {
        version: v,
        regs,
        player_type: 0,
        tags: HashMap::new(),
        property_sets: HashMap::new(),
        stonecutter: Vec::new(),
        enchantments: Vec::new(),
        no_fit: IdSet::default(),
        banner_items: IdSet::default(),
        bundle_items: IdSet::default(),
        map_items: IdSet::default(),
        disabled: IdSet::default(),
        required_features: Vec::new(),
        fuel: IdSet::default(),
        brewing_ingredients: IdSet::default(),
        remainders: HashMap::new(),
        hover_name: default_hover_name,
        items,
    };
    let feats = match v {
        Version::V26_1 => include_str!("../data/26.1.2/features.txt"),
        Version::V26_2 => include_str!("../data/26.2/features.txt"),
        Version::V26_3 => include_str!("../data/26.3/features.txt"),
    };
    for line in feats.lines() {
        let mut f = line.split_ascii_whitespace();
        if f.next() == Some("F") {
            if let Some(id) = f.next().and_then(|x| x.parse().ok()) {
                e.required_features.push((id, f.map(|x| x.to_owned()).collect()));
            }
        }
    }
    for line in src.lines() {
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        match head {
            "player_type" => e.player_type = rest.trim().parse().unwrap_or(0),
            "propset" => {
                let (k, ids) = rest.split_once(' ').unwrap_or((rest, ""));
                e.property_sets.insert(k.to_owned(), IdSet::from_ids(nums(ids)));
            }
            "sc" => e.stonecutter.push(IdSet::from_ids(nums(rest))),
            "ench" => {
                let mut parts = rest.split('|');
                let mut f = parts.next().unwrap_or("").split_ascii_whitespace();
                let id: usize = f.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let name = f.next().unwrap_or("").to_owned();
                let mut n = || f.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0);
                let def = EnchantmentDef {
                    name,
                    max_level: n(),
                    anvil_cost: n(),
                    min_cost_base: n(),
                    min_cost_per_level: n(),
                    prevent_armor_change: n() != 0,
                    supported: IdSet::from_ids(nums(parts.next().unwrap_or(""))),
                    exclusive: IdSet::from_ids(nums(parts.next().unwrap_or(""))),
                };
                if e.enchantments.len() <= id {
                    e.enchantments.resize(id + 1, EnchantmentDef::default());
                }
                e.enchantments[id] = def;
            }
            "tag" => {
                let mut f = rest.splitn(3, ' ');
                let (reg, name, ids) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
                e.tags.insert(format!("{reg}/{name}"), Tag::new(nums(ids).collect()));
            }
            "nofit" => e.no_fit = IdSet::from_ids(nums(rest)),
            "banner" => e.banner_items = IdSet::from_ids(nums(rest)),
            "bundleitem" => e.bundle_items = IdSet::from_ids(nums(rest)),
            "mapitem" => e.map_items = IdSet::from_ids(nums(rest)),
            "disabled" => e.disabled = IdSet::from_ids(nums(rest)),
            "fuel" => e.fuel = IdSet::from_ids(nums(rest)),
            "brewing_ingredient" => e.brewing_ingredients = IdSet::from_ids(nums(rest)),
            "remainder" => {
                let (id, hex) = rest.split_once(' ').unwrap_or((rest, ""));
                let bytes = unhex(hex);
                if let (Ok(id), Ok(s)) = (id.parse(), ItemStack::decode(&mut Rd::new(&bytes), v)) {
                    e.remainders.insert(id, s);
                }
            }
            _ => {}
        }
    }
    e
}

impl Env {
    /// Data of an unmodified vanilla server of this version.
    pub fn vanilla(v: Version) -> &'static Env {
        VANILLA[v.idx()].get_or_init(|| parse(v))
    }

    /// Replaces a tag with what the server sent (`registry` without namespace, e.g. `"item"`).
    pub fn set_tag(&mut self, registry: &str, name: &str, ids: Vec<i32>) {
        self.tags.insert(format!("{registry}/{name}"), Tag::new(ids));
    }
    pub fn tag(&self, registry: &str, name: &str) -> Option<&Tag> {
        // Avoids allocating for the hot, constant lookups.
        thread_local!(static KEY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) });
        KEY.with(|k| {
            let mut k = k.borrow_mut();
            k.clear();
            k.push_str(registry);
            k.push('/');
            if !name.contains(':') {
                k.push_str("minecraft:");
            }
            k.push_str(name);
            self.tags.get(k.as_str())
        })
    }
    #[inline]
    pub fn in_tag(&self, registry: &str, name: &str, id: i32) -> bool {
        self.tag(registry, name).is_some_and(|t| t.contains(id))
    }
    /// `stack.is(ItemTags.X)`
    #[inline]
    pub fn item_in(&self, name: &str, s: &ItemStack) -> bool {
        !s.is_empty() && self.in_tag("item", name, s.item)
    }
    /// `HolderSet.contains(holder)` for a set over `registry`.
    pub fn holder_set_contains(&self, registry: &str, set: &HolderSet, id: i32) -> bool {
        match set {
            HolderSet::Ids(ids) => ids.contains(&id),
            HolderSet::Tag(t) => self.in_tag(registry, t, id),
        }
    }
    /// Members of a holder set in order.
    pub fn holder_set_ids(&self, registry: &str, set: &HolderSet) -> Vec<i32> {
        match set {
            HolderSet::Ids(ids) => ids.clone(),
            HolderSet::Tag(t) => self.tag(registry, t).map(|t| t.ids.clone()).unwrap_or_default(),
        }
    }
    /// `recipeAccess.propertySet(key).test(stack)`
    pub fn prop(&self, key: &str, s: &ItemStack) -> bool {
        !s.is_empty() && self.property_sets.get(key).is_some_and(|p| p.contains(s.item))
    }
    /// `ClientboundUpdateEnabledFeaturesPacket`: an item is enabled when its required flags are a
    /// subset of the server's.
    pub fn set_enabled_features(&mut self, enabled: &[String]) {
        let full = |s: &str| if s.contains(':') { s.to_owned() } else { format!("minecraft:{s}") };
        let enabled: Vec<String> = enabled.iter().map(|s| full(s)).collect();
        self.disabled = IdSet::from_ids(self.required_features.iter().filter(|(_, req)| !req.iter().all(|r| enabled.contains(&full(r)))).map(|(id, _)| *id));
    }
    /// `stack.isItemEnabled(enabledFeatures)`
    #[inline]
    pub fn item_enabled(&self, s: &ItemStack) -> bool {
        s.is_empty() || !self.disabled.contains(s.item)
    }
    pub fn ench(&self, id: i32) -> Option<&EnchantmentDef> {
        self.enchantments.get(id as u32 as usize)
    }
}
