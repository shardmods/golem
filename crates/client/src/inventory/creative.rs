//! `CreativeModeInventoryScreen` and its `ItemPickerMenu`: tabs (`CreativeModeTabs`, dumped from
//! the real game: `golem_menu::creative_tabs`), scrolling, the inventory tab's slot wrappers and
//! destroy slot, and the `AbstractContainerScreen` input logic over all of it
//! (`golem_menu::screen::{ContainerScreen, CreativeBackend}`).
//!
//! The search tab's box is an `EditBox` (50 characters, 80 pixels); `refreshSearchResults` runs
//! the client's search trees (`golem_menu::search`) over the search tab's items: their tooltip
//! lines (en_us, dumped from the real game) and ids, or their item tags for a `#` query.
//!
//! Not modelled: saved hotbars (`HotbarManager`: the hotbar tab shows the empty-hotbar
//! placeholders, whose name component is not reproduced).

use super::screens::Screen;
use super::{apply_outs, click_error};
use crate::client::Client;
use golem_item::{ItemStack, Kind, Value};
use golem_menu::creative_tabs::{self, Tab, TabType};
use golem_menu::screen::{ContainerScreen, CreativeBackend, CreativeScreen, CreativeTab, KeyEv, MouseEv, DESTROY_SLOT};
use golem_menu::{layout, Containers, Env, MenuKind};

const IMAGE_WIDTH: i32 = 195;
const IMAGE_HEIGHT: i32 = 136;

/// One open creative inventory.
#[derive(Clone, Debug)]
pub struct CreativeUi {
    pub serial: u64,
    /// `ItemPickerMenu` and the tab kind (golem-menu's `slotClicked`).
    pub screen: Option<CreativeScreen>,
    pub acs: ContainerScreen,
    pub left: i32,
    pub top: i32,
    /// `CreativeModeTabs.allTabs()` as built for this screen (with or without the operator tab).
    tabs: &'static [Tab],
    /// `ItemPickerMenu.items`
    items: Vec<ItemStack>,
    scroll_offs: f32,
    scrolling: bool,
    ignore_text_input: bool,
    /// `searchBox`
    search: super::editbox::EditBox,
    /// Slot positions of the current `menu.slots`.
    pub(crate) positions: Vec<(i32, i32)>,
}

impl CreativeUi {
    /// `new CreativeModeInventoryScreen(player, enabledFeatures, operatorItemsTab)`.
    pub(crate) fn new(c: &mut Client) -> CreativeUi {
        c.inventory.screen_serial += 1;
        // hasPermissions(player): canUseGameMasterBlocks() && displayOperatorCreativeTab
        let perms = c.interact.permission_level >= 2 && c.inventory.operator_items_tab;
        let tabs = &creative_tabs::tabs(c.v).sets[perms as usize];
        CreativeUi {
            serial: c.inventory.screen_serial,
            screen: None,
            acs: ContainerScreen::new(),
            left: 0,
            top: 0,
            tabs,
            items: Vec::new(),
            scroll_offs: 0.0,
            scrolling: false,
            ignore_text_input: false,
            search: super::editbox::EditBox::with_width(50, 80),
            positions: Vec::new(),
        }
    }
    /// `isInventoryOpen()`: the survival-inventory tab is selected.
    pub fn is_inventory_open(&self) -> bool {
        self.screen.as_ref().is_some_and(|s| s.tab == CreativeTab::Inventory)
    }
    fn tab(&self, name: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.name == name)
    }
    /// The displayed tabs as (name, GUI-coordinate centre), for a controller.
    pub(crate) fn tab_centres(&self) -> Vec<(String, i32, i32)> {
        self.shown().map(|i| (self.tabs[i].name.clone(), self.left + self.tab_x(&self.tabs[i]) + 13, self.top + self.tab_y(&self.tabs[i]) + 16)).collect()
    }
    /// The search box is shown (the search tab is selected).
    pub(crate) fn search_shown(&self, c: &Client) -> bool {
        self.tab(&c.inventory.creative_tab).is_some_and(|i| self.tabs[i].ty == TabType::Search)
    }
    /// `CreativeModeTabs.tabs()`: the displayed tabs.
    fn shown(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.tabs.len()).filter(|&i| self.tabs[i].display)
    }
    fn tab_x(&self, t: &Tab) -> i32 {
        if t.aligned_right {
            IMAGE_WIDTH - 27 * (7 - t.column) + 1
        } else {
            27 * t.column
        }
    }
    fn tab_y(&self, t: &Tab) -> i32 {
        if t.top {
            -32
        } else {
            IMAGE_HEIGHT
        }
    }
    /// `checkTabClicked(tab, xm, ym)`
    fn check_tab_clicked(&self, i: usize, xm: f64, ym: f64) -> bool {
        let t = &self.tabs[i];
        let (x, y) = (self.tab_x(t) as f64, self.tab_y(t) as f64);
        xm >= x && xm <= x + 26.0 && ym >= y && ym <= y + 32.0
    }
    /// `ItemPickerMenu.calculateRowCount()`
    fn row_count(&self) -> i32 {
        (self.items.len() as i32 + 8) / 9 - 5
    }
    /// `getRowIndexForScroll`
    fn row_index(&self, f: f32) -> i32 {
        ((f * self.row_count() as f32) as f64 + 0.5).max(0.0) as i32
    }
    /// `ItemPickerMenu.canScroll()` and the tab's.
    fn can_scroll(&self, selected: usize) -> bool {
        self.tabs[selected].can_scroll && self.items.len() > 45
    }
    fn hovered_slot(&self, b: &CreativeBackend, x: f64, y: f64) -> Option<usize> {
        use golem_menu::screen::Backend;
        (0..b.slot_count()).find(|&i| {
            if !b.is_active(i) {
                return false;
            }
            let Some(&(sx, sy)) = self.positions.get(i) else { return false };
            let (x, y) = (x - self.left as f64, y - self.top as f64);
            x >= (sx - 1) as f64 && x < (sx + 17) as f64 && y >= (sy - 1) as f64 && y < (sy + 17) as f64
        })
    }
}

fn selected(c: &Client) -> usize {
    let Screen::Creative(ui) = &c.inventory.screen else { return 0 };
    ui.tab(&c.inventory.creative_tab).unwrap_or(0)
}

/// `ItemPickerMenu.scrollTo(scrollOffs)`: what the 45 grid slots show.
fn scroll_to(ui: &mut CreativeUi, f: f32) {
    let row = ui.row_index(f) as usize;
    let start = (row * 9).min(ui.items.len());
    let items = ui.items[start..].to_vec();
    if let Some(s) = &mut ui.screen {
        s.set_grid(&items);
    }
}

/// The empty-hotbar placeholder (`selectTab` for the hotbar tab): paper locked in place.
fn hotbar_placeholder(env: &Env) -> ItemStack {
    let paper = env.items.paper;
    let mut s = ItemStack::new(paper, 1);
    s.set(Kind::CreativeSlotLock, Value::Unit, env.version);
    s
}

/// `selectTab(tab)`
fn select_tab(c: &mut Client, idx: usize) {
    let old = selected(c);
    let env = c.inventory.env.as_ref();
    let Screen::Creative(ui) = &mut c.inventory.screen else { return };
    let name = ui.tabs[idx].name.clone();
    let ty = ui.tabs[idx].ty;
    ui.acs.clear_quick_craft();
    ui.items.clear();
    match ty {
        TabType::Hotbar => {
            // HotbarManager: no saved hotbars; each row shows its placeholder.
            if let Some(env) = env {
                for row in 0..9 {
                    for i in 0..9 {
                        ui.items.push(if i == row { hotbar_placeholder(env) } else { ItemStack::EMPTY });
                    }
                }
            }
        }
        TabType::Category => ui.items.extend(ui.tabs[idx].items.iter().cloned()),
        _ => {}
    }
    if let Some(s) = &mut ui.screen {
        s.tab = if ty == TabType::Inventory { CreativeTab::Inventory } else { CreativeTab::Items };
    }
    ui.positions = if ty == TabType::Inventory {
        // SlotWrapper positions over the inventory menu, then the destroy-item slot
        let mut p = Vec::with_capacity(DESTROY_SLOT + 1);
        for i in 0..46i32 {
            p.push(if (5..9).contains(&i) {
                let pos = i - 5;
                (54 + pos / 2 * 54, 6 + pos % 2 * 27)
            } else if i < 5 {
                (-2000, -2000)
            } else if i == 45 {
                (35, 20)
            } else {
                let pos = i - 9;
                (9 + pos % 9 * 18, if i >= 36 { 112 } else { 54 + pos / 9 * 18 })
            });
        }
        p.push((173, 112));
        p
    } else {
        layout::slot_positions(MenuKind::ItemPicker, 0, c.v)
    };
    if ty == TabType::Search {
        if old != idx {
            ui.search.set_value("");
        }
        c.inventory.creative_tab = name;
        refresh_search_results(c);
    } else {
        ui.search.set_value("");
        c.inventory.creative_tab = name;
    }
    if let Screen::Creative(ui) = &mut c.inventory.screen {
        ui.scroll_offs = 0.0;
        scroll_to(ui, 0.0);
    }
}

/// `refreshSearchResults()`: the search tab's items, or what the search trees find for the box's
/// value (`#` searches item tags).
fn refresh_search_results(c: &mut Client) {
    let env = c.inventory.env.as_ref();
    let Screen::Creative(ui) = &mut c.inventory.screen else { return };
    ui.items.clear();
    let Some(search_tab) = ui.tabs.iter().position(|t| t.ty == TabType::Search) else { return };
    let tab = &ui.tabs[search_tab];
    let term = ui.search.text();
    if term.is_empty() {
        ui.items.extend(tab.items.iter().cloned());
    } else if let Some(env) = env {
        let all = creative_tabs::tabs(c.v);
        let item_name = |s: &ItemStack| env.regs.name(golem_item::Reg::ITEM, s.item).unwrap_or("").to_owned();
        let (tree, query) = match term.strip_prefix('#') {
            // SessionSearchTrees.creativeTagSearch: the items' tags
            Some(rest) => {
                let ids = tab.items.iter().map(|s| env.tags.iter().filter_map(|(k, t)| k.strip_prefix("item/").filter(|_| t.ids.contains(&s.item)).map(str::to_owned)).collect()).collect();
                (golem_menu::search::SearchTree::ids(ids), rest.to_owned())
            }
            // creativeNameSearch: tooltip lines (creative flag) and the item id
            None => {
                let names = tab.item_index.iter().map(|&i| all.creative_lines[i].clone()).collect();
                let ids = tab.items.iter().map(|s| vec![item_name(s)]).collect();
                (golem_menu::search::SearchTree::full_text(names, ids), term.clone())
            }
        };
        let found = tree.search(&golem_menu::search::lower(&query));
        ui.items.extend(found.into_iter().map(|i| tab.items[i].clone()));
    }
    ui.scroll_offs = 0.0;
    scroll_to(ui, 0.0);
}

/// `init()`: layout, the selected tab, the `CreativeInventoryListener` (which reports every
/// inventory-menu slot that changed since it last looked).
pub(crate) fn init(c: &mut Client) {
    let w = c.inventory.window;
    let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return };
    // the constructor: player.containerMenu = new ItemPickerMenu(player) (scrollTo(0) empties
    // the shared CONTAINER)
    let mut scr = CreativeScreen { tab: CreativeTab::Items, picker: golem_menu::Menu::new(MenuKind::ItemPicker, 0, &cont.player, env) };
    scr.set_grid(&[]);
    let Screen::Creative(ui) = &mut c.inventory.screen else { return };
    ui.left = (w.gui_width - IMAGE_WIDTH) / 2;
    ui.top = (w.gui_height - IMAGE_HEIGHT) / 2;
    ui.screen = Some(scr);
    // CreativeModeTab tab = selectedTab; selectedTab = getDefaultTab(); selectTab(tab);
    let default = creative_tabs::tabs(c.v).default.clone();
    let want = c.inventory.creative_tab.clone();
    let want = if want.is_empty() { default.clone() } else { want };
    c.inventory.creative_tab = default.clone();
    let idx = ui.tab(&want).or_else(|| ui.tab(&default)).unwrap_or(0);
    select_tab(c, idx);
    // inventoryMenu.addSlotListener(new CreativeInventoryListener(minecraft))
    let (Some(cont), Some(env)) = (c.inventory.cont.as_mut(), c.inventory.env.as_ref()) else { return };
    cont.set_creative_screen(env, true);
    let effects = cont.take_effects();
    for e in effects {
        super::apply_effect(c, e);
    }
    let Screen::Creative(ui) = &c.inventory.screen else { return };
    let sel = selected(c);
    if !ui.tabs[sel].display {
        let d = ui.tab(&default).unwrap_or(0);
        select_tab(c, d);
    }
}

/// `removed()`: the listener is detached.
pub(crate) fn removed(cont: &mut Containers, env: &Env) {
    cont.set_creative_screen(env, false);
}

/// Run `f` over the screen's backend.
fn with_backend<R>(c: &mut Client, f: impl FnOnce(&mut CreativeUi, &mut CreativeBackend, &Env) -> R) -> Option<R> {
    let st = &mut c.inventory;
    let (Screen::Creative(ui), Some(cont), Some(env)) = (&mut st.screen, st.cont.as_mut(), st.env.as_ref()) else { return None };
    let mut scr = ui.screen.take()?;
    let r = {
        let mut b = CreativeBackend { c: cont, s: &mut scr };
        f(ui, &mut b, env)
    };
    ui.screen = Some(scr);
    Some(r)
}

/// `hasClickedOutside(mx, my, leftPos, topPos)` (the selected tab is checked with screen
/// coordinates, as the game does).
fn clicked_outside(ui: &CreativeUi, sel: usize, x: f64, y: f64) -> bool {
    let (l, t) = (ui.left as f64, ui.top as f64);
    let outside = x < l || y < t || x >= l + IMAGE_WIDTH as f64 || y >= t + IMAGE_HEIGHT as f64;
    outside && !ui.check_tab_clicked(sel, x, y)
}

fn inside_scrollbar(ui: &CreativeUi, sel: usize, x: f64, y: f64) -> bool {
    let (xs, ys) = ((ui.left + 175) as f64, (ui.top + 18) as f64);
    x >= xs && y >= ys && x < xs + 14.0 && y < ys + 112.0 && ui.tabs[sel].can_scroll
}

pub(crate) fn mouse_clicked(c: &mut Client, x: f64, y: f64, ev: &MouseEv, double: bool) -> bool {
    let sel = selected(c);
    {
        let Screen::Creative(ui) = &mut c.inventory.screen else { return false };
        if ev.button == 0 {
            let (xm, ym) = (x - ui.left as f64, y - ui.top as f64);
            if ui.shown().any(|i| ui.check_tab_clicked(i, xm, ym)) {
                return true;
            }
            if ui.tabs[sel].ty != TabType::Inventory && inside_scrollbar(ui, sel, x, y) {
                ui.scrolling = ui.can_scroll(sel);
                return true;
            }
        }
        // the search box (a widget, visible on the search tab): EditBox(leftPos + 82, topPos + 6,
        // 80, 9), not bordered (textX = leftPos + 82): a click places the cursor
        if ui.tabs[sel].ty == TabType::Search && ev.button == 0 {
            let (bx, by) = ((ui.left + 82) as f64, (ui.top + 6) as f64);
            if x >= bx && y >= by && x < bx + 80.0 && y < by + 9.0 {
                ui.search.on_click(x.floor() as i32 - (ui.left + 82), ev.shift, double);
                return true;
            }
        }
    }
    let r = with_backend(c, |ui, b, env| {
        let slot = ui.hovered_slot(b, x, y);
        let outside = clicked_outside(ui, sel, x, y);
        ui.acs.mouse_clicked_ev(b, env, slot, outside, ev, double)
    });
    finish(c, r, "mouseClicked");
    true
}

pub(crate) fn mouse_released(c: &mut Client, x: f64, y: f64, ev: &MouseEv) {
    let sel = selected(c);
    if ev.button == 0 {
        let Screen::Creative(ui) = &mut c.inventory.screen else { return };
        ui.scrolling = false;
        let (xm, ym) = (x - ui.left as f64, y - ui.top as f64);
        let hit = ui.shown().find(|&i| ui.check_tab_clicked(i, xm, ym));
        if let Some(t) = hit {
            select_tab(c, t);
            return;
        }
    }
    let r = with_backend(c, |ui, b, env| {
        let slot = ui.hovered_slot(b, x, y);
        let outside = clicked_outside(ui, sel, x, y);
        ui.acs.mouse_released_ev(b, env, slot, outside, ev)
    });
    finish(c, r, "mouseReleased");
}

pub(crate) fn mouse_dragged(c: &mut Client, x: f64, y: f64, _button: i32) {
    if let Screen::Creative(ui) = &mut c.inventory.screen {
        if ui.scrolling {
            let ys = (ui.top + 18) as f32;
            let ys2 = ys + 112.0;
            ui.scroll_offs = ((y as f32 - ys - 7.5) / (ys2 - ys - 15.0)).clamp(0.0, 1.0);
            let f = ui.scroll_offs;
            scroll_to(ui, f);
            return;
        }
    }
    with_backend(c, |ui, b, env| {
        let slot = ui.hovered_slot(b, x, y);
        ui.acs.mouse_dragged_ev(b, env, slot);
    });
}

pub(crate) fn mouse_scrolled(c: &mut Client, sx: f64, sy: f64) {
    // super.mouseScrolled: a bundle under the cursor (AbstractContainerScreen)
    let bundle = with_backend(c, |ui, b, env| {
        use golem_menu::screen::Backend;
        let h = ui.acs.hovered?;
        if h >= b.slot_count() || !b.has_item(h) || !env.item_in("bundles", b.item(h)) {
            return None;
        }
        let shown = golem_menu::screen::bundle_items_to_show(b.item(h), env);
        if shown == 0 {
            return None;
        }
        Some((h, shown))
    })
    .flatten();
    if let Some((_h, _shown)) = bundle {
        c.inventory.mismatch("creative inventory: bundle scroll (not modelled)".into());
        return;
    }
    let sel = selected(c);
    let Screen::Creative(ui) = &mut c.inventory.screen else { return };
    if !ui.can_scroll(sel) {
        return;
    }
    // subtractInputFromScroll
    ui.scroll_offs = (ui.scroll_offs - (sy / ui.row_count() as f64) as f32).clamp(0.0, 1.0);
    let f = ui.scroll_offs;
    scroll_to(ui, f);
    let _ = sx;
}

pub(crate) fn render(c: &mut Client, x: f64, y: f64) {
    let r = with_backend(c, |ui, b, env| {
        let h = ui.hovered_slot(b, x, y);
        ui.acs.render(b, env, h)
    });
    finish(c, r, "render");
}

fn finish(c: &mut Client, r: Option<Result<Vec<golem_menu::screen::Out>, golem_menu::client::ClickError>>, what: &str) {
    match r {
        Some(Ok(outs)) => apply_outs(c, outs),
        Some(Err(e)) => click_error(c, what, e),
        None => {}
    }
}

/// Is this key a digit (`InputConstants.getKey(event).getNumericKeyValue()`)?
fn numeric(c: &Client, key: i32) -> bool {
    if c.v >= golem_proto::Version::V26_3 {
        (30..=39).contains(&key)
    } else {
        (48..=57).contains(&key)
    }
}

/// `CreativeModeInventoryScreen.keyPressed`
pub(crate) fn key_pressed(c: &mut Client, key: i32, mods: u32, mappings: &[String]) -> bool {
    let esc = if c.v >= golem_proto::Version::V26_3 { key == 41 } else { key == 256 };
    let has = |n: &str| mappings.iter().any(|m| m == n);
    let k = KeyEv {
        inventory: has("key.inventory"),
        pick_item: has("key.pickItem"),
        drop: has("key.drop"),
        swap_offhand: has("key.swapOffhand"),
        hotbar: std::array::from_fn(|i| mappings.iter().any(|s| s.strip_prefix("key.hotbar.").and_then(|n| n.parse::<usize>().ok()) == Some(i + 1))),
        ctrl: if c.v >= golem_proto::Version::V26_3 { mods & 0xc0 != 0 } else { mods & 2 != 0 },
    };
    let sel = selected(c);
    let Screen::Creative(ui) = &mut c.inventory.screen else { return false };
    ui.ignore_text_input = false;
    if ui.tabs[sel].ty != TabType::Search {
        if has("key.chat") {
            ui.ignore_text_input = true;
            if let Some(s) = ui.tab("search") {
                select_tab(c, s);
            }
            return true;
        }
    } else {
        // the hovered creative slot must hold something for a hotbar key to swap
        // doQuickSwap = !isCreativeSlot(hoveredSlot) || hoveredSlot.hasItem()
        let hovered_ok = with_backend(c, |ui, b, _| {
            use golem_menu::screen::Backend;
            match ui.acs.hovered {
                Some(h) if b.s.tab == CreativeTab::Items && h < 45 => b.has_item(h),
                _ => true,
            }
        })
        .unwrap_or(true);
        if hovered_ok && numeric(c, key) {
            let r = with_backend(c, |ui, b, env| {
                let mut out = Vec::new();
                ui.acs.check_hotbar_key_pressed(b, env, &k, &mut out).map(|done| (done, out))
            });
            match r {
                Some(Ok((true, outs))) => {
                    apply_outs(c, outs);
                    if let Screen::Creative(ui) = &mut c.inventory.screen {
                        ui.ignore_text_input = true;
                    }
                    return true;
                }
                Some(Ok((false, outs))) => apply_outs(c, outs),
                Some(Err(e)) => click_error(c, "keyPressed", e),
                None => {}
            }
        }
        // searchBox.keyPressed (refreshing the results when the value changed); the focused box
        // takes every other key but escape
        if !esc {
            let k = if c.v >= golem_proto::Version::V26_3 { super::editbox::sdl_to_glfw(key) } else { key };
            let changed = match &mut c.inventory.screen {
                Screen::Creative(ui) => ui.search.key_pressed(k, super::editbox::glfw_mods(c.v, mods)).1,
                _ => false,
            };
            if changed {
                refresh_search_results(c);
            }
            return true;
        }
    }
    // AbstractContainerScreen.keyPressed: escape and the inventory key close
    if esc {
        on_close(c);
        return true;
    }
    let r = with_backend(c, |ui, b, env| ui.acs.key_pressed_ev(b, env, &k));
    match r {
        Some(Ok((close, outs))) => {
            apply_outs(c, outs);
            if close {
                on_close(c);
                return true;
            }
            false
        }
        Some(Err(e)) => {
            click_error(c, "keyPressed", e);
            false
        }
        None => false,
    }
}

/// `slotClicked` on a creative slot: `searchBox.moveCursorToEnd(false); searchBox.setHighlightPos(0)`.
pub(crate) fn search_select_all(c: &mut Client) {
    if let Screen::Creative(ui) = &mut c.inventory.screen {
        ui.search.select_all();
    }
}

/// `keyReleased`: `ignoreTextInput = false`.
pub(crate) fn key_released(c: &mut Client) {
    if let Screen::Creative(ui) = &mut c.inventory.screen {
        ui.ignore_text_input = false;
    }
}

/// `charTyped`: only the search tab's box takes text; a changed value refreshes the results.
pub(crate) fn char_typed(c: &mut Client, cp: u32) {
    let sel = selected(c);
    let Screen::Creative(ui) = &mut c.inventory.screen else { return };
    if ui.ignore_text_input || ui.tabs[sel].ty != TabType::Search {
        return;
    }
    if ui.search.char_typed(cp).1 {
        refresh_search_results(c);
    }
}

/// `onClose()`: `player.closeContainer()`, `onStopHovering`, `setScreen(null)`.
pub(crate) fn on_close(c: &mut Client) {
    let outs = with_backend(c, |ui, b, env| ui.acs.on_close(b, env).unwrap_or_default()).unwrap_or_default();
    super::screens::close_container(c);
    apply_outs(c, outs);
}

/// The creative menu as the tape's State record sees it (`player.containerMenu` is the
/// `ItemPickerMenu`): its slots' contents hash.
pub(crate) fn container_hash(ui: &CreativeUi, cont: &Containers, v: golem_proto::Version) -> u64 {
    let Some(scr) = &ui.screen else { return super::FNV_OFFSET };
    let mut h = super::FNV_OFFSET;
    for i in 0..scr.slot_count() {
        let s = if scr.tab == CreativeTab::Inventory {
            if i == DESTROY_SLOT {
                &scr.picker.conts[0].items[0]
            } else {
                cont.inventory_menu.item(&cont.player, i)
            }
        } else {
            scr.picker.item(&cont.player, i)
        };
        h = super::stack_hash(h, s, v);
    }
    h
}
