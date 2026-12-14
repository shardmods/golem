//! The player's hands and inventory as interaction sees them: `InteractionHand` and accessors onto
//! the inventory module (`c.inventory`, golem-menu's `Inventory`), which owns the player inventory.

use crate::client::Client;
use golem_menu::Inventory;
use golem_proto::item::ItemStack;

/// `Inventory.SLOT_OFFHAND`
pub const SLOT_OFFHAND: i32 = Inventory::SLOT_OFFHAND;

/// `InteractionHand`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Main,
    Off,
}

impl Hand {
    pub const VALUES: [Hand; 2] = [Hand::Main, Hand::Off];
    pub fn proto(self) -> golem_proto::types::Hand {
        match self {
            Hand::Main => golem_proto::types::Hand::MainHand,
            Hand::Off => golem_proto::types::Hand::OffHand,
        }
    }
}

/// `player.getInventory()` (None before the login packet created the player).
pub fn inventory(c: &Client) -> Option<&Inventory> {
    c.inventory.inventory()
}

/// `player.getInventory()`, mutable.
pub fn inventory_mut(c: &mut Client) -> Option<&mut Inventory> {
    c.inventory.cont.as_mut().map(|ct| &mut ct.player.inventory)
}

/// `player.getItemInHand(hand)`
pub fn held(c: &Client, hand: Hand) -> &ItemStack {
    c.inventory.held(hand.proto())
}

/// `player.getMainHandItem()`
pub fn main_hand(c: &Client) -> &ItemStack {
    held(c, Hand::Main)
}

/// The stack object in `hand`, to change in place (`shrink`, `grow`, `split`). Before the player
/// exists a throwaway empty stack.
pub fn held_mut(c: &mut Client, hand: Hand) -> &mut ItemStack {
    let Some(ct) = c.inventory.cont.as_mut() else {
        c.interact.no_inventory = ItemStack::default();
        return &mut c.interact.no_inventory;
    };
    let inv = &mut ct.player.inventory;
    let slot = match hand {
        Hand::Main => inv.selected,
        Hand::Off => SLOT_OFFHAND,
    };
    inv.get_mut(slot).expect("hand slot exists")
}

/// `player.setItemInHand(hand, stack)`
pub fn set_held(c: &mut Client, hand: Hand, stack: ItemStack) {
    c.inventory.set_held(hand.proto(), stack);
}

/// Item registry id of the main hand item, `None` when empty.
pub fn main_hand_item_id(c: &Client) -> Option<u32> {
    let s = main_hand(c);
    if s.is_empty() {
        None
    } else {
        Some(s.item_or_air() as u32)
    }
}

/// `Inventory.getSelectedSlot()`
pub fn selected(c: &Client) -> i32 {
    c.inventory.selected_slot()
}

/// `Inventory.setSelectedSlot(slot)`
pub fn set_selected_slot(c: &mut Client, slot: i32) {
    c.inventory.set_selected_slot(slot);
}

/// `Inventory.removeFromSelected(all)`: splits the selected stack in place.
///
/// `MultiPlayerGameMode.destroyingItem` is the held stack object itself (`getMainHandItem()`), not a
/// copy, so the split shows in it too (a stack split down to nothing reads as empty in
/// `sameDestroyTarget`). Golem keeps a copy; when the copy is the held stack's value, it follows
/// the split.
pub fn remove_from_selected(c: &mut Client, all: bool) -> ItemStack {
    let same_object = c.interact.gm.destroying_item == *main_hand(c);
    let removed = match inventory_mut(c) {
        Some(inv) => inv.remove_from_selected(all),
        None => ItemStack::default(),
    };
    if same_object {
        c.interact.gm.destroying_item = main_hand(c).clone();
    }
    removed
}

/// `player.getInventory().getItem(slot)` (0-35 main, 36-39 armour, 40 off hand, 41 body, 42 saddle).
pub fn slot(c: &Client, slot: i32) -> &ItemStack {
    static EMPTY: ItemStack = ItemStack::EMPTY;
    inventory(c).map(|i| i.get(slot)).unwrap_or(&EMPTY)
}

/// `player.getInventory().setItem(slot, stack)`
pub fn set_slot(c: &mut Client, slot: i32, stack: ItemStack) {
    if let Some(inv) = inventory_mut(c) {
        inv.set_item(slot, stack);
    }
}

/// `player.getInventory().add(stack)` (`Inventory.add`): merges into matching stacks and free
/// slots; `stack` keeps what did not fit. Returns whether anything was added.
pub fn inventory_add(c: &mut Client, stack: &mut ItemStack) -> bool {
    let (v, instabuild) = (c.v, c.play.as_ref().is_some_and(|p| p.player.abilities().instabuild));
    match inventory_mut(c) {
        Some(inv) => inv.add(stack, instabuild, v),
        None => false,
    }
}
