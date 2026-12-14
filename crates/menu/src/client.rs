//! The glue around the menus: what `MultiPlayerGameMode` and `ClientPacketListener` do with
//! them. [`Containers`] owns the player's inventory, the `InventoryMenu` and the open container
//! menu; clicks go in, [`ClickPacket`]s (and side [`Effect`]s) come out.

use crate::env::Env;
use crate::ext::matches;
use crate::inventory::{Effect, Inventory, Player};
use crate::menu::{ClickType, Menu, MenuError, MenuKind, MountInfo, Res};
use crate::merchant::MerchantOffer;
use golem_item::{HashedStack, ItemStack};

/// Exactly what `ServerboundContainerClickPacket` carries.
#[derive(Clone, Debug, PartialEq)]
pub struct ClickPacket {
    pub container_id: i32,
    pub state_id: i32,
    pub slot: i16,
    pub button: i8,
    pub click_type: ClickType,
    /// Slots whose content changed, in the iteration order of the `Int2ObjectOpenHashMap` the
    /// client builds (which is the order they are written to the wire).
    pub changed_slots: Vec<(i16, HashedStack)>,
    pub carried: HashedStack,
}

/// Iteration order of a default-constructed fastutil `Int2ObjectOpenHashMap` after inserting
/// `keys` (distinct, in the given order): the zero key first, then the table from the top down.
pub fn fastutil_order(keys: &[i32]) -> Vec<i32> {
    fn mix(x: i32) -> u32 {
        let h = (x as u32).wrapping_mul(0x9E37_79B9);
        h ^ (h >> 16)
    }
    fn max_fill(n: usize) -> usize {
        ((n as f32 * 0.75).ceil() as usize).min(n - 1)
    }
    fn array_size(expected: usize) -> usize {
        ((expected as f32 / 0.75).ceil() as usize).next_power_of_two().max(2)
    }
    let mut n = array_size(16);
    let mut table: Vec<i32> = vec![0; n];
    let mut has_zero = false;
    let mut size = 0usize;
    let put = |table: &mut Vec<i32>, n: usize, k: i32| {
        let mask = n - 1;
        let mut pos = mix(k) as usize & mask;
        while table[pos] != 0 {
            pos = (pos + 1) & mask;
        }
        table[pos] = k;
    };
    for &k in keys {
        if k == 0 {
            has_zero = true;
        } else {
            put(&mut table, n, k);
        }
        let old = size;
        size += 1;
        if old >= max_fill(n) {
            let new_n = array_size(size + 1);
            let mut nt = vec![0; new_n];
            for i in (0..n).rev() {
                if table[i] != 0 {
                    put(&mut nt, new_n, table[i]);
                }
            }
            table = nt;
            n = new_n;
        }
    }
    let mut out = Vec::with_capacity(size);
    if has_zero {
        out.push(0);
    }
    for i in (0..n).rev() {
        if table[i] != 0 {
            out.push(table[i]);
        }
    }
    out
}

/// A problem producing a click packet.
#[derive(Clone, Debug, PartialEq)]
pub enum ClickError {
    /// The game would have thrown inside `clicked` (and crashed).
    Menu(MenuError),
    /// `Shorts.checkedCast(slot)` / `SignedBytes.checkedCast(button)` would throw.
    OutOfRange,
    /// A stack could not be hashed (the game throws `IllegalArgumentException`).
    Hash(String),
}

impl std::fmt::Display for ClickError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ClickError {}

/// `MultiPlayerGameMode.handleContainerInput` for one menu: run the prediction and build the packet.
pub fn handle_container_input(menu: &mut Menu, p: &mut Player, env: &Env, slot: i32, button: i32, ty: ClickType) -> Result<ClickPacket, ClickError> {
    let n = menu.slots.len();
    let mut before: Vec<ItemStack> = Vec::with_capacity(n);
    for i in 0..n {
        before.push(menu.item(p, i).copy());
    }
    menu.clicked(p, env, slot, button, ty).map_err(ClickError::Menu)?;
    let mut changed_idx: Vec<i32> = Vec::new();
    for (i, b) in before.iter().enumerate() {
        if !matches(b, menu.item(p, i)) {
            changed_idx.push(i as i32);
        }
    }
    let hash = |s: &ItemStack| HashedStack::create(&crate::bundle::strip(s), &env.regs).map_err(|e| ClickError::Hash(e.to_string()));
    let mut changed_slots = Vec::with_capacity(changed_idx.len());
    for k in fastutil_order(&changed_idx) {
        changed_slots.push((k as i16, hash(menu.item(p, k as usize))?));
    }
    let carried = hash(&menu.carried)?;
    if slot < i16::MIN as i32 || slot > i16::MAX as i32 || button < i8::MIN as i32 || button > i8::MAX as i32 {
        return Err(ClickError::OutOfRange);
    }
    Ok(ClickPacket { container_id: menu.container_id, state_id: menu.state_id, slot: slot as i16, button: button as i8, click_type: ty, changed_slots, carried })
}

/// The local player's container state: inventory, `inventoryMenu` and `containerMenu`.
#[derive(Clone, Debug)]
pub struct Containers {
    pub player: Player,
    pub inventory_menu: Menu,
    /// The open container (`player.containerMenu` when it is not the inventory menu).
    pub container_menu: Option<Menu>,
    /// `inventoryMenu.lastSlots`: what `broadcastChanges` last told the creative listener.
    last_slots: Vec<ItemStack>,
    /// A `CreativeInventoryListener` is attached (the creative inventory screen is open).
    creative_listener: bool,
    /// `MultiPlayerGameMode.carriedIndex`
    carried_index: i32,
}

impl Containers {
    pub fn new(env: &Env) -> Containers {
        let player = Player::default();
        let inventory_menu = Menu::new(MenuKind::Inventory, 0, &player, env);
        let last_slots = vec![ItemStack::EMPTY; inventory_menu.slots.len()];
        Containers { player, inventory_menu, container_menu: None, last_slots, creative_listener: false, carried_index: 0 }
    }
    pub fn inventory(&self) -> &Inventory {
        &self.player.inventory
    }
    /// `player.containerMenu`
    pub fn menu(&self) -> &Menu {
        self.container_menu.as_ref().unwrap_or(&self.inventory_menu)
    }
    pub fn menu_mut(&mut self) -> &mut Menu {
        self.container_menu.as_mut().unwrap_or(&mut self.inventory_menu)
    }
    /// The open menu together with the player (they are borrowed together all the time).
    pub fn split(&mut self) -> (&mut Menu, &mut Player) {
        (self.container_menu.as_mut().unwrap_or(&mut self.inventory_menu), &mut self.player)
    }
    /// Effects produced since the last call (drops, creative slot packets, ...), in order.
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.player.effects)
    }
    /// `player.hasContainerOpen()`
    pub fn has_container_open(&self) -> bool {
        self.container_menu.is_some()
    }

    // ------------------------------------------------------------------ serverbound

    /// `MultiPlayerGameMode.handleContainerInput(containerId, slot, button, type, player)`.
    /// `Ok(None)`: the click names another container than the open one and is ignored.
    pub fn handle_container_input(&mut self, env: &Env, container_id: i32, slot: i32, button: i32, ty: ClickType) -> Result<Option<ClickPacket>, ClickError> {
        if container_id != self.menu().container_id {
            return Ok(None);
        }
        self.player.other_inventory_open = self.container_menu.is_some();
        let (menu, p) = self.split();
        handle_container_input(menu, p, env, slot, button, ty).map(Some)
    }
    /// `MultiPlayerGameMode.handleInventoryButtonClick` plus the screen's local
    /// `menu.clickMenuButton`: returns `true` when `ServerboundContainerButtonClickPacket(containerId, id)`
    /// is to be sent (screens send it only if the local call returned `true`).
    pub fn click_menu_button(&mut self, env: &Env, id: i32) -> Res<bool> {
        let (menu, p) = self.split();
        menu.click_menu_button(p, env, id)
    }
    /// `MultiPlayerGameMode.ensureHasSentCarriedItem`: `Some(slot)` when
    /// `ServerboundSetCarriedItemPacket(slot)` must be sent first.
    pub fn ensure_has_sent_carried_item(&mut self) -> Option<i32> {
        let sel = self.player.inventory.selected;
        if sel != self.carried_index {
            self.carried_index = sel;
            Some(sel)
        } else {
            None
        }
    }
    /// `LocalPlayer.closeContainer()`: returns the container id for `ServerboundContainerClosePacket`.
    pub fn close_container(&mut self) -> i32 {
        let id = self.menu().container_id;
        self.client_side_close_container();
        id
    }
    /// `MultiPlayerGameMode.dropItem(player, all)` (the drop key outside of screens): the
    /// predicted removal; the caller sends `ServerboundPlayerActionPacket` (after
    /// [`Self::ensure_has_sent_carried_item`]) and swings if the result is non-empty (26.3).
    pub fn drop_selected(&mut self, all: bool) -> ItemStack {
        self.player.inventory.remove_from_selected(all)
    }

    // ------------------------------------------------------------------ clientbound

    /// `handleOpenScreen`: `type` is the `minecraft:menu` network id. Unknown types open nothing.
    pub fn handle_open_screen(&mut self, env: &Env, container_id: i32, menu_type: i32) -> bool {
        match MenuKind::from_id(env, menu_type) {
            Some(kind) => {
                self.open(Menu::new(kind, container_id, &self.player, env));
                true
            }
            None => false,
        }
    }
    /// `handleMountScreenOpen` (`kind`: [`MenuKind::Horse`] or [`MenuKind::Nautilus`]).
    pub fn handle_mount_screen_open(&mut self, kind: MenuKind, container_id: i32, columns: i32, mount: MountInfo) {
        self.open(Menu::new_mount(kind, container_id, columns, mount));
    }
    /// `player.containerMenu = menu` without touching the previous menu (the caller runs the old
    /// screen's `removed()` itself, as `Gui.setScreen` does); `None` is `Player.closeContainer`
    /// (`containerMenu = inventoryMenu`).
    pub fn set_container_menu(&mut self, menu: Option<Menu>) {
        self.container_menu = menu;
        if self.container_menu.is_none() {
            self.player.other_inventory_open = false;
        }
    }
    /// `MenuScreens.create` -> `MenuType.create(containerId, inventory)`: the menu a
    /// `ClientboundOpenScreenPacket` names, not yet installed.
    pub fn create_menu(&self, env: &Env, container_id: i32, menu_type: i32) -> Option<Menu> {
        MenuKind::from_id(env, menu_type).map(|kind| Menu::new(kind, container_id, &self.player, env))
    }
    fn open(&mut self, menu: Menu) {
        // setScreen(new): the previous screen's `removed()` runs `menu.removed(player)`
        self.menu_mut().removed();
        self.container_menu = Some(menu);
    }
    /// The inventory screen (E) was closed: `InventoryMenu.removed` clears the crafting result.
    pub fn inventory_screen_closed(&mut self) {
        self.inventory_menu.removed();
    }
    /// `handleContainerContent`
    pub fn handle_container_content(&mut self, env: &Env, container_id: i32, state_id: i32, items: Vec<ItemStack>, carried: ItemStack) -> Res {
        if container_id == 0 {
            self.inventory_menu.initialize_contents(&mut self.player, env, state_id, items, carried)
        } else if container_id == self.menu().container_id {
            let (menu, p) = self.split();
            menu.initialize_contents(p, env, state_id, items, carried)
        } else {
            Ok(())
        }
    }
    /// `handleContainerSetSlot`. `creative_screen`: `None` when the creative inventory screen is
    /// not open, else `Some(isInventoryOpen())` (its survival-inventory tab is selected).
    pub fn handle_container_set_slot(&mut self, env: &Env, container_id: i32, state_id: i32, slot: i32, stack: ItemStack, creative_screen: Option<bool>) -> Res {
        let creative = creative_screen.is_some_and(|inventory_open| !inventory_open);
        let mut r = Ok(());
        if container_id == 0 {
            r = self.inventory_menu.set_item(&mut self.player, env, slot, state_id, stack);
        } else if container_id == self.menu().container_id && (container_id != 0 || !creative) {
            let (menu, p) = self.split();
            r = menu.set_item(p, env, slot, state_id, stack);
        }
        if creative_screen.is_some() {
            self.broadcast_inventory_changes(env);
        }
        r
    }
    /// `handleContainerSetData`
    pub fn handle_container_set_data(&mut self, container_id: i32, id: i32, value: i32) -> Res {
        if self.menu().container_id == container_id {
            self.menu_mut().set_data(id, value)
        } else {
            Ok(())
        }
    }
    /// `handleSetCursorItem` (ignored while the creative inventory screen is open).
    pub fn handle_set_cursor_item(&mut self, stack: ItemStack, creative_screen_open: bool) {
        if !creative_screen_open {
            self.menu_mut().carried = stack;
        }
    }
    /// `handleSetPlayerInventory`
    pub fn handle_set_player_inventory(&mut self, slot: i32, stack: ItemStack) {
        self.player.inventory.set_item(slot, stack);
    }
    /// `handleSetHeldSlot`
    pub fn handle_set_held_slot(&mut self, slot: i32) {
        self.player.inventory.set_selected_slot(slot);
    }
    /// `handleContainerClose` / `LocalPlayer.clientSideCloseContainer`
    pub fn client_side_close_container(&mut self) {
        self.menu_mut().removed();
        self.container_menu = None;
        self.player.other_inventory_open = false;
    }
    /// `handleMerchantOffers`
    pub fn handle_merchant_offers(&mut self, container_id: i32, offers: Vec<MerchantOffer>, villager_xp: i32, level: i32, show_progress: bool, can_restock: bool) {
        let m = self.menu_mut();
        if container_id == m.container_id && m.kind == MenuKind::Merchant {
            m.merchant_set_offers(offers, villager_xp, level, show_progress, can_restock);
        }
    }

    // ------------------------------------------------------------------ creative listener

    /// The creative inventory screen opened (`addSlotListener(new CreativeInventoryListener)`) or
    /// closed. Opening immediately broadcasts: every inventory-menu slot that differs from what
    /// was last broadcast yields an [`Effect::CreativeSet`].
    pub fn set_creative_screen(&mut self, env: &Env, open: bool) {
        self.creative_listener = open;
        if open {
            self.broadcast_inventory_changes(env);
        }
    }
    /// `player.inventoryMenu.broadcastChanges()` (only the creative listener observes it).
    pub fn broadcast_inventory_changes(&mut self, env: &Env) {
        for i in 0..self.inventory_menu.slots.len() {
            let cur = self.inventory_menu.item(&self.player, i);
            if !matches(&self.last_slots[i], cur) {
                let copy = cur.copy();
                self.last_slots[i] = copy.clone();
                if self.creative_listener {
                    self.player.handle_creative_mode_item_add(&copy, i as i32, env);
                }
            }
        }
    }
}
