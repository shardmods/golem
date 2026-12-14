//! Inventory subsystem: the local player's inventory and container menus (`golem-menu`), the
//! screens that show them, and everything a GUI sends.
//! (Hook contract: crates/client/ARCHITECTURE.md.)
//!
//! * this file — `State`, the clientbound container packets (`ClientPacketListener.handle*`),
//!   the public view of the inventory for the other subsystems (held items, equipment, cursor,
//!   open container), equipment → movement simulation, and the cross-check logs the verifier
//!   reads.
//! * [`env`] — `golem_menu::Env` filled from the connection (tags, recipe property sets,
//!   stonecutter recipes, enchantment registry order).
//! * [`screens`] — `Gui.setScreen` and the screens golem models: `AbstractContainerScreen` (with
//!   per-screen geometry, the recipe-book button), `CreativeModeInventoryScreen`, `DeathScreen`.
//! * [`mouse`] — the parts of `MouseHandler` a screen sees (cursor, double click, drags).
//!
//! `crate::interact` reads and changes the inventory through this module's API
//! (`interact::hand`); [`sync`] pushes worn equipment to the movement simulation and copies the
//! player's abilities into the menus' player.

pub mod book;
pub mod creative;
pub mod editbox;
pub mod recipe_book;
pub mod env;
pub mod mouse;
pub mod screens;
pub use screens::{widgets, Widget};
pub mod stations;

use crate::client::Client;
use crate::input::InputEvent;
use golem_item::ItemStack;
use golem_menu::screen::Out;
use golem_menu::{ClickPacket, Containers, Effect, Env, EquipmentSlot, Inventory, MenuKind, MountInfo};
use golem_proto::cb::CbPlayPacket as CP;
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::types::Hand;
use golem_proto::Serverbound;
use std::collections::VecDeque;

/// One call of a method the recorder hooks (tape `Gui::Action`, recorder/TAPE.md), as golem
/// made it. The verifier compares these with the tape's records.
#[derive(Clone, Debug, PartialEq)]
pub struct GuiCall {
    pub name: &'static str,
    pub ints: Vec<i64>,
    pub strs: Vec<String>,
}

/// The window as `Window` reports it (tape Meta `window.*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// `getScreenWidth/Height()`: the window in screen coordinates (what cursor positions use).
    pub screen_width: i32,
    pub screen_height: i32,
    /// `getGuiScaledWidth/Height()`
    pub gui_width: i32,
    pub gui_height: i32,
}

impl Default for Window {
    /// The lab's client window (lab/SCRIPTS.md: 640x480, GUI scale 2).
    fn default() -> Self {
        Window { screen_width: 640, screen_height: 480, gui_width: 320, gui_height: 240 }
    }
}

/// This subsystem's state, stored in `Client::inventory`.
pub struct State {
    /// `player.getInventory()`, `player.inventoryMenu`, `player.containerMenu`. `None` before
    /// `handleLogin` created the local player.
    pub(crate) cont: Option<Containers>,
    /// What the menus need from the connection (`None` before login).
    pub(crate) env: Option<Env>,
    /// The screen golem shows (`Gui.screen`), except the chat screens, which `crate::chat` owns.
    pub screen: screens::Screen,
    pub mouse: mouse::Mouse,
    pub window: Window,
    /// `Util.getNanos()` offset of the driver's clock (the verifier passes the tape's
    /// `time.nanoTime`): double clicks compare `Util.getMillis()` values.
    pub clock_offset_nanos: i64,
    gui_log: VecDeque<GuiCall>,
    screen_log: VecDeque<String>,
    mismatches: Vec<String>,
    /// `LocalPlayer.showDeathScreen` (login packet, game event 11).
    pub(crate) show_death_screen: bool,
    pub(crate) hardcore: bool,
    /// `player.experienceLevel` (enchanting costs).
    experience_level: i32,
    /// `ClientRecipeBook` settings: `(open, filtering)` for crafting, furnace, blast furnace,
    /// smoker.
    pub(crate) recipe_book: [(bool, bool); 4],
    /// `ClientRecipeBook`: known recipes, highlights, collections.
    pub(crate) recipes: recipe_book::Book,
    /// `Util.getMillis()` at the previous rendered frame (`DeltaTracker.lastMs`).
    pub(crate) last_frame_ms: Option<i64>,
    /// What [`push_equipment`] last told the simulation.
    worn: Option<Vec<ItemStack>>,
    pub(crate) screen_serial: u64,
    /// `CreativeModeInventoryScreen.selectedTab` (a static: it outlives screens and connections).
    pub(crate) creative_tab: String,
    /// `options.operatorItemsTab()`
    pub operator_items_tab: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            cont: None,
            env: None,
            screen: screens::Screen::None,
            mouse: Default::default(),
            window: Default::default(),
            clock_offset_nanos: 0,
            gui_log: VecDeque::new(),
            screen_log: VecDeque::new(),
            mismatches: Vec::new(),
            show_death_screen: true,
            hardcore: false,
            experience_level: 0,
            recipe_book: [(false, false); 4],
            recipes: Default::default(),
            last_frame_ms: None,
            worn: None,
            screen_serial: 0,
            creative_tab: String::new(),
            operator_items_tab: false,
        }
    }
}

static EMPTY: ItemStack = ItemStack::EMPTY;

// ───────────────────────────── the public view ─────────────────────────────

impl State {
    /// The local player's inventory and menus (`None` before login).
    pub fn containers(&self) -> Option<&Containers> {
        self.cont.as_ref()
    }
    pub fn env(&self) -> Option<&Env> {
        self.env.as_ref()
    }
    /// `player.getInventory()`
    pub fn inventory(&self) -> Option<&Inventory> {
        self.cont.as_ref().map(|c| &c.player.inventory)
    }
    /// `player.getItemInHand(hand)`
    pub fn held(&self, hand: Hand) -> &ItemStack {
        match self.inventory() {
            Some(inv) => match hand {
                Hand::MainHand => inv.selected_item(),
                Hand::OffHand => inv.get(Inventory::SLOT_OFFHAND),
            },
            None => &EMPTY,
        }
    }
    /// `Inventory.getSelectedSlot()`
    pub fn selected_slot(&self) -> i32 {
        self.inventory().map(|i| i.selected).unwrap_or(0)
    }
    /// `player.getItemBySlot(slot)` (hands included).
    pub fn equipment(&self, slot: EquipmentSlot) -> &ItemStack {
        match slot {
            EquipmentSlot::Mainhand => self.held(Hand::MainHand),
            _ => match (self.inventory(), Inventory::equipment_index(slot)) {
                (Some(inv), Some(i)) => inv.get(i),
                _ => &EMPTY,
            },
        }
    }
    /// The creative inventory's `ItemPickerMenu` while it is `player.containerMenu`.
    fn picker(&self) -> Option<&golem_menu::Menu> {
        match &self.screen {
            screens::Screen::Creative(ui) => ui.screen.as_ref().map(|s| &s.picker),
            _ => None,
        }
    }
    /// `player.containerMenu.getCarried()`: the stack on the cursor (the picker delegates to
    /// the inventory menu).
    pub fn carried(&self) -> &ItemStack {
        match (&self.cont, self.picker()) {
            (Some(c), Some(_)) => &c.inventory_menu.carried,
            (Some(c), None) => &c.menu().carried,
            _ => &EMPTY,
        }
    }
    /// `player.containerMenu.containerId` (0 = only the inventory).
    pub fn container_id(&self) -> i32 {
        match self.picker() {
            Some(p) => p.container_id,
            None => self.cont.as_ref().map(|c| c.menu().container_id).unwrap_or(0),
        }
    }
    /// `player.containerMenu.getStateId()`
    pub fn state_id(&self) -> i32 {
        match self.picker() {
            Some(p) => p.state_id,
            None => self.cont.as_ref().map(|c| c.menu().state_id).unwrap_or(0),
        }
    }
    /// `player.hasContainerOpen()`
    pub fn has_container_open(&self) -> bool {
        self.picker().is_some() || self.cont.as_ref().is_some_and(|c| c.has_container_open())
    }
    /// A screen of this module is open (chat screens are `crate::chat`'s).
    pub fn is_screen_open(&self) -> bool {
        !matches!(self.screen, screens::Screen::None)
    }
    /// The open screen's class (`""` when none), as the tape names it.
    pub fn screen_class(&self) -> String {
        self.screen.class()
    }
    /// Window coordinates (what `InputEvent::MouseButton` / `MouseMove` carry) of the centre of
    /// slot `i` of the open screen's menu, for a controller that clicks slots as a player would:
    /// container screens (in `menu.slots` order) and the creative inventory (the selected tab's
    /// slots). `None` when no screen shows that slot (or the open recipe book covers it).
    pub fn slot_window_pos(&self, i: usize) -> Option<(f64, f64)> {
        let (left, top, pos) = match &self.screen {
            screens::Screen::Container(ui) => {
                if ui.book.as_ref().is_some_and(|b| b.visible && b.narrow) || !self.cont.as_ref()?.menu().is_active(i) {
                    return None;
                }
                (ui.left, ui.top, &ui.positions)
            }
            screens::Screen::Creative(ui) => (ui.left, ui.top, &ui.positions),
            _ => return None,
        };
        let &(sx, sy) = pos.get(i)?;
        let w = self.window;
        let (gx, gy) = ((left + sx + 8) as f64 + 0.5, (top + sy + 8) as f64 + 0.5);
        Some((gx * w.screen_width as f64 / w.gui_width as f64, gy * w.screen_height as f64 / w.gui_height as f64))
    }

    // ── mutations the interaction code makes (its predictions) ──

    /// `Inventory.setSelectedSlot(slot)` (hotbar keys, scroll wheel, pick block).
    pub fn set_selected_slot(&mut self, slot: i32) {
        if let Some(c) = &mut self.cont {
            c.player.inventory.set_selected_slot(slot);
        }
    }
    /// `Inventory.removeFromSelected(all)` (the drop key outside screens).
    pub fn remove_from_selected(&mut self, all: bool) -> ItemStack {
        match &mut self.cont {
            Some(c) => c.drop_selected(all),
            None => ItemStack::EMPTY,
        }
    }
    /// `player.setItemInHand(hand, stack)`
    pub fn set_held(&mut self, hand: Hand, stack: ItemStack) {
        if let Some(c) = &mut self.cont {
            let inv = &mut c.player.inventory;
            let slot = match hand {
                Hand::MainHand => inv.selected,
                Hand::OffHand => Inventory::SLOT_OFFHAND,
            };
            inv.set_item(slot, stack);
        }
    }

    // ── tape State record (recorder/TAPE.md) ──

    /// FNV-1a over the network encoding of every inventory-menu slot (`Hooks.menuHash`).
    pub fn inventory_hash(&self, v: golem_proto::Version) -> u64 {
        match &self.cont {
            Some(c) => menu_hash(&c.inventory_menu, &c.player, v),
            None => FNV_OFFSET,
        }
    }
    /// The same over the open container menu; 0 when only the inventory menu is open.
    pub fn container_hash(&self, v: golem_proto::Version) -> u64 {
        if let (screens::Screen::Creative(ui), Some(c)) = (&self.screen, &self.cont) {
            if ui.screen.is_some() {
                return creative::container_hash(ui, c, v);
            }
        }
        match &self.cont {
            Some(c) => c.container_menu.as_ref().map(|m| menu_hash(m, &c.player, v)).unwrap_or(0),
            None => 0,
        }
    }
    /// Low 32 bits of the carried stack's hash.
    pub fn carried_hash(&self, v: golem_proto::Version) -> i32 {
        stack_hash(FNV_OFFSET, self.carried(), v) as i32
    }

    // ── cross-checks for the verifier ──

    /// The next hooked GUI-level call golem made (oldest first).
    pub fn take_gui_call(&mut self) -> Option<GuiCall> {
        self.gui_log.pop_front()
    }
    /// The next screen change golem made (class name, `""` = closed).
    pub fn take_screen_change(&mut self) -> Option<String> {
        self.screen_log.pop_front()
    }
    /// Disagreements found while following recorded `Gui.setScreen` calls.
    pub fn take_mismatches(&mut self) -> Vec<String> {
        std::mem::take(&mut self.mismatches)
    }
    pub(crate) fn log_call(&mut self, name: &'static str, ints: Vec<i64>, strs: Vec<String>) {
        if self.gui_log.len() >= 256 {
            self.gui_log.pop_front();
        }
        self.gui_log.push_back(GuiCall { name, ints, strs });
    }
    pub(crate) fn log_screen(&mut self, class: String) {
        if self.screen_log.len() >= 64 {
            self.screen_log.pop_front();
        }
        self.screen_log.push_back(class);
    }
    pub(crate) fn mismatch(&mut self, m: String) {
        self.mismatches.push(m);
    }
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
fn mix(h: u64, v: u64) -> u64 {
    (h ^ v).wrapping_mul(0x100_0000_01b3)
}
/// `Hooks.stackHash`: FNV-1a over `ItemStack.OPTIONAL_STREAM_CODEC` bytes, then their count.
fn stack_hash(h: u64, s: &ItemStack, v: golem_proto::Version) -> u64 {
    let s = &golem_menu::bundle::strip(s);
    if s.is_empty() {
        return mix(h, 0);
    }
    let mut w = golem::wire::Wr::new();
    s.encode(&mut w, v);
    let mut h = h;
    for &b in &w.buf {
        h = mix(h, b as u64);
    }
    mix(h, 0x100 + w.buf.len() as u64)
}
fn menu_hash(m: &golem_menu::Menu, p: &golem_menu::Player, v: golem_proto::Version) -> u64 {
    let mut h = FNV_OFFSET;
    for i in 0..m.slots.len() {
        h = stack_hash(h, m.item(p, i), v);
    }
    h
}

/// The encodings a stack can have on the real client: a stack's `ItemEnchantments` /
/// stored enchantments live in an `Object2IntOpenHashMap` keyed by `Holder.Reference`s, whose
/// `hashCode` is the identity hash, so their encoded order differs from run to run.
fn encodings(s: &ItemStack, v: golem_proto::Version) -> Vec<ItemStack> {
    use golem_item::{Kind, Value};
    let mut out = vec![s.clone()];
    let Some(patch) = &s.patch else { return out };
    for (ci, c) in patch.added.iter().enumerate() {
        if !matches!(c.kind, Kind::Enchantments | Kind::StoredEnchantments) {
            continue;
        }
        let Value::Enchantments(list) = &c.value else { continue };
        if list.len() < 2 || list.len() > 4 {
            continue;
        }
        let mut next = Vec::new();
        for base in &out {
            for perm in permutations(list) {
                let mut b = base.clone();
                if let Some(p) = &mut b.patch {
                    p.added[ci].value = Value::Enchantments(perm);
                }
                next.push(b);
            }
        }
        out = next;
    }
    let _ = v;
    out
}

fn permutations(l: &[(i32, i32)]) -> Vec<Vec<(i32, i32)>> {
    if l.len() <= 1 {
        return vec![l.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..l.len() {
        let mut rest = l.to_vec();
        let x = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, x);
            out.push(p);
        }
    }
    out
}

/// Does `want` equal the menu hash of these slots for some order of their enchantments (see
/// [`encodings`])? `Some(false)`: equal as stored, `Some(true)`: only up to that order.
fn hash_matches<'a>(stacks: impl Iterator<Item = &'a ItemStack>, want: u64, v: golem_proto::Version) -> Option<bool> {
    let all: Vec<Vec<ItemStack>> = stacks.map(|s| encodings(s, v)).collect();
    let mut states: Vec<(u64, bool)> = vec![(FNV_OFFSET, false)];
    for alts in &all {
        let mut next = Vec::with_capacity(states.len() * alts.len());
        for &(h, permuted) in &states {
            for (k, a) in alts.iter().enumerate() {
                next.push((stack_hash(h, a, v), permuted || k > 0));
            }
        }
        next.sort_unstable();
        next.dedup_by_key(|x| x.0);
        next.truncate(4096);
        states = next;
    }
    let hit: Vec<bool> = states.iter().filter(|x| x.0 == want).map(|x| x.1).collect();
    if hit.contains(&false) {
        Some(false)
    } else if hit.is_empty() {
        None
    } else {
        Some(true)
    }
}

impl State {
    /// [`Self::inventory_hash`] compared with the tape's value up to enchantment order.
    pub fn inventory_hash_matches(&self, v: golem_proto::Version, want: u64) -> Option<bool> {
        let c = self.cont.as_ref()?;
        let m = &c.inventory_menu;
        hash_matches((0..m.slots.len()).map(|i| m.item(&c.player, i)), want, v)
    }
    /// [`Self::container_hash`] compared with the tape's value up to enchantment order.
    pub fn container_hash_matches(&self, v: golem_proto::Version, want: u64) -> Option<bool> {
        let got = self.container_hash(v);
        if got == want {
            return Some(false);
        }
        let c = self.cont.as_ref()?;
        if self.picker().is_some() {
            return None;
        }
        let m = c.container_menu.as_ref()?;
        hash_matches((0..m.slots.len()).map(|i| m.item(&c.player, i)), want, v)
    }
}

// ───────────────────────────── the rest of the client ─────────────────────────────

/// Worn items → the movement simulation (`crate::entities::equipment::apply_worn_equipment`):
/// leather boots on powder snow, elytra gliding.
fn push_equipment(c: &mut Client) {
    let Some(cont) = c.inventory.cont.as_ref() else { return };
    let inv = &cont.player.inventory;
    let worn: Vec<ItemStack> = std::iter::once(inv.selected_item().clone()).chain((36..43).map(|i| inv.get(i).clone())).collect();
    if c.inventory.worn.as_ref() == Some(&worn) {
        return;
    }
    let v = c.v;
    if let Some(pl) = &mut c.play {
        use crate::entities::equipment::slot;
        let ids = [slot::MAINHAND, slot::FEET, slot::LEGS, slot::CHEST, slot::HEAD, slot::OFFHAND, slot::BODY, slot::SADDLE];
        let list: Vec<(i32, &ItemStack)> = ids.iter().copied().zip(worn.iter()).collect();
        crate::entities::equipment::apply_worn_equipment(&mut pl.player, v, &list);
    }
    c.inventory.worn = Some(worn);
}

/// Copy what the menus read about the player from the simulation (abilities, game mode).
fn sync_player(c: &mut Client) {
    let xp = c.inventory.experience_level;
    let (Some(cont), Some(pl)) = (c.inventory.cont.as_mut(), c.play.as_ref()) else { return };
    let a = pl.player.abilities();
    cont.player.instabuild = a.instabuild;
    cont.player.may_build = a.may_build;
    cont.player.creative = pl.player.game_mode() == golem_sim::GameMode::Creative;
    cont.player.experience_level = xp;
    cont.player.spectator = pl.player.is_spectator();
}

/// Bring the inventory's view of the rest of the client up to date: the player's abilities and
/// game mode into the menus' player, worn equipment (which interact's equip swaps and drops
/// change directly) into the movement simulation. Interact calls it before it reads the
/// inventory between ticks.
pub fn sync(c: &mut Client) {
    if c.inventory.cont.is_some() {
        sync_player(c);
        push_equipment(c);
    }
}

/// Run `f` with the menus' player up to date, then push worn equipment.
pub(crate) fn with<R>(c: &mut Client, f: impl FnOnce(&mut Client) -> R) -> R {
    sync_player(c);
    let r = f(c);
    push_equipment(c);
    r
}

// ───────────────────────────── sending ─────────────────────────────

fn hashed(h: &golem_item::HashedStack, v: golem_proto::Version) -> Option<golem_proto::item::HashedItem> {
    match h {
        golem_item::HashedStack::Empty => None,
        golem_item::HashedStack::Actual(a) => Some(golem_proto::item::HashedItem {
            item: a.item,
            count: a.count,
            components: golem_proto::item::HashedPatch {
                added: a.added.iter().map(|(k, x)| (k.id(v).unwrap_or(-1), *x)).collect(),
                removed: a.removed.iter().map(|k| k.id(v).unwrap_or(-1)).collect(),
            },
        }),
    }
}

fn input_of(t: golem_menu::ClickType) -> sb::ContainerInput {
    use golem_menu::ClickType as T;
    match t {
        T::Pickup => sb::ContainerInput::Pickup,
        T::QuickMove => sb::ContainerInput::QuickMove,
        T::Swap => sb::ContainerInput::Swap,
        T::Clone => sb::ContainerInput::Clone,
        T::Throw => sb::ContainerInput::Throw,
        T::QuickCraft => sb::ContainerInput::QuickCraft,
        T::PickupAll => sb::ContainerInput::PickupAll,
    }
}

fn input_name(t: golem_menu::ClickType) -> &'static str {
    use golem_menu::ClickType as T;
    match t {
        T::Pickup => "PICKUP",
        T::QuickMove => "QUICK_MOVE",
        T::Swap => "SWAP",
        T::Clone => "CLONE",
        T::Throw => "THROW",
        T::QuickCraft => "QUICK_CRAFT",
        T::PickupAll => "PICKUP_ALL",
    }
}

/// `MultiPlayerGameMode.handleContainerInput`'s packet.
pub(crate) fn send_click(c: &mut Client, p: &ClickPacket) {
    let v = c.v;
    let pkt = sb::ContainerClick {
        container_id: p.container_id,
        state_id: p.state_id,
        slot_num: p.slot,
        button_num: p.button,
        input: input_of(p.click_type),
        changed_slots: p.changed_slots.iter().map(|(s, h)| sb::ChangedSlot { slot: *s, stack: hashed(h, v) }).collect(),
        carried_item: hashed(&p.carried, v),
    };
    c.send(Serverbound::Play(SP::ContainerClick(pkt)));
}

/// Side effects of a prediction (golem-menu `Effect`).
pub(crate) fn apply_effect(c: &mut Client, e: Effect) {
    match e {
        // player.drop(stack, thrown) -> LivingEntity.drop: on the client only swing(MAIN_HAND).
        Effect::Drop { .. } => crate::interact::swing(c, crate::interact::hand::Hand::Main),
        Effect::CreativeDrop { stack, sent } => {
            c.inventory.log_call("creativeItemDrop", vec![stack.count as i64], vec![]);
            if sent {
                c.send(Serverbound::Play(SP::SetCreativeModeSlot(sb::SetCreativeModeSlot { slot_num: -1, item_stack: stack })));
            }
        }
        Effect::CreativeSet { slot, stack } => {
            c.inventory.log_call("creativeItemAdd", vec![slot as i64, stack.count as i64], vec![]);
            c.send(Serverbound::Play(SP::SetCreativeModeSlot(sb::SetCreativeModeSlot { slot_num: slot as i16, item_stack: stack })));
        }
        Effect::SelectBundleItem { slot, index } => {
            c.send(Serverbound::Play(SP::BundleItemSelected(sb::BundleItemSelected { slot_id: slot, selected_item_index: index })));
        }
        Effect::AnvilName { name } => c.inventory.log_call("anvilName", vec![], vec![name]),
        Effect::RenameItem { name } => c.send(Serverbound::Play(SP::RenameItem(sb::RenameItem { name }))),
        Effect::SlotStateChanged { slot, container_id, enabled } => {
            c.inventory.log_call("slotStateChanged", vec![slot as i64, container_id as i64, enabled as i64], vec![]);
            c.send(Serverbound::Play(SP::ContainerSlotStateChanged(sb::ContainerSlotStateChanged { slot_id: slot, container_id, new_state: enabled })));
        }
    }
}

pub(crate) fn apply_outs(c: &mut Client, outs: Vec<Out>) {
    let had = !outs.is_empty();
    // AbstractRecipeBookScreen.slotClicked: the book's slotClicked after the screen's click
    let mut pending: Option<i32> = None;
    for o in outs {
        match o {
            Out::Input { container_id, slot, button, ty } => {
                if let Some(s) = pending.take() {
                    recipe_book::slot_clicked(c, s);
                }
                c.inventory.log_call("containerInput", vec![container_id as i64, slot as i64, button as i64, ty as i64], vec![input_name(ty).to_owned()]);
                pending = Some(slot);
            }
            Out::Click(p) => send_click(c, &p),
            Out::Effect(e) => apply_effect(c, e),
            Out::CreativeSlotClicked => creative::search_select_all(c),
        }
    }
    if let Some(s) = pending {
        recipe_book::slot_clicked(c, s);
    }
    if had {
        screens::sync_anvil_box(c);
    }
}

/// A prediction failed where the game would have thrown (and crashed): remember it.
pub(crate) fn click_error(c: &mut Client, what: &str, e: golem_menu::client::ClickError) {
    c.inventory.mismatch(format!("{what}: the game would throw here: {e}"));
}

// ───────────────────────────── packets ─────────────────────────────

/// Called for every play-phase clientbound packet, before the core handler.
pub(crate) fn on_packet(c: &mut Client, p: &CP) {
    match p {
        CP::Login(p) => {
            // handleLogin: a new LocalPlayer (inventory, menus), MultiPlayerGameMode, level.
            let env = env::build(c);
            c.inventory.cont = Some(Containers::new(&env));
            c.inventory.env = Some(env);
            c.inventory.show_death_screen = p.show_death_screen;
            c.inventory.hardcore = p.hardcore;
            c.inventory.experience_level = 0;
            c.inventory.worn = None;
            // a new LocalPlayer with a new ClientRecipeBook
            c.inventory.recipes = Default::default();
            c.inventory.recipe_book = [(false, false); 4];
            // startWaitingForNewLevel: LevelLoadingScreen (closed by the level-load tracker).
            screens::replace_unmodelled(c, screens::LOADING_SCREEN);
            push_equipment(c);
            return;
        }
        CP::Respawn(_) => {
            with(c, |c| {
                // handleRespawn: oldPlayer.closeContainer() if a container is open, then a new
                // LocalPlayer (the recipe book is kept).
                if c.inventory.has_container_open() {
                    screens::close_container(c);
                }
            });
            if let Some(env) = &c.inventory.env {
                c.inventory.cont = Some(Containers::new(env));
            }
            c.inventory.experience_level = 0;
            c.inventory.worn = None;
            screens::replace_unmodelled(c, screens::LOADING_SCREEN);
            push_equipment(c);
            return;
        }
        _ => {}
    }
    if c.inventory.cont.is_none() {
        return;
    }
    with(c, |c| on_play_packet(c, p));
}

fn on_play_packet(c: &mut Client, p: &CP) {
    let creative_screen = screens::creative_inventory_open(c);
    let v = c.v;
    macro_rules! parts {
        () => {{
            let st = &mut c.inventory;
            match (st.cont.as_mut(), st.env.as_ref()) {
                (Some(cont), Some(env)) => (cont, env, &mut st.mismatches),
                _ => return,
            }
        }};
    }
    match p {
        CP::OpenScreen(p) => {
            // MenuScreens.create
            let (cont, env, _) = parts!();
            match cont.create_menu(env, p.container_id, p.kind) {
                Some(menu) => screens::open_menu_screen(c, menu),
                None => c.inventory.mismatch(format!("open_screen: no screen for menu type {}", p.kind)),
            }
        }
        CP::MountScreenOpen(p) => {
            // handleMountScreenOpen: a horse or a nautilus; nothing for other entities.
            let Some(e) = c.entities.entity(p.entity_id) else { return };
            let kind = if e.info.horse { MenuKind::Horse } else if e.info.is("AbstractNautilus") { MenuKind::Nautilus } else { return };
            let adult = e.is_alive() && !e.is_baby();
            let tag = |t: &str| c.tags.contains(v, "entity_type", t, e.type_id as u32);
            let mount = if kind == MenuKind::Horse {
                // AbstractHorse.canUseSlot: the saddle needs an adult tamed horse (FLAG_TAME 2);
                // Llama.canUseSlot: anything. The slots' isActive (HorseInventoryMenu).
                let llama = e.info.is("Llama");
                let saddle = llama || (adult && e.horse_flag(2));
                MountInfo { entity_type: e.type_id, can_use_saddle: saddle, can_use_body: true, saddle_active: saddle && tag("can_equip_saddle"), body_active: tag("can_wear_horse_armor") || llama }
            } else {
                // AbstractNautilus.canUseSlot: saddle and body need an adult tame nautilus
                // (TamableAnimal.DATA_FLAGS_ID bit 4)
                let tame = e.info.acc("TamableAnimal", "DATA_FLAGS_ID").is_some_and(|id| e.data_byte(id) & 4 != 0);
                let ok = adult && tame;
                MountInfo { entity_type: e.type_id, can_use_saddle: ok, can_use_body: ok, saddle_active: ok, body_active: ok }
            };
            screens::open_mount_screen(c, kind, p.container_id, p.inventory_columns, mount);
        }
        CP::ContainerSetContent(p) => {
            let (cont, env, mm) = parts!();
            if let Err(e) = cont.handle_container_content(env, p.container_id, p.state_id, p.items.clone(), p.carried_item.clone()) {
                mm.push(format!("container_set_content: {e}"));
            }
            let effects = cont.take_effects();
            for e in effects {
                apply_effect(c, e);
            }
            screens::sync_anvil_box(c);
        }
        CP::ContainerSetSlot(p) => {
            let (cont, env, mm) = parts!();
            let r = cont.handle_container_set_slot(env, p.container_id, p.state_id, p.slot as i32, p.item_stack.clone(), creative_screen);
            if let Err(e) = r {
                mm.push(format!("container_set_slot: {e}"));
            }
            let effects = cont.take_effects();
            for e in effects {
                apply_effect(c, e);
            }
            screens::sync_anvil_box(c);
            book::lectern_sync(c);
        }
        CP::ContainerSetData(p) => {
            let (cont, _, mm) = parts!();
            if let Err(e) = cont.handle_container_set_data(p.container_id, p.id as i32, p.value as i32) {
                mm.push(format!("container_set_data: {e}"));
            }
            stations::beacon_data_changed(c);
            book::lectern_sync(c);
        }
        CP::SetCursorItem(p) => parts!().0.handle_set_cursor_item(p.contents.clone(), creative_screen.is_some()),
        CP::SetPlayerInventory(p) => parts!().0.handle_set_player_inventory(p.slot, p.contents.clone()),
        CP::SetHeldSlot(p) => parts!().0.handle_set_held_slot(p.slot),
        CP::ContainerClose(_) => screens::client_side_close_container(c),
        CP::MerchantOffers(p) => {
            let (cont, _, _) = parts!();
            let offers = p.offers.iter().filter_map(|o| env::merchant_offer(o, v)).collect();
            cont.handle_merchant_offers(p.container_id, offers, p.villager_xp, p.villager_level, p.show_progress, p.can_restock);
        }
        CP::UpdateRecipes(p) => env::apply_recipes(c, p),
        CP::UpdateTags(p) => env::apply_tags(c, &p.tags),
        CP::RecipeBookAdd(_) | CP::RecipeBookRemove(_) | CP::RecipeBookSettings(_) => {
            recipe_book::on_packet(c, p);
        }
        CP::SetExperience(p) => c.inventory.experience_level = p.experience_level,
        CP::GameEvent(p) => {
            // IMMEDIATE_RESPAWN
            if p.event == 11 {
                c.inventory.show_death_screen = p.param == 0.0;
            }
        }
        CP::PlayerCombatKill(p) => {
            if c.play.as_ref().map(|pl| pl.player_id) == Some(p.player_id) {
                if c.inventory.show_death_screen {
                    screens::set_screen(c, screens::Screen::Death(screens::DeathScreen::default()));
                } else {
                    screens::respawn(c);
                }
            }
        }
        CP::OpenBook(_) => screens::replace_unmodelled(c, "net.minecraft.client.gui.screens.inventory.BookViewScreen"),
        CP::OpenSignEditor(p) => screens::open_sign_editor(c, p.pos, p.is_front_text),
        _ => {}
    }
}

// ───────────────────────────── input and ticks ─────────────────────────────

/// Called for every input event. Return true if this subsystem consumed it.
pub(crate) fn on_input(c: &mut Client, ev: &InputEvent) -> bool {
    if c.inventory.cont.is_none() {
        return false;
    }
    with(c, |c| screens::on_input(c, ev))
}

/// `gui.tick()`: the open screen's `tick()`, death/sleep screen checks.
pub(crate) fn tick_screen(c: &mut Client) {
    if c.inventory.cont.is_none() {
        return;
    }
    with(c, screens::tick);
}

/// `MultiPlayerGameMode.handleInventoryButtonClick` (enchanting, stonecutter, loom, lectern).
pub(crate) fn send_button_click(c: &mut Client, container_id: i32, id: i32) {
    c.inventory.log_call("inventoryButtonClick", vec![container_id as i64, id as i64], vec![]);
    c.send(Serverbound::Play(SP::ContainerButtonClick(sb::ContainerButtonClick { container_id, button_id: id })));
}

/// The inventory key in `Minecraft.handleKeybinds`: `player.sendOpenInventory()` when riding a
/// mount with its own inventory screen (`isServerControlledInventory`), else
/// `gui.setScreen(new InventoryScreen(player))`.
pub(crate) fn open_inventory_key(c: &mut Client) {
    if c.inventory.cont.is_none() {
        crate::interact::set_screen(c, true);
        return;
    }
    with(c, screens::open_inventory_key);
}
