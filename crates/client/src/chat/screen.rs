//! The chat screen as far as it decides what is sent: `ChatScreen`, its `EditBox` and
//! `CommandSuggestions` (when the box asks the server for completions, the popup that captures
//! Up/Down/Tab/Escape, history, drafts).

use golem_auth::command::{CommandTree, Parse, ParseSource, Suggest, Suggestion, Suggestions, SuggestionsBuilder};

/// `StringUtil.isAllowedChatCharacter`.
pub fn is_allowed_chat_character(ch: u32) -> bool {
    ch != 167 && ch >= 32 && ch != 127
}

/// GLFW key codes (`InputConstants`), which is what `KeyEvent.key()` holds.
pub mod key {
    pub const ENTER: i32 = 257;
    pub const KP_ENTER: i32 = 335;
    pub const ESCAPE: i32 = 256;
    pub const TAB: i32 = 258;
    pub const BACKSPACE: i32 = 259;
    pub const DELETE: i32 = 261;
    pub const RIGHT: i32 = 262;
    pub const LEFT: i32 = 263;
    pub const DOWN: i32 = 264;
    pub const UP: i32 = 265;
    pub const PAGE_UP: i32 = 266;
    pub const PAGE_DOWN: i32 = 267;
    pub const HOME: i32 = 268;
    pub const END: i32 = 269;
    pub const A: i32 = 65;
    pub const X: i32 = 88;
    pub const SHIFT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const ALT: u32 = 4;
}

/// `EditBox` (single line, max length 256).
#[derive(Clone, Debug, Default)]
pub struct EditBox {
    pub value: Vec<u16>,
    pub cursor: usize,
    pub highlight: usize,
}

const MAX_LENGTH: usize = 256;

fn is_high_surrogate(c: u16) -> bool {
    (0xd800..0xdc00).contains(&c)
}
fn is_low_surrogate(c: u16) -> bool {
    (0xdc00..0xe000).contains(&c)
}

impl EditBox {
    /// `setValue(value)`; returns true (the responder always runs).
    pub fn set_value(&mut self, value: &[u16]) {
        self.value = value[..value.len().min(MAX_LENGTH)].to_vec();
        self.cursor = self.value.len();
        self.highlight = self.cursor;
    }
    /// `insertText(input)`; returns whether the value changed hands (responder called).
    pub fn insert_text(&mut self, input: &[u16]) -> bool {
        let start = self.cursor.min(self.highlight);
        let end = self.cursor.max(self.highlight);
        let max_insertion = MAX_LENGTH as isize - self.value.len() as isize + (end - start) as isize;
        if max_insertion <= 0 {
            return false;
        }
        let mut max_insertion = max_insertion as usize;
        // StringUtil.filterText works on chars (UTF-16 units)
        let mut text: Vec<u16> = input.iter().copied().filter(|&c| is_allowed_chat_character(c as u32)).collect();
        if max_insertion < text.len() {
            if is_high_surrogate(text[max_insertion - 1]) {
                max_insertion -= 1;
            }
            text.truncate(max_insertion);
        }
        let n = text.len();
        self.value.splice(start..end, text);
        self.cursor = (start + n).min(self.value.len());
        self.highlight = self.cursor;
        true
    }
    /// `Util.offsetByCodepoints(value, cursor, dir)`.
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
    /// `getWordPosition(dir)` (one word).
    fn word_position(&self, dir: i32) -> usize {
        let sp = ' ' as u16;
        let len = self.value.len();
        let mut result = self.cursor;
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
    fn move_cursor_to(&mut self, pos: usize, extend: bool) {
        self.cursor = pos.min(self.value.len());
        if !extend {
            self.highlight = self.cursor;
        }
    }
    /// `deleteCharsToPos(pos)`; true when the responder ran.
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
        self.cursor = start;
        self.highlight = start;
        true
    }
    /// `keyPressed(event)`: (handled, value changed).
    pub fn key_pressed(&mut self, k: i32, mods: u32) -> (bool, bool) {
        let ctrl = mods & key::CONTROL != 0;
        let shift = mods & key::SHIFT != 0;
        let alt = mods & key::ALT != 0;
        match k {
            key::BACKSPACE | key::DELETE => {
                let dir = if k == key::BACKSPACE { -1 } else { 1 };
                // deleteText(dir, wholeWord): deleteWords does nothing on an empty value and
                // replaces a selection; both are what delete_to does.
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
                    self.cursor = self.value.len();
                    self.highlight = 0;
                    (true, false)
                } else if shortcut && k == 67 {
                    (true, false) // copy
                } else if shortcut && k == 86 {
                    // paste: the clipboard is not modelled; vanilla inserts its contents here.
                    (true, false)
                } else if shortcut && k == key::X {
                    let changed = self.insert_text(&[]);
                    (true, changed)
                } else {
                    (false, false)
                }
            }
        }
    }
}

/// Where the server's answer to a `ServerboundCommandSuggestionPacket` goes.
#[derive(Clone, Debug, PartialEq)]
enum ServerPart {
    Waiting(u64),
    Done(Suggestions),
    /// Cancelled by a later request of the same update: the combined future never completes.
    Dead,
}

/// `CommandSuggestions.pendingSuggestions`.
#[derive(Clone, Debug)]
struct Pending {
    input: Vec<u16>,
    locals: Vec<Suggestions>,
    server: Option<ServerPart>,
}

impl Pending {
    fn is_done(&self) -> bool {
        matches!(self.server, None | Some(ServerPart::Done(_)))
    }
    fn join(&self) -> Suggestions {
        let mut parts = self.locals.clone();
        if let Some(ServerPart::Done(s)) = &self.server {
            parts.push(s.clone());
        }
        Suggestions::merge(&self.input, parts)
    }
}

/// `CommandSuggestions.SuggestionsList`.
#[derive(Clone, Debug)]
pub struct SuggestionsList {
    original_contents: Vec<u16>,
    pub list: Vec<Suggestion>,
    pub current: usize,
    tab_cycles: bool,
}

/// What the screen wants done after an input.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Effects {
    /// `ServerboundCommandSuggestionPacket` texts to send, in order.
    pub ask_server: Vec<String>,
    /// Enter: the text handed to `handleChatInput`.
    pub submit: Option<String>,
    pub close: bool,
}

pub struct ChatScreen {
    pub input: EditBox,
    history_buffer: Vec<u16>,
    history_pos: usize,
    pub is_draft: bool,
    /// `exitReason != INTERRUPTED` and not saving drafts: see `shouldDiscardDraft`.
    pub closed_intentionally: bool,
    // CommandSuggestions
    current_parse: Option<(Vec<u16>, Parse)>,
    parse_is_command: bool,
    parse_is_message: bool,
    pending: Option<Pending>,
    pub suggestions: Option<SuggestionsList>,
    allow_suggestions: bool,
    keep_suggestions: bool,
    /// Suggestion lists that came from argument types whose completions are not ported.
    pub unknown_suggestions: u64,
}

/// Everything `updateCommandInfo` reads from outside the screen.
pub struct Ctx<'a> {
    pub tree: &'a CommandTree,
    pub source: ParseSource<'a>,
    pub recent: &'a [String],
    /// Allocates the token of the next server request (`++pendingSuggestionsId` happened).
    pub next_token: &'a mut dyn FnMut() -> u64,
    pub auto_suggestions: bool,
}

fn u16s(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `CommandSuggestions.getLastWordIndex`: end of the last `\s+` run.
fn last_word_index(text: &[u16]) -> usize {
    let ws = |c: u16| matches!(c, 0x20 | 0x09 | 0x0a | 0x0b | 0x0c | 0x0d);
    let mut result = 0;
    for (i, &c) in text.iter().enumerate() {
        if ws(c) {
            result = i + 1;
        }
    }
    result
}

impl ChatScreen {
    /// `new ChatScreen(initial, isDraft)` + `init()`.
    pub fn open(initial: &str, is_draft: bool, ctx: &mut Ctx<'_>) -> (ChatScreen, Effects) {
        let mut s = ChatScreen {
            input: EditBox::default(),
            history_buffer: Vec::new(),
            history_pos: ctx.recent.len(),
            is_draft,
            closed_intentionally: false,
            current_parse: None,
            parse_is_command: false,
            parse_is_message: false,
            pending: None,
            suggestions: None,
            allow_suggestions: false,
            keep_suggestions: false,
            unknown_suggestions: 0,
        };
        let mut fx = Effects::default();
        // input.setValue(initial) runs before the responder is installed.
        s.input.set_value(&u16s(initial));
        s.update_command_info(ctx, &mut fx);
        (s, fx)
    }

    pub fn value(&self) -> String {
        String::from_utf16_lossy(&self.input.value)
    }

    /// `onEdited`.
    fn on_edited(&mut self, ctx: &mut Ctx<'_>, fx: &mut Effects) {
        self.allow_suggestions = true;
        self.update_command_info(ctx, fx);
        self.is_draft = false;
    }

    /// `CommandSuggestions.updateCommandInfo()`.
    fn update_command_info(&mut self, ctx: &mut Ctx<'_>, fx: &mut Effects) {
        let command = self.input.value.clone();
        if self.current_parse.as_ref().is_some_and(|(t, _)| *t != command) {
            self.current_parse = None;
            self.parse_is_command = false;
            self.parse_is_message = false;
        }
        if !self.keep_suggestions {
            self.suggestions = None;
        }
        let starts_with_slash = command.first() == Some(&('/' as u16));
        let cursor = self.input.cursor;
        if starts_with_slash {
            if self.current_parse.is_none() {
                let parse = ctx.tree.parse_results(&command, 1, &ctx.source);
                self.parse_is_command = true;
                self.parse_is_message = ctx.tree.has_message_arguments(&parse);
                self.current_parse = Some((command.clone(), parse));
            }
            if cursor >= 1 && (self.suggestions.is_none() || !self.keep_suggestions) {
                let parse = &self.current_parse.as_ref().unwrap().1;
                let answers = ctx.tree.completion_suggestions(&command, parse, cursor, &ctx.source);
                let mut locals = Vec::new();
                let mut server = None;
                let mut asks = 0;
                for a in answers {
                    match a {
                        Suggest::Local(s) => locals.push(s),
                        Suggest::Unknown => self.unknown_suggestions += 1,
                        Suggest::AskServer => {
                            // ClientSuggestionProvider.customSuggestion: cancels the previous
                            // future, takes the next id and sends context.getInput().
                            asks += 1;
                            let token = (ctx.next_token)();
                            fx.ask_server.push(String::from_utf16_lossy(&command[..cursor.min(command.len())]));
                            server = Some(if asks > 1 { ServerPart::Dead } else { ServerPart::Waiting(token) });
                        }
                    }
                }
                self.pending = Some(Pending { input: command, locals, server });
                // pendingSuggestions.thenAccept(...): runs now if everything was local.
                if self.pending.as_ref().unwrap().is_done() {
                    self.update_usage_info(ctx.auto_suggestions);
                }
            }
        } else if !is_blank(&command) {
            self.parse_is_message = true;
            let partial = &command[..cursor.min(command.len())];
            let mut b = SuggestionsBuilder::new(partial, last_word_index(partial));
            b.suggest_matching(ctx.source.env.custom_tab_suggestions());
            let s = b.build();
            self.pending = Some(Pending { input: partial.to_vec(), locals: vec![s], server: None });
        } else {
            self.pending = None;
        }
    }

    /// The tail of `updateUsageInfo` (the usage text itself is display only).
    fn update_usage_info(&mut self, auto_suggestions: bool) {
        self.suggestions = None;
        if self.allow_suggestions && auto_suggestions {
            self.show_suggestions();
        }
    }

    /// `showSuggestions`.
    fn show_suggestions(&mut self) {
        let Some(p) = &self.pending else { return };
        if !p.is_done() {
            return;
        }
        let s = p.join();
        if s.is_empty() {
            return;
        }
        // sortSuggestions
        let partial = &self.input.value[..self.input.cursor.min(self.input.value.len())];
        let last_word = String::from_utf16_lossy(&partial[last_word_index(partial)..]).to_lowercase();
        let namespaced = format!("minecraft:{last_word}");
        let (mut first, mut rest): (Vec<Suggestion>, Vec<Suggestion>) = (Vec::new(), Vec::new());
        for x in s.list {
            if x.text.starts_with(&last_word) || x.text.starts_with(&namespaced) {
                first.push(x);
            } else {
                rest.push(x);
            }
        }
        first.extend(rest);
        self.suggestions = Some(SuggestionsList { original_contents: self.input.value.clone(), list: first, current: 0, tab_cycles: false });
    }

    /// The server answered request `token` (`completeCustomSuggestions` reached its future).
    pub fn server_suggestions(&mut self, token: u64, result: Suggestions, auto_suggestions: bool) {
        if let Some(p) = &mut self.pending {
            if p.server == Some(ServerPart::Waiting(token)) {
                p.server = Some(ServerPart::Done(result));
            }
        }
        // The thenAccept of whichever update asked: `if (this.pendingSuggestions.isDone())`.
        if self.pending.as_ref().is_some_and(|p| p.is_done()) {
            self.update_usage_info(auto_suggestions);
        }
    }

    /// `SuggestionsList.select` after a cycle.
    fn cycle(&mut self, dir: i32) {
        if let Some(l) = &mut self.suggestions {
            let n = l.list.len() as i32;
            let mut c = l.current as i32 + dir;
            if c < 0 {
                c += n;
            }
            if c >= n {
                c -= n;
            }
            l.current = c as usize;
        }
    }

    /// `SuggestionsList.useSuggestion()`.
    fn use_suggestion(&mut self, ctx: &mut Ctx<'_>, fx: &mut Effects) {
        let Some(l) = &self.suggestions else { return };
        let s = l.list[l.current].clone();
        let applied = s.apply(&l.original_contents);
        self.keep_suggestions = true;
        self.input.set_value(&applied);
        self.on_edited(ctx, fx);
        let end = s.start + s.text.encode_utf16().count();
        self.input.cursor = end.min(self.input.value.len());
        self.input.highlight = self.input.cursor;
        self.keep_suggestions = false;
        if let Some(l) = &mut self.suggestions {
            l.tab_cycles = true;
        }
    }

    /// `ChatScreen.charTyped` -> `EditBox.charTyped`.
    pub fn char_typed(&mut self, codepoint: u32, ctx: &mut Ctx<'_>) -> Effects {
        let mut fx = Effects::default();
        if is_allowed_chat_character(codepoint) {
            if let Some(ch) = char::from_u32(codepoint) {
                let mut buf = [0u16; 2];
                if self.input.insert_text(ch.encode_utf16(&mut buf)) {
                    self.on_edited(ctx, &mut fx);
                }
            }
        }
        fx
    }

    /// `ChatScreen.keyPressed(event)` (press and repeat). `k`/`mods` use GLFW numbering.
    pub fn key_pressed(&mut self, k: i32, mods: u32, ctx: &mut Ctx<'_>) -> Effects {
        let mut fx = Effects::default();
        // commandSuggestions.keyPressed(event)
        if self.suggestions.is_some() {
            match k {
                key::UP | key::DOWN => {
                    self.cycle(if k == key::UP { -1 } else { 1 });
                    self.suggestions.as_mut().unwrap().tab_cycles = false;
                    return fx;
                }
                key::TAB => {
                    if self.suggestions.as_ref().unwrap().tab_cycles {
                        self.cycle(if mods & key::SHIFT != 0 { -1 } else { 1 });
                    }
                    self.use_suggestion(ctx, &mut fx);
                    return fx;
                }
                key::ESCAPE => {
                    self.suggestions = None;
                    return fx;
                }
                _ => {}
            }
        } else if k == key::TAB {
            // focused == input, isCycleFocus, allowHiding == false
            self.show_suggestions();
            return fx;
        }
        if self.is_draft && k == key::BACKSPACE {
            self.input.set_value(&[]);
            self.on_edited(ctx, &mut fx);
            self.is_draft = false;
            return fx;
        }
        // Screen.keyPressed: Escape closes; then the focused edit box.
        if k == key::ESCAPE {
            self.closed_intentionally = true;
            fx.close = true;
            return fx;
        }
        let (handled, changed) = self.input.key_pressed(k, mods);
        if changed {
            self.on_edited(ctx, &mut fx);
        }
        if handled {
            return fx;
        }
        if k == key::ENTER || k == key::KP_ENTER {
            // hasAllowedInput(): chat restrictions are not modelled (always allowed).
            fx.submit = Some(self.value());
            fx.close = true;
            return fx;
        }
        match k {
            key::DOWN => self.move_in_history(1, ctx, &mut fx),
            key::UP => self.move_in_history(-1, ctx, &mut fx),
            _ => {}
        }
        fx
    }

    /// `moveInHistory(dir)`.
    fn move_in_history(&mut self, dir: i32, ctx: &mut Ctx<'_>, fx: &mut Effects) {
        let max = ctx.recent.len() as i32;
        let new_pos = (self.history_pos as i32 + dir).clamp(0, max);
        if new_pos == self.history_pos as i32 {
            return;
        }
        if new_pos == max {
            self.history_pos = max as usize;
            let buf = self.history_buffer.clone();
            self.input.set_value(&buf);
            self.on_edited(ctx, fx);
        } else {
            if self.history_pos as i32 == max {
                self.history_buffer = self.input.value.clone();
            }
            let v = u16s(&ctx.recent[new_pos as usize]);
            self.input.set_value(&v);
            self.on_edited(ctx, fx);
            // commandSuggestions.setAllowSuggestions(false)
            self.allow_suggestions = false;
            self.suggestions = None;
            self.history_pos = new_pos as usize;
        }
    }

    /// `insertText(text, replace)` (clicked chat text).
    pub fn insert_text(&mut self, text: &str, replace: bool, ctx: &mut Ctx<'_>) -> Effects {
        let mut fx = Effects::default();
        if replace {
            self.input.set_value(&u16s(text));
            self.on_edited(ctx, &mut fx);
        } else if self.input.insert_text(&u16s(text)) {
            self.on_edited(ctx, &mut fx);
        }
        fx
    }
}

/// `String.isBlank()`.
fn is_blank(s: &[u16]) -> bool {
    s.iter().all(|&c| golem_auth::command::StringReader::is_whitespace(c))
}
