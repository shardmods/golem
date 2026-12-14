//! Every argument type of the `minecraft:command_argument_type` registry (26.x), as far as the
//! client needs it: does the text parse, where does it end (`ArgumentType.parse`), and what does
//! the chat box suggest (`ArgumentType.listSuggestions`).
//!
//! Exact (ported line by line): the brigadier types, `entity`, `game_profile`, `score_holder`,
//! `message`, the coordinate types, ranges, `time`, `uuid`, identifiers, the resource types and
//! the enum-like types. Structural (same grammar; the final codec validation of the parsed value
//! against the game's data-driven codecs is not ported, so a well-formed but semantically wrong
//! value parses here and fails in vanilla): `component`, `style`, `particle` options, item
//! components and predicates, inline loot tables/predicates/modifiers/dialogs.
//! `objective_criteria` accepts any `type:value` statistic name without checking the registries.

pub mod blocks;
pub mod selector;
pub mod snbt;

use crate::command::{ArgumentParser, BuiltinArgument, ParseSource, StringKind, StringReader, Suggest, Suggestions, SuggestionsBuilder, SyntaxError};
use selector::EntitySelectorParser;

type R<T> = Result<T, SyntaxError>;

/// `GameType` names, in `GameType.values()` order.
pub const GAME_MODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const TEAM_COLORS: [&str; 16] =
    ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];
const CUSTOM_CRITERIA: [&str; 11] = ["dummy", "trigger", "deathCount", "playerKillCount", "totalKillCount", "health", "food", "air", "armor", "xp", "level"];

/// `Identifier.read(reader)`: greedy over `[0-9a-z_:/.-]`, then `Identifier.parse`. Returns the
/// id as `namespace:path`.
pub fn read_identifier(r: &mut StringReader<'_>) -> R<String> {
    let start = r.cursor();
    while r.can_read() && is_allowed_in_identifier(r.peek()) {
        r.skip();
    }
    let raw = r.text(start, r.cursor());
    parse_identifier(&raw).ok_or_else(|| {
        r.set_cursor(start);
        SyntaxError
    })
}

pub fn is_allowed_in_identifier(c: u16) -> bool {
    matches!(char::from_u32(c as u32), Some('0'..='9' | 'a'..='z' | '_' | ':' | '/' | '.' | '-'))
}

/// `Identifier.parse(String)` / `bySeparator(id, ':')`.
pub fn parse_identifier(raw: &str) -> Option<String> {
    let (ns, path) = match raw.find(':') {
        Some(0) => ("minecraft", &raw[1..]),
        Some(i) => (&raw[..i], &raw[i + 1..]),
        None => ("minecraft", raw),
    };
    let ns_ok = ns != ".." && ns.chars().all(|c| matches!(c, '_' | '-' | 'a'..='z' | '0'..='9' | '.'));
    let path_ok = path.chars().all(|c| matches!(c, '_' | '-' | 'a'..='z' | '0'..='9' | '/' | '.'));
    (ns_ok && path_ok).then(|| format!("{ns}:{path}"))
}

/// Would `UUID.fromString` accept this?
pub fn is_java_uuid(s: &str) -> bool {
    if s.len() > 36 || !s.is_ascii() {
        return false;
    }
    let parts: Vec<&str> = s.split('-').collect();
    // Long.parseLong(component, 16): optional '+', then hex digits that fit a long.
    parts.len() == 5
        && parts.iter().all(|p| {
            let d = p.strip_prefix('+').unwrap_or(p);
            !d.is_empty() && d.chars().all(|c| c.is_ascii_hexdigit()) && u128::from_str_radix(d, 16).is_ok_and(|v| v <= i64::MAX as u128)
        })
}

/// `ParserUtils.readWhile(reader, c -> c != ' ')`.
fn read_token(r: &mut StringReader<'_>) -> String {
    let start = r.cursor();
    while r.can_read() && r.peek() != ' ' as u16 {
        r.skip();
    }
    r.text(start, r.cursor())
}

/// `MinMaxBounds.*.fromReader`.
pub mod bounds {
    use super::*;

    fn allowed(r: &StringReader<'_>) -> bool {
        let c = r.peek();
        if (b'0' as u16..=b'9' as u16).contains(&c) || c == '-' as u16 {
            return true;
        }
        c == '.' as u16 && (!r.can_read_n(2) || r.peek_at(1) != '.' as u16)
    }

    fn read_number<T>(r: &mut StringReader<'_>, convert: &dyn Fn(&str) -> Option<T>) -> R<Option<T>> {
        let start = r.cursor();
        while r.can_read() && allowed(r) {
            r.skip();
        }
        let t = r.text(start, r.cursor());
        if t.is_empty() {
            return Ok(None);
        }
        convert(&t).map(Some).ok_or(SyntaxError)
    }

    fn from_reader<T: Clone>(r: &mut StringReader<'_>, convert: &dyn Fn(&str) -> Option<T>) -> R<(Option<T>, Option<T>)> {
        if !r.can_read() {
            return Err(SyntaxError);
        }
        let start = r.cursor();
        let inner = (|| {
            let min = read_number(r, convert)?;
            let max = if r.can_read_n(2) && r.peek() == '.' as u16 && r.peek_at(1) == '.' as u16 {
                r.skip();
                r.skip();
                read_number(r, convert)?
            } else {
                min.clone()
            };
            if min.is_none() && max.is_none() {
                return Err(SyntaxError);
            }
            Ok((min, max))
        })();
        if inner.is_err() {
            r.set_cursor(start);
        }
        inner
    }

    /// `Double.parseDouble` / `Float.parseFloat` over `[0-9.-]`.
    fn decimal_ok(t: &str) -> bool {
        let body = t.strip_prefix('-').unwrap_or(t);
        let mut parts = body.splitn(2, '.');
        let int = parts.next().unwrap_or("");
        let frac = parts.next();
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        digits(int) && frac.map_or(true, digits) && (!int.is_empty() || frac.is_some_and(|f| !f.is_empty()))
    }
    fn int_ok(t: &str) -> Option<i32> {
        let d = t.strip_prefix('-').unwrap_or(t);
        if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        t.parse::<i32>().ok()
    }

    pub fn ints(r: &mut StringReader<'_>) -> R<(Option<i32>, Option<i32>)> {
        let start = r.cursor();
        let (min, max) = from_reader(r, &int_ok)?;
        if let (Some(a), Some(b)) = (min, max) {
            if a > b {
                r.set_cursor(start);
                return Err(SyntaxError); // ERROR_SWAPPED
            }
        }
        Ok((min, max))
    }
    pub fn doubles(r: &mut StringReader<'_>) -> R<(Option<f64>, Option<f64>)> {
        let start = r.cursor();
        let (min, max) = from_reader(r, &|t| if decimal_ok(t) { t.parse::<f64>().ok() } else { None })?;
        if let (Some(a), Some(b)) = (min, max) {
            if a > b {
                r.set_cursor(start);
                return Err(SyntaxError);
            }
        }
        Ok((min, max))
    }
    pub fn float_degrees(r: &mut StringReader<'_>) -> R<()> {
        from_reader(r, &|t| if decimal_ok(t) { t.parse::<f32>().ok() } else { None }).map(|_| ())
    }
}

// ------------------------------------------------------------------ coordinates

/// `WorldCoordinate.isRelative`.
fn is_relative(r: &mut StringReader<'_>) -> bool {
    if r.peek_is('~') {
        r.skip();
        true
    } else {
        false
    }
}
/// `WorldCoordinate.parseDouble`.
fn world_double(r: &mut StringReader<'_>) -> R<()> {
    if r.peek_is('^') || !r.can_read() {
        return Err(SyntaxError);
    }
    is_relative(r);
    if r.can_read() && r.peek() != ' ' as u16 {
        r.read_double()?;
    }
    Ok(())
}
/// `WorldCoordinate.parseInt`.
fn world_int(r: &mut StringReader<'_>) -> R<()> {
    if r.peek_is('^') || !r.can_read() {
        return Err(SyntaxError);
    }
    let relative = is_relative(r);
    if r.can_read() && r.peek() != ' ' as u16 {
        if relative {
            r.read_double()?;
        } else {
            r.read_int()?;
        }
    }
    Ok(())
}
/// `LocalCoordinates.readDouble`.
fn local_double(r: &mut StringReader<'_>, start: usize) -> R<()> {
    if !r.can_read() {
        return Err(SyntaxError);
    }
    if !r.peek_is('^') {
        r.set_cursor(start);
        return Err(SyntaxError);
    }
    r.skip();
    if r.can_read() && r.peek() != ' ' as u16 {
        r.read_double()?;
    }
    Ok(())
}
/// `n` coordinates separated by single spaces; an incomplete list rewinds to the start.
fn coords(r: &mut StringReader<'_>, n: usize, one: &dyn Fn(&mut StringReader<'_>, usize) -> R<()>) -> R<()> {
    let start = r.cursor();
    one(r, start)?;
    for _ in 1..n {
        if !r.peek_is(' ') {
            r.set_cursor(start);
            return Err(SyntaxError);
        }
        r.skip();
        one(r, start)?;
    }
    Ok(())
}
fn vec3(r: &mut StringReader<'_>, ints: bool) -> R<()> {
    if r.peek_is('^') {
        coords(r, 3, &|r, s| local_double(r, s))
    } else if ints {
        coords(r, 3, &|r, _| world_int(r))
    } else {
        coords(r, 3, &|r, _| world_double(r))
    }
}
/// `ColumnPosArgument` / `Vec2Argument` / `RotationArgument`.
fn two(r: &mut StringReader<'_>, ints: bool) -> R<()> {
    if !r.can_read() {
        return Err(SyntaxError);
    }
    coords(r, 2, &|r, _| if ints { world_int(r) } else { world_double(r) })
}

/// Java's `String.split(" ")`: trailing empty strings are dropped.
fn java_split(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.split(' ').collect();
    while v.len() > 0 && v.last() == Some(&"") {
        v.pop();
    }
    v
}

/// `SharedSuggestionProvider.suggestCoordinates` / `suggest2DCoordinates`.
fn suggest_coordinates(mut b: SuggestionsBuilder<'_>, c: [String; 3], three: bool, valid: &dyn Fn(&str) -> bool) -> Suggest {
    let input = b.remaining();
    let mut result: Vec<String> = Vec::new();
    let [x, y, z] = c;
    if input.is_empty() {
        let full = if three { format!("{x} {y} {z}") } else { format!("{x} {z}") };
        if valid(&full) {
            result.push(x.clone());
            if three {
                result.push(format!("{x} {y}"));
            }
            result.push(full);
        }
    } else {
        let f = java_split(&input);
        if f.len() == 1 {
            let full = if three { format!("{} {y} {z}", f[0]) } else { format!("{} {z}", f[0]) };
            if valid(&full) {
                if three {
                    result.push(format!("{} {y}", f[0]));
                }
                result.push(full);
            }
        } else if f.len() == 2 && three {
            let full = format!("{} {} {z}", f[0], f[1]);
            if valid(&full) {
                result.push(full);
            }
        }
    }
    b.suggest_matching(result);
    Suggest::Local(b.build())
}

/// `Commands.createValidator(parser)`: the parser accepts the text (it need not consume it all).
fn validator(text: &str, parse: &dyn Fn(&mut StringReader<'_>) -> R<()>) -> bool {
    let u: Vec<u16> = text.encode_utf16().collect();
    parse(&mut StringReader::new(&u)).is_ok()
}

// ------------------------------------------------------------------ structural parsers

/// `ComponentPredicateParser` grammar (`item_predicate`): terminals skip whitespace first.
fn item_predicate(r: &mut StringReader<'_>, source: &ParseSource<'_>) -> R<()> {
    let ch = |r: &mut StringReader<'_>, c: char| -> bool {
        let save = r.cursor();
        r.skip_whitespace();
        if r.peek_is(c) {
            r.skip();
            true
        } else {
            r.set_cursor(save);
            false
        }
    };
    let start = r.cursor();
    let fail = |r: &mut StringReader<'_>| {
        r.set_cursor(start);
        Err(SyntaxError)
    };
    // type := element | '#' tag | '*'
    if ch(r, '#') {
        match read_identifier(r) {
            Ok(id) if source.env.registry_has_tag("minecraft:item", &id) => {}
            _ => return fail(r),
        }
    } else if !ch(r, '*') {
        match read_identifier(r) {
            Ok(id) if source.env.registry_contains("minecraft:item", &id) => {}
            _ => return fail(r),
        }
    }
    if !ch(r, '[') {
        return Ok(());
    }
    // '[' cut [conditions] ']' ; conditions := alternatives (',' conditions)? ;
    // alternatives := term ('|' alternatives)? ; term := test | '!' test
    if !ch(r, ']') {
        loop {
            loop {
                ch(r, '!');
                r.skip_whitespace();
                let Ok(_id) = read_identifier(r) else { return fail(r) };
                if ch(r, '=') || ch(r, '~') {
                    r.skip_whitespace();
                    if snbt::parse(r).is_err() {
                        return fail(r);
                    }
                }
                if !ch(r, '|') {
                    break;
                }
            }
            if !ch(r, ',') {
                break;
            }
        }
        if !ch(r, ']') {
            return fail(r);
        }
    }
    Ok(())
}

/// `NbtPathArgument.parse`.
fn nbt_path(r: &mut StringReader<'_>) -> R<()> {
    let mut first = true;
    let allowed = |c: u16| !matches!(char::from_u32(c as u32), Some(' ' | '"' | '\'' | '[' | ']' | '.' | '{' | '}'));
    let object_node = |r: &mut StringReader<'_>, empty: bool| -> R<()> {
        if empty {
            return Err(SyntaxError);
        }
        if r.peek_is('{') {
            snbt::parse_compound(r)?;
        }
        Ok(())
    };
    while r.can_read() && r.peek() != ' ' as u16 {
        if r.peek_is('"') || r.peek_is('\'') {
            let name = r.read_string()?;
            object_node(r, name.is_empty())?;
        } else if r.peek_is('[') {
            r.skip();
            if !r.can_read() {
                return Err(SyntaxError);
            }
            if r.peek_is('{') {
                snbt::parse_compound(r)?;
                r.expect(']')?;
            } else if r.peek_is(']') {
                r.skip();
            } else {
                r.read_int()?;
                r.expect(']')?;
            }
        } else if r.peek_is('{') {
            if !first {
                return Err(SyntaxError);
            }
            snbt::parse_compound(r)?;
        } else {
            let start = r.cursor();
            while r.can_read() && allowed(r.peek()) {
                r.skip();
            }
            object_node(r, r.cursor() == start)?;
        }
        first = false;
        if r.can_read() && !r.peek_is(' ') && !r.peek_is('[') && !r.peek_is('{') {
            r.expect('.')?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ the argument types

/// Properties an `ArgumentTypeInfo` serialises next to the parser id.
#[derive(Clone, Debug, PartialEq)]
pub enum Props {
    None,
    Float { min: Option<f32>, max: Option<f32> },
    Double { min: Option<f64>, max: Option<f64> },
    Integer { min: Option<i32>, max: Option<i32> },
    Long { min: Option<i64>, max: Option<i64> },
    /// 0 single word, 1 quotable phrase, 2 greedy phrase.
    String(i32),
    /// bit 0 single, bit 1 players only.
    Entity(u8),
    /// bit 0 multiple.
    ScoreHolder(u8),
    Time(i32),
    Registry(String),
}

/// A `minecraft:*` argument type.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    Entity { single: bool, players_only: bool },
    GameProfile,
    BlockPos,
    ColumnPos,
    Vec3,
    Vec2,
    BlockState,
    BlockPredicate,
    ItemStack,
    ItemPredicate,
    /// One of a fixed set of unquoted words (`team_color`, `gamemode`, `entity_anchor`, ...).
    Word(&'static [&'static str]),
    HexColor,
    /// `component`, `style`, `nbt_tag`: one SNBT value.
    Snbt,
    NbtCompound,
    NbtPath,
    Objective,
    ObjectiveCriteria,
    Operation,
    Particle,
    Angle,
    Rotation,
    ScoreboardSlot,
    ScoreHolder { multiple: bool },
    Swizzle,
    Team,
    Slot { single: bool },
    Identifier,
    Function,
    IntRange,
    FloatRange,
    Dimension,
    Time { minimum: i32 },
    ResourceOrTag(String),
    ResourceOrTagKey(String),
    Resource(String),
    ResourceKey(String),
    ResourceSelector(String),
    /// `loot_table`, `loot_predicate`, `loot_modifier`, `dialog`: an id or an inline value.
    ResourceOrId(&'static str),
    Uuid,
    /// 26.1.x `color` (`ColorArgument`): a `ChatFormatting` colour or `reset`, matched after
    /// `cleanName` (lower case, letters only).
    ChatColor,
    /// 26.3 `slot_source`: a slot range name, else a `slot_source` id or inline value.
    SlotSource,
}

const DISPLAY_SLOT_BASE: [&str; 3] = ["list", "sidebar", "below_name"];
fn display_slots() -> Vec<String> {
    DISPLAY_SLOT_BASE.iter().map(|s| s.to_string()).chain(TEAM_COLORS.iter().map(|c| format!("sidebar.team.{c}"))).collect()
}

/// `SlotRanges`: (name, number of slots).
fn slot_ranges() -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = vec![("contents".into(), 1)];
    for (prefix, size) in [("container.", 54), ("hotbar.", 9), ("inventory.", 27), ("enderchest.", 27), ("mob.inventory.", 8), ("horse.", 15)] {
        for i in 0..size {
            v.push((format!("{prefix}{i}"), 1));
        }
        v.push((format!("{prefix}*"), size));
    }
    for n in ["weapon", "weapon.mainhand", "weapon.offhand"] {
        v.push((n.into(), 1));
    }
    v.push(("weapon.*".into(), 2));
    for n in ["armor.head", "armor.chest", "armor.legs", "armor.feet", "armor.body"] {
        v.push((n.into(), 1));
    }
    v.push(("armor.*".into(), 5));
    for n in ["saddle", "horse.chest", "player.cursor"] {
        v.push((n.into(), 1));
    }
    for i in 0..4 {
        v.push((format!("player.crafting.{i}"), 1));
    }
    v.push(("player.crafting.*".into(), 4));
    v
}

fn registry_suggest(mut b: SuggestionsBuilder<'_>, source: &ParseSource<'_>, key: &str, tags: bool) -> Suggest {
    // ClientSuggestionProvider.suggestRegistryElements: unknown registry -> ask the server.
    if !source.env.has_registry(key) {
        return Suggest::AskServer;
    }
    if tags {
        b.suggest_resource_prefixed(source.env.registry_tags(key), "#");
    }
    b.suggest_resource(source.env.registry_elements(key));
    Suggest::Local(b.build())
}

fn entity_suggest(b: SuggestionsBuilder<'_>, source: &ParseSource<'_>, with_selected: bool) -> Suggest {
    let mut reader = StringReader::new(b.input);
    reader.set_cursor(b.start);
    let mut parser = EntitySelectorParser::new(source.allow_selectors, source.env);
    let _ = parser.parse(&mut reader);
    let env = source.env;
    let s = parser.fill_suggestions(&b, &|sb| {
        let mut names = env.online_player_names();
        if with_selected {
            names.extend(env.selected_entities());
        }
        sb.suggest_matching(names);
    });
    Suggest::Local(s)
}

impl ArgumentParser for Arg {
    fn parse(&self, r: &mut StringReader<'_>, source: &ParseSource<'_>) -> R<()> {
        let env = source.env;
        match self {
            Arg::Entity { single, players_only } => {
                let s = EntitySelectorParser::new(source.allow_selectors, env).parse(r)?;
                if (s.max_results > 1 && *single) || (s.includes_entities && *players_only && !s.current_entity) {
                    r.set_cursor(0);
                    return Err(SyntaxError);
                }
                Ok(())
            }
            Arg::GameProfile => {
                if r.peek_is('@') {
                    let s = EntitySelectorParser::new(source.allow_selectors, env).parse(r)?;
                    if s.includes_entities {
                        return Err(SyntaxError);
                    }
                } else {
                    read_token(r);
                }
                Ok(())
            }
            Arg::ScoreHolder { multiple } => {
                if r.peek_is('@') {
                    let s = EntitySelectorParser::new(source.allow_selectors, env).parse(r)?;
                    if !*multiple && s.max_results > 1 {
                        return Err(SyntaxError);
                    }
                } else {
                    read_token(r);
                }
                Ok(())
            }
            Arg::BlockPos => vec3(r, true),
            Arg::Vec3 => vec3(r, false),
            Arg::ColumnPos => two(r, true),
            Arg::Vec2 | Arg::Rotation => two(r, false),
            Arg::BlockState => blocks::BlockParser::new(source, false, true).parse(r),
            Arg::BlockPredicate => blocks::BlockParser::new(source, true, true).parse(r),
            Arg::ItemStack => blocks::parse_item(r, source),
            Arg::ItemPredicate => item_predicate(r, source),
            Arg::Word(words) => {
                let start = r.cursor();
                let w = String::from_utf16_lossy(r.read_unquoted_string());
                if words.contains(&w.as_str()) {
                    Ok(())
                } else {
                    // EntityAnchorArgument rewinds; the others leave the cursor. Either way it fails.
                    let _ = start;
                    Err(SyntaxError)
                }
            }
            Arg::ScoreboardSlot => {
                let w = String::from_utf16_lossy(r.read_unquoted_string());
                display_slots().contains(&w).then_some(()).ok_or(SyntaxError)
            }
            Arg::HexColor => {
                let w = String::from_utf16_lossy(r.read_unquoted_string());
                // Integer.parseInt(s, i, j, 16) accepts a sign in front of the digits of each group.
                let group = |g: &str| {
                    let d = g.strip_prefix(['+', '-']).unwrap_or(g);
                    !d.is_empty() && d.chars().all(|c| c.is_ascii_hexdigit())
                };
                let ok = match w.len() {
                    3 => w.chars().all(|c| c.is_ascii_hexdigit()),
                    6 => group(&w[0..2]) && group(&w[2..4]) && group(&w[4..6]),
                    _ => false,
                };
                ok.then_some(()).ok_or(SyntaxError)
            }
            Arg::Snbt => snbt::parse(r).map(|_| ()),
            Arg::NbtCompound => snbt::parse_compound(r),
            Arg::NbtPath => nbt_path(r),
            Arg::Objective | Arg::Team => {
                r.read_unquoted_string();
                Ok(())
            }
            Arg::ObjectiveCriteria => {
                let start = r.cursor();
                let id = read_token(r);
                let known = CUSTOM_CRITERIA.contains(&id.as_str())
                    || ["teamkill.", "killedByTeam."].iter().any(|p| id.strip_prefix(p).is_some_and(|c| TEAM_COLORS.contains(&c)))
                    || id.contains(':');
                if !known {
                    r.set_cursor(start);
                    return Err(SyntaxError);
                }
                Ok(())
            }
            Arg::Operation => {
                if !r.can_read() {
                    return Err(SyntaxError);
                }
                let t = read_token(r);
                ["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"].contains(&t.as_str()).then_some(()).ok_or(SyntaxError)
            }
            Arg::Particle => {
                let id = read_identifier(r)?;
                if !env.registry_contains("minecraft:particle_type", &id) {
                    return Err(SyntaxError);
                }
                if r.peek_is('{') {
                    snbt::parse_compound(r)?;
                } else if PARTICLES_WITH_REQUIRED_OPTIONS.contains(&id.as_str()) {
                    // readParticle: the type's codec decodes an empty compound and fails.
                    return Err(SyntaxError);
                }
                Ok(())
            }
            Arg::Angle => {
                if !r.can_read() {
                    return Err(SyntaxError);
                }
                is_relative(r);
                if r.can_read() && r.peek() != ' ' as u16 {
                    r.read_float()?;
                }
                Ok(())
            }
            Arg::Swizzle => {
                let mut seen = [false; 3];
                while r.can_read() && r.peek() != ' ' as u16 {
                    let i = match char::from_u32(r.read() as u32) {
                        Some('x') => 0,
                        Some('y') => 1,
                        Some('z') => 2,
                        _ => return Err(SyntaxError),
                    };
                    if seen[i] {
                        return Err(SyntaxError);
                    }
                    seen[i] = true;
                }
                Ok(())
            }
            Arg::Slot { single } => {
                let name = read_token(r);
                match slot_ranges().into_iter().find(|(n, _)| *n == name) {
                    Some((_, size)) if !*single || size == 1 => Ok(()),
                    _ => Err(SyntaxError),
                }
            }
            Arg::Identifier | Arg::Dimension => read_identifier(r).map(|_| ()),
            Arg::Function => {
                if r.peek_is('#') {
                    r.skip();
                }
                read_identifier(r).map(|_| ())
            }
            Arg::IntRange => bounds::ints(r).map(|_| ()),
            Arg::FloatRange => bounds::doubles(r).map(|_| ()),
            Arg::Time { minimum } => {
                let value = r.read_float()?;
                let unit = String::from_utf16_lossy(r.read_unquoted_string());
                let factor = match unit.as_str() {
                    "d" => 24000,
                    "s" => 20,
                    "t" | "" => 1,
                    _ => return Err(SyntaxError),
                };
                // Math.round(float): floor(x + 0.5), saturating.
                let ticks = ((value * factor as f32) as f64 + 0.5).floor().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
                (ticks >= *minimum).then_some(()).ok_or(SyntaxError)
            }
            Arg::ResourceOrTag(key) | Arg::ResourceOrTagKey(key) => {
                let check = matches!(self, Arg::ResourceOrTag(_));
                if r.peek_is('#') {
                    let cursor = r.cursor();
                    r.skip();
                    match read_identifier(r) {
                        Ok(id) if !check || env.registry_has_tag(key, &id) => Ok(()),
                        _ => {
                            r.set_cursor(cursor);
                            Err(SyntaxError)
                        }
                    }
                } else {
                    let id = read_identifier(r)?;
                    (!check || env.registry_contains(key, &id)).then_some(()).ok_or(SyntaxError)
                }
            }
            Arg::Resource(key) => {
                let id = read_identifier(r)?;
                env.registry_contains(key, &id).then_some(()).ok_or(SyntaxError)
            }
            Arg::ResourceKey(_) => read_identifier(r).map(|_| ()),
            Arg::ResourceSelector(key) => {
                let start = r.cursor();
                while r.can_read() && (is_allowed_in_identifier(r.peek()) || r.peek_is('*') || r.peek_is('?')) {
                    r.skip();
                }
                let mut pattern = r.text(start, r.cursor());
                if !pattern.contains(':') {
                    pattern = format!("minecraft:{pattern}");
                }
                env.registry_elements(key).iter().any(|e| wildcard_match(e, &pattern)).then_some(()).ok_or(SyntaxError)
            }
            Arg::ResourceOrId(key) => {
                // Grammar: an inline SNBT value, or an identifier that must exist when the client
                // has the registry (`elementLookup`).
                let start = r.cursor();
                let mut probe = r.clone();
                probe.skip_whitespace();
                let inline = probe.can_read() && matches!(char::from_u32(probe.peek() as u32), Some('{' | '[' | '"' | '\''));
                if inline {
                    return snbt::parse(r).map(|_| ());
                }
                let id = read_identifier(r)?;
                if env.has_registry(key) && !env.registry_contains(key, &id) {
                    r.set_cursor(start);
                    return Err(SyntaxError);
                }
                Ok(())
            }
            Arg::ChatColor => {
                let w = String::from_utf16_lossy(r.read_unquoted_string());
                let clean: String = w.to_lowercase().chars().filter(|c| c.is_ascii_lowercase()).collect();
                let ok = clean == "reset" || TEAM_COLORS.iter().any(|c| c.replace('_', "") == clean);
                ok.then_some(()).ok_or(SyntaxError)
            }
            Arg::SlotSource => {
                let start = r.cursor();
                let name = read_token(r);
                if slot_ranges().iter().any(|(n, _)| *n == name) {
                    return Ok(());
                }
                r.set_cursor(start);
                Arg::ResourceOrId("minecraft:slot_source").parse(r, source)
            }
            Arg::Uuid => {
                let start = r.cursor();
                let mut end = start;
                while end < r.total_len() && matches!(char::from_u32(r.slice(end, end + 1)[0] as u32), Some('-' | 'A'..='F' | 'a'..='f' | '0'..='9')) {
                    end += 1;
                }
                if end > start && is_java_uuid(&r.text(start, end)) {
                    r.set_cursor(end);
                    Ok(())
                } else {
                    Err(SyntaxError)
                }
            }
        }
    }

    fn list_suggestions(&self, mut b: SuggestionsBuilder<'_>, source: &ParseSource<'_>) -> Suggest {
        let env = source.env;
        let local = |b: SuggestionsBuilder<'_>| Suggest::Local(b.build());
        match self {
            Arg::Entity { players_only, .. } => entity_suggest(b, source, !*players_only),
            Arg::GameProfile => entity_suggest(b, source, false),
            Arg::BlockPos | Arg::Vec3 | Arg::ColumnPos | Arg::Vec2 => {
                let rem = b.remaining();
                let relevant = matches!(self, Arg::BlockPos | Arg::ColumnPos);
                let c = if rem.starts_with('^') {
                    ["^".to_string(), "^".to_string(), "^".to_string()]
                } else if relevant {
                    env.relevant_coordinates()
                } else {
                    env.absolute_coordinates()
                };
                let me = self.clone();
                let three = matches!(self, Arg::BlockPos | Arg::Vec3);
                suggest_coordinates(b, c, three, &|t| validator(t, &|r| me.parse(r, source)))
            }
            Arg::Word(words) => {
                b.suggest_matching(words.iter());
                local(b)
            }
            Arg::ScoreboardSlot => {
                b.suggest_matching(display_slots());
                local(b)
            }
            Arg::HexColor => {
                b.suggest_matching(["F00", "FF0000"]);
                local(b)
            }
            Arg::Objective => Suggest::AskServer,
            Arg::Operation => {
                b.suggest_matching(["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"]);
                local(b)
            }
            Arg::Team => {
                b.suggest_matching(env.all_teams());
                local(b)
            }
            Arg::BlockState => blocks::BlockParser::new(source, false, true).fill_suggestions(&b),
            Arg::BlockPredicate => blocks::BlockParser::new(source, true, true).fill_suggestions(&b),
            Arg::ItemStack => blocks::item_suggestions(&b, source),
            Arg::Particle => {
                b.suggest_resource(env.registry_elements("minecraft:particle_type"));
                local(b)
            }
            Arg::Slot { single } => {
                b.suggest_matching(slot_ranges().into_iter().filter(|(_, n)| !*single || *n == 1).map(|(n, _)| n));
                local(b)
            }
            Arg::Dimension => {
                b.suggest_resource(env.levels());
                local(b)
            }
            Arg::Time { .. } => {
                let rem: Vec<u16> = b.remaining_units().to_vec();
                let mut reader = StringReader::new(&rem);
                if reader.read_float().is_err() {
                    return local(b);
                }
                let mut off = b.create_offset(b.start + reader.cursor());
                off.suggest_matching(["d", "s", "t", ""]);
                local(off)
            }
            Arg::ResourceOrTag(key) | Arg::ResourceOrTagKey(key) => registry_suggest(b, source, key, true),
            Arg::Resource(key) | Arg::ResourceKey(key) | Arg::ResourceSelector(key) => registry_suggest(b, source, key, false),
            Arg::ResourceOrId(key) => registry_suggest(b, source, key, false),
            Arg::SlotSource => registry_suggest(b, source, "minecraft:slot_source", false),
            Arg::ChatColor => {
                b.suggest_matching(TEAM_COLORS.iter().copied().chain(["reset"]));
                local(b)
            }
            // No listSuggestions override in vanilla.
            Arg::Snbt | Arg::NbtCompound | Arg::NbtPath | Arg::Angle | Arg::Rotation | Arg::ScoreHolder { .. } | Arg::Swizzle | Arg::Identifier | Arg::Function | Arg::IntRange | Arg::FloatRange | Arg::Uuid => {
                local(b)
            }
            // Ported for parsing only: block/item/particle/criteria completion lists.
            // Not ported: the item predicate grammar's packrat error suggestions, the criteria list.
            Arg::ItemPredicate | Arg::ObjectiveCriteria => Suggest::Unknown,
        }
    }
}

/// Particle types whose options codec rejects an empty compound (`dust` without `{...}`), from the
/// real game (golden/ArgsGolden.java; the geyser ones exist from 26.2 on).
const PARTICLES_WITH_REQUIRED_OPTIONS: [&str; 19] = [
    "minecraft:block", "minecraft:block_crumble", "minecraft:block_marker", "minecraft:dust", "minecraft:dust_color_transition", "minecraft:dust_pillar",
    "minecraft:entity_effect", "minecraft:falling_dust", "minecraft:flash", "minecraft:geyser", "minecraft:geyser_base", "minecraft:geyser_plume",
    "minecraft:geyser_poof", "minecraft:item", "minecraft:sculk_charge", "minecraft:shriek", "minecraft:tinted_leaves", "minecraft:trail", "minecraft:vibration",
];

/// `FilenameUtils.wildcardMatch(text, pattern)` (case sensitive; `*` any run, `?` one character).
fn wildcard_match(text: &str, pattern: &str) -> bool {
    let (t, p): (Vec<char>, Vec<char>) = (text.chars().collect(), pattern.chars().collect());
    let (mut ti, mut pi, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// `brigadier:bool` suggestions (`BoolArgumentType.listSuggestions`).
struct Brigadier(BuiltinArgument);
impl ArgumentParser for Brigadier {
    fn parse(&self, r: &mut StringReader<'_>, source: &ParseSource<'_>) -> R<()> {
        self.0.parse(r, source)
    }
    fn is_signable(&self) -> bool {
        self.0.is_signable()
    }
    fn list_suggestions(&self, mut b: SuggestionsBuilder<'_>, _source: &ParseSource<'_>) -> Suggest {
        if self.0 == BuiltinArgument::Bool {
            let rem = b.remaining_lower();
            for v in ["true", "false"] {
                if v.starts_with(&rem) {
                    b.suggest(v);
                }
            }
            return Suggest::Local(b.build());
        }
        Suggest::Local(Suggestions::default())
    }
}

/// The parser for an entry of `ClientboundCommandsPacket`: `parser` is the registry name of the
/// argument type (`brigadier:integer`, `minecraft:entity`, ...). `None` for an unknown type
/// (vanilla cannot decode such a packet).
pub fn argument_for(parser: &str, props: &Props) -> Option<Box<dyn ArgumentParser>> {
    let b = |a: BuiltinArgument| -> Option<Box<dyn ArgumentParser>> { Some(Box::new(Brigadier(a))) };
    let a = |a: Arg| -> Option<Box<dyn ArgumentParser>> { Some(Box::new(a)) };
    let reg = || match props {
        Props::Registry(k) => parse_identifier(k).unwrap_or_else(|| k.clone()),
        _ => String::new(),
    };
    let name = parser.strip_prefix("minecraft:").unwrap_or(parser);
    match (name, props) {
        ("brigadier:bool", _) => b(BuiltinArgument::Bool),
        ("brigadier:float", Props::Float { min, max }) => b(BuiltinArgument::Float { min: min.unwrap_or(-f32::MAX), max: max.unwrap_or(f32::MAX) }),
        ("brigadier:double", Props::Double { min, max }) => b(BuiltinArgument::Double { min: min.unwrap_or(-f64::MAX), max: max.unwrap_or(f64::MAX) }),
        ("brigadier:integer", Props::Integer { min, max }) => b(BuiltinArgument::Integer { min: min.unwrap_or(i32::MIN), max: max.unwrap_or(i32::MAX) }),
        ("brigadier:long", Props::Long { min, max }) => b(BuiltinArgument::Long { min: min.unwrap_or(i64::MIN), max: max.unwrap_or(i64::MAX) }),
        ("brigadier:string", Props::String(k)) => b(BuiltinArgument::String(match k {
            0 => StringKind::SingleWord,
            1 => StringKind::QuotablePhrase,
            _ => StringKind::GreedyPhrase,
        })),
        ("message", _) => b(BuiltinArgument::Message),
        ("entity", Props::Entity(f)) => a(Arg::Entity { single: f & 1 != 0, players_only: f & 2 != 0 }),
        ("score_holder", Props::ScoreHolder(f)) => a(Arg::ScoreHolder { multiple: f & 1 != 0 }),
        ("time", Props::Time(m)) => a(Arg::Time { minimum: *m }),
        ("game_profile", _) => a(Arg::GameProfile),
        ("block_pos", _) => a(Arg::BlockPos),
        ("column_pos", _) => a(Arg::ColumnPos),
        ("vec3", _) => a(Arg::Vec3),
        ("vec2", _) => a(Arg::Vec2),
        ("block_state", _) => a(Arg::BlockState),
        ("block_predicate", _) => a(Arg::BlockPredicate),
        ("item_stack", _) => a(Arg::ItemStack),
        ("item_predicate", _) => a(Arg::ItemPredicate),
        ("team_color", _) => a(Arg::Word(&TEAM_COLORS)),
        ("hex_color", _) => a(Arg::HexColor),
        ("component" | "style" | "nbt_tag", _) => a(Arg::Snbt),
        ("nbt_compound_tag", _) => a(Arg::NbtCompound),
        ("nbt_path", _) => a(Arg::NbtPath),
        ("objective", _) => a(Arg::Objective),
        ("objective_criteria", _) => a(Arg::ObjectiveCriteria),
        ("operation", _) => a(Arg::Operation),
        ("particle", _) => a(Arg::Particle),
        ("angle", _) => a(Arg::Angle),
        ("rotation", _) => a(Arg::Rotation),
        ("scoreboard_slot", _) => a(Arg::ScoreboardSlot),
        ("swizzle", _) => a(Arg::Swizzle),
        ("team", _) => a(Arg::Team),
        ("item_slot", _) => a(Arg::Slot { single: true }),
        ("item_slots", _) => a(Arg::Slot { single: false }),
        ("resource_location", _) => a(Arg::Identifier),
        ("function", _) => a(Arg::Function),
        ("entity_anchor", _) => a(Arg::Word(&["feet", "eyes"])),
        ("int_range", _) => a(Arg::IntRange),
        ("float_range", _) => a(Arg::FloatRange),
        ("dimension", _) => a(Arg::Dimension),
        ("gamemode", _) => a(Arg::Word(&GAME_MODES)),
        ("resource_or_tag", _) => a(Arg::ResourceOrTag(reg())),
        ("resource_or_tag_key", _) => a(Arg::ResourceOrTagKey(reg())),
        ("resource", _) => a(Arg::Resource(reg())),
        ("resource_key", _) => a(Arg::ResourceKey(reg())),
        ("resource_selector", _) => a(Arg::ResourceSelector(reg())),
        ("template_mirror", _) => a(Arg::Word(&["none", "left_right", "front_back"])),
        ("template_rotation", _) => a(Arg::Word(&["none", "clockwise_90", "180", "counterclockwise_90"])),
        ("heightmap", _) => a(Arg::Word(&["world_surface", "ocean_floor", "motion_blocking", "motion_blocking_no_leaves"])),
        ("loot_table", _) => a(Arg::ResourceOrId("minecraft:loot_table")),
        ("loot_predicate", _) => a(Arg::ResourceOrId("minecraft:predicate")),
        ("loot_modifier", _) => a(Arg::ResourceOrId("minecraft:item_modifier")),
        ("dialog", _) => a(Arg::ResourceOrId("minecraft:dialog")),
        ("uuid", _) => a(Arg::Uuid),
        // 26.1.x
        ("color", _) => a(Arg::ChatColor),
        // 26.3
        ("context_float_provider", _) => a(Arg::ResourceOrId("minecraft:context_float_provider")),
        ("context_int_provider", _) => a(Arg::ResourceOrId("minecraft:context_int_provider")),
        ("feature", _) => a(Arg::ResourceOrId("minecraft:worldgen/feature")),
        ("slot_source", _) => a(Arg::SlotSource),
        ("swing_animation", _) => a(Arg::Word(&["none", "whack", "stab"])),
        _ => None,
    }
}
