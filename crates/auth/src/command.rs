//! Which arguments of a command get signed.
//!
//! `ClientPacketListener.sendCommand` parses the command with the brigadier dispatcher built from
//! the server's `ClientboundCommandsPacket`, then `SignableCommand.of(parseResults)` collects every
//! parsed argument whose type is a `SignedArgument` (only `minecraft:message` in 26.x). This module
//! ports that pipeline: the node tree as the packet builds it (`NodeResolver` + `CommandNode.addChild`),
//! `CommandDispatcher.parseNodes`, and `ArgumentVisitor.visitArguments(…, rejectRootRedirects = true)`.
//!
//! Brigadier's own argument types and `minecraft:message` are built in. Every other argument type
//! must be supplied by the command-tree layer through [`ArgumentParser`]: the parse outcome of
//! *earlier* arguments decides which branch a command takes, so an approximate parser can change
//! the answer.
//!
//! Strings are handled as UTF-16 code units, like Java, so cursors, ranges and the 256-"character"
//! message limit agree with vanilla for non-BMP text.

use std::collections::HashMap;

/// `com.mojang.brigadier.StringReader` over UTF-16 code units.
#[derive(Clone)]
pub struct StringReader<'a> {
    s: &'a [u16],
    cursor: usize,
}

/// A `CommandSyntaxException`. Only its existence matters to the parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxError;

impl<'a> StringReader<'a> {
    pub fn new(s: &'a [u16]) -> Self {
        StringReader { s, cursor: 0 }
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn set_cursor(&mut self, c: usize) {
        self.cursor = c;
    }
    pub fn total_len(&self) -> usize {
        self.s.len()
    }
    pub fn remaining_len(&self) -> usize {
        self.s.len() - self.cursor
    }
    pub fn can_read(&self) -> bool {
        self.can_read_n(1)
    }
    pub fn can_read_n(&self, n: usize) -> bool {
        self.cursor + n <= self.s.len()
    }
    /// Panics at end of input, like `charAt`; guard with [`Self::can_read`].
    pub fn peek(&self) -> u16 {
        self.s[self.cursor]
    }
    pub fn read(&mut self) -> u16 {
        let c = self.s[self.cursor];
        self.cursor += 1;
        c
    }
    pub fn skip(&mut self) {
        self.cursor += 1;
    }
    /// `peek(offset)`; guard with [`Self::can_read_n`].
    pub fn peek_at(&self, offset: usize) -> u16 {
        self.s[self.cursor + offset]
    }
    /// `expect(c)`.
    pub fn expect(&mut self, c: char) -> Result<(), SyntaxError> {
        if !self.can_read() || self.peek() != c as u16 {
            return Err(SyntaxError);
        }
        self.skip();
        Ok(())
    }
    /// `getRemaining()`.
    pub fn remaining(&self) -> &'a [u16] {
        &self.s[self.cursor..]
    }
    /// `getString().substring(start, end)` as text.
    pub fn text(&self, start: usize, end: usize) -> String {
        String::from_utf16_lossy(&self.s[start..end])
    }
    pub fn peek_is(&self, ch: char) -> bool {
        self.can_read() && self.peek() == ch as u16
    }
    pub fn slice(&self, start: usize, end: usize) -> &'a [u16] {
        &self.s[start..end]
    }
    fn is(c: u16, ch: char) -> bool {
        c == ch as u16
    }
    /// `Character.isWhitespace` for the BMP.
    pub fn is_whitespace(c: u16) -> bool {
        match c {
            0x09..=0x0d | 0x1c..=0x1f => true,
            0xa0 | 0x2007 | 0x202f => false,
            _ => char::from_u32(c as u32).is_some_and(|ch| ch.is_whitespace() && ch != '\u{85}'),
        }
    }
    pub fn skip_whitespace(&mut self) {
        while self.can_read() && Self::is_whitespace(self.peek()) {
            self.skip();
        }
    }
    fn is_allowed_number(c: u16) -> bool {
        (b'0' as u16..=b'9' as u16).contains(&c) || Self::is(c, '.') || Self::is(c, '-')
    }
    pub fn is_allowed_in_unquoted_string(c: u16) -> bool {
        c < 128 && {
            let b = c as u8;
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+')
        }
    }
    fn number_token(&mut self) -> String {
        let start = self.cursor;
        while self.can_read() && Self::is_allowed_number(self.peek()) {
            self.skip();
        }
        String::from_utf16_lossy(&self.s[start..self.cursor])
    }
    /// `Integer.parseInt` / `Long.parseLong` over `[0-9.-]*`: optional `-`, then digits only.
    fn read_integral(&mut self, min: i128, max: i128) -> Result<i128, SyntaxError> {
        let start = self.cursor;
        let t = self.number_token();
        let digits = t.strip_prefix('-').unwrap_or(&t);
        let ok = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        let v = if ok { t.parse::<i128>().ok().filter(|v| (min..=max).contains(v)) } else { None };
        v.ok_or_else(|| {
            if !t.is_empty() {
                self.cursor = start;
            }
            SyntaxError
        })
    }
    pub fn read_int(&mut self) -> Result<i32, SyntaxError> {
        self.read_integral(i32::MIN as i128, i32::MAX as i128).map(|v| v as i32)
    }
    pub fn read_long(&mut self) -> Result<i64, SyntaxError> {
        self.read_integral(i64::MIN as i128, i64::MAX as i128).map(|v| v as i64)
    }
    /// `Double.parseDouble` restricted to the characters `[0-9.-]`: `-?(digits[.digits*] | .digits)`.
    fn read_decimal_token(&mut self) -> Result<String, SyntaxError> {
        let start = self.cursor;
        let t = self.number_token();
        let body = t.strip_prefix('-').unwrap_or(&t);
        let mut parts = body.splitn(2, '.');
        let int = parts.next().unwrap_or("");
        let frac = parts.next();
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let ok = digits(int) && frac.map_or(true, digits) && (!int.is_empty() || frac.is_some_and(|f| !f.is_empty()));
        if ok {
            Ok(t)
        } else {
            if !t.is_empty() {
                self.cursor = start;
            }
            Err(SyntaxError)
        }
    }
    pub fn read_double(&mut self) -> Result<f64, SyntaxError> {
        let t = self.read_decimal_token()?;
        t.parse::<f64>().map_err(|_| SyntaxError)
    }
    pub fn read_float(&mut self) -> Result<f32, SyntaxError> {
        let t = self.read_decimal_token()?;
        t.parse::<f32>().map_err(|_| SyntaxError)
    }
    pub fn read_unquoted_string(&mut self) -> &'a [u16] {
        let start = self.cursor;
        while self.can_read() && Self::is_allowed_in_unquoted_string(self.peek()) {
            self.skip();
        }
        &self.s[start..self.cursor]
    }
    pub fn read_string_until(&mut self, terminator: u16) -> Result<Vec<u16>, SyntaxError> {
        let mut out = Vec::new();
        let mut escaped = false;
        while self.can_read() {
            let c = self.read();
            if escaped {
                if c != terminator && !Self::is(c, '\\') {
                    self.cursor -= 1;
                    return Err(SyntaxError);
                }
                out.push(c);
                escaped = false;
            } else if Self::is(c, '\\') {
                escaped = true;
            } else if c == terminator {
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        Err(SyntaxError)
    }
    /// `readString`: quoted (`"` or `'`) or unquoted.
    pub fn read_string(&mut self) -> Result<Vec<u16>, SyntaxError> {
        if !self.can_read() {
            return Ok(Vec::new());
        }
        let next = self.peek();
        if Self::is(next, '"') || Self::is(next, '\'') {
            self.skip();
            self.read_string_until(next)
        } else {
            Ok(self.read_unquoted_string().to_vec())
        }
    }
    pub fn read_boolean(&mut self) -> Result<bool, SyntaxError> {
        let start = self.cursor;
        let v = self.read_string()?;
        let t: Vec<u16> = "true".encode_utf16().collect();
        let f: Vec<u16> = "false".encode_utf16().collect();
        if v.is_empty() {
            Err(SyntaxError)
        } else if v == t {
            Ok(true)
        } else if v == f {
            Ok(false)
        } else {
            self.cursor = start;
            Err(SyntaxError)
        }
    }
}

/// What parsing and suggesting need to know about the client (`ClientSuggestionProvider` +
/// `CommandBuildContext.simple(registryAccess, enabledFeatures)`). Every method has a neutral
/// default so tests can use [`NoEnv`].
pub trait Env {
    /// `registryAccess().lookup(key).isPresent()`: built-in registries plus the ones the server
    /// synchronised in configuration. `key` is the registry id, e.g. `minecraft:enchantment`.
    fn has_registry(&self, _key: &str) -> bool {
        false
    }
    fn registry_contains(&self, _key: &str, _id: &str) -> bool {
        false
    }
    /// A tag of the registry as the client currently has it (after `update_tags`).
    fn registry_has_tag(&self, _key: &str, _tag: &str) -> bool {
        false
    }
    /// Element ids of a registry, in registry order.
    fn registry_elements(&self, _key: &str) -> Vec<String> {
        Vec::new()
    }
    fn registry_tags(&self, _key: &str) -> Vec<String> {
        Vec::new()
    }
    /// `getOnlinePlayerNames()`: profile names of the tab list entries.
    fn online_player_names(&self) -> Vec<String> {
        Vec::new()
    }
    /// `getCustomTabSuggestions()`.
    fn custom_tab_suggestions(&self) -> Vec<String> {
        self.online_player_names()
    }
    /// `getSelectedEntities()`: the UUID string of the entity under the crosshair.
    fn selected_entities(&self) -> Vec<String> {
        Vec::new()
    }
    fn all_teams(&self) -> Vec<String> {
        Vec::new()
    }
    /// `getRelevantCoordinates()` / `getAbsoluteCoordinates()` as text triples.
    fn relevant_coordinates(&self) -> [String; 3] {
        ["~".into(), "~".into(), "~".into()]
    }
    fn absolute_coordinates(&self) -> [String; 3] {
        ["~".into(), "~".into(), "~".into()]
    }
    /// `levels()`: dimension ids from the login packet.
    fn levels(&self) -> Vec<String> {
        Vec::new()
    }
    /// `getAvailableSounds()`.
    fn available_sounds(&self) -> Vec<String> {
        Vec::new()
    }
    /// `SuggestionProviders.SUMMONABLE_ENTITIES`.
    fn summonable_entities(&self) -> Vec<String> {
        Vec::new()
    }
    /// 26.1.x: `EntitySelectorOptions` before `InvertableSetOptionState` (the `team` option may
    /// repeat freely; `type` is unavailable once a type is fixed, including by `@a`/`@p`/`@r`).
    fn legacy_selector_options(&self) -> bool {
        false
    }
    /// `block.getStateDefinition()`: property names with their allowed values.
    fn block_properties(&self, _block: &str) -> Vec<(String, Vec<String>)> {
        Vec::new()
    }
    /// `block.defaultBlockState().hasBlockEntity()`.
    fn block_has_entity(&self, _block: &str) -> bool {
        false
    }
    /// The elements of a tag of a registry as the client currently has it.
    fn registry_tag_elements(&self, _key: &str, _tag: &str) -> Vec<String> {
        Vec::new()
    }
}

/// An [`Env`] that knows nothing.
pub struct NoEnv;
impl Env for NoEnv {}

/// The command source as far as parsing is concerned (`ClientSuggestionProvider`).
#[derive(Clone, Copy)]
pub struct ParseSource<'a> {
    /// May use nodes flagged "restricted" in the commands packet. True for the client's normal
    /// source (`sendCommand`, `verifyCommand`'s first pass); false for the `restrictedSuggestionsProvider`.
    pub allows_restricted: bool,
    /// `EntitySelectorParser.allowSelectors(source)`: the local player has
    /// `Permissions.COMMANDS_ENTITY_SELECTORS`, i.e. permission level ≥ 2 (gamemasters), as last told
    /// by the server through entity event 24–28.
    pub allow_selectors: bool,
    pub env: &'a dyn Env,
}

impl ParseSource<'static> {
    /// A source without registries or players (tests, tools).
    pub fn bare(allows_restricted: bool, allow_selectors: bool) -> Self {
        ParseSource { allows_restricted, allow_selectors, env: &NoEnv }
    }
}

/// One `com.mojang.brigadier.suggestion.Suggestion` (the tooltip is not kept).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Suggestion {
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// `IntegerSuggestion`: sorts by this value against other integer suggestions.
    pub int: Option<i32>,
}

impl Suggestion {
    /// `Suggestion.apply(input)`.
    pub fn apply(&self, input: &[u16]) -> Vec<u16> {
        if self.start == 0 && self.end == input.len() {
            return self.text.encode_utf16().collect();
        }
        let mut out = Vec::new();
        if self.start > 0 {
            out.extend_from_slice(&input[..self.start.min(input.len())]);
        }
        out.extend(self.text.encode_utf16());
        if self.end < input.len() {
            out.extend_from_slice(&input[self.end..]);
        }
        out
    }
    /// `Suggestion.expand(command, range)`.
    fn expand(&self, command: &[u16], start: usize, end: usize) -> Suggestion {
        if start == self.start && end == self.end {
            return self.clone();
        }
        let mut t: Vec<u16> = Vec::new();
        if start < self.start {
            t.extend_from_slice(&command[start..self.start.min(command.len())]);
        }
        t.extend(self.text.encode_utf16());
        if end > self.end {
            t.extend_from_slice(&command[self.end.min(command.len())..end.min(command.len())]);
        }
        Suggestion { start, end, text: String::from_utf16_lossy(&t), int: None }
    }
}

/// `String.compareToIgnoreCase`.
fn compare_ignore_case(a: &str, b: &str) -> std::cmp::Ordering {
    let fold = |c: u16| -> u16 {
        match char::from_u32(c as u32) {
            Some(ch) => {
                let up = ch.to_uppercase().next().unwrap_or(ch);
                let lo = up.to_lowercase().next().unwrap_or(up);
                if (lo as u32) < 0x10000 {
                    lo as u16
                } else {
                    c
                }
            }
            None => c,
        }
    };
    let (mut ia, mut ib) = (a.encode_utf16(), b.encode_utf16());
    loop {
        match (ia.next(), ib.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                let (x, y) = (fold(x), fold(y));
                if x != y {
                    return x.cmp(&y);
                }
            }
        }
    }
}

/// `com.mojang.brigadier.suggestion.Suggestions`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Suggestions {
    pub start: usize,
    pub end: usize,
    pub list: Vec<Suggestion>,
}

impl Suggestions {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    /// `Suggestions.create(command, suggestions)`: expand everything to the common range, drop
    /// duplicates, sort ignoring case. (Vanilla's order among entries that differ only in case
    /// comes from a `HashSet`; here it is the insertion order.)
    pub fn create(command: &[u16], suggestions: Vec<Suggestion>) -> Suggestions {
        if suggestions.is_empty() {
            return Suggestions::default();
        }
        let start = suggestions.iter().map(|s| s.start).min().unwrap();
        let end = suggestions.iter().map(|s| s.end).max().unwrap();
        let mut list: Vec<Suggestion> = Vec::new();
        for s in &suggestions {
            let e = s.expand(command, start, end);
            if !list.contains(&e) {
                list.push(e);
            }
        }
        // compareToIgnoreCase; IntegerSuggestion compares numerically with its own kind.
        list.sort_by(|a, b| match (a.int, b.int) {
            (Some(x), Some(y)) => x.cmp(&y),
            _ => compare_ignore_case(&a.text, &b.text),
        });
        Suggestions { start, end, list }
    }
    /// `Suggestions.merge(command, input)`.
    pub fn merge(command: &[u16], mut input: Vec<Suggestions>) -> Suggestions {
        match input.len() {
            0 => Suggestions::default(),
            1 => input.pop().unwrap(),
            _ => Suggestions::create(command, input.into_iter().flat_map(|s| s.list).collect()),
        }
    }
}

/// `SuggestionsBuilder`: `input` is the text up to the cursor, `start` where the node begins.
#[derive(Clone)]
pub struct SuggestionsBuilder<'a> {
    pub input: &'a [u16],
    pub start: usize,
    pub result: Vec<Suggestion>,
}

impl<'a> SuggestionsBuilder<'a> {
    pub fn new(input: &'a [u16], start: usize) -> Self {
        SuggestionsBuilder { input, start: start.min(input.len()), result: Vec::new() }
    }
    pub fn remaining_units(&self) -> &'a [u16] {
        &self.input[self.start..]
    }
    pub fn remaining(&self) -> String {
        String::from_utf16_lossy(self.remaining_units())
    }
    /// `getRemainingLowerCase()` (`toLowerCase(Locale.ROOT)`).
    pub fn remaining_lower(&self) -> String {
        self.remaining().to_lowercase()
    }
    /// `suggest(text)`: ignored when it equals what is already typed.
    pub fn suggest(&mut self, text: &str) {
        if text != self.remaining() {
            self.result.push(Suggestion { start: self.start, end: self.input.len(), text: text.to_owned(), int: None });
        }
    }
    /// `suggest(int)`: an `IntegerSuggestion`, added even when it equals what is typed.
    pub fn suggest_int(&mut self, value: i32) {
        self.result.push(Suggestion { start: self.start, end: self.input.len(), text: value.to_string(), int: Some(value) });
    }
    /// `createOffset(start)`: a fresh builder over the same input.
    pub fn create_offset(&self, start: usize) -> SuggestionsBuilder<'a> {
        SuggestionsBuilder::new(self.input, start)
    }
    /// `add(other)`.
    pub fn add(&mut self, other: SuggestionsBuilder<'a>) {
        self.result.extend(other.result);
    }
    /// `build()`.
    pub fn build(self) -> Suggestions {
        Suggestions::create(self.input, self.result)
    }
    /// `SharedSuggestionProvider.suggest(values, builder)`.
    pub fn suggest_matching<S: AsRef<str>>(&mut self, values: impl IntoIterator<Item = S>) {
        let prefix = self.remaining_lower();
        for v in values {
            if matches_sub_str(&prefix, &v.as_ref().to_lowercase()) {
                self.suggest(v.as_ref());
            }
        }
    }
    /// `SharedSuggestionProvider.suggestResource(ids, builder)`.
    pub fn suggest_resource<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>) {
        let prefix = self.remaining_lower();
        suggest_resource_filtered(ids, &prefix, |id| self.suggest(id));
    }
    /// `SharedSuggestionProvider.suggestResource(ids, builder, prefix)` (tags: `#`).
    pub fn suggest_resource_prefixed<S: AsRef<str>>(&mut self, ids: impl IntoIterator<Item = S>, tag_prefix: &str) {
        let prefix = self.remaining_lower();
        let mut out = Vec::new();
        filter_resources_prefixed(ids, &prefix, tag_prefix, |id| out.push(format!("{tag_prefix}{id}")));
        for o in out {
            self.suggest(&o);
        }
    }
}

/// `SharedSuggestionProvider.matchesSubStr(pattern, input)`: prefix of the whole or of any
/// part after `.`, `_` or `/`.
pub fn matches_sub_str(pattern: &str, input: &str) -> bool {
    let mut index = 0usize;
    while !input[index..].starts_with(pattern) {
        let next = input[index..].find(|c| c == '.' || c == '_' || c == '/');
        match next {
            None => return false,
            Some(n) => index += n + 1,
        }
    }
    true
}

/// `SharedSuggestionProvider.filterResources(ids, prefix, idGetter, consumer)`.
pub(crate) fn suggest_resource_filtered<S: AsRef<str>>(ids: impl IntoIterator<Item = S>, prefix: &str, mut out: impl FnMut(&str)) {
    let has_namespace = prefix.contains(':');
    for id in ids {
        let id = id.as_ref();
        let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
        if has_namespace {
            if matches_sub_str(prefix, id) {
                out(id);
            }
        } else if matches_sub_str(prefix, ns) || matches_sub_str(prefix, path) {
            out(id);
        }
    }
}

/// `filterResources(ids, lowerCaseRemaining, prefix, ...)`: the typed text must start with the
/// (possibly partial) prefix, which is then cut off before matching.
fn filter_resources_prefixed<S: AsRef<str>>(ids: impl IntoIterator<Item = S>, remaining: &str, prefix: &str, out: impl FnMut(&str)) {
    if remaining.is_empty() {
        suggest_resource_filtered(ids, "", out);
    } else {
        // Strings.commonPrefix(remaining, prefix)
        let common: String = remaining.chars().zip(prefix.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect();
        if !common.is_empty() {
            suggest_resource_filtered(ids, &remaining[common.len()..], out);
        }
    }
}

/// What a node answers when asked for completions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suggest {
    /// Answered on the client.
    Local(Suggestions),
    /// `SharedSuggestionProvider.customSuggestion`: a `ServerboundCommandSuggestionPacket` goes out.
    AskServer,
    /// This argument type's suggestions are not ported; treated as empty by callers.
    Unknown,
}

/// An argument type. `parse` advances the reader past the argument or fails.
/// `Send + Sync` so a built [`CommandTree`] can be shared between bots on different threads.
pub trait ArgumentParser: Send + Sync {
    fn parse(&self, reader: &mut StringReader<'_>, source: &ParseSource<'_>) -> Result<(), SyntaxError>;
    /// `argument.getType() instanceof SignedArgument`.
    fn is_signable(&self) -> bool {
        false
    }
    /// `ArgumentType.listSuggestions(context, builder)`. Brigadier's default is no suggestions.
    fn list_suggestions(&self, _builder: SuggestionsBuilder<'_>, _source: &ParseSource<'_>) -> Suggest {
        Suggest::Local(Suggestions::default())
    }
}

/// `brigadier:string` modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringKind {
    SingleWord,
    QuotablePhrase,
    GreedyPhrase,
}

/// The argument types this crate can parse exactly.
#[derive(Clone, Debug, PartialEq)]
pub enum BuiltinArgument {
    Bool,
    Integer { min: i32, max: i32 },
    Long { min: i64, max: i64 },
    Float { min: f32, max: f32 },
    Double { min: f64, max: f64 },
    String(StringKind),
    /// `minecraft:message` (`MessageArgument`), the only signed argument type.
    Message,
}

impl ArgumentParser for BuiltinArgument {
    fn parse(&self, r: &mut StringReader<'_>, source: &ParseSource<'_>) -> Result<(), SyntaxError> {
        fn ranged<V: PartialOrd>(r: &mut StringReader<'_>, start: usize, v: V, min: &V, max: &V) -> Result<(), SyntaxError> {
            if v < *min || v > *max {
                r.set_cursor(start);
                Err(SyntaxError)
            } else {
                Ok(())
            }
        }
        let start = r.cursor();
        match self {
            BuiltinArgument::Bool => r.read_boolean().map(|_| ()),
            BuiltinArgument::Integer { min, max } => {
                let v = r.read_int()?;
                ranged(r, start, v, min, max)
            }
            BuiltinArgument::Long { min, max } => {
                let v = r.read_long()?;
                ranged(r, start, v, min, max)
            }
            BuiltinArgument::Float { min, max } => {
                let v = r.read_float()?;
                ranged(r, start, v, min, max)
            }
            BuiltinArgument::Double { min, max } => {
                let v = r.read_double()?;
                ranged(r, start, v, min, max)
            }
            BuiltinArgument::String(StringKind::GreedyPhrase) => {
                r.set_cursor(r.total_len());
                Ok(())
            }
            BuiltinArgument::String(StringKind::SingleWord) => {
                r.read_unquoted_string();
                Ok(())
            }
            BuiltinArgument::String(StringKind::QuotablePhrase) => r.read_string().map(|_| ()),
            BuiltinArgument::Message => parse_message(r, source),
        }
    }
    fn is_signable(&self) -> bool {
        matches!(self, BuiltinArgument::Message)
    }
}

/// `MessageArgument.Message.parseText(reader, allowSelectors)`.
fn parse_message(r: &mut StringReader<'_>, source: &ParseSource<'_>) -> Result<(), SyntaxError> {
    use crate::args::selector::{EntitySelectorParser, SelectorError};
    if r.remaining_len() > 256 {
        return Err(SyntaxError); // argument.message.too_long
    }
    if !source.allow_selectors {
        r.set_cursor(r.total_len());
        return Ok(());
    }
    while r.can_read() {
        if r.peek() != '@' as u16 {
            r.skip();
            continue;
        }
        let start = r.cursor();
        match EntitySelectorParser::new(true, source.env).parse(r) {
            Ok(_) => {}
            // Not a selector after all: `@` followed by nothing or by an unknown type letter.
            Err(SelectorError::MissingSelectorType | SelectorError::UnknownSelectorType) => r.set_cursor(start + 1),
            Err(_) => return Err(SyntaxError),
        }
    }
    Ok(())
}

pub enum NodeKind {
    Root,
    Literal(String),
    /// `suggestions`: the id of the node's custom suggestion provider when the packet sets the
    /// custom-suggestions flag (`minecraft:ask_server`, `minecraft:summonable_entities`, ...).
    Argument { name: String, parser: Box<dyn ArgumentParser>, suggestions: Option<String> },
}

/// One entry of `ClientboundCommandsPacket`: flags byte (`type` = bits 0–1, `executable` = 0x04,
/// `redirect` = 0x08, custom suggestions = 0x10 (irrelevant here), `restricted` = 0x20), child
/// indices, optional redirect index, and the literal / argument stub.
pub struct PacketNode {
    pub kind: NodeKind,
    pub executable: bool,
    pub restricted: bool,
    pub children: Vec<usize>,
    pub redirect: Option<usize>,
}

struct Node {
    kind: NodeKind,
    name: Vec<u16>,
    executable: bool,
    restricted: bool,
    redirect: Option<usize>,
    /// `children` (LinkedHashMap, insertion order) split like brigadier does.
    children: Vec<usize>,
    literals: HashMap<Vec<u16>, usize>,
    arguments: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TreeError {
    BadIndex(usize),
    /// A node redirects (transitively) to itself; vanilla's packet validation rejects this.
    RedirectCycle,
    /// A redirect or child pointing at something a builder cannot hold.
    Invalid(&'static str),
}

/// The client's command dispatcher (`ClientPacketListener.commands`).
pub struct CommandTree {
    nodes: Vec<Node>,
    root: usize,
}

impl CommandTree {
    /// An empty dispatcher (what the client has before the first commands packet): nothing parses,
    /// so nothing is signed.
    pub fn empty() -> Self {
        Self::from_packet(vec![PacketNode { kind: NodeKind::Root, executable: false, restricted: false, children: vec![], redirect: None }], 0).unwrap()
    }

    /// `ClientboundCommandsPacket.getRoot`: resolve entries depth-first from the root, a node's
    /// redirect before the node itself, children in listed order and merged by name exactly like
    /// `CommandNode.addChild`.
    pub fn from_packet(entries: Vec<PacketNode>, root_index: usize) -> Result<CommandTree, TreeError> {
        let n = entries.len();
        if root_index >= n {
            return Err(TreeError::BadIndex(root_index));
        }
        for e in &entries {
            for &c in e.children.iter().chain(e.redirect.iter()) {
                if c >= n {
                    return Err(TreeError::BadIndex(c));
                }
            }
        }
        // A redirect chain is followed while *constructing* a node, so it must be acyclic.
        for start in 0..n {
            let mut cur = entries[start].redirect;
            let mut steps = 0;
            while let Some(c) = cur {
                steps += 1;
                if steps > n {
                    return Err(TreeError::RedirectCycle);
                }
                cur = entries[c].redirect;
            }
        }
        let child_lists: Vec<Vec<usize>> = entries.iter().map(|e| e.children.clone()).collect();
        let is_root: Vec<bool> = entries.iter().map(|e| matches!(e.kind, NodeKind::Root)).collect();
        let nodes: Vec<Node> = entries
            .into_iter()
            .map(|e| {
                let name = match &e.kind {
                    NodeKind::Root => Vec::new(),
                    NodeKind::Literal(s) => s.encode_utf16().collect(),
                    NodeKind::Argument { name, .. } => name.encode_utf16().collect(),
                };
                let root = matches!(e.kind, NodeKind::Root);
                Node {
                    kind: e.kind,
                    name,
                    // A RootCommandNode is built bare: flags do not apply to it.
                    executable: e.executable && !root,
                    restricted: e.restricted && !root,
                    redirect: if root { None } else { e.redirect },
                    children: Vec::new(),
                    literals: HashMap::new(),
                    arguments: Vec::new(),
                }
            })
            .collect();
        let mut tree = CommandTree { nodes, root: root_index };
        // resolve(): each entry is visited once; children are attached after the node exists.
        let mut resolved = vec![false; n];
        // Depth-first resolution honouring "redirect first".
        fn resolve(tree: &mut CommandTree, child_lists: &[Vec<usize>], is_root: &[bool], resolved: &mut [bool], idx: usize) {
            if resolved[idx] {
                return;
            }
            if let Some(r) = tree.nodes[idx].redirect {
                resolve(tree, child_lists, is_root, resolved, r);
            }
            if resolved[idx] {
                return;
            }
            resolved[idx] = true;
            for &c in &child_lists[idx] {
                resolve(tree, child_lists, is_root, resolved, c);
                if !is_root[c] {
                    tree.add_child(idx, c);
                }
            }
        }
        resolve(&mut tree, &child_lists, &is_root, &mut resolved, root_index);
        Ok(tree)
    }

    /// `CommandNode.addChild`: a child with the same *name* (literal text or argument name) is
    /// merged into the existing one instead of being added.
    fn add_child(&mut self, parent: usize, node: usize) {
        let name = self.nodes[node].name.clone();
        let existing = self.nodes[parent].children.iter().copied().find(|&c| self.nodes[c].name == name);
        match existing {
            Some(child) => {
                if child == node {
                    return;
                }
                if self.nodes[node].executable {
                    self.nodes[child].executable = true;
                }
                let grandchildren = self.nodes[node].children.clone();
                for g in grandchildren {
                    self.add_child(child, g);
                }
            }
            None => {
                self.nodes[parent].children.push(node);
                match self.nodes[node].kind {
                    NodeKind::Literal(_) => {
                        self.nodes[parent].literals.insert(name, node);
                    }
                    NodeKind::Argument { .. } => self.nodes[parent].arguments.push(node),
                    NodeKind::Root => {}
                }
            }
        }
    }

    /// `CommandNode.getRelevantNodes`.
    fn relevant_nodes(&self, node: usize, reader: &StringReader<'_>) -> Vec<usize> {
        let n = &self.nodes[node];
        if n.literals.is_empty() {
            return n.arguments.clone();
        }
        let start = reader.cursor();
        let mut end = start;
        while end < reader.total_len() && reader.slice(end, end + 1)[0] != ' ' as u16 {
            end += 1;
        }
        match n.literals.get(reader.slice(start, end)) {
            Some(&l) => vec![l],
            None => n.arguments.clone(),
        }
    }

    fn parse_node(&self, node: usize, reader: &mut StringReader<'_>, ctx: &mut Context, source: &ParseSource<'_>) -> Result<(), SyntaxError> {
        let n = &self.nodes[node];
        let start = reader.cursor();
        match &n.kind {
            NodeKind::Root => Ok(()),
            NodeKind::Literal(_) => {
                // LiteralCommandNode.parse
                let end = start + n.name.len();
                if reader.can_read_n(n.name.len()) && reader.slice(start, end) == n.name.as_slice() {
                    reader.set_cursor(end);
                    if !reader.can_read() || reader.peek() == ' ' as u16 {
                        ctx.with_node(node, start, end);
                        return Ok(());
                    }
                    reader.set_cursor(start);
                }
                Err(SyntaxError)
            }
            NodeKind::Argument { parser, .. } => {
                parser.parse(reader, source)?;
                let end = reader.cursor();
                match ctx.arguments.iter_mut().find(|(k, _, _)| *k == node_name_key(&n.name)) {
                    Some(slot) => *slot = (node_name_key(&n.name), start, end),
                    None => ctx.arguments.push((node_name_key(&n.name), start, end)),
                }
                ctx.with_node(node, start, end);
                Ok(())
            }
        }
    }

    /// `CommandDispatcher.parseNodes`.
    fn parse_nodes(&self, node: usize, original: &StringReader<'_>, context_so_far: &Context, source: &ParseSource<'_>, depth: usize) -> Parse {
        let mut errors = 0usize;
        // `errors` of the returned parse is `exceptions.size()`: a map keyed by node, so each
        // failing child counts once.
        let mut potentials: Vec<Parse> = Vec::new();
        let cursor = original.cursor();
        // Brigadier recurses without bound; a pathological redirect loop would overflow the Java stack.
        if depth > 512 {
            return Parse { context: context_so_far.clone(), cursor, errors: 0 };
        }
        for child in self.relevant_nodes(node, original) {
            let c = &self.nodes[child];
            if c.restricted && !source.allows_restricted {
                continue;
            }
            let mut context = context_so_far.clone();
            let mut reader = original.clone();
            let ok = self.parse_node(child, &mut reader, &mut context, source).is_ok() && !(reader.can_read() && reader.peek() != ' ' as u16);
            if !ok {
                errors += 1;
                continue;
            }
            context.command = c.executable;
            if reader.can_read_n(if c.redirect.is_none() { 2 } else { 1 }) {
                reader.skip();
                if let Some(redirect) = c.redirect {
                    let child_context = Context::new(redirect, reader.cursor());
                    let parse = self.parse_nodes(redirect, &reader, &child_context, source, depth + 1);
                    context.child = Some(Box::new(parse.context));
                    return Parse { context, cursor: parse.cursor, errors: parse.errors };
                }
                let parse = self.parse_nodes(child, &reader, &context, source, depth + 1);
                potentials.push(parse);
            } else {
                potentials.push(Parse { context, cursor: reader.cursor(), errors: 0 });
            }
        }
        if !potentials.is_empty() {
            if potentials.len() > 1 {
                let total = original.total_len();
                // Stable, like List.sort.
                potentials.sort_by(|a, b| {
                    use std::cmp::Ordering::*;
                    let (ar, br) = (a.cursor < total, b.cursor < total);
                    if !ar && br {
                        Less
                    } else if ar && !br {
                        Greater
                    } else if a.errors == 0 && b.errors != 0 {
                        Less
                    } else if a.errors != 0 && b.errors == 0 {
                        Greater
                    } else {
                        Equal
                    }
                });
            }
            return potentials.swap_remove(0);
        }
        Parse { context: context_so_far.clone(), cursor, errors }
    }

    /// `commands.parse(reader, source)` with the reader at `start` (the chat box parses the whole
    /// line, slash included, from cursor 1; all ranges are then offsets into that line).
    pub fn parse_results(&self, input: &[u16], start: usize, source: &ParseSource<'_>) -> Parse {
        let mut reader = StringReader::new(input);
        reader.set_cursor(start.min(input.len()));
        self.parse_nodes(self.root, &reader, &Context::new(self.root, reader.cursor()), source, 0)
    }

    /// `SignableCommand.of(parse).arguments()`:
    /// `ArgumentVisitor.visitArguments(parse, …, rejectRootRedirects = true)`.
    pub fn signable_arguments(&self, input: &[u16], parse: &Parse) -> Vec<SignableArgument> {
        let mut signable = Vec::new();
        self.visit_arguments(parse, true, |name, parser, s, e| {
            if parser.is_signable() {
                signable.push(SignableArgument { name: name.to_owned(), value: String::from_utf16_lossy(&input[s..e]) });
            }
        });
        signable
    }

    /// `CommandSuggestions.hasMessageArguments(parse)` (`rejectRootRedirects = false`).
    pub fn has_message_arguments(&self, parse: &Parse) -> bool {
        let mut found = false;
        self.visit_arguments(parse, false, |_, parser, _, _| found |= parser.is_signable());
        found
    }

    fn visit_arguments(&self, parse: &Parse, reject_root_redirects: bool, mut out: impl FnMut(&str, &dyn ArgumentParser, usize, usize)) {
        let root_of_root = parse.context.root;
        let mut ctx = Some(&parse.context);
        let mut first = true;
        while let Some(c) = ctx {
            if !first && reject_root_redirects && c.root == root_of_root {
                break;
            }
            first = false;
            for &(node, _, _) in &c.nodes {
                if let NodeKind::Argument { name, parser, .. } = &self.nodes[node].kind {
                    // `values.get(argument.getName())`: the map is keyed by name, so a repeated
                    // name yields the last parsed range.
                    if let Some(&(_, s, e)) = c.arguments.iter().find(|(k, _, _)| *k == node_name_key(&self.nodes[node].name)) {
                        out(name, parser.as_ref(), s, e);
                    }
                }
            }
            ctx = c.child.as_deref();
        }
    }

    /// `ClientPacketListener.isValidCommand(parse)`.
    pub fn is_valid_command(&self, input: &[u16], parse: &Parse) -> bool {
        parse.cursor >= input.len() && parse.errors == 0 && parse.context.last_child().command
    }

    /// `commands.parse(command, source)` (the command without the leading `/`).
    pub fn parse(&self, command: &str, source: &ParseSource<'_>) -> ParsedCommand {
        let utf16: Vec<u16> = command.encode_utf16().collect();
        let parse = self.parse_results(&utf16, 0, source);
        let signable = self.signable_arguments(&utf16, &parse);
        let valid = self.is_valid_command(&utf16, &parse);
        ParsedCommand { signable_arguments: signable, valid, cursor: parse.cursor, errors: parse.errors }
    }

    // ------------------------------------------------------------------ suggestions

    /// `parse.getContext().findSuggestionContext(cursor)`: `(parent node, start position)`.
    /// `None` is brigadier's `IllegalStateException("Can't find node before cursor")`.
    pub fn find_suggestion_context(&self, parse: &Parse, cursor: usize) -> Option<(usize, usize)> {
        let mut c = &parse.context;
        loop {
            if c.range.0 > cursor {
                return None;
            }
            if c.range.1 < cursor {
                if let Some(child) = c.child.as_deref() {
                    c = child;
                    continue;
                }
                return Some(match c.nodes.last() {
                    Some(&(node, _, end)) => (node, end + 1),
                    None => (c.root, c.range.0),
                });
            }
            let mut prev = c.root;
            for &(node, s, e) in &c.nodes {
                if s <= cursor && cursor <= e {
                    return Some((prev, s));
                }
                prev = node;
            }
            return Some((prev, c.range.0));
        }
    }

    /// `CommandDispatcher.getCompletionSuggestions(parse, cursor)`, one answer per child of the
    /// node before the cursor, in `parent.getChildren()` order. `input` is the full text.
    pub fn completion_suggestions(&self, input: &[u16], parse: &Parse, cursor: usize, source: &ParseSource<'_>) -> Vec<Suggest> {
        let cursor = cursor.min(input.len());
        let Some((parent, start_pos)) = self.find_suggestion_context(parse, cursor) else { return Vec::new() };
        let start = start_pos.min(cursor);
        let truncated = &input[..cursor];
        self.nodes[parent].children.iter().map(|&child| self.list_suggestions(child, SuggestionsBuilder::new(truncated, start), source)).collect()
    }

    /// `CommandNode.listSuggestions(context, builder)`.
    fn list_suggestions(&self, node: usize, mut builder: SuggestionsBuilder<'_>, source: &ParseSource<'_>) -> Suggest {
        match &self.nodes[node].kind {
            NodeKind::Root => Suggest::Local(Suggestions::default()),
            NodeKind::Literal(literal) => {
                // LiteralCommandNode: literalLowerCase.startsWith(builder.getRemainingLowerCase())
                if literal.to_lowercase().starts_with(&builder.remaining_lower()) {
                    builder.suggest(literal);
                }
                Suggest::Local(builder.build())
            }
            NodeKind::Argument { parser, suggestions, .. } => match suggestions.as_deref() {
                None => parser.list_suggestions(builder, source),
                // SuggestionProviders.getProvider(id): unknown ids fall back to ASK_SERVER.
                Some("minecraft:available_sounds") => {
                    builder.suggest_resource(source.env.available_sounds());
                    Suggest::Local(builder.build())
                }
                Some("minecraft:summonable_entities") => {
                    builder.suggest_resource(source.env.summonable_entities());
                    Suggest::Local(builder.build())
                }
                Some(_) => Suggest::AskServer,
            },
        }
    }
}

fn node_name_key(name: &[u16]) -> Vec<u16> {
    name.to_vec()
}

/// `CommandContextBuilder`.
#[derive(Clone)]
pub struct Context {
    root: usize,
    /// `range`: starts as `StringRange.at(start)` and grows to cover every parsed node.
    range: (usize, usize),
    /// (node, range start, range end)
    nodes: Vec<(usize, usize, usize)>,
    /// name → range, insertion ordered, last write wins
    arguments: Vec<(Vec<u16>, usize, usize)>,
    command: bool,
    child: Option<Box<Context>>,
}

impl Context {
    fn new(root: usize, start: usize) -> Self {
        Context { root, range: (start, start), nodes: Vec::new(), arguments: Vec::new(), command: false, child: None }
    }
    /// `withNode(node, range)`.
    fn with_node(&mut self, node: usize, start: usize, end: usize) {
        self.nodes.push((node, start, end));
        self.range = (self.range.0.min(start), self.range.1.max(end));
    }
    /// `getLastChild()`.
    fn last_child(&self) -> &Context {
        let mut last = self;
        while let Some(c) = last.child.as_deref() {
            last = c;
        }
        last
    }
    /// Ranges of the parsed arguments of this context, in `getArguments().values()` order.
    pub fn argument_ranges(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.arguments.iter().map(|&(_, s, e)| (s, e))
    }
}

/// `ParseResults`.
pub struct Parse {
    pub context: Context,
    /// `getReader().getCursor()`.
    pub cursor: usize,
    /// `getExceptions().size()`.
    pub errors: usize,
}

/// `SignableCommand.Argument`: the argument node's name and the exact substring the player typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignableArgument {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCommand {
    /// `SignableCommand.of(parse).arguments()`, in parse order.
    pub signable_arguments: Vec<SignableArgument>,
    /// `ClientPacketListener.isValidCommand(parse)`: fully consumed, no errors, ends on an executable node.
    pub valid: bool,
    /// `parse.getReader().getCursor()` in UTF-16 units.
    pub cursor: usize,
    /// `parse.getExceptions().size()`.
    pub errors: usize,
}

/// `ClientPacketListener.verifyCommand`, used by `sendUnattendedCommand` (commands run from click
/// events / dialogs): only `NoIssues` is sent without asking the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandCheck {
    NoIssues,
    ParseErrors,
    SignatureRequired,
    PermissionsRequired,
}

impl CommandTree {
    /// `source` is the player's normal source (`suggestionsProvider`); the second pass uses the
    /// `restrictedSuggestionsProvider` (`PermissionSet.NO_PERMISSIONS`: no restricted nodes, no selectors).
    pub fn verify_command(&self, command: &str, source: &ParseSource<'_>) -> CommandCheck {
        let with = self.parse(command, source);
        if !with.valid {
            CommandCheck::ParseErrors
        } else if !with.signable_arguments.is_empty() {
            CommandCheck::SignatureRequired
        } else if !self.parse(command, &ParseSource { allows_restricted: false, allow_selectors: false, env: source.env }).valid {
            CommandCheck::PermissionsRequired
        } else {
            CommandCheck::NoIssues
        }
    }
}

/// Simple stand-in parsers for tests and tools. The real argument types are in [`crate::args`].
pub mod approx {
    use super::*;

    /// Consumes up to the next space (most single-token `minecraft:*` arguments: names, ids, numbers).
    pub struct Token;
    impl ArgumentParser for Token {
        fn parse(&self, r: &mut StringReader<'_>, _: &ParseSource<'_>) -> Result<(), SyntaxError> {
            let start = r.cursor();
            while r.can_read() && r.peek() != ' ' as u16 {
                r.skip();
            }
            if r.cursor() == start {
                Err(SyntaxError)
            } else {
                Ok(())
            }
        }
    }

    /// Consumes `count` space-separated tokens (e.g. 3 for `minecraft:vec3` / `block_pos`).
    pub struct Tokens(pub usize);
    impl ArgumentParser for Tokens {
        fn parse(&self, r: &mut StringReader<'_>, s: &ParseSource<'_>) -> Result<(), SyntaxError> {
            for i in 0..self.0 {
                if i > 0 {
                    if !r.can_read() || r.peek() != ' ' as u16 {
                        return Err(SyntaxError);
                    }
                    r.skip();
                }
                Token.parse(r, s)?;
            }
            Ok(())
        }
    }

    /// Consumes the rest of the input (greedy types such as `minecraft:component`, NBT, text).
    pub struct Rest;
    impl ArgumentParser for Rest {
        fn parse(&self, r: &mut StringReader<'_>, _: &ParseSource<'_>) -> Result<(), SyntaxError> {
            r.set_cursor(r.total_len());
            Ok(())
        }
    }
}
