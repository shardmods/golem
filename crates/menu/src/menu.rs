//! `AbstractContainerMenu`: slots, containers, carried item and the click state machine
//! (`clicked` / `doClick`, `moveItemStackTo`, `Slot` semantics), ported literally.
//!
//! Java stacks are mutable shared objects; here they are values living in container cells.
//! Wherever the original relies on two names for one object (the hotbar-swap onto the very slot
//! being clicked, `moveItemStackTo` over its own source slot, a taken stack that is already the
//! carried item when `onTake` runs) the port handles that case explicitly.

use crate::bundle::{self, BundleError, Mutable};
use crate::env::Env;
use crate::ext::{same, same_item, StackExt};
use crate::inventory::{EquipmentSlot, Player};
use crate::merchant::MerchantState;
use golem_item::{ItemStack, Kind, Value};

/// `ContainerInput` (formerly `ClickType`), with its network ids.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum ClickType {
    Pickup = 0,
    QuickMove = 1,
    Swap = 2,
    Clone = 3,
    Throw = 4,
    QuickCraft = 5,
    PickupAll = 6,
}

impl ClickType {
    pub fn from_id(id: i32) -> Option<ClickType> {
        Some(match id {
            0 => ClickType::Pickup,
            1 => ClickType::QuickMove,
            2 => ClickType::Swap,
            3 => ClickType::Clone,
            4 => ClickType::Throw,
            5 => ClickType::QuickCraft,
            6 => ClickType::PickupAll,
            _ => return None,
        })
    }
}

/// `AbstractContainerMenu.SLOT_CLICKED_OUTSIDE`
pub const SLOT_CLICKED_OUTSIDE: i32 = -999;

/// Where the real client would throw (and crash with a "Container click" report).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuError {
    /// `IndexOutOfBoundsException` on `slots.get(index)` / `dataSlots.get(id)`.
    BadIndex(i32),
    /// An exception inside bundle logic (`ItemStackTemplate.fromNonEmptyStack`, fraction overflow).
    Bundle,
    /// `ClassCastException` and friends.
    Other,
}

impl From<BundleError> for MenuError {
    fn from(_: BundleError) -> Self {
        MenuError::Bundle
    }
}

impl std::fmt::Display for MenuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for MenuError {}

pub type Res<T = ()> = Result<T, MenuError>;

/// Every menu type: the `minecraft:menu` registry, the player's `InventoryMenu`, the mount
/// inventories (opened by their own packet) and the creative `ItemPickerMenu`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum MenuKind {
    /// `generic_9x1` .. `generic_9x6` (rows).
    Generic9(u8),
    Generic3x3,
    Crafter,
    Anvil,
    Beacon,
    BlastFurnace,
    BrewingStand,
    Crafting,
    Enchantment,
    Furnace,
    Grindstone,
    Hopper,
    Lectern,
    Loom,
    Merchant,
    ShulkerBox,
    Smithing,
    Smoker,
    CartographyTable,
    Stonecutter,
    /// `InventoryMenu` (container id 0).
    Inventory,
    /// `HorseInventoryMenu`
    Horse,
    /// `NautilusInventoryMenu`
    Nautilus,
    /// `CreativeModeInventoryScreen.ItemPickerMenu`
    ItemPicker,
}

impl MenuKind {
    /// By `minecraft:menu` registry key (with or without namespace).
    pub fn from_name(name: &str) -> Option<MenuKind> {
        Some(match name.strip_prefix("minecraft:").unwrap_or(name) {
            "generic_9x1" => MenuKind::Generic9(1),
            "generic_9x2" => MenuKind::Generic9(2),
            "generic_9x3" => MenuKind::Generic9(3),
            "generic_9x4" => MenuKind::Generic9(4),
            "generic_9x5" => MenuKind::Generic9(5),
            "generic_9x6" => MenuKind::Generic9(6),
            "generic_3x3" => MenuKind::Generic3x3,
            "crafter_3x3" => MenuKind::Crafter,
            "anvil" => MenuKind::Anvil,
            "beacon" => MenuKind::Beacon,
            "blast_furnace" => MenuKind::BlastFurnace,
            "brewing_stand" => MenuKind::BrewingStand,
            "crafting" => MenuKind::Crafting,
            "enchantment" => MenuKind::Enchantment,
            "furnace" => MenuKind::Furnace,
            "grindstone" => MenuKind::Grindstone,
            "hopper" => MenuKind::Hopper,
            "lectern" => MenuKind::Lectern,
            "loom" => MenuKind::Loom,
            "merchant" => MenuKind::Merchant,
            "shulker_box" => MenuKind::ShulkerBox,
            "smithing" => MenuKind::Smithing,
            "smoker" => MenuKind::Smoker,
            "cartography_table" => MenuKind::CartographyTable,
            "stonecutter" => MenuKind::Stonecutter,
            _ => return None,
        })
    }
    /// By network id in `minecraft:menu` (as in `ClientboundOpenScreenPacket`).
    pub fn from_id(env: &Env, id: i32) -> Option<MenuKind> {
        let name = golem::data::get(env.version).registry_name("minecraft:menu", id as u32)?;
        Self::from_name(name)
    }
}

/// Container id of the player inventory in [`Slot::cont`].
pub const PLAYER: u8 = 255;

/// What kind of `Container` backs a group of slots.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContKind {
    /// `SimpleContainer` (`max`: its `getMaxStackSize()`).
    Simple { max: i32 },
    /// `ResultContainer`: one stack whatever the slot index.
    Result,
    /// `TransientCraftingContainer` of the given width (square).
    Crafting { w: u8 },
    /// `MerchantContainer`
    Merchant,
    /// `ContainerSingleItem` over a mount's equipment slot.
    Equipment,
}

#[derive(Clone, Debug)]
pub struct Cont {
    pub kind: ContKind,
    pub items: Vec<ItemStack>,
}

impl Cont {
    fn new(kind: ContKind, size: usize) -> Cont {
        Cont { kind, items: vec![ItemStack::EMPTY; size] }
    }
}

/// `Slot` subclass / anonymous override.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotKind {
    Plain,
    /// `ArmorSlot`; `mount`: owned by the mount instead of the player.
    Armor { eq: EquipmentSlot, mount: bool },
    /// `ResultSlot` (crafting).
    CraftResult,
    FurnaceFuel,
    FurnaceResult,
    Shulker,
    Crafter,
    /// `NonInteractiveResultSlot`
    CrafterResult,
    AnvilInput,
    SmithTemplate,
    SmithBase,
    SmithAddition,
    /// `ItemCombinerMenu` result slot.
    CombinerResult,
    GrindInput,
    GrindResult,
    BeaconPayment,
    BrewPotion,
    BrewIngredient,
    BrewFuel,
    CartoMap,
    CartoAdditional,
    CartoResult,
    EnchantItem,
    EnchantLapis,
    LoomBanner,
    LoomDye,
    LoomPattern,
    LoomResult,
    MerchantResult,
    StonecutterResult,
    Lectern,
    /// `CustomCreativeSlot`
    CreativePicker,
}

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    /// Index into [`Menu::conts`], or [`PLAYER`].
    pub cont: u8,
    /// `getContainerSlot()`
    pub idx: u8,
    pub kind: SlotKind,
}

/// The mount behind a horse / nautilus inventory, as far as slot rules read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MountInfo {
    /// Network id of the mount's entity type (for `Equippable.allowed_entities`).
    pub entity_type: i32,
    /// `mount.canUseSlot(EquipmentSlot.SADDLE)`
    pub can_use_saddle: bool,
    /// `mount.canUseSlot(EquipmentSlot.BODY)`
    pub can_use_body: bool,
    /// Saddle slot `isActive()` (GUI only).
    pub saddle_active: bool,
    /// Body armor slot `isActive()` (GUI only).
    pub body_active: bool,
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub kind: MenuKind,
    pub container_id: i32,
    pub state_id: i32,
    pub slots: Vec<Slot>,
    pub conts: Vec<Cont>,
    pub carried: ItemStack,
    /// Data slot values (`ContainerData` / `DataSlot`s in `addDataSlot` order).
    pub data: Vec<i32>,
    pub(crate) qc_type: i32,
    pub(crate) qc_status: i32,
    pub(crate) qc_slots: Vec<u16>,
    /// `ResultSlot.removeCount`
    pub(crate) remove_count: i32,
    // ---- per-kind state
    pub(crate) anvil_repair_item_count_cost: i32,
    pub(crate) anvil_item_name: Option<String>,
    pub(crate) anvil_only_renaming: bool,
    /// `LoomMenu.selectablePatterns` (banner pattern ids).
    pub loom_patterns: Vec<i32>,
    /// `StonecutterMenu.recipesForInput.size()`
    pub stonecutter_recipes: i32,
    pub(crate) stonecutter_input: i32,
    pub merchant: MerchantState,
    pub mount: Option<MountInfo>,
    /// The anvil screen's name box while an `AnvilScreen` shows this menu (its slot listener).
    pub anvil_box: Option<crate::combine::AnvilBox>,
}

static EMPTY: ItemStack = ItemStack::EMPTY;

impl Menu {
    // ------------------------------------------------------------------ construction helpers

    pub(crate) fn blank(kind: MenuKind, container_id: i32) -> Menu {
        Menu {
            kind,
            container_id,
            state_id: 0,
            slots: Vec::new(),
            conts: Vec::new(),
            carried: ItemStack::EMPTY,
            data: Vec::new(),
            qc_type: -1,
            qc_status: 0,
            qc_slots: Vec::new(),
            remove_count: 0,
            anvil_repair_item_count_cost: 0,
            anvil_item_name: None,
            anvil_only_renaming: false,
            loom_patterns: Vec::new(),
            stonecutter_recipes: 0,
            stonecutter_input: 0,
            merchant: MerchantState::default(),
            mount: None,
            anvil_box: None,
        }
    }
    pub(crate) fn add_cont(&mut self, kind: ContKind, size: usize) -> u8 {
        self.conts.push(Cont::new(kind, size));
        (self.conts.len() - 1) as u8
    }
    pub(crate) fn add_slot(&mut self, cont: u8, idx: usize, kind: SlotKind) {
        self.slots.push(Slot { cont, idx: idx as u8, kind });
    }
    /// `addInventoryHotbarSlots`
    pub(crate) fn add_hotbar(&mut self) {
        for x in 0..9 {
            self.add_slot(PLAYER, x, SlotKind::Plain);
        }
    }
    /// `addStandardInventorySlots`
    pub(crate) fn add_std_inventory(&mut self) {
        for i in 9..36 {
            self.add_slot(PLAYER, i, SlotKind::Plain);
        }
        self.add_hotbar();
    }

    // ------------------------------------------------------------------ container access

    /// `slot.getItem()`
    #[inline]
    pub fn item<'a>(&'a self, p: &'a Player, i: usize) -> &'a ItemStack {
        let s = self.slots[i];
        self.cell(p, s.cont, s.idx)
    }
    #[inline]
    pub(crate) fn cell<'a>(&'a self, p: &'a Player, c: u8, idx: u8) -> &'a ItemStack {
        if c == PLAYER {
            p.inventory.get(idx as i32)
        } else {
            let cont = &self.conts[c as usize];
            match cont.kind {
                ContKind::Result | ContKind::Equipment => &cont.items[0],
                _ => cont.items.get(idx as usize).unwrap_or(&EMPTY),
            }
        }
    }
    #[inline]
    pub(crate) fn cell_mut<'a>(&'a mut self, p: &'a mut Player, c: u8, idx: u8) -> &'a mut ItemStack {
        if c == PLAYER {
            // equipment/main slots only; menu slots never point elsewhere
            p.inventory.get_mut(idx as i32).expect("valid inventory slot")
        } else {
            let cont = &mut self.conts[c as usize];
            match cont.kind {
                ContKind::Result | ContKind::Equipment => &mut cont.items[0],
                _ => &mut cont.items[idx as usize],
            }
        }
    }
    #[inline]
    pub(crate) fn item_mut<'a>(&'a mut self, p: &'a mut Player, i: usize) -> &'a mut ItemStack {
        let s = self.slots[i];
        self.cell_mut(p, s.cont, s.idx)
    }
    #[inline]
    pub fn has_item(&self, p: &Player, i: usize) -> bool {
        !self.item(p, i).is_empty()
    }
    /// `Container.getMaxStackSize()`
    fn cont_max(&self, c: u8) -> i32 {
        if c == PLAYER {
            return 99;
        }
        match self.conts[c as usize].kind {
            ContKind::Simple { max } => max,
            _ => 99,
        }
    }
    /// `container.setItem(slot, stack)`
    pub(crate) fn cont_set_item(&mut self, p: &mut Player, env: &Env, c: u8, idx: u8, mut stack: ItemStack) {
        if c == PLAYER {
            p.inventory.set_item(idx as i32, stack);
            return;
        }
        let kind = self.conts[c as usize].kind;
        match kind {
            ContKind::Simple { max } => {
                stack.limit(max.min(stack.max(env.version)));
                self.conts[c as usize].items[idx as usize] = stack;
                self.cont_set_changed(p, env, c);
            }
            ContKind::Result | ContKind::Equipment => self.conts[c as usize].items[0] = stack,
            ContKind::Crafting { .. } => {
                self.conts[c as usize].items[idx as usize] = stack;
                self.slots_changed(p, env, c);
            }
            ContKind::Merchant => {
                stack.limit(99.min(stack.max(env.version)));
                self.conts[c as usize].items[idx as usize] = stack;
                if idx < 2 {
                    self.merchant_update_sell_item(p, env);
                }
            }
        }
    }
    /// `container.removeItem(slot, count)`
    pub(crate) fn cont_remove_item(&mut self, p: &mut Player, env: &Env, c: u8, idx: u8, count: i32) -> ItemStack {
        if c == PLAYER {
            return p.inventory.remove_item(idx as i32, count);
        }
        let kind = self.conts[c as usize].kind;
        let helper = |items: &mut Vec<ItemStack>, idx: u8, count: i32| -> ItemStack {
            match items.get_mut(idx as usize) {
                Some(s) if !s.is_empty() && count > 0 => s.split_j(count),
                _ => ItemStack::EMPTY,
            }
        };
        match kind {
            ContKind::Simple { .. } => {
                let r = helper(&mut self.conts[c as usize].items, idx, count);
                if !r.is_empty() {
                    self.cont_set_changed(p, env, c);
                }
                r
            }
            ContKind::Result => self.conts[c as usize].items[0].take(),
            ContKind::Equipment => {
                let s = &mut self.conts[c as usize].items[0];
                if s.is_empty() {
                    ItemStack::EMPTY
                } else {
                    s.split_j(count)
                }
            }
            ContKind::Crafting { .. } => {
                let r = helper(&mut self.conts[c as usize].items, idx, count);
                if !r.is_empty() {
                    self.slots_changed(p, env, c);
                }
                r
            }
            ContKind::Merchant => {
                let cur = self.conts[c as usize].items[idx as usize].cnt();
                if idx == 2 && cur > 0 {
                    return helper(&mut self.conts[c as usize].items, idx, cur);
                }
                let r = helper(&mut self.conts[c as usize].items, idx, count);
                if !r.is_empty() && idx < 2 {
                    self.merchant_update_sell_item(p, env);
                }
                r
            }
        }
    }
    /// `container.removeItemNoUpdate(slot)`
    pub(crate) fn cont_remove_no_update(&mut self, p: &mut Player, c: u8, idx: u8) -> ItemStack {
        self.cell_mut(p, c, idx).take()
    }

    // ------------------------------------------------------------------ Slot

    /// `slot.set(stack)`
    pub fn slot_set(&mut self, p: &mut Player, env: &Env, i: usize, stack: ItemStack) {
        let s = self.slots[i];
        self.cont_set_item(p, env, s.cont, s.idx, stack);
        self.slot_set_changed(p, env, i);
    }
    /// `slot.setByPlayer(stack)` (`ArmorSlot`'s `onEquipItem` does nothing client-side).
    #[inline]
    pub(crate) fn slot_set_by_player(&mut self, p: &mut Player, env: &Env, i: usize, stack: ItemStack) {
        self.slot_set(p, env, i, stack)
    }
    /// `slot.setChanged()`
    pub(crate) fn slot_set_changed(&mut self, p: &mut Player, env: &Env, i: usize) {
        let s = self.slots[i];
        self.cont_set_changed(p, env, s.cont);
        if matches!(s.kind, SlotKind::Crafter | SlotKind::Lectern) {
            self.slots_changed(p, env, s.cont);
        }
    }
    /// `slot.getMaxStackSize()`
    fn slot_max(&self, i: usize) -> i32 {
        match self.slots[i].kind {
            SlotKind::Armor { .. } | SlotKind::BeaconPayment | SlotKind::BrewPotion | SlotKind::EnchantItem => 1,
            _ => self.cont_max(self.slots[i].cont),
        }
    }
    /// `slot.getMaxStackSize(stack)`
    pub fn slot_max_for(&self, i: usize, stack: &ItemStack, env: &Env) -> i32 {
        if self.slots[i].kind == SlotKind::FurnaceFuel && stack.is_item(env.items.bucket) {
            return 1;
        }
        self.slot_max(i).min(stack.max(env.version))
    }
    /// `slot.remove(amount)`
    pub(crate) fn slot_remove(&mut self, p: &mut Player, env: &Env, i: usize, amount: i32) -> ItemStack {
        let s = self.slots[i];
        match s.kind {
            SlotKind::CrafterResult => return ItemStack::EMPTY,
            SlotKind::CraftResult => {
                let cur = self.item(p, i).cnt();
                if cur > 0 {
                    self.remove_count += amount.min(cur);
                }
            }
            _ => {}
        }
        self.cont_remove_item(p, env, s.cont, s.idx, amount)
    }
    /// `slot.mayPlace(stack)`
    pub fn may_place(&self, i: usize, s: &ItemStack, _p: &Player, env: &Env) -> bool {
        let v = env.version;
        match self.slots[i].kind {
            SlotKind::Plain | SlotKind::AnvilInput | SlotKind::EnchantItem | SlotKind::Lectern | SlotKind::CreativePicker => true,
            SlotKind::Armor { eq, mount } => self.is_equippable_in_slot(s, eq, mount, env),
            SlotKind::CraftResult
            | SlotKind::FurnaceResult
            | SlotKind::CrafterResult
            | SlotKind::CombinerResult
            | SlotKind::GrindResult
            | SlotKind::CartoResult
            | SlotKind::LoomResult
            | SlotKind::MerchantResult
            | SlotKind::StonecutterResult => false,
            SlotKind::FurnaceFuel => self.is_fuel(s, env) || s.is_item(env.items.bucket),
            SlotKind::Shulker => !env.no_fit.contains(s.item_or_air()),
            SlotKind::Crafter => !self.crafter_slot_disabled(i as i32),
            SlotKind::SmithTemplate => env.prop("minecraft:smithing_template", s),
            SlotKind::SmithBase => env.prop("minecraft:smithing_base", s),
            SlotKind::SmithAddition => env.prop("minecraft:smithing_addition", s),
            SlotKind::GrindInput => s.damageable(v) || crate::combine::has_any_enchantments(s, v),
            SlotKind::BeaconPayment => env.item_in("beacon_payment_items", s),
            SlotKind::BrewPotion => self.is_potion_input(s, env),
            SlotKind::BrewIngredient => self.is_brewing_ingredient(s, env),
            SlotKind::BrewFuel => Self::is_brewing_fuel(s, env),
            SlotKind::CartoMap => s.has_c(Kind::MapId, v),
            SlotKind::CartoAdditional => s.is_item(env.items.paper) || s.is_item(env.items.map) || s.is_item(env.items.glass_pane),
            SlotKind::EnchantLapis => s.is_item(env.items.lapis_lazuli),
            SlotKind::LoomBanner => env.banner_items.contains(s.item_or_air()),
            SlotKind::LoomDye => Self::is_dye_item(s, env),
            SlotKind::LoomPattern => Self::is_pattern_item(s, env),
        }
    }
    /// `slot.mayPickup(player)`
    pub fn may_pickup(&self, i: usize, p: &Player, env: &Env) -> bool {
        match self.slots[i].kind {
            SlotKind::Armor { .. } => {
                let s = self.item(p, i);
                !(!s.is_empty() && !p.creative && crate::combine::has_prevent_armor_change(s, env))
            }
            SlotKind::CrafterResult => false,
            SlotKind::CombinerResult => match self.kind {
                MenuKind::Anvil => (p.instabuild || p.experience_level >= self.data[0]) && self.data[0] > 0,
                _ => true,
            },
            SlotKind::MerchantResult => env.version < golem::version::Version::V26_3 || self.merchant_result_may_pickup(p, env),
            SlotKind::CreativePicker => {
                let s = self.item(p, i);
                if !s.is_empty() {
                    env.item_enabled(s) && !s.has_c(Kind::CreativeSlotLock, env.version)
                } else {
                    true
                }
            }
            _ => true,
        }
    }
    /// `slot.allowModification(player)`
    fn allow_modification(&self, i: usize, p: &Player, env: &Env) -> bool {
        if self.slots[i].kind == SlotKind::CrafterResult {
            return false;
        }
        self.may_pickup(i, p, env) && self.may_place(i, self.item(p, i), p, env)
    }
    /// `slot.isActive()` (GUI: inactive slots cannot be hovered).
    pub fn is_active(&self, i: usize) -> bool {
        match (self.slots[i].kind, self.mount) {
            (SlotKind::Armor { eq: EquipmentSlot::Saddle, mount: true }, Some(m)) => m.saddle_active,
            (SlotKind::Armor { eq: EquipmentSlot::Body, mount: true }, Some(m)) => m.body_active,
            _ => true,
        }
    }
    /// `slot.isFake()`
    pub fn is_fake(&self, i: usize) -> bool {
        matches!(self.slots[i].kind, SlotKind::CraftResult | SlotKind::CrafterResult)
    }
    /// `LivingEntity.isEquippableInSlot`
    fn is_equippable_in_slot(&self, s: &ItemStack, slot: EquipmentSlot, mount: bool, env: &Env) -> bool {
        match s.comp(Kind::Equippable, env.version) {
            Some(Value::Equippable(e)) => {
                let (ty, can_use) = match (mount, self.mount) {
                    (true, Some(m)) => (m.entity_type, if slot == EquipmentSlot::Saddle { m.can_use_saddle } else { m.can_use_body }),
                    _ => (env.player_type, true),
                };
                EquipmentSlot::from_id(e.slot) == slot && can_use && e.allowed_entities.as_ref().is_none_or(|set| env.holder_set_contains("entity_type", set, ty))
            }
            _ => slot == EquipmentSlot::Mainhand,
        }
    }
    /// `player.getEquipmentSlotForItem(stack)`
    pub fn equipment_slot_for_item(s: &ItemStack, env: &Env) -> EquipmentSlot {
        match s.comp(Kind::Equippable, env.version) {
            Some(Value::Equippable(e)) => EquipmentSlot::from_id(e.slot),
            _ => EquipmentSlot::Mainhand,
        }
    }
    /// `Item.onCraftedBy(stack, player)`: only `MapItem` does anything client-side.
    pub(crate) fn on_crafted_by(stack: &mut ItemStack, env: &Env) {
        if !stack.is_empty() && env.map_items.contains(stack.item) && stack.has_c(Kind::MapPostProcessing, env.version) {
            stack.remove(Kind::MapPostProcessing, env.version);
        }
    }
    /// The part of `slot.onTake(player, carried)` that touches `carried` itself.
    pub(crate) fn on_take_stack(&mut self, i: usize, taken: &mut ItemStack, env: &Env) {
        match self.slots[i].kind {
            SlotKind::CraftResult => {
                if self.remove_count > 0 {
                    Self::on_crafted_by(taken, env);
                }
                self.remove_count = 0;
            }
            SlotKind::FurnaceResult | SlotKind::MerchantResult | SlotKind::StonecutterResult | SlotKind::CartoResult => Self::on_crafted_by(taken, env),
            SlotKind::CombinerResult if self.kind == MenuKind::Smithing => Self::on_crafted_by(taken, env),
            _ => {}
        }
    }
    /// `slot.tryRemove(amount, maxAmount, player)`
    pub(crate) fn try_remove(&mut self, p: &mut Player, env: &Env, i: usize, amount: i32, max_amount: i32) -> Option<ItemStack> {
        if self.slots[i].kind == SlotKind::CrafterResult {
            return None;
        }
        if !self.may_pickup(i, p, env) {
            return None;
        }
        if !self.allow_modification(i, p, env) && max_amount < self.item(p, i).cnt() {
            return None;
        }
        let amount = amount.min(max_amount);
        let result = self.slot_remove(p, env, i, amount);
        if result.is_empty() {
            return None;
        }
        if self.item(p, i).is_empty() {
            self.slot_set_by_player(p, env, i, ItemStack::EMPTY);
        }
        Some(result)
    }
    /// `slot.safeTake(amount, maxAmount, player)`
    pub(crate) fn safe_take(&mut self, p: &mut Player, env: &Env, i: usize, amount: i32, max_amount: i32) -> Res<ItemStack> {
        match self.try_remove(p, env, i, amount, max_amount) {
            Some(mut t) => {
                self.on_take_stack(i, &mut t, env);
                self.on_take(p, env, i)?;
                Ok(t)
            }
            None => Ok(ItemStack::EMPTY),
        }
    }
    /// `slot.safeInsert(input, amount)`: `input` keeps what did not go in.
    pub(crate) fn safe_insert(&mut self, p: &mut Player, env: &Env, i: usize, input: &mut ItemStack, amount: i32) {
        if self.slots[i].kind == SlotKind::CrafterResult {
            return;
        }
        if input.is_empty() || !self.may_place(i, input, p, env) {
            return;
        }
        let slot_cnt = self.item(p, i).cnt();
        let transferable = amount.min(input.cnt()).min(self.slot_max_for(i, input, env) - slot_cnt);
        if transferable <= 0 {
            return;
        }
        if self.item(p, i).is_empty() {
            let part = input.split_j(transferable);
            self.slot_set_by_player(p, env, i, part);
        } else if same(self.item(p, i), input) {
            input.count -= transferable;
            let mut s = self.item_mut(p, i).take();
            s.count += transferable;
            self.slot_set_by_player(p, env, i, s);
        }
    }

    // ------------------------------------------------------------------ misc AbstractContainerMenu

    /// `isValidSlotIndex`
    pub fn is_valid_slot_index(&self, i: i32) -> bool {
        i == -1 || i == SLOT_CLICKED_OUTSIDE || i < self.slots.len() as i32
    }
    fn slot_at(&self, i: i32) -> Res<usize> {
        if i >= 0 && (i as usize) < self.slots.len() {
            Ok(i as usize)
        } else {
            Err(MenuError::BadIndex(i))
        }
    }
    /// `getQuickcraftMask(header, type)`
    pub fn quickcraft_mask(header: i32, ty: i32) -> i32 {
        header & 3 | (ty & 3) << 2
    }
    fn reset_quick_craft(&mut self) {
        self.qc_status = 0;
        self.qc_slots.clear();
    }
    /// `canItemQuickReplace(slot, stack, ignoreSize)`
    pub fn can_item_quick_replace(&self, p: &Player, env: &Env, i: usize, stack: &ItemStack, ignore_size: bool) -> bool {
        let s = self.item(p, i);
        let slot_empty = s.is_empty();
        if !slot_empty && same(stack, s) {
            s.cnt() + if ignore_size { 0 } else { stack.cnt() } <= stack.max(env.version)
        } else {
            slot_empty
        }
    }
    /// `getQuickCraftPlaceCount`
    pub fn quick_craft_place_count(n: usize, ty: i32, stack: &ItemStack, env: &Env) -> i32 {
        match ty {
            0 => (stack.cnt() as f32 / n as f32).floor() as i32,
            1 => 1,
            2 => stack.max(env.version),
            _ => stack.cnt(),
        }
    }
    /// `canDragTo(slot)`
    pub fn can_drag_to(&self, i: usize) -> bool {
        !(self.kind == MenuKind::ItemPicker && self.slots[i].kind == SlotKind::CreativePicker)
    }
    /// `canTakeItemForPickAll(carried, target)`
    pub fn can_take_item_for_pick_all(&self, i: usize) -> bool {
        match self.kind {
            MenuKind::Merchant => false,
            MenuKind::ItemPicker => self.slots[i].kind != SlotKind::CreativePicker,
            MenuKind::Inventory | MenuKind::Crafting => self.slots[i].kind != SlotKind::CraftResult,
            MenuKind::Smithing => self.slots[i].kind != SlotKind::CombinerResult,
            MenuKind::CartographyTable => self.slots[i].kind != SlotKind::CartoResult,
            MenuKind::Stonecutter => self.slots[i].kind != SlotKind::StonecutterResult,
            _ => true,
        }
    }

    // ------------------------------------------------------------------ packets -> menu

    /// `setItem(slot, stateId, stack)` (`ClientboundContainerSetSlotPacket`).
    pub fn set_item(&mut self, p: &mut Player, env: &Env, slot: i32, state_id: i32, stack: ItemStack) -> Res {
        let i = self.slot_at(slot)?;
        self.slot_set(p, env, i, stack);
        self.state_id = state_id;
        self.screen_listener(p, env);
        Ok(())
    }
    /// `initializeContents(stateId, items, carried)` (`ClientboundContainerSetContentPacket`).
    pub fn initialize_contents(&mut self, p: &mut Player, env: &Env, state_id: i32, items: Vec<ItemStack>, carried: ItemStack) -> Res {
        for (i, s) in items.into_iter().enumerate() {
            let i = self.slot_at(i as i32)?;
            self.slot_set(p, env, i, s);
        }
        // `this.carried = carried` writes the field directly; `ItemPickerMenu.getCarried()` reads
        // the inventory menu's, so for the picker the write is never seen
        if self.kind != MenuKind::ItemPicker {
            self.carried = carried;
        }
        self.state_id = state_id;
        self.screen_listener(p, env);
        Ok(())
    }
    /// `setData(id, value)` (`ClientboundContainerSetDataPacket`).
    pub fn set_data(&mut self, id: i32, value: i32) -> Res {
        match self.data.get_mut(id as u32 as usize) {
            Some(d) if id >= 0 => {
                *d = value;
                Ok(())
            }
            _ => Err(MenuError::BadIndex(id)),
        }
    }
    /// `setSelectedBundleItemIndex(slot, index)`
    pub fn set_selected_bundle_item_index(&mut self, p: &mut Player, env: &Env, slot: i32, index: i32) -> Res {
        if slot >= 0 && (slot as usize) < self.slots.len() {
            self.toggle_selected_item(p, env, slot as usize, index)?;
        }
        Ok(())
    }
    /// `BundleItem.getSelectedItemIndex(slot i's stack)` (-1: none selected).
    pub fn bundle_selected(&self, p: &Player, i: usize) -> i32 {
        bundle::selected(self.item(p, i))
    }
    /// The selection lives on the stack (`bundle::SELECTION`), as in the game's component.
    fn set_sel(&mut self, p: &mut Player, i: usize, sel: i32) {
        bundle::set_selected(self.item_mut(p, i), sel);
    }
    /// `BundleItem.toggleSelectedItem(stack, index)` for the stack in slot `i`.
    fn toggle_selected_item(&mut self, p: &mut Player, env: &Env, i: usize, index: i32) -> Res {
        let v = env.version;
        let sel = self.bundle_selected(p, i);
        let stack = self.item(p, i);
        let Some(Value::Stacks(items)) = stack.comp(Kind::BundleContents, v) else { return Ok(()) };
        let mut m = Mutable::of(items, sel, v);
        m.toggle_selected(index);
        let (value, sel) = m.to_immutable()?;
        self.item_mut(p, i).set(Kind::BundleContents, value, v);
        self.set_sel(p, i, sel);
        Ok(())
    }

    // ------------------------------------------------------------------ clicked / doClick

    /// `clicked(slotIndex, buttonNum, containerInput, player)`. `Err` is where the real client
    /// throws; state changes made before the throw are kept, as in the game.
    pub fn clicked(&mut self, p: &mut Player, env: &Env, slot_index: i32, button: i32, ty: ClickType) -> Res {
        let r = self.do_click(p, env, slot_index, button, ty);
        self.screen_listener(p, env);
        r
    }

    fn do_click(&mut self, p: &mut Player, env: &Env, slot_index: i32, button: i32, ty: ClickType) -> Res {
        let v = env.version;
        if ty == ClickType::QuickCraft {
            let expected = self.qc_status;
            self.qc_status = button & 3;
            if (expected != 1 || self.qc_status != 2) && expected != self.qc_status {
                self.reset_quick_craft();
            } else if self.carried.is_empty() {
                self.reset_quick_craft();
            } else if self.qc_status == 0 {
                self.qc_type = button >> 2 & 3;
                if self.qc_type == 0 || self.qc_type == 1 || (self.qc_type == 2 && p.instabuild) {
                    self.qc_status = 1;
                    self.qc_slots.clear();
                } else {
                    self.reset_quick_craft();
                }
            } else if self.qc_status == 1 {
                let i = self.slot_at(slot_index)?;
                if self.can_item_quick_replace(p, env, i, &self.carried, true)
                    && self.may_place(i, &self.carried, p, env)
                    && (self.qc_type == 2 || self.carried.cnt() > self.qc_slots.len() as i32)
                    && self.can_drag_to(i)
                    && !self.qc_slots.contains(&(i as u16))
                {
                    self.qc_slots.push(i as u16);
                }
            } else if self.qc_status == 2 {
                if !self.qc_slots.is_empty() {
                    if self.qc_slots.len() == 1 {
                        let slot = self.qc_slots[0] as i32;
                        self.reset_quick_craft();
                        return self.do_click(p, env, slot, self.qc_type, ClickType::Pickup);
                    }
                    let mut source = self.carried.copy();
                    if source.is_empty() {
                        self.reset_quick_craft();
                        return Ok(());
                    }
                    let mut remaining = self.carried.cnt();
                    let n = self.qc_slots.len();
                    for k in 0..n {
                        let i = self.qc_slots[k] as usize;
                        if self.can_item_quick_replace(p, env, i, &self.carried, true)
                            && self.may_place(i, &self.carried, p, env)
                            && (self.qc_type == 2 || self.carried.cnt() >= n as i32)
                            && self.can_drag_to(i)
                        {
                            let carry = self.item(p, i).cnt();
                            let max_size = source.max(v).min(self.slot_max_for(i, &source, env));
                            let new_count = (Self::quick_craft_place_count(n, self.qc_type, &source, env) + carry).min(max_size);
                            remaining -= new_count - carry;
                            let placed = source.copy_with_count(new_count);
                            self.slot_set_by_player(p, env, i, placed);
                        }
                    }
                    source.set_cnt(remaining);
                    self.carried = source;
                }
                self.reset_quick_craft();
            } else {
                self.reset_quick_craft();
            }
        } else if self.qc_status != 0 {
            self.reset_quick_craft();
        } else if (ty == ClickType::Pickup || ty == ClickType::QuickMove) && (button == 0 || button == 1) {
            let primary = button == 0;
            if slot_index == SLOT_CLICKED_OUTSIDE {
                if !self.carried.is_empty() {
                    if primary {
                        p.drop(&self.carried, true);
                        self.carried = ItemStack::EMPTY;
                    } else {
                        let one = self.carried.split_j(1);
                        p.drop(&one, true);
                    }
                }
            } else if ty == ClickType::QuickMove {
                if slot_index < 0 {
                    return Ok(());
                }
                let i = self.slot_at(slot_index)?;
                if !self.may_pickup(i, p, env) {
                    return Ok(());
                }
                let mut clicked = self.quick_move_stack(p, env, i)?;
                while clicked != 0 && self.item(p, i).item_or_air() == clicked {
                    clicked = self.quick_move_stack(p, env, i)?;
                }
            } else {
                if slot_index < 0 {
                    return Ok(());
                }
                let i = self.slot_at(slot_index)?;
                if !self.try_item_click_behaviour_override(p, env, primary, i)? {
                    let clicked_empty = self.item(p, i).is_empty();
                    if clicked_empty {
                        if !self.carried.is_empty() {
                            let amount = if primary { self.carried.cnt() } else { 1 };
                            let mut c = self.carried.take();
                            self.safe_insert(p, env, i, &mut c, amount);
                            self.carried = c;
                        }
                    } else if self.may_pickup(i, p, env) {
                        if self.carried.is_empty() {
                            let n = self.item(p, i).cnt();
                            let amount = if primary { n } else { (n + 1) / 2 };
                            if let Some(mut taken) = self.try_remove(p, env, i, amount, i32::MAX) {
                                self.on_take_stack(i, &mut taken, env);
                                self.carried = taken;
                                self.on_take(p, env, i)?;
                            }
                        } else if self.may_place(i, &self.carried, p, env) {
                            if same(self.item(p, i), &self.carried) {
                                let amount = if primary { self.carried.cnt() } else { 1 };
                                let mut c = self.carried.take();
                                self.safe_insert(p, env, i, &mut c, amount);
                                self.carried = c;
                            } else if self.carried.cnt() <= self.slot_max_for(i, &self.carried, env) {
                                let clicked = self.item_mut(p, i).take();
                                let carried = std::mem::replace(&mut self.carried, clicked);
                                self.slot_set_by_player(p, env, i, carried);
                            }
                        } else if same(self.item(p, i), &self.carried) {
                            let n = self.item(p, i).cnt();
                            let room = self.carried.max(v) - self.carried.cnt();
                            if let Some(mut taken) = self.try_remove(p, env, i, n, room) {
                                self.carried.count += taken.cnt();
                                self.on_take_stack(i, &mut taken, env);
                                self.on_take(p, env, i)?;
                            }
                        }
                    }
                }
                self.slot_set_changed(p, env, i);
            }
        } else if ty == ClickType::Swap && ((0..9).contains(&button) || button == 40) {
            let i = self.slot_at(slot_index)?;
            let slot = self.slots[i];
            let alias = slot.cont == PLAYER && slot.idx as i32 == button;
            let source_empty = p.inventory.get(button).is_empty();
            let target_empty = self.item(p, i).is_empty();
            if !source_empty || !target_empty {
                if source_empty {
                    if self.may_pickup(i, p, env) {
                        let ts = self.item_mut(p, i).take();
                        let n = ts.cnt();
                        p.inventory.set_item(button, ts);
                        if slot.kind == SlotKind::CraftResult {
                            self.remove_count += n;
                        }
                        self.slot_set_by_player(p, env, i, ItemStack::EMPTY);
                        let mut moved = p.inventory.get_mut(button).map(|s| s.take()).unwrap_or(ItemStack::EMPTY);
                        self.on_take_stack(i, &mut moved, env);
                        p.inventory.set_item(button, moved);
                        self.on_take(p, env, i)?;
                    }
                } else if target_empty {
                    if self.may_place(i, p.inventory.get(button), p, env) {
                        let max = self.slot_max_for(i, p.inventory.get(button), env);
                        if p.inventory.get(button).cnt() > max {
                            let part = p.inventory.get_mut(button).map(|s| s.split_j(max)).unwrap_or(ItemStack::EMPTY);
                            self.slot_set_by_player(p, env, i, part);
                        } else {
                            let source = p.inventory.remove_item_no_update(button);
                            self.slot_set_by_player(p, env, i, source);
                        }
                    }
                } else if self.may_pickup(i, p, env) && self.may_place(i, p.inventory.get(button), p, env) {
                    let max = self.slot_max_for(i, p.inventory.get(button), env);
                    if p.inventory.get(button).cnt() > max {
                        // (when `alias`, source and target are one object: the remainder goes back via `add`)
                        let mut ts = if alias { ItemStack::EMPTY } else { self.item_mut(p, i).take() };
                        let mut src = p.inventory.remove_item_no_update(button);
                        let part = src.split_j(max);
                        if alias {
                            ts = src;
                        } else {
                            p.inventory.set_item(button, src);
                        }
                        self.slot_set_by_player(p, env, i, part);
                        self.on_take_stack(i, &mut ts, env);
                        self.on_take(p, env, i)?;
                        if !p.inventory.add(&mut ts, p.instabuild, v) {
                            p.drop(&ts, true);
                        }
                    } else if alias {
                        self.slot_set_changed(p, env, i);
                        self.on_take(p, env, i)?;
                    } else {
                        let ts = self.item_mut(p, i).take();
                        let source = std::mem::replace(p.inventory.get_mut(button).expect("hotbar/offhand"), ts);
                        self.slot_set_by_player(p, env, i, source);
                        let mut moved = p.inventory.remove_item_no_update(button);
                        self.on_take_stack(i, &mut moved, env);
                        p.inventory.set_item(button, moved);
                        self.on_take(p, env, i)?;
                    }
                }
            }
        } else if ty == ClickType::Clone && p.instabuild && self.carried.is_empty() && slot_index >= 0 {
            let i = self.slot_at(slot_index)?;
            if self.has_item(p, i) {
                let item = self.item(p, i);
                let mut c = item.copy_with_count(item.max(v));
                if v >= golem::version::Version::V26_2 && matches!(self.slots[i].kind, SlotKind::CraftResult | SlotKind::CartoResult) {
                    Self::on_crafted_by(&mut c, env);
                }
                self.carried = c;
            }
        } else if ty == ClickType::Throw && self.carried.is_empty() && slot_index >= 0 {
            let i = self.slot_at(slot_index)?;
            let amount = if button == 0 { 1 } else { self.item(p, i).cnt() };
            if !p.can_drop_items() {
                return Ok(());
            }
            let mut stack = self.safe_take(p, env, i, amount, i32::MAX)?;
            p.drop(&stack, true);
            p.handle_creative_mode_item_drop(&stack, env);
            if button == 1 {
                while !stack.is_empty() && same_item(self.item(p, i), &stack) {
                    if !p.can_drop_items() {
                        return Ok(());
                    }
                    stack = self.safe_take(p, env, i, amount, i32::MAX)?;
                    p.drop(&stack, true);
                    p.handle_creative_mode_item_drop(&stack, env);
                }
            }
        } else if ty == ClickType::PickupAll && slot_index >= 0 {
            let i = self.slot_at(slot_index)?;
            if !self.carried.is_empty() && (!self.has_item(p, i) || !self.may_pickup(i, p, env)) {
                let n = self.slots.len() as i32;
                let start = if button == 0 { 0 } else { n - 1 };
                let step = if button == 0 { 1 } else { -1 };
                for pass in 0..2 {
                    let mut k = start;
                    while k >= 0 && k < n && self.carried.cnt() < self.carried.max(v) {
                        let t = k as usize;
                        if self.has_item(p, t)
                            && self.can_item_quick_replace(p, env, t, &self.carried, true)
                            && self.may_pickup(t, p, env)
                            && self.can_take_item_for_pick_all(t)
                        {
                            let s = self.item(p, t);
                            let (cnt, max) = (s.cnt(), s.max(v));
                            if pass != 0 || cnt != max {
                                let room = self.carried.max(v) - self.carried.cnt();
                                let removed = self.safe_take(p, env, t, cnt, room)?;
                                self.carried.count += removed.cnt();
                            }
                        }
                        k += step;
                    }
                }
            }
        }
        Ok(())
    }

    /// `tryItemClickBehaviourOverride`: bundles.
    fn try_item_click_behaviour_override(&mut self, p: &mut Player, env: &Env, primary: bool, i: usize) -> Res<bool> {
        let v = env.version;
        // carried.overrideStackedOnOther(slot, action, player)
        if !self.carried.is_empty() && env.item_enabled(&self.carried) && env.bundle_items.contains(self.carried.item) {
            if let Some(Value::Stacks(items)) = self.carried.comp(Kind::BundleContents, v) {
                let other_empty = self.item(p, i).is_empty();
                let mut m = Mutable::of(items, bundle::selected(&self.carried), v);
                if primary && !other_empty {
                    // contents.tryTransfer(slot, player)
                    let other = self.item(p, i);
                    if let Some(w) = bundle::weight_of(other, v) {
                        let max_amount = m.max_amount_to_add(w)?;
                        if bundle::can_item_be_in_bundle(other, env) {
                            let n = other.cnt();
                            let mut taken = self.safe_take(p, env, i, n, max_amount)?;
                            m.try_insert(&mut taken, env)?;
                        }
                    }
                    let (value, k) = m.to_immutable()?;
                    self.carried.set(Kind::BundleContents, value, v);
                    bundle::set_selected(&mut self.carried, k);
                    self.slots_changed(p, env, PLAYER);
                    return Ok(true);
                } else if !primary && other_empty {
                    if let Some(mut stack) = m.remove_one(v)? {
                        let n = stack.cnt();
                        self.safe_insert(p, env, i, &mut stack, n);
                        if stack.cnt() > 0 {
                            m.try_insert(&mut stack, env)?;
                        }
                    }
                    let (value, k) = m.to_immutable()?;
                    self.carried.set(Kind::BundleContents, value, v);
                    bundle::set_selected(&mut self.carried, k);
                    self.slots_changed(p, env, PLAYER);
                    return Ok(true);
                }
            }
        }
        // clicked.overrideOtherStackedOnMe(carried, slot, action, player, carriedAccess)
        let clicked = self.item(p, i);
        if clicked.is_empty() || !env.item_enabled(clicked) || !env.bundle_items.contains(clicked.item) {
            return Ok(false);
        }
        let other_empty = self.carried.is_empty();
        if primary && other_empty {
            self.toggle_selected_item(p, env, i, -1)?;
            return Ok(false);
        }
        let sel = self.bundle_selected(p, i);
        let Some(Value::Stacks(items)) = self.item(p, i).comp(Kind::BundleContents, v) else { return Ok(false) };
        let mut m = Mutable::of(items, sel, v);
        if primary && !other_empty {
            if self.allow_modification(i, p, env) {
                let mut c = self.carried.take();
                let r = m.try_insert(&mut c, env);
                self.carried = c;
                r?;
            }
        } else if !primary && other_empty {
            if self.allow_modification(i, p, env) {
                if let Some(removed) = m.remove_one(v)? {
                    self.carried = removed;
                }
            }
        } else {
            self.toggle_selected_item(p, env, i, -1)?;
            return Ok(false);
        }
        let (value, sel) = m.to_immutable()?;
        self.item_mut(p, i).set(Kind::BundleContents, value, v);
        self.set_sel(p, i, sel);
        self.slots_changed(p, env, PLAYER);
        Ok(true)
    }

    // ------------------------------------------------------------------ moveItemStackTo

    /// `moveItemStackTo(stack, startSlot, endSlot, backwards)` where `stack` is the stack sitting
    /// in slot `src` (it always is in vanilla).
    pub(crate) fn move_item_stack_to(&mut self, p: &mut Player, env: &Env, src: usize, start: usize, end: usize, backwards: bool) -> bool {
        let v = env.version;
        let mut changed = false;
        let range: Vec<usize> = if backwards { (start..end).rev().collect() } else { (start..end).collect() };
        let ss = self.slots[src];
        let same_cell = |s: Slot| s.cont == ss.cont && s.idx == ss.idx;
        if self.item(p, src).stackable(v) {
            for &d in &range {
                if self.item(p, src).is_empty() {
                    break;
                }
                let ds = self.slots[d];
                if same_cell(ds) {
                    // one object under two names
                    let c = self.item(p, src).cnt();
                    let max = self.slot_max_for(d, self.item(p, src), env);
                    if 2 * c <= max {
                        self.item_mut(p, src).set_cnt(2 * c);
                        self.slot_set_changed(p, env, d);
                        changed = true;
                    } else if c < max {
                        self.item_mut(p, src).set_cnt(max);
                        self.slot_set_changed(p, env, d);
                        changed = true;
                    }
                    continue;
                }
                let target = self.item(p, d);
                if !target.is_empty() && same(self.item(p, src), target) {
                    let total = target.cnt() + self.item(p, src).cnt();
                    let max = self.slot_max_for(d, target, env);
                    let tc = target.cnt();
                    if total <= max {
                        self.item_mut(p, src).set_cnt(0);
                        self.item_mut(p, d).set_cnt(total);
                        self.slot_set_changed(p, env, d);
                        changed = true;
                    } else if tc < max {
                        self.item_mut(p, src).count -= max - tc;
                        self.item_mut(p, d).set_cnt(max);
                        self.slot_set_changed(p, env, d);
                        changed = true;
                    }
                }
            }
        }
        if !self.item(p, src).is_empty() {
            for &d in &range {
                if self.item(p, d).is_empty() && self.may_place(d, self.item(p, src), p, env) {
                    let max = self.slot_max_for(d, self.item(p, src), env);
                    let n = self.item(p, src).cnt().min(max);
                    let part = self.item_mut(p, src).split_j(n);
                    self.slot_set_by_player(p, env, d, part);
                    self.slot_set_changed(p, env, d);
                    changed = true;
                    break;
                }
            }
        }
        changed
    }
}
