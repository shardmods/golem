//! Registry name tables (network id -> key) and enum name tables, per version.
//!
//! Decoding never needs these (the wire carries raw ids); hashing does, because the Codec side
//! writes registry *keys* and enum *names*. The tables are dumped from the real game
//! (`golden/run.sh`) with the vanilla datapack loaded the way a dedicated server loads it.
//! Data-driven registries (enchantments, trims, ...) are whatever the server sent during
//! configuration, so [`Registries::set`] lets a connection replace them.

use golem::version::Version;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// A registry, named by its key path (`minecraft:` implied), e.g. `Reg("item")`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Reg(pub &'static str);

#[allow(missing_docs)]
impl Reg {
    pub const ITEM: Reg = Reg("item");
    pub const BLOCK: Reg = Reg("block");
    pub const FLUID: Reg = Reg("fluid");
    pub const ENCHANTMENT: Reg = Reg("enchantment");
    pub const DATA_COMPONENT_TYPE: Reg = Reg("data_component_type");
    pub const DATA_COMPONENT_PREDICATE_TYPE: Reg = Reg("data_component_predicate_type");
    pub const SOUND_EVENT: Reg = Reg("sound_event");
    pub const MOB_EFFECT: Reg = Reg("mob_effect");
    pub const POTION: Reg = Reg("potion");
    pub const ATTRIBUTE: Reg = Reg("attribute");
    pub const ENTITY_TYPE: Reg = Reg("entity_type");
    pub const BLOCK_ENTITY_TYPE: Reg = Reg("block_entity_type");
    pub const DAMAGE_TYPE: Reg = Reg("damage_type");
    pub const TRIM_MATERIAL: Reg = Reg("trim_material");
    pub const TRIM_PATTERN: Reg = Reg("trim_pattern");
    pub const INSTRUMENT: Reg = Reg("instrument");
    pub const JUKEBOX_SONG: Reg = Reg("jukebox_song");
    pub const BANNER_PATTERN: Reg = Reg("banner_pattern");
    pub const MAP_DECORATION_TYPE: Reg = Reg("map_decoration_type");
    pub const VILLAGER_TYPE: Reg = Reg("villager_type");
    pub const WOLF_VARIANT: Reg = Reg("wolf_variant");
    pub const WOLF_SOUND_VARIANT: Reg = Reg("wolf_sound_variant");
    pub const PIG_VARIANT: Reg = Reg("pig_variant");
    pub const PIG_SOUND_VARIANT: Reg = Reg("pig_sound_variant");
    pub const COW_VARIANT: Reg = Reg("cow_variant");
    pub const COW_SOUND_VARIANT: Reg = Reg("cow_sound_variant");
    pub const CHICKEN_VARIANT: Reg = Reg("chicken_variant");
    pub const CHICKEN_SOUND_VARIANT: Reg = Reg("chicken_sound_variant");
    pub const ZOMBIE_NAUTILUS_VARIANT: Reg = Reg("zombie_nautilus_variant");
    pub const FROG_VARIANT: Reg = Reg("frog_variant");
    pub const PAINTING_VARIANT: Reg = Reg("painting_variant");
    pub const CAT_VARIANT: Reg = Reg("cat_variant");
    pub const CAT_SOUND_VARIANT: Reg = Reg("cat_sound_variant");
    pub const CONSUME_EFFECT_TYPE: Reg = Reg("consume_effect_type");
    pub const PARTICLE_TYPE: Reg = Reg("particle_type");
    pub const DIALOG: Reg = Reg("dialog");
    pub const DECORATED_POT_PATTERN: Reg = Reg("decorated_pot_pattern");
    pub const BLOCK_TRANSFORMER: Reg = Reg("block_transformer");
    pub const RECIPE_BOOK_CATEGORY: Reg = Reg("recipe_book_category");
    pub const CHAT_TYPE: Reg = Reg("chat_type");
}

/// One registry: keys in network-id order.
#[derive(Debug, Default)]
pub struct RegTable {
    /// Full keys (`namespace:path`).
    pub names: Vec<String>,
    index: OnceLock<HashMap<String, i32>>,
}

impl RegTable {
    pub fn new(names: Vec<String>) -> Self {
        RegTable { names, index: OnceLock::new() }
    }
    #[inline]
    pub fn name(&self, id: i32) -> Option<&str> {
        self.names.get(id as u32 as usize).map(|s| s.as_str())
    }
    pub fn id(&self, name: &str) -> Option<i32> {
        let idx = self.index.get_or_init(|| self.names.iter().enumerate().map(|(i, n)| (n.clone(), i as i32)).collect());
        if let Some(i) = idx.get(name) {
            return Some(*i);
        }
        if !name.contains(':') {
            return idx.get(&format!("minecraft:{name}")).copied();
        }
        None
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.names.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The enums whose *names* the Codec side writes (the wire carries their ids).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum En {
    Rarity,
    DyeColor,
    ItemUseAnimation,
    SwingAnimationType,
    EquipmentSlot,
    EquipmentSlotGroup,
    AttributeOperation,
    FireworkShape,
    AttributeDisplayType,
    FoxVariant,
    SalmonVariant,
    ParrotVariant,
    TropicalFishPattern,
    MooshroomVariant,
    RabbitVariant,
    HorseVariant,
    LlamaVariant,
    AxolotlVariant,
    PlayerModelType,
    MapPostProcessing,
    CraftingBookCategory,
    CookingBookCategory,
}

const EN_FILE_NAMES: [&str; 22] = [
    "Rarity",
    "DyeColor",
    "ItemUseAnimation",
    "SwingAnimationType",
    "EquipmentSlot",
    "EquipmentSlotGroup",
    "AttributeModifier.Operation",
    "FireworkExplosion.Shape",
    "ItemAttributeModifiers.Display.Type",
    "Fox.Variant",
    "Salmon.Variant",
    "Parrot.Variant",
    "TropicalFish.Pattern",
    "MushroomCow.Variant",
    "Rabbit.Variant",
    "Variant",
    "Llama.Variant",
    "Axolotl.Variant",
    "PlayerModelType",
    "MapPostProcessing",
    "CraftingBookCategory",
    "CookingBookCategory",
];

/// All registries of one connection.
#[derive(Clone, Debug)]
pub struct Registries {
    pub version: Version,
    tables: HashMap<String, Arc<RegTable>>,
    enums: Arc<Vec<Vec<(i32, String)>>>,
}

fn full(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

fn parse(v: Version) -> Registries {
    let (reg_src, enum_src) = match v {
        Version::V26_1 => (include_str!("../data/26.1.2/registries.txt"), include_str!("../data/26.1.2/enums.txt")),
        Version::V26_2 => (include_str!("../data/26.2/registries.txt"), include_str!("../data/26.2/enums.txt")),
        Version::V26_3 => (include_str!("../data/26.3/registries.txt"), include_str!("../data/26.3/enums.txt")),
    };
    let mut tables = HashMap::new();
    let mut cur: Option<(String, Vec<String>)> = None;
    for line in reg_src.lines() {
        if let Some(h) = line.strip_prefix('@') {
            if let Some((n, names)) = cur.take() {
                tables.insert(n, Arc::new(RegTable::new(names)));
            }
            let name = h.split(' ').next().unwrap_or("").to_owned();
            cur = Some((name, Vec::new()));
        } else if let Some((_, names)) = cur.as_mut() {
            names.push(full(line));
        }
    }
    if let Some((n, names)) = cur.take() {
        tables.insert(n, Arc::new(RegTable::new(names)));
    }
    let mut enums: Vec<Vec<(i32, String)>> = vec![Vec::new(); EN_FILE_NAMES.len()];
    let mut cur: Option<usize> = None;
    for line in enum_src.lines() {
        if let Some(h) = line.strip_prefix('@') {
            cur = EN_FILE_NAMES.iter().position(|n| *n == h);
        } else if let (Some(i), Some((id, name))) = (cur, line.split_once(' ')) {
            if let Ok(id) = id.parse() {
                enums[i].push((id, name.to_owned()));
            }
        }
    }
    Registries { version: v, tables, enums: Arc::new(enums) }
}

static VANILLA: [OnceLock<Registries>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
static EMPTY: OnceLock<RegTable> = OnceLock::new();

impl Registries {
    /// The registries of an unmodified vanilla server of this version.
    pub fn vanilla(v: Version) -> &'static Registries {
        VANILLA[v.idx()].get_or_init(|| parse(v))
    }
    pub fn table(&self, reg: Reg) -> &RegTable {
        match self.tables.get(reg.0) {
            Some(t) => t,
            None => EMPTY.get_or_init(RegTable::default),
        }
    }
    /// Key of `id` in `reg`.
    #[inline]
    pub fn name(&self, reg: Reg, id: i32) -> Option<&str> {
        self.table(reg).name(id)
    }
    /// Network id of a key (`minecraft:` may be omitted).
    #[inline]
    pub fn id(&self, reg: Reg, name: &str) -> Option<i32> {
        self.table(reg).id(name)
    }
    /// Replaces a (data-driven) registry with what the server sent: keys in the order received.
    pub fn set(&mut self, reg: &str, names: Vec<String>) {
        let key = reg.strip_prefix("minecraft:").unwrap_or(reg).to_owned();
        self.tables.insert(key, Arc::new(RegTable::new(names.iter().map(|n| full(n)).collect())));
    }
    /// Serialized name of an enum constant by its network id.
    pub fn enum_name(&self, e: En, id: i32) -> Option<&str> {
        self.enums[e as usize].iter().find(|(i, _)| *i == id).map(|(_, n)| n.as_str())
    }
    pub fn enum_id(&self, e: En, name: &str) -> Option<i32> {
        self.enums[e as usize].iter().find(|(_, n)| n == name).map(|(i, _)| *i)
    }
}
