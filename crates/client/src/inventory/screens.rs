//! The screens golem models and `Gui.setScreen` (26.2+; `Minecraft.setScreen` in 26.1.x).
//!
//! * [`Screen::Container`]: every `AbstractContainerScreen` over a menu — the geometry
//!   (`imageWidth/Height`, `leftPos/topPos`, slot positions from `golem_menu::layout`), the
//!   recipe-book button of `AbstractRecipeBookScreen`, and the slot logic of
//!   `golem_menu::screen::ContainerScreen`.
//! * [`Screen::Creative`]: `CreativeModeInventoryScreen` (crate::inventory::creative).
//! * [`Screen::Death`]: `DeathScreen` and its respawn button.
//! * [`Screen::Other`]: a screen golem does not model (loading screen, pause menu, book view,
//!   ...), known from the tape's `Gui.setScreen` record or opened here without a model.
//!
//! Raw input (`MouseButton`, `Key`, `Char`, `Scroll`, `MouseMove` and the frame boundary) drives
//! all of it; the tape's `Gui::Action` records are only compared (see crates/verify).

use super::mouse::scaled;
use super::{apply_outs, click_error, Window};
use crate::client::Client;
use crate::input::InputEvent;
use golem_menu::screen::{ContainerScreen, KeyEv, MouseEv};
use golem_menu::{layout, Menu, MenuKind, MountInfo};
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::{Serverbound, Version};

pub const LOADING_SCREEN: &str = "net.minecraft.client.gui.screens.LevelLoadingScreen";
const INV: &str = "net.minecraft.client.gui.screens.inventory.";

/// `RecipeBookComponent` (see `super::recipe_book`).
pub use super::recipe_book::Component as RecipeBook;

/// Widgets and state of the container screens that have more than slots.
#[derive(Clone, Debug, Default)]
pub enum Extra {
    #[default]
    None,
    /// `AnvilScreen.name` (the menu holds its value for the slot listener).
    Anvil(super::editbox::EditBox),
    Merchant(MerchantUi),
    Enchantment,
    Stonecutter(super::stations::GridUi),
    Loom(super::stations::GridUi),
    Beacon(super::stations::BeaconUi),
}

/// `MerchantScreen`: the 7 trade buttons, the scroll position, the selected offer.
#[derive(Clone, Debug, Default)]
pub struct MerchantUi {
    pub shop_item: i32,
    pub scroll_off: i32,
    /// `isDragging` (the scroller)
    dragging: bool,
    /// `TradeOfferButton.visible` (false until a render pass sees the offers)
    visible: [bool; 7],
}

/// One open `AbstractContainerScreen`.
#[derive(Clone, Debug)]
pub struct ContainerUi {
    /// Simple class name (`InventoryScreen`, `ContainerScreen`, ...).
    pub class: &'static str,
    /// Identity of this screen object (`MouseHandler.lastClick.screen`).
    pub serial: u64,
    /// The screen shows `player.inventoryMenu` (`InventoryScreen`).
    pub on_inventory_menu: bool,
    pub acs: ContainerScreen,
    pub image_width: i32,
    pub image_height: i32,
    pub left: i32,
    pub top: i32,
    /// `Slot.x/y` of the menu's slots.
    pub positions: Vec<(i32, i32)>,
    pub book: Option<RecipeBook>,
    /// `InventoryScreen.buttonClicked`
    button_clicked: bool,
    /// `ContainerEventHandler.focused` is the recipe-book button / `isDragging`.
    focused_button: bool,
    dragging: bool,
    /// `BundleMouseActions.scrollWheelHandler`
    bundle_scroll: crate::interact::keys::ScrollWheelHandler,
    pub extra: Extra,
}

/// `DeathScreen`
#[derive(Clone, Debug, Default)]
pub struct DeathScreen {
    delay_ticker: i32,
    /// The respawn button was pressed (`button.active = false`).
    respawn_pressed: bool,
    serial: u64,
}

/// `SignEditScreen` / `HangingSignEditScreen`: four lines edited through a `TextFieldHelper`.
#[derive(Clone, Debug)]
pub struct SignUi {
    pub pos: golem_proto::BlockPos,
    pub front: bool,
    pub hanging: bool,
    pub lines: [String; 4],
    pub line: usize,
    field: super::editbox::TextFieldHelper,
}

impl SignUi {
    fn load_line(&mut self) {
        // signField.setCursorToEnd() on the current line
        let t: Vec<u16> = self.lines[self.line].encode_utf16().collect();
        self.field.set_cursor_to_end(&t);
    }
    /// `getMaxTextLineWidth()` (SignBlockEntity 90, HangingSignBlockEntity 60)
    fn max_line_width(&self) -> i32 {
        if self.hanging {
            60
        } else {
            90
        }
    }
    /// An edit of the current line through `signField` (`setMessage` stores the result).
    fn edit<R>(&mut self, f: impl FnOnce(&mut super::editbox::TextFieldHelper, &mut Vec<u16>, &dyn Fn(&[u16]) -> bool) -> R) -> R {
        let max = self.max_line_width();
        let mut msg: Vec<u16> = self.lines[self.line].encode_utf16().collect();
        // s -> font.width(s) <= sign.getMaxTextLineWidth()
        let valid = move |s: &[u16]| golem_menu::font::width(s) <= max;
        let r = f(&mut self.field, &mut msg, &valid);
        self.lines[self.line] = String::from_utf16_lossy(&msg);
        r
    }
}

/// What `Gui.screen` is.
#[derive(Clone, Debug, Default)]
pub enum Screen {
    #[default]
    None,
    Container(Box<ContainerUi>),
    Creative(Box<super::creative::CreativeUi>),
    Death(DeathScreen),
    Sign(Box<SignUi>),
    Book(Box<super::book::BookUi>),
    Lectern(super::book::LecternUi),
    /// A screen golem does not model, by class name.
    Other(String),
}

impl Screen {
    /// The class name as the tape's `Gui.setScreen` record writes it.
    pub fn class(&self) -> String {
        match self {
            Screen::None => String::new(),
            Screen::Container(u) => format!("{INV}{}", u.class),
            Screen::Creative(_) => format!("{INV}CreativeModeInventoryScreen"),
            Screen::Death(_) => "net.minecraft.client.gui.screens.DeathScreen".into(),
            Screen::Sign(u) => format!("{INV}{}", if u.hanging { "HangingSignEditScreen" } else { "SignEditScreen" }),
            Screen::Book(b) => b.class().to_owned(),
            Screen::Lectern(_) => super::book::LECTERN.to_owned(),
            Screen::Other(c) => c.clone(),
        }
    }
    fn serial(&self) -> u64 {
        match self {
            Screen::Container(u) => u.serial,
            Screen::Creative(u) => u.serial,
            Screen::Death(d) => d.serial,
            Screen::Book(b) => b.serial,
            Screen::Lectern(l) => l.serial,
            _ => 0,
        }
    }
    fn modelled(&self) -> bool {
        matches!(self, Screen::Container(_) | Screen::Creative(_) | Screen::Death(_) | Screen::Sign(_) | Screen::Book(_) | Screen::Lectern(_))
    }
}

/// The screen class and image size `MenuScreens` gives a menu type.
fn screen_for(kind: MenuKind) -> Option<(&'static str, i32, i32, Option<usize>)> {
    Some(match kind {
        MenuKind::Generic9(r) => ("ContainerScreen", 176, 114 + r as i32 * 18, None),
        MenuKind::Generic3x3 => ("DispenserScreen", 176, 166, None),
        MenuKind::Crafter => ("CrafterScreen", 176, 166, None),
        MenuKind::Anvil => ("AnvilScreen", 176, 166, None),
        MenuKind::Beacon => ("BeaconScreen", 230, 219, None),
        MenuKind::BlastFurnace => ("BlastFurnaceScreen", 176, 166, Some(2)),
        MenuKind::BrewingStand => ("BrewingStandScreen", 176, 166, None),
        MenuKind::Crafting => ("CraftingScreen", 176, 166, Some(0)),
        MenuKind::Enchantment => ("EnchantmentScreen", 176, 166, None),
        MenuKind::Furnace => ("FurnaceScreen", 176, 166, Some(1)),
        MenuKind::Grindstone => ("GrindstoneScreen", 176, 166, None),
        MenuKind::Hopper => ("HopperScreen", 176, 133, None),
        MenuKind::Lectern => return None,
        MenuKind::Loom => ("LoomScreen", 176, 166, None),
        MenuKind::Merchant => ("MerchantScreen", 276, 166, None),
        MenuKind::ShulkerBox => ("ShulkerBoxScreen", 176, 167, None),
        MenuKind::Smithing => ("SmithingScreen", 176, 166, None),
        MenuKind::Smoker => ("SmokerScreen", 176, 166, Some(3)),
        MenuKind::CartographyTable => ("CartographyTableScreen", 176, 166, None),
        MenuKind::Stonecutter => ("StonecutterScreen", 176, 166, None),
        MenuKind::Inventory => ("InventoryScreen", 176, 166, Some(0)),
        MenuKind::Horse => ("HorseInventoryScreen", 176, 166, None),
        MenuKind::Nautilus => ("NautilusInventoryScreen", 176, 166, None),
        MenuKind::ItemPicker => return None,
    })
}

impl ContainerUi {
    fn new(c: &mut Client, kind: MenuKind, columns: i32, on_inventory_menu: bool) -> Option<ContainerUi> {
        let (class, w, h, book) = screen_for(kind)?;
        c.inventory.screen_serial += 1;
        let book = book.map(|ty| {
            let mut b = RecipeBook::new(ty);
            b.visible = c.inventory.recipe_book[ty].0;
            b
        });
        Some(ContainerUi {
            class,
            serial: c.inventory.screen_serial,
            on_inventory_menu,
            acs: ContainerScreen::new(),
            image_width: w,
            image_height: h,
            left: 0,
            top: 0,
            positions: layout::slot_positions(kind, columns, c.v),
            book,
            button_clicked: false,
            focused_button: false,
            dragging: false,
            bundle_scroll: Default::default(),
            extra: match kind {
                MenuKind::Anvil => Extra::Anvil(super::editbox::EditBox::with_width(50, 103)),
                MenuKind::Merchant => Extra::Merchant(MerchantUi::default()),
                MenuKind::Enchantment => Extra::Enchantment,
                MenuKind::Stonecutter => Extra::Stonecutter(Default::default()),
                MenuKind::Loom => Extra::Loom(Default::default()),
                MenuKind::Beacon => Extra::Beacon(Default::default()),
                _ => Extra::None,
            },
        })
    }

    /// `init()`: `leftPos/topPos`; recipe-book screens position from the book.
    fn init(&mut self, w: &Window) {
        self.left = (w.gui_width - self.image_width) / 2;
        self.top = (w.gui_height - self.image_height) / 2;
        if let Some(b) = &mut self.book {
            b.narrow = w.gui_width < 379;
            self.left = Self::book_left(b, w.gui_width, self.image_width);
        }
    }
    /// `RecipeBookComponent.updateScreenPosition`
    fn book_left(b: &RecipeBook, width: i32, image_width: i32) -> i32 {
        if b.visible && !b.narrow {
            177 + (width - image_width - 200) / 2
        } else {
            (width - image_width) / 2
        }
    }
    /// `getRecipeBookButtonPosition()`: the 20x18 `ImageButton`.
    pub(crate) fn book_button(&self, w: &Window) -> Option<(i32, i32)> {
        self.book.as_ref()?;
        Some(match self.class {
            "InventoryScreen" => (self.left + 104, w.gui_height / 2 - 22),
            "CraftingScreen" => (self.left + 5, w.gui_height / 2 - 49),
            _ => (self.left + 20, w.gui_height / 2 - 49),
        })
    }
    fn over_book_button(&self, w: &Window, x: f64, y: f64) -> bool {
        match self.book_button(w) {
            Some((bx, by)) => x >= bx as f64 && y >= by as f64 && x < (bx + 20) as f64 && y < (by + 18) as f64,
            None => false,
        }
    }
    fn book_covers(&self) -> bool {
        self.book.as_ref().is_some_and(|b| b.visible && b.narrow)
    }
    /// `isHovering(slot, x, y)` (recipe-book screens: never while the book covers the screen).
    fn hovering(&self, i: usize, x: f64, y: f64) -> bool {
        if self.book_covers() {
            return false;
        }
        let Some(&(sx, sy)) = self.positions.get(i) else { return false };
        let (x, y) = (x - self.left as f64, y - self.top as f64);
        x >= (sx - 1) as f64 && x < (sx + 16 + 1) as f64 && y >= (sy - 1) as f64 && y < (sy + 16 + 1) as f64
    }
    /// `getHoveredSlot(x, y)`: the first active slot under the cursor.
    fn hovered_slot(&self, menu: &Menu, x: f64, y: f64) -> Option<usize> {
        (0..menu.slots.len()).find(|&i| menu.is_active(i) && self.hovering(i, x, y))
    }
    /// `hasClickedOutside` (recipe-book screens: also not on the open book).
    fn clicked_outside(&self, x: f64, y: f64) -> bool {
        let (l, t) = (self.left as f64, self.top as f64);
        let outside = x < l || y < t || x >= l + self.image_width as f64 || y >= t + self.image_height as f64;
        match &self.book {
            Some(b) => b.clicked_outside(x, y, self.left, self.top, self.image_width, self.image_height) && outside,
            _ => outside,
        }
    }
}

// ───────────────────────────── Gui.setScreen ─────────────────────────────

/// `Gui.setScreen(screen)` (26.2+) / `Minecraft.setScreen` (26.1.x).
pub(crate) fn set_screen(c: &mut Client, mut new: Screen) {
    // this.screen.removed()
    let old = std::mem::take(&mut c.inventory.screen);
    removed(c, old);
    if matches!(new, Screen::None) {
        // the in-game screen: a dead player gets the death screen (or respawns at once)
        let dead = c.play.as_ref().is_some_and(|pl| pl.player.is_dead_or_dying());
        if c.play.is_some() && dead {
            if c.inventory.show_death_screen {
                new = Screen::Death(DeathScreen::default());
            } else {
                respawn(c);
            }
        }
        // (else: hud.getChat().restoreChatScreen(), which crate::chat owns)
    }
    let open = !matches!(new, Screen::None);
    let class = new.class();
    c.inventory.screen = new;
    c.inventory.log_screen(class);
    // releaseMouse + KeyMapping.releaseAll / restoreToggleStatesOnScreenClosed + grabMouse
    crate::interact::set_screen(c, open);
    c.inventory.mouse.sync_grab(c.interact.mouse_grabbed, &c.inventory.window);
    if open {
        init(c);
    }
}

/// `screen.removed()`
fn removed(c: &mut Client, old: Screen) {
    if let Screen::Sign(u) = old {
        // AbstractSignEditScreen.removed: ServerboundSignUpdatePacket
        c.send(Serverbound::Play(SP::SignUpdate(sb::SignUpdate { pos: u.pos, is_front_text: u.front, lines: u.lines.clone() })));
        return;
    }
    let env = c.inventory.env.as_ref();
    let Some(cont) = c.inventory.cont.as_mut() else { return };
    match old {
        Screen::Container(ui) => {
            // AbstractContainerScreen.removed: menu.removed(player) on the screen's own menu
            if ui.on_inventory_menu {
                cont.inventory_menu.removed();
            } else if let Some(m) = cont.container_menu.as_mut() {
                m.removed();
            }
        }
        Screen::Creative(_) => {
            if let Some(env) = env {
                super::creative::removed(cont, env);
            }
        }
        _ => {}
    }
}

/// `screen.init(width, height)`
fn init(c: &mut Client) {
    let w = c.inventory.window;
    match &mut c.inventory.screen {
        Screen::Container(ui) => {
            // InventoryScreen.init: a player with infinite materials gets the creative inventory.
            if ui.class == "InventoryScreen" && c.inventory.cont.as_ref().is_some_and(|k| k.player.instabuild) {
                open_creative(c);
                return;
            }
            ui.init(&w);
            if ui.book.is_some() {
                // AbstractRecipeBookScreen.init: recipeBookComponent.init, then leftPos from it
                super::recipe_book::init(c, w.gui_width, w.gui_height, w.gui_width < 379);
                if let Screen::Container(ui) = &mut c.inventory.screen {
                    if let Some(b) = &ui.book {
                        ui.left = ContainerUi::book_left(b, w.gui_width, ui.image_width);
                    }
                }
                return;
            }
            if matches!(ui.extra, Extra::Beacon(_)) {
                super::stations::beacon_data_changed(c);
                return;
            }
            if matches!(ui.extra, Extra::Anvil(_)) {
                // AnvilScreen.subInit (name box) + ItemCombinerScreen.init (slot listener)
                if let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) {
                    let (menu, p) = cont.split();
                    menu.anvil_attach_screen(p, env);
                    let effects = cont.take_effects();
                    for e in effects {
                        super::apply_effect(c, e);
                    }
                }
                sync_anvil_box(c);
            }
        }
        Screen::Death(d) => {
            c.inventory.screen_serial += 1;
            d.serial = c.inventory.screen_serial;
            d.delay_ticker = 0;
            d.respawn_pressed = false;
        }
        Screen::Creative(_) => super::creative::init(c),
        _ => {}
    }
}

fn open_creative(c: &mut Client) {
    let ui = super::creative::CreativeUi::new(c);
    set_screen(c, Screen::Creative(Box::new(ui)));
}

/// A screen golem has no model of replaces the current one.
pub(crate) fn replace_unmodelled(c: &mut Client, class: &str) {
    // LocalPlayer.openItemGui (interact's writable-book use) -> BookEditScreen
    if class == super::book::EDIT {
        super::book::open_from_use(c);
        return;
    }
    if c.inventory.screen.class() != class {
        set_screen(c, Screen::Other(class.to_owned()));
    }
}

/// `MenuScreens.create`: `player.containerMenu = menu; gui.setScreen(screen)`.
pub(crate) fn open_menu_screen(c: &mut Client, menu: Menu) {
    let kind = menu.kind;
    let old_was_inventory = matches!(&c.inventory.screen, Screen::Container(u) if u.on_inventory_menu);
    let Some(cont) = c.inventory.cont.as_mut() else { return };
    // The old screen's removed() acts on its own menu: the inventory menu is still the player's;
    // an old container menu is detached by the assignment and its removal changes nothing seen.
    cont.set_container_menu(Some(menu));
    match ContainerUi::new(c, kind, 0, false) {
        Some(ui) => {
            if old_was_inventory {
                // keep `removed` from touching the new menu: do the inventory menu's here
                if let Some(cont) = c.inventory.cont.as_mut() {
                    cont.inventory_menu.removed();
                }
                c.inventory.screen = Screen::None;
            } else if matches!(c.inventory.screen, Screen::Container(_)) {
                c.inventory.screen = Screen::None;
            }
            set_screen(c, Screen::Container(Box::new(ui)));
        }
        None => {
            // LecternScreen (a book view over the menu)
            if matches!(c.inventory.screen, Screen::Container(_)) {
                c.inventory.screen = Screen::None;
            }
            c.inventory.screen_serial += 1;
            let serial = c.inventory.screen_serial;
            set_screen(c, Screen::Lectern(super::book::LecternUi { current: 0, serial }));
            super::book::lectern_sync(c);
        }
    }
}

/// `handleMountScreenOpen`
pub(crate) fn open_mount_screen(c: &mut Client, kind: MenuKind, container_id: i32, columns: i32, mount: MountInfo) {
    let Some(cont) = c.inventory.cont.as_mut() else { return };
    cont.set_container_menu(Some(Menu::new_mount(kind, container_id, columns, mount)));
    if matches!(c.inventory.screen, Screen::Container(_)) {
        c.inventory.screen = Screen::None;
    }
    if let Some(ui) = ContainerUi::new(c, kind, columns, false) {
        set_screen(c, Screen::Container(Box::new(ui)));
    }
}

/// `LocalPlayer.closeContainer()`: `ServerboundContainerClosePacket`, then
/// `clientSideCloseContainer()`.
pub(crate) fn close_container(c: &mut Client) {
    let id = c.inventory.container_id();
    c.send(Serverbound::Play(SP::ContainerClose(sb::ContainerClose { container_id: id })));
    client_side_close_container(c);
}

/// `LocalPlayer.clientSideCloseContainer()`: `containerMenu = inventoryMenu`, `setScreen(null)`.
pub(crate) fn client_side_close_container(c: &mut Client) {
    // The old container screen's removed() then acts on the detached menu.
    let detached = matches!(&c.inventory.screen, Screen::Container(u) if !u.on_inventory_menu);
    if let Some(cont) = c.inventory.cont.as_mut() {
        cont.set_container_menu(None);
    }
    if detached {
        c.inventory.screen = Screen::None;
        // still a setScreen(null) for the input state and the log
    }
    set_screen(c, Screen::None);
}

/// `LocalPlayer.respawn()`
pub(crate) fn respawn(c: &mut Client) {
    c.inventory.log_call("respawn", vec![], vec![]);
    c.send(Serverbound::Play(SP::ClientCommand(sb::ClientCommand { action: sb::ClientCommandAction::PerformRespawn })));
    c.interact.keys.reset_toggle_keys();
}

/// Is the creative inventory open, and on which tab: `None` = not open, `Some(true)` = its
/// survival-inventory tab (`isInventoryOpen()`).
pub(crate) fn creative_inventory_open(c: &Client) -> Option<bool> {
    match &c.inventory.screen {
        Screen::Creative(u) => Some(u.is_inventory_open()),
        _ => None,
    }
}

/// The inventory key (`Minecraft.handleKeybinds`).
pub(crate) fn open_inventory_key(c: &mut Client) {
    // gameMode.isServerControlledInventory(): player.isPassenger() && player.getVehicle()
    // instanceof HasCustomInventoryScreen (AbstractHorse, AbstractNautilus, AbstractChestBoat)
    let server_controlled = c.entities.player_vehicle().and_then(|id| c.entities.entity(id)).is_some_and(|e| {
        e.info.horse || e.info.is("AbstractNautilus") || e.info.is("AbstractChestedHorse") || e.info.is("AbstractChestBoat")
    });
    if server_controlled {
        let id = c.play.as_ref().map(|pl| pl.player_id).unwrap_or(0);
        c.send(Serverbound::Play(SP::PlayerCommand(sb::PlayerCommand { id, action: sb::PlayerCommandAction::OpenInventory, data: 0 })));
        return;
    }
    // tutorial.onOpenInventory(); gui.setScreen(new InventoryScreen(player))
    if let Some(ui) = ContainerUi::new(c, MenuKind::Inventory, 0, true) {
        set_screen(c, Screen::Container(Box::new(ui)));
    }
}

// ───────────────────────────── recorded screens (cross-check) ─────────────────────────────

/// A recorded `Gui.setScreen(class)`: golem made its own screen changes already; this checks
/// them, and follows the screens golem does not model.
fn recorded_screen(c: &mut Client, class: &str) {
    // golem's own changes, in order
    if let Some(front) = c.inventory.take_screen_change() {
        if front == class {
            return;
        }
        let ours = c.inventory.screen.class();
        // a change golem made that vanilla did not (or in another order)
        c.inventory.mismatch(format!("screen: vanilla opened {:?}, golem {:?} (now {:?})", short(class), short(&front), short(&ours)));
        // drop the rest of golem's pending changes: the record is the truth from here
        while c.inventory.take_screen_change().is_some() {}
        if class == ours {
            return;
        }
    }
    let ours = c.inventory.screen.class();
    if ours == class {
        return;
    }
    let modelled_record = is_modelled_class(class);
    // a screen golem models that vanilla opened or closed differently; a switch to a screen golem
    // does not model (disconnection, pause menu, ...) is only followed
    if modelled_record || (class.is_empty() && c.inventory.screen.modelled()) {
        c.inventory.mismatch(format!("screen: vanilla opened {:?}, golem has {:?}", short(class), short(&ours)));
    }
    if !modelled_record {
        // follow it (loading screens, pause menu, ...); a modelled screen it replaces is removed
        let new = if class.is_empty() { Screen::None } else { Screen::Other(class.to_owned()) };
        let old = std::mem::replace(&mut c.inventory.screen, new);
        removed(c, old);
        // the log entry for this change is the record itself
    }
}

fn short(class: &str) -> &str {
    class.rsplit('.').next().unwrap_or(class)
}

fn is_modelled_class(class: &str) -> bool {
    let s = short(class);
    s == "DeathScreen" || s == "CreativeModeInventoryScreen" || s.ends_with("SignEditScreen") || (class.starts_with(INV) && s != "BookViewScreen" && !s.contains("CommandBlock") && !s.contains("Jigsaw") && !s.contains("Structure") && !s.contains("TestBlock") && !s.contains("TestInstance"))
}

// ───────────────────────────── input ─────────────────────────────

/// `event.hasShiftDown()` / `hasControlDown()` from the event's modifier bits.
fn shift(v: Version, mods: u32) -> bool {
    if v >= Version::V26_3 {
        mods & 0x3 != 0
    } else {
        mods & 1 != 0
    }
}
fn ctrl(v: Version, mods: u32) -> bool {
    if v >= Version::V26_3 {
        mods & 0xc0 != 0
    } else {
        mods & 2 != 0
    }
}
/// The GLFW-numbered button (26.3 SDL: 1 left, 2 middle, 3 right).
fn button_num(v: Version, b: u32) -> i32 {
    if v >= Version::V26_3 {
        match b {
            1 => 0,
            2 => 2,
            3 => 1,
            n => n as i32 - 1,
        }
    } else {
        b as i32
    }
}
/// `event.isEscape()`
/// A clickable widget of the open screen, for a controller that presses it with real mouse
/// input: its name and the window coordinates of its centre.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub name: String,
    pub x: f64,
    pub y: f64,
}

/// The widgets of the open screen (golem's own screens and the in-bed chat screen): text buttons
/// by their English label ("Done", "Sign", "Sign and Close", "Cancel", "Take Book", "Respawn",
/// "Title Screen", "Leave Bed"), "page_back" / "page_forward", text fields ("page", "title",
/// "name", "search"), "recipe_book", and "tab:<creative tab>". Widgets the screen hides are left
/// out.
pub fn widgets(c: &Client) -> Vec<Widget> {
    let w = c.inventory.window;
    let mut out: Vec<(String, f64, f64)> = Vec::new();
    // (name, x, y, width, height) in GUI coordinates
    let mut add = |name: &str, x: i32, y: i32, wd: i32, h: i32| out.push((name.to_owned(), x as f64 + wd as f64 / 2.0, y as f64 + h as f64 / 2.0));
    let (mid, left) = (w.gui_width / 2, (w.gui_width - 192) / 2);
    if c.chat.in_bed {
        add("Leave Bed", mid - 100, w.gui_height - 40, 200, 20);
    }
    match &c.inventory.screen {
        Screen::Death(d) => {
            if d.delay_ticker >= 20 {
                add("Respawn", mid - 100, w.gui_height / 4 + 72, 200, 20);
                add("Title Screen", mid - 100, w.gui_height / 4 + 96, 200, 20);
            }
        }
        Screen::Sign(_) => add("Done", mid - 100, w.gui_height / 4 + 144, 200, 20),
        Screen::Book(b) => {
            if b.signing.is_some() {
                add("title", (w.gui_width - 114) / 2 - 3, 50, 114, 20);
                add("Sign and Close", mid - 100, 196, 98, 20);
                add("Cancel", mid + 2, 196, 98, 20);
            } else {
                add("page", (w.gui_width - 114) / 2 - 8, 28, 122, 134);
                if b.current > 0 {
                    add("page_back", left + 43, 2 + 157, 23, 13);
                }
                add("page_forward", left + 116, 2 + 157, 23, 13);
                add("Sign", mid - 100, 196, 98, 20);
                add("Done", mid + 2, 196, 98, 20);
            }
        }
        Screen::Lectern(l) => {
            let n = super::book::lectern_pages(c);
            if l.current < n - 1 {
                add("page_forward", left + 116, 2 + 157, 23, 13);
            }
            if l.current > 0 {
                add("page_back", left + 43, 2 + 157, 23, 13);
            }
            if c.inventory.cont.as_ref().is_some_and(|k| k.player.may_build) {
                add("Done", mid - 100, 196, 98, 20);
                add("Take Book", mid + 2, 196, 98, 20);
            } else {
                add("Done", mid - 100, 196, 200, 20);
            }
        }
        Screen::Container(ui) => {
            if let Some((bx, by)) = ui.book_button(&w) {
                add("recipe_book", bx, by, 20, 18);
            }
            if let Extra::Anvil(_) = &ui.extra {
                add("name", ui.left + 62, ui.top + 24, 103, 12);
            }
        }
        Screen::Creative(ui) => {
            for (name, x, y) in ui.tab_centres() {
                add(&format!("tab:{name}"), x, y, 0, 0);
            }
            if ui.search_shown(c) {
                add("search", ui.left + 82, ui.top + 6, 80, 9);
            }
        }
        _ => {}
    }
    let (sx, sy) = (w.screen_width as f64 / w.gui_width as f64, w.screen_height as f64 / w.gui_height as f64);
    out.into_iter().map(|(name, x, y)| Widget { name, x: x * sx, y: y * sy }).collect()
}

/// The in-bed chat screen's "Leave Bed" button under a press of `button` at window `x`/`y`.
pub(crate) fn leave_bed_hit(c: &Client, button: u32, x: f64, y: f64) -> bool {
    let w = c.inventory.window;
    let (x, y) = super::mouse::scaled(x, y, &w);
    let (bx, by) = (w.gui_width / 2 - 100, w.gui_height - 40);
    button_num(c.v, button) == 0 && x >= bx as f64 && y >= by as f64 && x < (bx + 200) as f64 && y < (by + 20) as f64
}

/// `KeyEvent.isSelection()`: enter, space, keypad enter.
fn is_selection(v: Version, key: i32) -> bool {
    if v >= Version::V26_3 {
        matches!(key, 40 | 44 | 88)
    } else {
        matches!(key, 257 | 32 | 335)
    }
}

fn is_escape(v: Version, key: i32) -> bool {
    if v >= Version::V26_3 {
        key == 41
    } else {
        key == 256
    }
}

fn has(m: &[String], name: &str) -> bool {
    m.iter().any(|s| s == name)
}
fn hotbar(m: &[String]) -> [bool; 9] {
    std::array::from_fn(|i| m.iter().any(|s| s.strip_prefix("key.hotbar.").and_then(|n| n.parse::<usize>().ok()) == Some(i + 1)))
}
fn mouse_ev(v: Version, button: u32, mods: u32, mappings: &[String]) -> MouseEv {
    MouseEv { button: button_num(v, button), shift: shift(v, mods), pick_item: has(mappings, "key.pickItem"), swap_offhand: has(mappings, "key.swapOffhand"), hotbar: hotbar(mappings) }
}

pub(crate) fn on_input(c: &mut Client, ev: &InputEvent) -> bool {
    c.inventory.mouse.sync_grab(c.interact.mouse_grabbed, &c.inventory.window);
    match ev {
        InputEvent::Screen { class, .. } => {
            recorded_screen(c, class);
            // not consumed: crate::chat follows the same records
            false
        }
        InputEvent::MouseMove { x, y } => {
            let active = c.interact.window_active;
            c.inventory.mouse.on_move(*x, *y, active);
            true
        }
        InputEvent::Frame => {
            frame(c);
            true
        }
        InputEvent::MouseButton { action, button, mods, x, y, mappings } => {
            let pressed = *action == 1;
            let b = button_num(c.v, *button);
            c.inventory.mouse.xpos = *x;
            c.inventory.mouse.ypos = *y;
            c.inventory.mouse.on_button(b, *mods, pressed);
            if !c.inventory.screen.modelled() {
                return false;
            }
            let w = c.inventory.window;
            let (gx, gy) = scaled(*x, *y, &w);
            let ev = mouse_ev(c.v, *button, *mods, mappings);
            if pressed {
                let now = now_ms(c);
                let serial = c.inventory.screen.serial();
                let double = c.inventory.mouse.is_double_click(now, serial, b);
                if mouse_clicked(c, gx, gy, &ev, double) {
                    c.inventory.mouse.clicked(now, serial, b);
                }
            } else {
                mouse_released(c, gx, gy, &ev);
            }
            true
        }
        InputEvent::Key { action, key, mods, mappings } => {
            if !c.inventory.screen.modelled() {
                return false;
            }
            if *action == 0 && matches!(&c.inventory.screen, Screen::Container(u) if u.book.is_some()) {
                super::recipe_book::key_released(c);
            }
            if *action == 0 && matches!(c.inventory.screen, Screen::Creative(_)) {
                super::creative::key_released(c);
            }
            if *action != 0 && matches!(c.inventory.screen, Screen::Sign(_)) {
                sign_key(c, *key, *mods);
                return true;
            }
            if *action != 0 && matches!(c.inventory.screen, Screen::Lectern(_)) {
                super::book::lectern_key(c, *key);
                return true;
            }
            if *action != 0 && matches!(c.inventory.screen, Screen::Book(_)) {
                if super::book::key_pressed(c, *key, *mods) && !c.inventory.is_screen_open() {
                    c.interact.keys.set(mappings, false);
                }
                return true;
            }
            if *action != 0 {
                if key_pressed(c, *key, *mods, mappings) && !c.inventory.is_screen_open() {
                    // the screen closed itself: KeyMapping.set(key, false)
                    c.interact.keys.set(mappings, false);
                }
            }
            true
        }
        InputEvent::Char { codepoint } => {
            // AbstractRecipeBookScreen.charTyped: the book's search box first
            if matches!(&c.inventory.screen, Screen::Container(u) if u.book.is_some()) && super::recipe_book::char_typed(c, *codepoint) {
                return true;
            }
            match &mut c.inventory.screen {
                Screen::Creative(_) => super::creative::char_typed(c, *codepoint),
                Screen::Container(ui) => {
                    let changed = match &mut ui.extra {
                        Extra::Anvil(b) => b.char_typed(*codepoint).1,
                        _ => false,
                    };
                    if changed {
                        anvil_box_changed(c);
                    }
                }
                Screen::Sign(u) => {
                    // TextFieldHelper.charTyped
                    let cp = *codepoint;
                    u.edit(|f, m, valid| f.char_typed(m, cp, valid));
                }
                Screen::Book(_) => super::book::char_typed(c, *codepoint),
                Screen::Lectern(_) => {}
                Screen::Death(_) => {}
                _ => return false,
            }
            true
        }
        InputEvent::Scroll { dx, dy } => {
            if !c.inventory.screen.modelled() {
                return false;
            }
            let st = &c.interact;
            let sx = (if st.discrete_mouse_scroll { dx.signum() } else { *dx }) * st.mouse_wheel_sensitivity;
            let sy = (if st.discrete_mouse_scroll { dy.signum() } else { *dy }) * st.mouse_wheel_sensitivity;
            mouse_scrolled(c, sx, sy);
            true
        }
        _ => false,
    }
}

fn now_ms(c: &Client) -> i64 {
    (c.inventory.clock_offset_nanos + c.now_nanos()).div_euclid(1_000_000)
}

/// `screen.mouseClicked(event, doubleClick)`
fn mouse_clicked(c: &mut Client, x: f64, y: f64, ev: &MouseEv, double: bool) -> bool {
    let w = c.inventory.window;
    // EnchantmentScreen / StonecutterScreen / LoomScreen / BeaconScreen act first
    if matches!(&c.inventory.screen, Screen::Container(u) if matches!(u.extra, Extra::Enchantment | Extra::Stonecutter(_) | Extra::Loom(_) | Extra::Beacon(_))) && super::stations::mouse_clicked(c, x, y, ev) {
        return true;
    }
    // AbstractRecipeBookScreen.mouseClicked: the book first, then (narrow and open) nothing else
    if matches!(&c.inventory.screen, Screen::Container(u) if u.book.is_some()) {
        if super::recipe_book::mouse_clicked(c, x, y, ev.button, ev.shift) {
            return true;
        }
        if matches!(&c.inventory.screen, Screen::Container(u) if u.book_covers()) {
            return true;
        }
    }
    match &mut c.inventory.screen {
        Screen::Death(d) => {
            // DeathScreen buttons (active after 20 ticks): respawn, title screen
            let active = d.delay_ticker >= 20;
            let (bx, by) = (w.gui_width / 2 - 100, w.gui_height / 4 + 72);
            let over = |bx: i32, by: i32| x >= bx as f64 && y >= by as f64 && x < (bx + 200) as f64 && y < (by + 20) as f64;
            if active && !d.respawn_pressed && over(bx, by) {
                if ev.button == 0 {
                    d.respawn_pressed = true;
                    respawn(c);
                }
                return true;
            }
            if active && over(bx, by + 24) {
                if ev.button == 0 {
                    c.inventory.mismatch("death screen: title-screen button (not modelled)".into());
                }
                return true;
            }
            false
        }
        Screen::Creative(_) => super::creative::mouse_clicked(c, x, y, ev, double),
        Screen::Book(_) => super::book::mouse_clicked(c, x, y, ev.button, ev.shift, double),
        Screen::Lectern(_) => super::book::lectern_clicked(c, x, y, ev.button),
        Screen::Sign(_) => {
            // the Done button (width / 2 - 100, height / 4 + 144, 200x20)
            let (bx, by) = (w.gui_width / 2 - 100, w.gui_height / 4 + 144);
            if x >= bx as f64 && y >= by as f64 && x < (bx + 200) as f64 && y < (by + 20) as f64 {
                if ev.button == 0 {
                    sign_done(c);
                }
                return true;
            }
            false
        }
        Screen::Container(ui) => {
            let (l, t) = ((w.gui_width - ui.image_width) / 2, (w.gui_height - ui.image_height) / 2);
            if let Extra::Merchant(m) = &mut ui.extra {
                let n = c.inventory.cont.as_ref().map(|k| k.menu().merchant.offers.len()).unwrap_or(0) as i32;
                // MerchantScreen.mouseClicked: the scroller
                if n > 7 && x > (l + 94) as f64 && x < (l + 94 + 6) as f64 && y > (t + 18) as f64 && y <= (t + 18 + 139 + 1) as f64 {
                    m.dragging = true;
                }
                // the trade buttons (widgets: TradeOfferButton, 88x20 from (xo + 5, yo + 18))
                for i in 0..7 {
                    let (bx, by) = (l + 5, t + 18 + 20 * i as i32);
                    if m.visible[i] && x >= bx as f64 && y >= by as f64 && x < (bx + 88) as f64 && y < (by + 20) as f64 {
                        if ev.button == 0 {
                            m.shop_item = i as i32 + m.scroll_off;
                            let item = m.shop_item;
                            ui.focused_button = true;
                            ui.dragging = true;
                            post_trade_click(c, item);
                        }
                        return true;
                    }
                }
            }
            if let Extra::Anvil(b) = &mut ui.extra {
                // the name box (EditBox at xo + 62, yo + 24, 103x12, not bordered: textX = xo + 62):
                // AbstractWidget.mouseClicked -> onClick places the cursor by glyph widths
                if x >= (l + 62) as f64 && y >= (t + 24) as f64 && x < (l + 62 + 103) as f64 && y < (t + 24 + 12) as f64 {
                    if ev.button == 0 {
                        b.on_click(x.floor() as i32 - (l + 62), ev.shift, double);
                    }
                    return true;
                }
            }
            // super.mouseClicked: the widgets (the recipe-book button)
            if ui.over_book_button(&w, x, y) {
                if ev.button == 0 {
                    toggle_recipe_book(c);
                    if let Screen::Container(ui) = &mut c.inventory.screen {
                        ui.focused_button = true;
                        ui.dragging = true;
                    }
                }
                return true;
            }
            let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return true };
            let slot = ui.hovered_slot(cont.menu(), x, y);
            let outside = ui.clicked_outside(x, y);
            match ui.acs.mouse_clicked_ev(cont, env, slot, outside, ev, double) {
                Ok(outs) => apply_outs(c, outs),
                Err(e) => click_error(c, "mouseClicked", e),
            }
            true
        }
        _ => false,
    }
}

/// `screen.mouseReleased(event)`
fn mouse_released(c: &mut Client, x: f64, y: f64, ev: &MouseEv) {
    if matches!(c.inventory.screen, Screen::Book(_)) {
        super::book::mouse_released(c, ev.button);
        return;
    }
    match &mut c.inventory.screen {
        Screen::Creative(_) => super::creative::mouse_released(c, x, y, ev),
        Screen::Container(ui) => {
            if let Extra::Merchant(m) = &mut ui.extra {
                m.dragging = false;
            }
            super::stations::mouse_released(ui);
            // ContainerEventHandler: a drag started on a button ends there
            if ev.button == 0 && ui.dragging {
                ui.dragging = false;
            }
            // InventoryScreen.mouseReleased
            if ui.button_clicked {
                ui.button_clicked = false;
                return;
            }
            let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return };
            let slot = ui.hovered_slot(cont.menu(), x, y);
            let outside = ui.clicked_outside(x, y);
            match ui.acs.mouse_released_ev(cont, env, slot, outside, ev) {
                Ok(outs) => apply_outs(c, outs),
                Err(e) => click_error(c, "mouseReleased", e),
            }
        }
        _ => {}
    }
}

/// The recipe-book `ImageButton`: `toggleVisibility()`, reposition, `onRecipeBookButtonClick`.
fn toggle_recipe_book(c: &mut Client) {
    let w = c.inventory.window;
    let Screen::Container(ui) = &c.inventory.screen else { return };
    let Some(visible) = ui.book.as_ref().map(|b| b.visible) else { return };
    super::recipe_book::set_visible(c, !visible);
    let Screen::Container(ui) = &mut c.inventory.screen else { return };
    let Some(b) = &ui.book else { return };
    ui.left = ContainerUi::book_left(b, w.gui_width, ui.image_width);
    if ui.class == "InventoryScreen" {
        ui.button_clicked = true;
    }
}


/// `screen.keyPressed(event)`; returns its result.
fn key_pressed(c: &mut Client, key: i32, mods: u32, mappings: &[String]) -> bool {
    let v = c.v;
    match &c.inventory.screen {
        Screen::Death(_) => false,
        Screen::Creative(_) => super::creative::key_pressed(c, key, mods, mappings),
        Screen::Container(ui) if matches!(ui.extra, Extra::Anvil(_)) => {
            // AnvilScreen.keyPressed: escape closes without onClose; a box that can take input
            // takes every other key
            if is_escape(v, key) {
                close_container(c);
                return true;
            }
            let editable = matches!(&ui.extra, Extra::Anvil(b) if b.editable);
            if editable {
                let changed = match &mut c.inventory.screen {
                    Screen::Container(ui) => match &mut ui.extra {
                        Extra::Anvil(b) => b.key_pressed(if v >= Version::V26_3 { super::editbox::sdl_to_glfw(key) } else { key }, super::editbox::glfw_mods(v, mods)).1,
                        _ => false,
                    },
                    _ => false,
                };
                if changed {
                    anvil_box_changed(c);
                }
                return true;
            }
            container_key_pressed(c, key, mods, mappings)
        }
        Screen::Container(_) => container_key_pressed(c, key, mods, mappings),
        _ => false,
    }
}

/// `AbstractContainerScreen.keyPressed` (with `AbstractRecipeBookScreen`'s book first).
fn container_key_pressed(c: &mut Client, key: i32, mods: u32, mappings: &[String]) -> bool {
    let v = c.v;
    match &c.inventory.screen {
        Screen::Container(ui) => {
            // AbstractRecipeBookScreen: the open book takes escape first (when it is not next to
            // the container, i.e. narrow) — then Screen.keyPressed: escape closes.
            if let Some(b) = &ui.book {
                // RecipeBookComponent.keyPressed (escape when not next to the container)
                if b.visible && is_escape(v, key) && b.narrow {
                    super::recipe_book::set_visible(c, false);
                    return true;
                }
                let selection = is_selection(v, key);
                let k = if v >= Version::V26_3 { super::editbox::sdl_to_glfw(key) } else { key };
                if super::recipe_book::key_pressed(c, k, super::editbox::glfw_mods(v, mods), is_escape(v, key), selection, has(mappings, "key.chat"), shift(v, mods)) {
                    return true;
                }
            }
            if is_escape(v, key) {
                on_close(c);
                return true;
            }
            let k = KeyEv {
                inventory: has(mappings, "key.inventory"),
                pick_item: has(mappings, "key.pickItem"),
                drop: has(mappings, "key.drop"),
                swap_offhand: has(mappings, "key.swapOffhand"),
                hotbar: hotbar(mappings),
                ctrl: ctrl(v, mods),
            };
            let Screen::Container(ui) = &mut c.inventory.screen else { return false };
            let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return false };
            match ui.acs.key_pressed_ev(cont, env, &k) {
                Ok((close, outs)) => {
                    apply_outs(c, outs);
                    if close {
                        on_close(c);
                        return true;
                    }
                    false
                }
                Err(e) => {
                    click_error(c, "keyPressed", e);
                    false
                }
            }
        }
        _ => false,
    }
}

/// `AbstractContainerScreen.onClose()`: `player.closeContainer()`, `onStopHovering`,
/// `Screen.onClose()` (`setScreen(null)` again).
pub(crate) fn on_close(c: &mut Client) {
    let outs = match &mut c.inventory.screen {
        Screen::Container(ui) => match (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) {
            (Some(cont), Some(env)) => ui.acs.on_close(cont, env).unwrap_or_default(),
            _ => Vec::new(),
        },
        Screen::Creative(_) => {
            super::creative::on_close(c);
            return;
        }
        _ => Vec::new(),
    };
    close_container(c);
    apply_outs(c, outs);
}

/// `AbstractContainerScreen.mouseScrolled`: a bundle under the cursor changes its selection.
fn mouse_scrolled(c: &mut Client, sx: f64, sy: f64) {
    if matches!(c.inventory.screen, Screen::Creative(_)) {
        super::creative::mouse_scrolled(c, sx, sy);
        return;
    }
    // super.mouseScrolled: a bundle under the cursor (BundleMouseActions.onMouseScrolled)
    let declined = {
        let Screen::Container(ui) = &mut c.inventory.screen else { return };
        let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return };
        match ui.acs.hovered {
            Some(h) if h < cont.menu().slots.len() && cont.menu().has_item(&cont.player, h) => {
                let stack = cont.menu().item(&cont.player, h);
                let shown = golem_menu::screen::bundle_items_to_show(stack, env);
                if !env.item_in("bundles", stack) || shown == 0 {
                    true
                } else {
                    let (wx, wy) = ui.bundle_scroll.on_mouse_scroll(sx, sy);
                    let wheel = if wy == 0 { -wx } else { wy };
                    if wheel != 0 {
                        let selected = cont.menu().bundle_selected(&cont.player, h);
                        let next = crate::interact::keys::ScrollWheelHandler::get_next_scroll_wheel_selection(wheel as f64, selected, shown);
                        if selected != next {
                            match ui.acs.select_bundle_item(cont, env, h, next) {
                                Ok(outs) => apply_outs(c, outs),
                                Err(e) => click_error(c, "mouseScrolled", e),
                            }
                        }
                    }
                    false
                }
            }
            _ => true,
        }
    };
    if !declined {
        return;
    }
    // MerchantScreen / StonecutterScreen / LoomScreen after super declined
    let n = c.inventory.cont.as_ref().map(|k| k.menu().merchant.offers.len() as i32).unwrap_or(0);
    if let Screen::Container(ui) = &mut c.inventory.screen {
        if let Extra::Merchant(m) = &mut ui.extra {
            if n > 7 {
                m.scroll_off = ((m.scroll_off as f64 - sy) as i32).clamp(0, n - 7);
            }
            return;
        }
    }
    super::stations::mouse_scrolled(c, sy);
}

/// The end of a rendered frame: `MouseHandler.handleAccumulatedMovement` (the screen's
/// `mouseMoved` / `mouseDragged`) and the screen's render pass (`hoveredSlot`).
fn frame(c: &mut Client) {
    let moved = c.inventory.mouse.take_moved();
    // DeltaTracker.advanceTime(Util.getMillis()): getGameTimeDeltaTicks() for this frame
    let now = now_ms(c);
    let delta = c.inventory.last_frame_ms.map(|l| (now - l) as f32 / 50.0).unwrap_or(0.0);
    c.inventory.last_frame_ms = Some(now);
    super::recipe_book::frame(c, delta);
    if !c.interact.window_active || !c.inventory.screen.modelled() {
        return;
    }
    let w = c.inventory.window;
    let (x, y) = c.inventory.mouse.scaled(&w);
    if moved {
        if let Some((button, _)) = c.inventory.mouse.active_button {
            mouse_dragged(c, x, y, button);
        }
    }
    // extractRenderState(graphics, (int) mouseX, (int) mouseY, a)
    let (ix, iy) = (x as i32 as f64, y as i32 as f64);
    match &mut c.inventory.screen {
        Screen::Container(ui) => {
            if ui.book_covers() {
                return;
            }
            let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return };
            if let Extra::Merchant(m) = &mut ui.extra {
                // MerchantScreen.extractContents: button.visible = index < offers.size()
                let n = cont.menu().merchant.offers.len();
                if n > 0 {
                    for i in 0..7 {
                        m.visible[i] = i < n;
                    }
                }
            }
            let hovered = ui.hovered_slot(cont.menu(), ix, iy);
            match ui.acs.render(cont, env, hovered) {
                Ok(outs) => apply_outs(c, outs),
                Err(e) => click_error(c, "render", e),
            }
        }
        Screen::Creative(_) => super::creative::render(c, ix, iy),
        _ => {}
    }
}

/// `screen.mouseDragged(event, dx, dy)`
fn mouse_dragged(c: &mut Client, x: f64, y: f64, button: i32) {
    if matches!(c.inventory.screen, Screen::Book(_)) {
        let shift = c.inventory.mouse.active_button.is_some_and(|(_, m)| shift(c.v, m));
        super::book::mouse_dragged(c, x, y, button, shift);
        return;
    }
    if super::stations::mouse_dragged(c, y) {
        return;
    }
    match &mut c.inventory.screen {
        Screen::Container(ui) => {
            if ui.book_covers() {
                return;
            }
            let (Some(cont), Some(env)) = (c.inventory.cont.as_ref(), c.inventory.env.as_ref()) else { return };
            if let Extra::Merchant(m) = &mut ui.extra {
                if m.dragging {
                    // MerchantScreen.mouseDragged
                    let n = cont.menu().merchant.offers.len() as i32;
                    let top = (ui.top + 18) as f32;
                    let bottom = top + 139.0;
                    let max = n - 7;
                    let s = (y as f32 - top - 13.5) / (bottom - top - 27.0) * max as f32 + 0.5;
                    m.scroll_off = (s as i32).clamp(0, max);
                    return;
                }
            }
            let slot = ui.hovered_slot(cont.menu(), x, y);
            let _ = button;
            ui.acs.mouse_dragged_ev(cont, env, slot);
        }
        Screen::Creative(_) => super::creative::mouse_dragged(c, x, y, button),
        _ => {}
    }
}

// ───────────────────────────── ticks ─────────────────────────────

/// `Gui.tick()`'s screen part.
pub(crate) fn tick(c: &mut Client) {
    // LevelLoadingScreen.tick: loadTracker.isLevelReady() -> onClose() (a multiplayer tracker has
    // no close delay, so this is the tick in which the client became loaded).
    if matches!(&c.inventory.screen, Screen::Other(cls) if cls == LOADING_SCREEN) && c.client_loaded() {
        set_screen(c, Screen::None);
    }
    let dead = c.play.as_ref().is_some_and(|pl| pl.player.is_dead_or_dying());
    // LocalPlayer.isSleeping() (the local player's entity data lives in the simulation)
    let sleeping = c.play.as_ref().is_some_and(|pl| pl.player.is_sleeping());
    if !matches!(c.inventory.screen, Screen::None) || c.chat.screen_text().is_some() {
        if c.chat.in_bed && !sleeping {
            crate::chat::player_woke_up(c);
        }
    } else if dead {
        set_screen(c, Screen::None);
    } else if sleeping {
        crate::chat::open_in_bed(c);
    }
    match &mut c.inventory.screen {
        Screen::Death(d) => {
            d.delay_ticker += 1;
        }
        Screen::Container(_) | Screen::Creative(_) => {
            // AbstractContainerScreen.tick: a dead player's container closes
            if dead {
                on_dead_close(c);
                return;
            }
            container_tick(c);
        }
        _ => {}
    }
}

fn on_dead_close(c: &mut Client) {
    close_container(c);
}

/// `containerTick()`
fn container_tick(c: &mut Client) {
    let instabuild = c.inventory.cont.as_ref().is_some_and(|k| k.player.instabuild);
    match &mut c.inventory.screen {
        Screen::Container(ui) => {
            if matches!(ui.extra, Extra::Beacon(_)) {
                super::stations::beacon_tick(c);
                return;
            }
            let inventory_screen = ui.class == "InventoryScreen";
            // AbstractRecipeBookScreen.containerTick: RecipeBookComponent.tick
            if ui.book.is_some() {
                super::recipe_book::tick(c);
            }
            // InventoryScreen.containerTick: infinite materials -> the creative inventory
            if inventory_screen && instabuild {
                open_creative(c);
            }
        }
        Screen::Creative(_) => {
            // CreativeModeInventoryScreen.containerTick
            if !instabuild {
                if let Some(ui) = ContainerUi::new(c, MenuKind::Inventory, 0, true) {
                    set_screen(c, Screen::Container(Box::new(ui)));
                }
            }
        }
        _ => {}
    }
}

/// `MerchantScreen.postButtonClick()`: `menu.setSelectionHint`, `menu.tryMoveItems`,
/// `ServerboundSelectTradePacket`.
fn post_trade_click(c: &mut Client, item: i32) {
    c.inventory.log_call("merchantSelect", vec![item as i64], vec![]);
    if let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) {
        let (menu, p) = cont.split();
        menu.merchant_set_selection_hint(p, env, item);
        menu.merchant_try_move_items(p, env, item);
        let effects = cont.take_effects();
        for e in effects {
            super::apply_effect(c, e);
        }
    }
    c.send(Serverbound::Play(SP::SelectTrade(sb::SelectTrade { item })));
}

/// The anvil's name box changed by typing: its responder (`onNameChanged`).
fn anvil_box_changed(c: &mut Client) {
    let text = match &c.inventory.screen {
        Screen::Container(ui) => match &ui.extra {
            Extra::Anvil(b) => b.text(),
            _ => return,
        },
        _ => return,
    };
    if let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) {
        let (menu, p) = cont.split();
        menu.anvil_name_changed(p, env, &text);
        let effects = cont.take_effects();
        for e in effects {
            super::apply_effect(c, e);
        }
    }
    sync_anvil_box(c);
}

/// Follow what the menu's slot listener did to the anvil's name box (`setValue`, `setEditable`).
pub(crate) fn sync_anvil_box(c: &mut Client) {
    let Some(state) = c.inventory.cont.as_ref().and_then(|k| k.menu().anvil_box.clone()) else { return };
    if let Screen::Container(ui) = &mut c.inventory.screen {
        if let Extra::Anvil(b) = &mut ui.extra {
            if b.text() != state.value {
                b.set_value(&state.value);
            }
            b.editable = state.editable;
        }
    }
}

/// `ClientPacketListener.handleOpenSignEditor` -> `LocalPlayer.openTextEdit(sign, isFrontText)`.
/// golem keeps no block entities: the sign is the block at `pos`, its text starts empty.
pub(crate) fn open_sign_editor(c: &mut Client, pos: golem_proto::BlockPos, front: bool) {
    let state = c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)).unwrap_or(0);
    let name = golem::data::get(c.v).state_block(state as u32).name;
    if !name.ends_with("_sign") {
        return;
    }
    let hanging = name.ends_with("_hanging_sign");
    let mut ui = SignUi { pos, front, hanging, lines: Default::default(), line: 0, field: Default::default() };
    ui.load_line();
    set_screen(c, Screen::Sign(Box::new(ui)));
}

/// `AbstractSignEditScreen.onDone()`: `setScreen(null)` (whose `removed()` sends the update).
fn sign_done(c: &mut Client) {
    let Screen::Sign(u) = &mut c.inventory.screen else { return };
    let lines: Vec<String> = u.lines.to_vec();
    c.inventory.log_call("signDone", vec![], lines);
    set_screen(c, Screen::None);
}

/// `AbstractSignEditScreen.keyPressed`
fn sign_key(c: &mut Client, key: i32, mods: u32) {
    let v = c.v;
    let Screen::Sign(u) = &mut c.inventory.screen else { return };
    // 26.3 SDL scancodes: up 82, down 81, return 40, keypad enter 88, escape 41
    let (up, down, enter, kp_enter, esc) = if v >= Version::V26_3 { (82, 81, 40, 88, 41) } else { (265, 264, 257, 335, 256) };
    if key == up {
        u.line = (u.line + 3) & 3;
        u.load_line();
    } else if key == down || key == enter || key == kp_enter {
        u.line = (u.line + 1) & 3;
        u.load_line();
    } else if u.edit(|f, m, _| f.key_pressed(m, if v >= Version::V26_3 { super::editbox::sdl_to_glfw(key) } else { key }, super::editbox::glfw_mods(v, mods))) {
    } else if key == esc {
        // Screen.keyPressed: escape -> onClose() -> onDone()
        sign_done(c);
    }
}
