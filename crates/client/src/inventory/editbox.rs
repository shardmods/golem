//! `EditBox` (single line) for the GUI text fields of this module: the anvil's name box and the
//! sign/book editors. Values are UTF-16 code units, as `String` positions are in Java.

/// `StringUtil.isAllowedChatCharacter`
pub fn is_allowed_chat_character(ch: u32) -> bool {
    ch != 167 && ch >= 32 && ch != 127
}

/// GLFW key codes (`KeyEvent.key()` up to 26.2; 26.3 events are mapped to these first).
pub mod key {
    pub const BACKSPACE: i32 = 259;
    pub const DELETE: i32 = 261;
    pub const RIGHT: i32 = 262;
    pub const LEFT: i32 = 263;
    pub const HOME: i32 = 268;
    pub const END: i32 = 269;
    pub const A: i32 = 65;
    pub const C: i32 = 67;
    pub const V: i32 = 86;
    pub const X: i32 = 88;
    pub const SHIFT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const ALT: u32 = 4;
}

#[derive(Clone, Debug)]
pub struct EditBox {
    pub value: Vec<u16>,
    pub cursor: usize,
    pub highlight: usize,
    pub max_length: usize,
    /// `isEditable`
    pub editable: bool,
    /// `displayPos`: the first code unit shown (scrolled by `scrollTo` with the default font)
    pub display_pos: usize,
    /// `getInnerWidth()`
    pub inner_width: i32,
}

fn is_high_surrogate(c: u16) -> bool {
    (0xd800..0xdc00).contains(&c)
}
fn is_low_surrogate(c: u16) -> bool {
    (0xdc00..0xe000).contains(&c)
}

impl EditBox {
    pub fn new(max_length: usize) -> EditBox {
        EditBox { value: Vec::new(), cursor: 0, highlight: 0, max_length, editable: true, display_pos: 0, inner_width: i32::MAX / 2 }
    }
    /// A box `inner_width` pixels wide inside (`width`, or `width - 8` when bordered).
    pub fn with_width(max_length: usize, inner_width: i32) -> EditBox {
        EditBox { inner_width, ..EditBox::new(max_length) }
    }
    /// `scrollTo(pos)`
    fn scroll_to(&mut self, pos: usize) {
        use golem_menu::font;
        let len = self.value.len();
        self.display_pos = self.display_pos.min(len);
        let shown = font::plain_index_at_width(&self.value[self.display_pos..], self.inner_width);
        let last = shown + self.display_pos;
        let mut d = self.display_pos as isize;
        if pos == self.display_pos {
            d -= (len - font::plain_tail_start(&self.value, self.inner_width)) as isize;
        }
        if pos > last {
            d += (pos - last) as isize;
        } else if pos as isize <= d {
            d = pos as isize;
        }
        self.display_pos = d.clamp(0, len as isize) as usize;
    }
    /// `setCursorPosition(pos)`
    fn set_cursor_position(&mut self, pos: usize) {
        self.cursor = pos.min(self.value.len());
        self.scroll_to(self.cursor);
    }
    /// `setHighlightPos(pos)`
    fn set_highlight_pos(&mut self, pos: usize) {
        self.highlight = pos.min(self.value.len());
        self.scroll_to(self.highlight);
    }
    /// `findClickedPositionInText(event)`: `local_x` is `floor(x) - textX`.
    pub fn clicked_position(&self, local_x: i32) -> usize {
        let p = local_x.min(self.inner_width);
        self.display_pos + golem_menu::font::plain_index_at_width(&self.value[self.display_pos..], p)
    }
    /// `onClick(event, doubleClick)`
    pub fn on_click(&mut self, local_x: i32, shift: bool, double: bool) {
        let pos = self.clicked_position(local_x);
        if double {
            // selectWord
            let start = self.word_position_from(-1, pos);
            let end = self.word_position_from(1, pos);
            self.move_cursor_to(start, false);
            self.move_cursor_to(end, true);
        } else {
            self.move_cursor_to(pos, shift);
        }
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.value)
    }
    /// `setValue(value)` (the responder always runs).
    pub fn set_value(&mut self, value: &str) {
        let v: Vec<u16> = value.encode_utf16().collect();
        self.value = v[..v.len().min(self.max_length)].to_vec();
        // moveCursorToEnd(false); setHighlightPos(cursorPos)
        self.move_cursor_to(self.value.len(), false);
        self.set_highlight_pos(self.cursor);
    }
    /// `insertText(input)`; returns whether the responder ran.
    pub fn insert_text(&mut self, input: &[u16]) -> bool {
        let start = self.cursor.min(self.highlight);
        let end = self.cursor.max(self.highlight);
        let max_insertion = self.max_length as isize - self.value.len() as isize + (end - start) as isize;
        if max_insertion <= 0 {
            return false;
        }
        let mut max_insertion = max_insertion as usize;
        let mut text: Vec<u16> = input.iter().copied().filter(|&c| is_allowed_chat_character(c as u32)).collect();
        if max_insertion < text.len() {
            if is_high_surrogate(text[max_insertion - 1]) {
                max_insertion -= 1;
            }
            text.truncate(max_insertion);
        }
        let n = text.len();
        self.value.splice(start..end, text);
        self.set_cursor_position(start + n);
        self.set_highlight_pos(self.cursor);
        true
    }
    /// `charTyped`: (handled, responder ran). `can_consume`: `canConsumeInput()`.
    pub fn char_typed(&mut self, cp: u32) -> (bool, bool) {
        if !is_allowed_chat_character(cp) {
            return (false, false);
        }
        if !self.editable {
            return (true, false);
        }
        let mut buf = [0u16; 2];
        let s = char::from_u32(cp).map(|c| c.encode_utf16(&mut buf).to_vec()).unwrap_or_default();
        let changed = self.insert_text(&s);
        (true, changed)
    }
    fn cursor_pos(&self, dir: i32) -> usize {
        let len = self.value.len();
        let mut pos = self.cursor;
        if dir >= 0 {
            for _ in 0..dir {
                if pos >= len {
                    break;
                }
                let c = self.value[pos];
                pos += 1;
                if is_high_surrogate(c) && pos < len && is_low_surrogate(self.value[pos]) {
                    pos += 1;
                }
            }
        } else {
            for _ in 0..-dir {
                if pos == 0 {
                    break;
                }
                pos -= 1;
                if is_low_surrogate(self.value[pos]) && pos > 0 && is_high_surrogate(self.value[pos - 1]) {
                    pos -= 1;
                }
            }
        }
        pos
    }
    fn word_position(&self, dir: i32) -> usize {
        self.word_position_from(dir, self.cursor)
    }
    fn word_position_from(&self, dir: i32, from: usize) -> usize {
        let sp = ' ' as u16;
        let len = self.value.len();
        let mut result = from;
        if dir >= 0 {
            match self.value[result..].iter().position(|&c| c == sp) {
                None => result = len,
                Some(i) => {
                    result += i;
                    while result < len && self.value[result] == sp {
                        result += 1;
                    }
                }
            }
        } else {
            while result > 0 && self.value[result - 1] == sp {
                result -= 1;
            }
            while result > 0 && self.value[result - 1] != sp {
                result -= 1;
            }
        }
        result
    }
    /// `moveCursorToEnd(false); setHighlightPos(0)`
    pub fn select_all(&mut self) {
        self.move_cursor_to(self.value.len(), false);
        self.set_highlight_pos(0);
    }
    /// `moveCursorTo(pos, extendSelection)`
    pub fn move_cursor_to(&mut self, pos: usize, extend: bool) {
        self.set_cursor_position(pos);
        if !extend {
            self.set_highlight_pos(self.cursor);
        }
    }
    fn delete_to(&mut self, pos: usize) -> bool {
        if self.value.is_empty() {
            return false;
        }
        if self.highlight != self.cursor {
            return self.insert_text(&[]);
        }
        let (start, end) = (pos.min(self.cursor), pos.max(self.cursor));
        if start == end {
            return false;
        }
        self.value.drain(start..end);
        self.set_cursor_position(start);
        self.move_cursor_to(start, false);
        true
    }
    /// `keyPressed(event)` of a focused, visible box: (handled, responder ran).
    pub fn key_pressed(&mut self, k: i32, mods: u32) -> (bool, bool) {
        let ctrl = mods & key::CONTROL != 0;
        let shift = mods & key::SHIFT != 0;
        let alt = mods & key::ALT != 0;
        match k {
            key::BACKSPACE | key::DELETE => {
                if !self.editable {
                    return (true, false);
                }
                let dir = if k == key::BACKSPACE { -1 } else { 1 };
                let pos = if ctrl { self.word_position(dir) } else { self.cursor_pos(dir) };
                let changed = self.delete_to(pos);
                (true, changed)
            }
            key::RIGHT | key::LEFT => {
                let dir = if k == key::RIGHT { 1 } else { -1 };
                let pos = if ctrl { self.word_position(dir) } else { self.cursor_pos(dir) };
                self.move_cursor_to(pos, shift);
                (true, false)
            }
            key::HOME => {
                self.move_cursor_to(0, shift);
                (true, false)
            }
            key::END => {
                self.move_cursor_to(self.value.len(), shift);
                (true, false)
            }
            _ => {
                let shortcut = ctrl && !shift && !alt;
                if shortcut && k == key::A {
                    self.move_cursor_to(self.value.len(), false);
                    self.set_highlight_pos(0);
                    (true, false)
                } else if shortcut && k == key::C {
                    (true, false)
                } else if shortcut && k == key::V {
                    // the clipboard is not modelled (vanilla inserts its contents here)
                    (true, false)
                } else if shortcut && k == key::X {
                    if !self.editable {
                        return (true, false);
                    }
                    let changed = self.insert_text(&[]);
                    (true, changed)
                } else {
                    (false, false)
                }
            }
        }
    }
}

/// `Util.offsetByCodepoints(input, pos, offset)`
pub fn offset_by_codepoints(s: &[u16], mut pos: usize, offset: i32) -> usize {
    let len = s.len();
    if offset >= 0 {
        for _ in 0..offset {
            if pos >= len {
                break;
            }
            let c = s[pos];
            pos += 1;
            if is_high_surrogate(c) && pos < len && is_low_surrogate(s[pos]) {
                pos += 1;
            }
        }
    } else {
        for _ in 0..-offset {
            if pos == 0 {
                break;
            }
            pos -= 1;
            if is_low_surrogate(s[pos]) && pos > 0 && is_high_surrogate(s[pos - 1]) {
                pos -= 1;
            }
        }
    }
    pos
}

/// `StringSplitter.getWordPosition(text, dir, from, stripSpaces)`
pub fn word_position(s: &[u16], dir: i32, from: usize, strip_spaces: bool) -> usize {
    let (sp, nl) = (b' ' as u16, b'\n' as u16);
    let mut result = from;
    let len = s.len();
    for _ in 0..dir.unsigned_abs() {
        if dir < 0 {
            while strip_spaces && result > 0 && (s[result - 1] == sp || s[result - 1] == nl) {
                result -= 1;
            }
            while result > 0 && s[result - 1] != sp && s[result - 1] != nl {
                result -= 1;
            }
        } else {
            match s.get(result..).and_then(|t| t.iter().position(|&c| c == sp || c == nl)) {
                None => result = len,
                Some(i) => {
                    result += i;
                    while strip_spaces && result < len && (s[result] == sp || s[result] == nl) {
                        result += 1;
                    }
                }
            }
        }
    }
    result
}

/// The text fields' modifier bits (GLFW: shift 1, control 2, alt 4) from an event's `mods`
/// (26.3: SDL's, shift 0x3, control 0xc0, alt 0x300).
pub fn glfw_mods(v: golem_proto::Version, mods: u32) -> u32 {
    if v < golem_proto::Version::V26_3 {
        return mods;
    }
    let mut m = 0;
    if mods & 0x3 != 0 {
        m |= key::SHIFT;
    }
    if mods & 0xc0 != 0 {
        m |= key::CONTROL;
    }
    if mods & 0x300 != 0 {
        m |= key::ALT;
    }
    m
}

/// 26.3 SDL scancodes of the editing keys to the GLFW codes above (other keys unchanged).
pub fn sdl_to_glfw(k: i32) -> i32 {
    match k {
        41 => 256,
        40 => 257,
        88 => 335,
        42 => 259,
        76 => 261,
        79 => 262,
        80 => 263,
        81 => 264,
        82 => 265,
        75 => 266,
        78 => 267,
        74 => 268,
        77 => 269,
        k => k,
    }
}

/// `TextFieldHelper` over one message (the sign editor's current line): cursor and selection in
/// UTF-16 code units; every edit is offered to `valid` (`stringValidator`) where vanilla does.
#[derive(Clone, Debug, Default)]
pub struct TextFieldHelper {
    pub cursor: usize,
    pub selection: usize,
}

impl TextFieldHelper {
    fn reset_selection(&mut self, selecting: bool) {
        if !selecting {
            self.selection = self.cursor;
        }
    }
    /// `setCursorToEnd(false)`
    pub fn set_cursor_to_end(&mut self, msg: &[u16]) {
        self.cursor = msg.len();
        self.selection = self.cursor;
    }
    fn delete_selection(&mut self, msg: &[u16]) -> Vec<u16> {
        if self.selection == self.cursor {
            return msg.to_vec();
        }
        let (a, b) = (self.cursor.min(self.selection), self.cursor.max(self.selection));
        let mut out = msg[..a].to_vec();
        out.extend_from_slice(&msg[b..]);
        self.cursor = a;
        self.selection = a;
        out
    }
    /// `insertText(message, text)`
    fn insert_text(&mut self, msg: &mut Vec<u16>, text: &[u16], valid: &dyn Fn(&[u16]) -> bool) {
        let mut message = msg.clone();
        if self.selection != self.cursor {
            message = self.delete_selection(&message);
        }
        self.cursor = self.cursor.min(message.len());
        let mut new = message[..self.cursor].to_vec();
        new.extend_from_slice(text);
        new.extend_from_slice(&message[self.cursor..]);
        if valid(&new) {
            self.cursor = new.len().min(self.cursor + text.len());
            self.selection = self.cursor;
            *msg = new;
        }
    }
    /// `charTyped`
    pub fn char_typed(&mut self, msg: &mut Vec<u16>, cp: u32, valid: &dyn Fn(&[u16]) -> bool) {
        if is_allowed_chat_character(cp) {
            let mut buf = [0u16; 2];
            if let Some(ch) = char::from_u32(cp) {
                let s = ch.encode_utf16(&mut buf).to_vec();
                self.insert_text(msg, &s, valid);
            }
        }
    }
    fn remove_chars_from_cursor(&mut self, msg: &mut Vec<u16>, count: i32) {
        if msg.is_empty() {
            return;
        }
        let new = if self.selection != self.cursor {
            self.delete_selection(msg)
        } else {
            let other = offset_by_codepoints(msg, self.cursor, count);
            let (a, b) = (other.min(self.cursor), other.max(self.cursor));
            let mut out = msg[..a].to_vec();
            out.extend_from_slice(&msg[b..]);
            if count < 0 {
                self.cursor = a;
                self.selection = a;
            }
            out
        };
        *msg = new;
    }
    /// `keyPressed(event)` with a GLFW key code; the clipboard is not modelled (paste inserts
    /// nothing, cut deletes the selection).
    pub fn key_pressed(&mut self, msg: &mut Vec<u16>, k: i32, mods: u32) -> bool {
        let ctrl = mods & key::CONTROL != 0;
        let shift = mods & key::SHIFT != 0;
        let alt = mods & key::ALT != 0;
        let shortcut = ctrl && !shift && !alt;
        if shortcut && k == key::A {
            self.selection = 0;
            self.cursor = msg.len();
            return true;
        }
        if shortcut && k == key::C {
            return true;
        }
        if shortcut && k == key::V {
            // paste(): insertText(clipboard); selectionPos = cursorPos
            self.insert_text(msg, &[], &|_| true);
            self.selection = self.cursor;
            return true;
        }
        if shortcut && k == key::X {
            *msg = self.delete_selection(msg);
            return true;
        }
        let word = ctrl;
        match k {
            key::BACKSPACE | key::DELETE => {
                let dir = if k == key::BACKSPACE { -1 } else { 1 };
                if word {
                    let p = word_position(msg, dir, self.cursor, true);
                    self.remove_chars_from_cursor(msg, p as i32 - self.cursor as i32);
                } else {
                    self.remove_chars_from_cursor(msg, dir);
                }
                k == key::BACKSPACE
            }
            key::LEFT | key::RIGHT => {
                let dir = if k == key::RIGHT { 1 } else { -1 };
                self.cursor = if word { word_position(msg, dir, self.cursor, true) } else { offset_by_codepoints(msg, self.cursor, dir) };
                self.reset_selection(shift);
                true
            }
            key::HOME => {
                self.cursor = 0;
                self.reset_selection(shift);
                true
            }
            key::END => {
                self.cursor = msg.len();
                self.reset_selection(shift);
                true
            }
            _ => false,
        }
    }
}
