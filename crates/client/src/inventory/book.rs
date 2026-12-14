//! `BookEditScreen` and `BookSignScreen`: a writable book's pages, the page buttons, Done
//! (`ServerboundEditBookPacket` without a title) and signing (with a title).
//!
//! The page editor is a `MultiLineEditBox` over a `MultilineTextField` (character limit 1024, 14
//! lines of 114 pixels, wrapped with the default font's metrics from `golem_menu::font`): an edit
//! whose result would wrap to more than 14 lines is rejected; up/down/home/end follow the wrapped
//! lines; a click inside the page places the cursor (`seekCursorToPoint`), a double click selects
//! a word, a drag selects up to the cursor.

use super::editbox::{key, sdl_to_glfw, EditBox};
use super::screens::{set_screen, Screen};
use crate::client::Client;
use golem_item::{Kind, Value};
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::types::Hand;
use golem_proto::{Serverbound, Version};

pub const EDIT: &str = "net.minecraft.client.gui.screens.inventory.BookEditScreen";
pub const SIGN: &str = "net.minecraft.client.gui.screens.inventory.BookSignScreen";

#[derive(Clone, Debug)]
pub struct BookUi {
    pub hand: Hand,
    pub pages: Vec<String>,
    pub current: usize,
    /// The page's `MultiLineEditBox`.
    page: MultilineTextField,
    /// `BookSignScreen` is showing: its title box (max 15).
    pub signing: Option<EditBox>,
    /// `BookSignScreen.titleValue` kept across Cancel.
    title_value: String,
    pub serial: u64,
    /// The page is the focused widget and a left-button drag on it is running
    /// (`ContainerEventHandler.isDragging`).
    page_drag: bool,
}

impl BookUi {
    pub fn class(&self) -> &'static str {
        if self.signing.is_some() {
            SIGN
        } else {
            EDIT
        }
    }
    fn store_page(&mut self) {
        self.pages[self.current] = self.page.text();
    }
    /// An edit of the page; the value listener stores it in `pages`.
    fn edit_page<R>(&mut self, f: impl FnOnce(&mut MultilineTextField) -> R) -> R {
        let r = f(&mut self.page);
        self.store_page();
        r
    }
    /// `updatePageContent`: `page.setValue(pages[currentPage], true)`.
    fn load_page(&mut self) {
        let t = self.pages[self.current].clone();
        self.page.set_value(&t, true);
    }
}

/// `Character.isWhitespace`
fn is_whitespace(c: u16) -> bool {
    matches!(c, 0x09..=0x0d | 0x1c..=0x1f | 0x20 | 0x1680 | 0x2000..=0x2006 | 0x2008..=0x200a | 0x2028 | 0x2029 | 0x205f | 0x3000)
}

/// `MultilineTextField` (UTF-16 code units; the cursor moves by unit, not by code point).
#[derive(Clone, Debug)]
pub struct MultilineTextField {
    value: Vec<u16>,
    cursor: usize,
    select_cursor: usize,
    selecting: bool,
    character_limit: usize,
    line_limit: usize,
    width: i32,
    /// `displayLines`
    lines: Vec<(usize, usize)>,
}

impl MultilineTextField {
    /// `new MultilineTextField(font, width)` with `setCharacterLimit` / `setLineLimit`.
    pub fn new(width: i32, character_limit: usize, line_limit: usize) -> MultilineTextField {
        let mut f = MultilineTextField { value: Vec::new(), cursor: 0, select_cursor: 0, selecting: false, character_limit, line_limit, width, lines: Vec::new() };
        f.reflow();
        f
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.value)
    }
    /// `reflowDisplayLines()`
    fn reflow(&mut self) {
        self.lines.clear();
        if self.value.is_empty() {
            self.lines.push((0, 0));
        } else {
            self.lines = golem_menu::font::split_lines(&self.value, self.width);
            if self.value.last() == Some(&(b'\n' as u16)) {
                self.lines.push((self.value.len(), self.value.len()));
            }
        }
    }
    /// `overflowsLineLimit(newValue)`
    fn overflows(&self, v: &[u16]) -> bool {
        self.line_limit != usize::MAX && golem_menu::font::split_lines(v, self.width).len() + golem_menu::font::ends_with_new_line(v) as usize > self.line_limit
    }
    /// `setValue(value, allowOverflowLineLimit)`
    pub fn set_value(&mut self, value: &str, allow_overflow: bool) {
        let v: Vec<u16> = value.encode_utf16().collect();
        let v = v[..v.len().min(self.character_limit)].to_vec();
        if allow_overflow || !self.overflows(&v) {
            self.value = v;
            self.cursor = self.value.len();
            self.select_cursor = self.cursor;
            self.reflow();
        }
    }
    fn selected(&self) -> (usize, usize) {
        (self.select_cursor.min(self.cursor), self.select_cursor.max(self.cursor))
    }
    /// `insertText(input)` (`StringUtil.filterText(input, true)`, truncated to the room left)
    pub fn insert_text(&mut self, input: &[u16]) {
        if input.is_empty() && self.select_cursor == self.cursor {
            return;
        }
        let mut text: Vec<u16> = input.iter().copied().filter(|&c| c == b'\n' as u16 || super::editbox::is_allowed_chat_character(c as u32)).collect();
        let room = self.character_limit.saturating_sub(self.value.len());
        text.truncate(room);
        let (a, b) = self.selected();
        let mut new = self.value[..a].to_vec();
        new.extend_from_slice(&text);
        new.extend_from_slice(&self.value[b..]);
        if !self.overflows(&new) {
            self.value = new;
            self.cursor = a + text.len();
            self.select_cursor = self.cursor;
            self.reflow();
        }
    }
    /// `deleteText(dir)`
    fn delete_text(&mut self, dir: isize) {
        if self.select_cursor == self.cursor {
            self.select_cursor = (self.cursor as isize + dir).clamp(0, self.value.len() as isize) as usize;
        }
        self.insert_text(&[]);
    }
    /// `seekCursor(ABSOLUTE, pos)`
    fn seek(&mut self, pos: isize) {
        self.cursor = pos.clamp(0, self.value.len() as isize) as usize;
        if !self.selecting {
            self.select_cursor = self.cursor;
        }
    }
    fn line_at_cursor(&self) -> Option<usize> {
        self.lines.iter().position(|&(b, e)| self.cursor >= b && self.cursor <= e)
    }
    /// `getCursorLineView(offset)`
    fn cursor_line(&self, offset: isize) -> (usize, usize) {
        match self.line_at_cursor() {
            Some(i) => self.lines[(i as isize + offset).clamp(0, self.lines.len() as isize - 1) as usize],
            None => *self.lines.last().unwrap_or(&(0, 0)),
        }
    }
    /// `seekCursorLine(offset)`
    fn seek_line(&mut self, offset: isize) {
        if offset != 0 {
            let (b, _) = self.cursor_line(0);
            let left = golem_menu::font::width(&self.value[b..self.cursor]) + 2;
            let (nb, ne) = self.cursor_line(offset);
            let col = golem_menu::font::plain_index_at_width(&self.value[nb..ne], left);
            self.seek((nb + col) as isize);
        }
    }
    fn word_end(&self, from: usize) -> usize {
        let mut e = from;
        while e < self.value.len() && !is_whitespace(self.value[e]) {
            e += 1;
        }
        e
    }
    /// `seekCursorToPoint(x, y)` (relative to the text area)
    fn seek_to_point(&mut self, x: f64, y: f64) {
        let left = x.floor() as i32;
        let top = (y / 9.0).floor() as i32;
        let (b, e) = self.lines[top.clamp(0, self.lines.len() as i32 - 1) as usize];
        let col = golem_menu::font::plain_index_at_width(&self.value[b..e], left);
        self.seek((b + col) as isize);
    }
    /// `MultiLineEditBox.onDrag(event)`: select up to the point, then `setSelecting(shift)`.
    pub fn on_drag(&mut self, x: f64, y: f64, shift: bool) {
        self.selecting = true;
        self.seek_to_point(x, y);
        self.selecting = shift;
    }
    /// `MultiLineEditBox.onClick(event, doubleClick)`: `x`/`y` relative to the text area.
    pub fn on_click(&mut self, x: f64, y: f64, shift: bool, double: bool) {
        if double {
            // selectWordAtCursor
            let b = self.previous_word();
            let e = if self.value.is_empty() { 0 } else { self.word_end(b) };
            self.seek(b as isize);
            self.selecting = true;
            self.seek(e as isize);
        } else {
            self.selecting = shift;
            self.seek_to_point(x, y);
        }
    }
    /// `getPreviousWord().beginIndex`
    fn previous_word(&self) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let mut p = self.cursor.min(self.value.len() - 1);
        while p > 0 && is_whitespace(self.value[p - 1]) {
            p -= 1;
        }
        while p > 0 && !is_whitespace(self.value[p - 1]) {
            p -= 1;
        }
        p
    }
    /// `getNextWord().beginIndex`
    fn next_word(&self) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let mut p = self.cursor.min(self.value.len() - 1);
        while p < self.value.len() && !is_whitespace(self.value[p]) {
            p += 1;
        }
        while p < self.value.len() && is_whitespace(self.value[p]) {
            p += 1;
        }
        p
    }
    /// `keyPressed(event)` with a GLFW key code; the clipboard is not modelled.
    pub fn key_pressed(&mut self, k: i32, mods: u32) -> bool {
        let ctrl = mods & key::CONTROL != 0;
        let shift = mods & key::SHIFT != 0;
        let alt = mods & key::ALT != 0;
        self.selecting = shift;
        let shortcut = ctrl && !shift && !alt;
        if shortcut && k == key::A {
            self.cursor = self.value.len();
            self.select_cursor = 0;
            return true;
        }
        if shortcut && (k == key::C || k == key::V) {
            return true;
        }
        if shortcut && k == key::X {
            self.insert_text(&[]);
            return true;
        }
        match k {
            257 | 335 => self.insert_text(&[b'\n' as u16]),
            key::BACKSPACE => {
                if ctrl {
                    let d = self.previous_word() as isize - self.cursor as isize;
                    self.delete_text(d);
                } else {
                    self.delete_text(-1);
                }
            }
            key::DELETE => {
                if ctrl {
                    let d = self.next_word() as isize - self.cursor as isize;
                    self.delete_text(d);
                } else {
                    self.delete_text(1);
                }
            }
            key::RIGHT => {
                let p = if ctrl { self.next_word() as isize } else { self.cursor as isize + 1 };
                self.seek(p);
            }
            key::LEFT => {
                let p = if ctrl { self.previous_word() as isize } else { self.cursor as isize - 1 };
                self.seek(p);
            }
            264 => {
                if !ctrl {
                    self.seek_line(1);
                }
            }
            265 => {
                if !ctrl {
                    self.seek_line(-1);
                }
            }
            266 => self.seek(0),
            267 => self.seek(self.value.len() as isize),
            key::HOME => {
                let p = if ctrl { 0 } else { self.cursor_line(0).0 };
                self.seek(p as isize);
            }
            key::END => {
                let p = if ctrl { self.value.len() } else { self.cursor_line(0).1 };
                self.seek(p as isize);
            }
            _ => return false,
        }
        true
    }
    /// `MultiLineEditBox.charTyped`
    pub fn char_typed(&mut self, cp: u32) {
        if super::editbox::is_allowed_chat_character(cp) {
            let mut buf = [0u16; 2];
            if let Some(ch) = char::from_u32(cp) {
                let s = ch.encode_utf16(&mut buf).to_vec();
                self.insert_text(&s);
            }
        }
    }
}

/// `LocalPlayer.openItemGui(stack, hand)` for a writable book. Interact reports the use as the
/// screen class; `startUseItem` tries the main hand first and a writable book's `use` always
/// succeeds, so the hand is the first one holding a writable book.
pub(crate) fn open_from_use(c: &mut Client) {
    let v = c.v;
    let hand = if c.inventory.held(Hand::MainHand).has(Kind::WritableBookContent, v) { Hand::MainHand } else { Hand::OffHand };
    let pages: Vec<String> = match c.inventory.held(hand).get(Kind::WritableBookContent, v) {
        Some(Value::WritableBook(w)) => w.pages.iter().map(|p| p.raw.clone()).collect(),
        _ => return,
    };
    let mut pages = pages;
    if pages.is_empty() {
        pages.push(String::new());
    }
    c.inventory.screen_serial += 1;
    let mut ui = BookUi { hand, pages, current: 0, page: MultilineTextField::new(114, 1024, 126 / 9), signing: None, title_value: String::new(), serial: c.inventory.screen_serial, page_drag: false };
    ui.load_page();
    set_screen(c, Screen::Book(Box::new(ui)));
}

fn slot_of(c: &Client, hand: Hand) -> i32 {
    match hand {
        Hand::MainHand => c.inventory.selected_slot(),
        Hand::OffHand => 40,
    }
}

/// `BookEditScreen.saveChanges` (after Done's `setScreen(null)`): trailing empty pages go, the
/// local copy of the book is updated, `ServerboundEditBookPacket(slot, pages, empty)`.
fn save(c: &mut Client, hand: Hand, mut pages: Vec<String>) {
    while pages.last().is_some_and(|p| p.is_empty()) {
        pages.pop();
    }
    c.inventory.log_call("bookSave", vec![], vec![]);
    set_local_copy(c, hand, &pages);
    let slot = slot_of(c, hand);
    c.send(Serverbound::Play(SP::EditBook(sb::EditBook { slot, pages, title: None })));
}

/// `updateLocalCopy`: the held book gets the new `WritableBookContent`.
fn set_local_copy(c: &mut Client, hand: Hand, pages: &[String]) {
    let v = c.v;
    let mut stack = c.inventory.held(hand).clone();
    let content = golem_item::types::WritableBookContent { pages: pages.iter().map(|p| golem_item::types::Filterable { raw: p.clone(), filtered: None }).collect() };
    stack.set(Kind::WritableBookContent, Value::WritableBook(content), v);
    c.inventory.set_held(hand, stack);
}

/// `BookSignScreen.saveChanges`: `ServerboundEditBookPacket(slot, pages, title.trim())`.
fn sign(c: &mut Client, hand: Hand, pages: Vec<String>, title: String) {
    c.inventory.log_call("bookSign", vec![], vec![]);
    let slot = slot_of(c, hand);
    c.send(Serverbound::Play(SP::EditBook(sb::EditBook { slot, pages, title: Some(title.trim().to_owned()) })));
}

/// Closes the book screens; returns (hand, pages, title box text).
fn take(c: &mut Client) -> Option<(Hand, Vec<String>, String)> {
    let Screen::Book(b) = &mut c.inventory.screen else { return None };
    if b.signing.is_none() {
        b.store_page();
    }
    let out = (b.hand, b.pages.clone(), b.signing.as_ref().map(|t| t.text()).unwrap_or_default());
    set_screen(c, Screen::None);
    Some(out)
}

enum Act {
    None,
    Swallow,
    SignAndClose,
    Cancel,
    Back,
    Forward,
    OpenSign,
    Done,
}

fn is_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

fn rect(x: f64, y: f64, rx: i32, ry: i32, w: i32, h: i32) -> bool {
    x >= rx as f64 && y >= ry as f64 && x < (rx + w) as f64 && y < (ry + h) as f64
}

/// `mouseClicked`: the screens' buttons.
pub(crate) fn mouse_clicked(c: &mut Client, x: f64, y: f64, button: i32, shift: bool, double: bool) -> bool {
    let w = c.inventory.window;
    // the page (MultiLineEditBox at (width - 114) / 2 - 8, 28, 122x134, inner padding 4; added
    // before the page buttons, so it takes the clicks where they overlap)
    if let Screen::Book(b) = &mut c.inventory.screen {
        let px = (w.gui_width - 114) / 2 - 8;
        if b.signing.is_none() && button == 0 && rect(x, y, px, 28, 122, 134) {
            b.page.on_click(x - px as f64 - 4.0, y - 28.0 - 4.0, shift, double);
            b.page_drag = true;
            return true;
        }
        // any other click moves the focus away from the page
        b.page_drag = false;
    }
    let Screen::Book(b) = &c.inventory.screen else { return false };
    let mid = w.gui_width / 2;
    let left = (w.gui_width - 192) / 2;
    let act = if let Some(t) = &b.signing {
        if rect(x, y, mid - 100, 196, 98, 20) && !is_blank(&t.text()) {
            Act::SignAndClose
        } else if rect(x, y, mid + 2, 196, 98, 20) {
            Act::Cancel
        } else {
            Act::None
        }
    } else if b.current > 0 && rect(x, y, left + 43, 2 + 157, 23, 13) {
        Act::Back
    } else if rect(x, y, left + 116, 2 + 157, 23, 13) {
        Act::Forward
    } else if rect(x, y, mid - 98 - 2, 196, 98, 20) {
        Act::OpenSign
    } else if rect(x, y, mid + 2, 196, 98, 20) {
        Act::Done
    } else {
        Act::None
    };
    let act = if button != 0 && !matches!(act, Act::None) { Act::Swallow } else { act };
    match act {
        Act::None => return false,
        Act::Swallow => {}
        Act::SignAndClose => {
            if let Some((hand, pages, title)) = take(c) {
                sign(c, hand, pages, title);
            }
        }
        Act::Done => {
            if let Some((hand, pages, _)) = take(c) {
                save(c, hand, pages);
            }
        }
        Act::Back => page_back(c),
        Act::Forward => page_forward(c),
        Act::Cancel | Act::OpenSign => {
            if let Screen::Book(b) = &mut c.inventory.screen {
                if let Some(t) = b.signing.take() {
                    b.title_value = t.text();
                } else {
                    b.store_page();
                    let mut t = EditBox::new(15);
                    t.set_value(&b.title_value.clone());
                    b.signing = Some(t);
                }
            }
            let ui = std::mem::take(&mut c.inventory.screen);
            set_screen(c, ui);
        }
    }
    true
}

fn page_back(c: &mut Client) {
    let Screen::Book(b) = &mut c.inventory.screen else { return };
    b.store_page();
    if b.current > 0 {
        b.current -= 1;
        b.load_page();
    }
}

fn page_forward(c: &mut Client) {
    let Screen::Book(b) = &mut c.inventory.screen else { return };
    b.store_page();
    if b.current + 1 < b.pages.len() {
        b.current += 1;
    } else {
        if b.pages.len() < 100 {
            b.pages.push(String::new());
        }
        if b.current + 1 < b.pages.len() {
            b.current += 1;
        }
    }
    b.load_page();
}

/// `keyPressed` (GLFW numbering; 26.3 SDL scancodes are mapped first).
pub(crate) fn key_pressed(c: &mut Client, k: i32, mods: u32) -> bool {
    let v = c.v;
    let k = if v >= Version::V26_3 { sdl_to_glfw(k) } else { k };
    let mods = super::editbox::glfw_mods(v, mods);
    let Screen::Book(b) = &mut c.inventory.screen else { return false };
    if let Some(t) = &mut b.signing {
        // titleBox focused: Enter with a title signs and closes
        if (k == 257 || k == 335) && !t.text().is_empty() {
            if let Some((hand, pages, title)) = take(c) {
                sign(c, hand, pages, title);
            }
            return true;
        }
        if t.key_pressed(k, mods).0 {
            return true;
        }
        if k == 256 {
            set_screen(c, Screen::None);
            return true;
        }
        return false;
    }
    match k {
        266 => {
            page_back(c);
            true
        }
        267 => {
            page_forward(c);
            true
        }
        257 | 335 => {
            // MultiLineEditBox: Enter inserts a line break
            b.edit_page(|p| p.insert_text(&[b'\n' as u16]));
            true
        }
        256 => {
            // Screen.keyPressed: escape -> onClose (no save)
            set_screen(c, Screen::None);
            true
        }
        _ => {
            let handled = b.edit_page(|p| p.key_pressed(k, mods));
            if !handled && (k == key::BACKSPACE || k == key::DELETE) {
                return true;
            }
            handled
        }
    }
}

/// `charTyped`: into the focused box.
pub(crate) fn char_typed(c: &mut Client, cp: u32) {
    let Screen::Book(b) = &mut c.inventory.screen else { return };
    match &mut b.signing {
        Some(t) => {
            t.char_typed(cp);
        }
        None => {
            b.edit_page(|p| p.char_typed(cp));
        }
    }
}


// ───────────────────────────── LecternScreen ─────────────────────────────

pub const LECTERN: &str = "net.minecraft.client.gui.screens.inventory.LecternScreen";

/// `LecternScreen` (a `BookViewScreen` over the lectern's menu): the page shown follows the menu's
/// data slot; the buttons send `ServerboundContainerButtonClickPacket`s (1 back, 2 forward,
/// 3 take the book).
#[derive(Clone, Debug, Default)]
pub struct LecternUi {
    pub current: i32,
    pub serial: u64,
}

/// `BookViewScreen.BookAccess.fromItem(menu.getBook()).getPageCount()`
pub(crate) fn lectern_pages(c: &Client) -> i32 {
    let v = c.v;
    let Some(k) = c.inventory.cont.as_ref() else { return 0 };
    let m = k.menu();
    if m.slots.is_empty() {
        return 0;
    }
    match m.item(&k.player, 0).get(Kind::WrittenBookContent, v).or_else(|| m.item(&k.player, 0).get(Kind::WritableBookContent, v)) {
        Some(Value::WrittenBook(w)) => w.pages.len() as i32,
        Some(Value::WritableBook(w)) => w.pages.len() as i32,
        _ => 0,
    }
}

/// The listener's `pageChanged` / `bookChanged`: `setPage(menu.getPage())`, clamped.
pub(crate) fn lectern_sync(c: &mut Client) {
    let n = lectern_pages(c);
    let page = c.inventory.cont.as_ref().map(|k| k.menu().data.first().copied().unwrap_or(0)).unwrap_or(0);
    if let Screen::Lectern(l) = &mut c.inventory.screen {
        l.current = page.clamp(0, (n - 1).max(0));
    }
}

fn lectern_button(c: &mut Client, id: i32) {
    let cid = c.inventory.container_id();
    super::send_button_click(c, cid, id);
}

pub(crate) fn lectern_clicked(c: &mut Client, x: f64, y: f64, button: i32) -> bool {
    let w = c.inventory.window;
    let Screen::Lectern(l) = &c.inventory.screen else { return false };
    let n = lectern_pages(c);
    let (left, mid) = ((w.gui_width - 192) / 2, w.gui_width / 2);
    let may_build = c.inventory.cont.as_ref().is_some_and(|k| k.player.may_build);
    let cur = l.current;
    // forward (visible before the last page), back (after the first)
    let act = if cur < n - 1 && rect(x, y, left + 116, 2 + 157, 23, 13) {
        Some(2)
    } else if cur > 0 && rect(x, y, left + 43, 2 + 157, 23, 13) {
        Some(1)
    } else if may_build && rect(x, y, mid - 100, 196, 98, 20) {
        Some(0)
    } else if may_build && rect(x, y, mid + 2, 196, 98, 20) {
        Some(3)
    } else if !may_build && rect(x, y, mid - 100, 196, 200, 20) {
        Some(0)
    } else {
        None
    };
    let Some(id) = act else { return false };
    if button == 0 {
        match id {
            0 => super::screens::close_container(c),
            id => lectern_button(c, id),
        }
    }
    true
}

pub(crate) fn lectern_key(c: &mut Client, k: i32) -> bool {
    let k = if c.v >= Version::V26_3 { sdl_to_glfw(k) } else { k };
    let Screen::Lectern(l) = &c.inventory.screen else { return false };
    let (cur, n) = (l.current, lectern_pages(c));
    match k {
        // escape -> onClose: closeContainer
        256 => {
            super::screens::close_container(c);
            true
        }
        266 => {
            if cur > 0 {
                lectern_button(c, 1);
            }
            true
        }
        267 => {
            if cur < n - 1 {
                lectern_button(c, 2);
            }
            true
        }
        _ => false,
    }
}

/// `Screen.mouseDragged`: the focused page, while a left-button drag on it runs.
pub(crate) fn mouse_dragged(c: &mut Client, x: f64, y: f64, button: i32, shift: bool) {
    let w = c.inventory.window;
    let Screen::Book(b) = &mut c.inventory.screen else { return };
    if b.page_drag && b.signing.is_none() && button == 0 {
        let px = (w.gui_width - 114) / 2 - 8;
        b.page.on_drag(x - px as f64 - 4.0, y - 28.0 - 4.0, shift);
    }
}

/// `Screen.mouseReleased`: a left-button release ends the drag.
pub(crate) fn mouse_released(c: &mut Client, button: i32) {
    if let Screen::Book(b) = &mut c.inventory.screen {
        if button == 0 {
            b.page_drag = false;
        }
    }
}
