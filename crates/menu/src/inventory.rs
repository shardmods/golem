//! `net.minecraft.world.entity.player.Inventory` and the bits of the local player that container
//! prediction reads or changes.

use crate::env::Env;
use crate::ext::{same, StackExt};
use golem::version::Version;
use golem_item::{ItemStack, Kind};

/// `EquipmentSlot`, with the game's network ids.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum EquipmentSlot {
    Mainhand = 0,
    Feet = 1,
    Legs = 2,
    Chest = 3,
    Head = 4,
    Offhand = 5,
    Body = 6,
    Saddle = 7,
}

impl EquipmentSlot {
    pub fn from_id(id: i32) -> EquipmentSlot {
        match id {
            1 => EquipmentSlot::Feet,
            2 => EquipmentSlot::Legs,
            3 => EquipmentSlot::Chest,
            4 => EquipmentSlot::Head,
            5 => EquipmentSlot::Offhand,
            6 => EquipmentSlot::Body,
            7 => EquipmentSlot::Saddle,
            _ => EquipmentSlot::Mainhand,
        }
    }
    /// `getIndex()` within its type.
    pub fn index(self) -> i32 {
        match self {
            EquipmentSlot::Mainhand | EquipmentSlot::Feet | EquipmentSlot::Body | EquipmentSlot::Saddle => 0,
            EquipmentSlot::Offhand | EquipmentSlot::Legs => 1,
            EquipmentSlot::Chest => 2,
            EquipmentSlot::Head => 3,
        }
    }
    pub fn is_humanoid_armor(self) -> bool {
        matches!(self, EquipmentSlot::Feet | EquipmentSlot::Legs | EquipmentSlot::Chest | EquipmentSlot::Head)
    }
}

/// The player inventory: 36 main slots (0..9 hotbar) and the equipment slots
/// 36 feet, 37 legs, 38 chest, 39 head, 40 offhand, 41 body, 42 saddle.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub items: [ItemStack; 36],
    pub equipment: [ItemStack; 7],
    pub selected: i32,
    pub times_changed: u32,
}

impl Default for Inventory {
    fn default() -> Self {
        Inventory { items: std::array::from_fn(|_| ItemStack::EMPTY), equipment: std::array::from_fn(|_| ItemStack::EMPTY), selected: 0, times_changed: 0 }
    }
}

static EMPTY: ItemStack = ItemStack::EMPTY;

impl Inventory {
    pub const INVENTORY_SIZE: i32 = 36;
    pub const SLOT_OFFHAND: i32 = 40;
    pub const SLOT_BODY_ARMOR: i32 = 41;
    pub const SLOT_SADDLE: i32 = 42;
    /// `getContainerSize()`
    pub const SIZE: i32 = 43;

    /// Inventory index of an equipment slot.
    pub fn equipment_index(slot: EquipmentSlot) -> Option<i32> {
        Some(match slot {
            EquipmentSlot::Feet => 36,
            EquipmentSlot::Legs => 37,
            EquipmentSlot::Chest => 38,
            EquipmentSlot::Head => 39,
            EquipmentSlot::Offhand => 40,
            EquipmentSlot::Body => 41,
            EquipmentSlot::Saddle => 42,
            EquipmentSlot::Mainhand => return None,
        })
    }

    /// `getItem(slot)`. Negative slots throw in the game; here they read as empty.
    #[inline]
    pub fn get(&self, slot: i32) -> &ItemStack {
        match slot {
            0..=35 => &self.items[slot as usize],
            36..=42 => &self.equipment[slot as usize - 36],
            _ => &EMPTY,
        }
    }
    #[inline]
    pub fn get_mut(&mut self, slot: i32) -> Option<&mut ItemStack> {
        match slot {
            0..=35 => Some(&mut self.items[slot as usize]),
            36..=42 => Some(&mut self.equipment[slot as usize - 36]),
            _ => None,
        }
    }
    /// `setItem(slot, stack)`
    pub fn set_item(&mut self, slot: i32, stack: ItemStack) {
        if let Some(s) = self.get_mut(slot) {
            *s = stack;
        }
    }
    /// `removeItem(slot, count)`
    pub fn remove_item(&mut self, slot: i32, count: i32) -> ItemStack {
        match slot {
            0..=35 => {
                let s = &mut self.items[slot as usize];
                if !s.is_empty() && count > 0 {
                    s.split_j(count)
                } else {
                    ItemStack::EMPTY
                }
            }
            36..=42 => {
                let s = &mut self.equipment[slot as usize - 36];
                if !s.is_empty() {
                    s.split_j(count)
                } else {
                    ItemStack::EMPTY
                }
            }
            _ => ItemStack::EMPTY,
        }
    }
    /// `removeItemNoUpdate(slot)`
    pub fn remove_item_no_update(&mut self, slot: i32) -> ItemStack {
        self.get_mut(slot).map(|s| s.take()).unwrap_or(ItemStack::EMPTY)
    }
    #[inline]
    pub fn selected_item(&self) -> &ItemStack {
        &self.items[self.selected as usize]
    }
    pub fn set_selected_slot(&mut self, slot: i32) {
        if Self::is_hotbar_slot(slot) {
            self.selected = slot;
        }
    }
    #[inline]
    pub fn is_hotbar_slot(slot: i32) -> bool {
        (0..9).contains(&slot)
    }
    /// `Container.getMaxStackSize(stack)`
    #[inline]
    fn max_for(stack: &ItemStack, v: Version) -> i32 {
        stack.max(v).min(99)
    }
    fn has_remaining_space_for_item(slot_stack: &ItemStack, new: &ItemStack, v: Version) -> bool {
        !slot_stack.is_empty() && same(slot_stack, new) && slot_stack.stackable(v) && slot_stack.cnt() < Self::max_for(slot_stack, v)
    }
    pub fn get_free_slot(&self) -> i32 {
        self.items.iter().position(|s| s.is_empty()).map(|i| i as i32).unwrap_or(-1)
    }
    pub fn get_slot_with_remaining_space(&self, new: &ItemStack, v: Version) -> i32 {
        if Self::has_remaining_space_for_item(self.get(self.selected), new, v) {
            return self.selected;
        }
        if Self::has_remaining_space_for_item(self.get(40), new, v) {
            return 40;
        }
        for (i, s) in self.items.iter().enumerate() {
            if Self::has_remaining_space_for_item(s, new, v) {
                return i as i32;
            }
        }
        -1
    }
    fn add_resource_any(&mut self, stack: &ItemStack, v: Version) -> i32 {
        let mut slot = self.get_slot_with_remaining_space(stack, v);
        if slot == -1 {
            slot = self.get_free_slot();
        }
        if slot == -1 {
            stack.cnt()
        } else {
            self.add_resource(slot, stack, v)
        }
    }
    fn add_resource(&mut self, slot: i32, stack: &ItemStack, v: Version) -> i32 {
        let mut count = stack.cnt();
        if self.get(slot).is_empty() {
            self.set_item(slot, stack.copy_with_count(0));
        }
        let Some(in_slot) = self.get_mut(slot) else { return count };
        let max_to_add = Self::max_for(in_slot, v) - in_slot.cnt();
        let to_add = count.min(max_to_add);
        if to_add == 0 {
            return count;
        }
        count -= to_add;
        in_slot.count += to_add;
        count
    }
    /// `add(stack)`: `stack` keeps what did not fit.
    pub fn add(&mut self, stack: &mut ItemStack, instabuild: bool, v: Version) -> bool {
        self.add_at(-1, stack, instabuild, v)
    }
    /// `add(slot, stack)`
    pub fn add_at(&mut self, mut slot: i32, stack: &mut ItemStack, instabuild: bool, v: Version) -> bool {
        if stack.is_empty() {
            return false;
        }
        if stack.damaged(v) {
            if slot == -1 {
                slot = self.get_free_slot();
            }
            if slot >= 0 {
                let moved = stack.copy_and_clear();
                self.set_main(slot, moved);
                true
            } else if instabuild {
                stack.set_cnt(0);
                true
            } else {
                false
            }
        } else {
            let mut last;
            loop {
                last = stack.cnt();
                let rest = if slot == -1 { self.add_resource_any(stack, v) } else { self.add_resource(slot, stack, v) };
                stack.set_cnt(rest);
                if !(!stack.is_empty() && stack.cnt() < last) {
                    break;
                }
            }
            if stack.cnt() == last && instabuild {
                stack.set_cnt(0);
                true
            } else {
                stack.cnt() < last
            }
        }
    }
    /// `this.items.set(slot, stack)` (main slots only).
    fn set_main(&mut self, slot: i32, stack: ItemStack) {
        if let Some(s) = self.items.get_mut(slot as usize) {
            *s = stack;
        }
    }
    /// `placeItemBackInInventory`. Returns what would be dropped (inventory full).
    pub fn place_item_back_in_inventory(&mut self, stack: &mut ItemStack, instabuild: bool, v: Version) -> Option<ItemStack> {
        while !stack.is_empty() {
            let mut slot = self.get_slot_with_remaining_space(stack, v);
            if slot == -1 {
                slot = self.get_free_slot();
            }
            if slot == -1 {
                return Some(stack.take());
            }
            let space = stack.max(v) - self.get(slot).cnt();
            let mut part = stack.split_j(space);
            self.add_at(slot, &mut part, instabuild, v);
        }
        None
    }
    /// `getSuitableHotbarSlot`
    pub fn get_suitable_hotbar_slot(&self, v: Version) -> i32 {
        for i in 0..9 {
            let idx = (self.selected + i) % 9;
            if self.items[idx as usize].is_empty() {
                return idx;
            }
        }
        for i in 0..9 {
            let idx = (self.selected + i) % 9;
            if !self.items[idx as usize].enchanted(v) {
                return idx;
            }
        }
        self.selected
    }
    /// `addAndPickItem` (creative pick block).
    pub fn add_and_pick_item(&mut self, stack: ItemStack, v: Version) {
        self.selected = self.get_suitable_hotbar_slot(v);
        let sel = self.selected as usize;
        if !self.items[sel].is_empty() {
            let free = self.get_free_slot();
            if free != -1 {
                self.items[free as usize] = self.items[sel].take();
            }
        }
        self.items[sel] = stack;
    }
    /// `pickSlot`
    pub fn pick_slot(&mut self, slot: i32, v: Version) {
        self.selected = self.get_suitable_hotbar_slot(v);
        if (0..36).contains(&slot) {
            self.items.swap(self.selected as usize, slot as usize);
        }
    }
    /// `findSlotMatchingItem`
    pub fn find_slot_matching_item(&self, stack: &ItemStack) -> i32 {
        self.items.iter().position(|s| !s.is_empty() && same(stack, s)).map(|i| i as i32).unwrap_or(-1)
    }
    /// `isUsableForCrafting`
    pub fn is_usable_for_crafting(s: &ItemStack, v: Version) -> bool {
        !s.damaged(v) && !s.enchanted(v) && !s.has_c(Kind::CustomName, v)
    }
    /// `removeFromSelected(all)` (the drop key outside of containers).
    pub fn remove_from_selected(&mut self, all: bool) -> ItemStack {
        let sel = self.selected;
        let n = self.get(sel).cnt();
        if n == 0 {
            ItemStack::EMPTY
        } else {
            self.remove_item(sel, if all { n } else { 1 })
        }
    }
    /// `contains(stack)`
    pub fn contains(&self, stack: &ItemStack) -> bool {
        (0..Self::SIZE).any(|i| {
            let s = self.get(i);
            !s.is_empty() && same(s, stack)
        })
    }
}

/// `TickThrottler` as used for `LocalPlayer.dropSpamThrottler` (step 20, threshold 1280).
#[derive(Clone, Copy, Debug, Default)]
pub struct DropThrottle {
    pub count: i32,
}

impl DropThrottle {
    pub fn increment(&mut self) {
        self.count += 20;
    }
    /// Call once per client tick.
    pub fn tick(&mut self) {
        if self.count > 0 {
            self.count -= 1;
        }
    }
    pub fn is_under_threshold(&self) -> bool {
        self.count < 1280
    }
}

/// Side effects of a prediction that leave the menu: the client layer turns them into packets.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// `player.drop(stack, thrownFromHand)` with a non-empty stack. Client-side this only swings
    /// the arm (26.3: always; <= 26.2 likewise, the item entity is the server's business).
    Drop { stack: ItemStack, thrown: bool },
    /// `player.handleCreativeModeItemDrop(stack)` was called. `sent` tells whether
    /// `MultiPlayerGameMode` would send `ServerboundSetCreativeModeSlotPacket(-1, stack)`.
    CreativeDrop { stack: ItemStack, sent: bool },
    /// `MultiPlayerGameMode.handleCreativeModeItemAdd(stack, slot)` passed its checks:
    /// send `ServerboundSetCreativeModeSlotPacket(slot, stack)`.
    CreativeSet { slot: i32, stack: ItemStack },
    /// Send `ServerboundSelectBundleItemPacket(slot, index)`.
    SelectBundleItem { slot: i32, index: i32 },
    /// `AnvilScreen.onNameChanged(name)` ran (the name box's responder).
    AnvilName { name: String },
    /// Send `ServerboundRenameItemPacket(name)`.
    RenameItem { name: String },
    /// `CrafterScreen.updateSlotState`: the menu's slot state changed locally; send
    /// `ServerboundContainerSlotStateChangedPacket(slot, containerId, enabled)`.
    SlotStateChanged { slot: i32, container_id: i32, enabled: bool },
}

/// The local player as far as menus are concerned.
#[derive(Clone, Debug)]
pub struct Player {
    pub inventory: Inventory,
    /// `abilities.instabuild` (`hasInfiniteMaterials()`).
    pub instabuild: bool,
    /// Game mode is creative (`isCreative()`), from the player-info game mode.
    pub creative: bool,
    /// `abilities.mayBuild`
    pub may_build: bool,
    pub experience_level: i32,
    /// `Player.enchantmentSeed` (0 on the client until an enchantment is performed locally).
    pub enchantment_seed: i32,
    pub drop_throttle: DropThrottle,
    /// `isSpectator()` (the crafter screen ignores spectators' slot toggles).
    pub spectator: bool,
    /// Test hook: overrides `canDropItems()`.
    pub can_drop_override: Option<bool>,
    /// A container screen other than the creative inventory is open
    /// (`handleCreativeModeItemDrop` is then a no-op).
    pub other_inventory_open: bool,
    /// Effects of the prediction currently running; drained by the caller.
    pub effects: Vec<Effect>,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            inventory: Inventory::default(),
            instabuild: false,
            creative: false,
            may_build: true,
            experience_level: 0,
            enchantment_seed: 0,
            drop_throttle: DropThrottle::default(),
            spectator: false,
            can_drop_override: None,
            other_inventory_open: false,
            effects: Vec::new(),
        }
    }
}

impl Player {
    /// `LocalPlayer.canDropItems()`
    pub fn can_drop_items(&self) -> bool {
        self.can_drop_override.unwrap_or_else(|| self.drop_throttle.is_under_threshold())
    }
    /// `player.drop(stack, thrownFromHand)`: client-side nothing happens to the stack.
    pub fn drop(&mut self, stack: &ItemStack, thrown: bool) {
        if !stack.is_empty() {
            self.effects.push(Effect::Drop { stack: crate::bundle::strip(stack), thrown });
        }
    }
    /// `LocalPlayer.handleCreativeModeItemDrop` -> `MultiPlayerGameMode.handleCreativeModeItemDrop`
    pub fn handle_creative_mode_item_drop(&mut self, stack: &ItemStack, env: &Env) {
        let sent = self.instabuild && !self.other_inventory_open && !stack.is_empty() && env.item_enabled(stack);
        if sent {
            self.drop_throttle.increment();
        }
        self.effects.push(Effect::CreativeDrop { stack: crate::bundle::strip(stack), sent });
    }
    /// `MultiPlayerGameMode.handleCreativeModeItemAdd`
    pub fn handle_creative_mode_item_add(&mut self, stack: &ItemStack, slot: i32, env: &Env) {
        if self.instabuild && env.item_enabled(stack) {
            self.effects.push(Effect::CreativeSet { slot, stack: crate::bundle::strip(stack) });
        }
    }
}
