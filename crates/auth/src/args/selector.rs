//! `EntitySelectorParser` and `EntitySelectorOptions`: `@e[type=!player,distance=..5]`, player
//! names and UUIDs. Only what decides whether the text parses and where it ends is kept, plus the
//! three facts argument types ask the result (`getMaxResults`, `includesEntities`,
//! `isSelfSelector`) and the suggestion state for the chat box.

use super::snbt;
use super::{bounds, read_identifier, GAME_MODES};
use crate::command::{Env, StringReader, SuggestionsBuilder, SyntaxError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectorError {
    /// `ERROR_MISSING_SELECTOR_TYPE`: `@` at the end of the input.
    MissingSelectorType,
    /// `ERROR_UNKNOWN_SELECTOR_TYPE`: `@` followed by something that is not `a e n p r s`.
    UnknownSelectorType,
    Other,
}
impl From<SyntaxError> for SelectorError {
    fn from(_: SyntaxError) -> Self {
        SelectorError::Other
    }
}
impl From<SelectorError> for SyntaxError {
    fn from(_: SelectorError) -> Self {
        SyntaxError
    }
}

/// What `EntitySelector` exposes to the argument types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector {
    pub max_results: i32,
    pub includes_entities: bool,
    /// `isSelfSelector()` (`@s`).
    pub current_entity: bool,
}

/// `InvertableSetOptionState.Limitation`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Limitation {
    #[default]
    None,
    Single,
    Multiple,
}

/// `InvertableSetOptionState`.
#[derive(Clone, Default, Debug)]
struct InvertableSet {
    state: Limitation,
    tags: Vec<String>,
}
impl InvertableSet {
    fn can_parse_positive(&self) -> bool {
        self.state == Limitation::None
    }
    fn can_parse_negative(&self) -> bool {
        self.state != Limitation::Single
    }
    fn can_parse_any(&self) -> bool {
        self.state != Limitation::Single
    }
    fn can_parse_tag(&self, tag: &str) -> bool {
        self.can_parse_negative() && !self.tags.iter().any(|t| t == tag)
    }
    fn can_parse_element(&self, inverted: bool) -> bool {
        if inverted {
            self.can_parse_negative()
        } else {
            self.can_parse_positive()
        }
    }
    fn mark_element(&mut self, inverted: bool) {
        self.state = if inverted { Limitation::Multiple } else { Limitation::Single };
    }
    fn mark_tag(&mut self, tag: String) {
        self.state = Limitation::Multiple;
        self.tags.push(tag);
    }
}

/// Which suggestion function the parser had installed when it stopped (`this.suggestions`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Suggesting {
    NameOrSelector,
    Name,
    Selector,
    OpenOptions,
    OptionsKeyOrClose,
    OptionsKey,
    OptionsNextOrClose,
    Nothing,
    /// The `gamemode` option's value: (may add normal, may add inverted).
    GameMode(bool, bool),
    /// The `type` option's value.
    Type,
}

const OPTION_NAMES: [&str; 22] = [
    "name", "distance", "level", "x", "y", "z", "dx", "dy", "dz", "x_rotation", "y_rotation", "limit", "sort", "gamemode", "team", "type", "tag", "nbt", "scores",
    "advancements", "predicate", "",
];

pub struct EntitySelectorParser<'e> {
    allow_selectors: bool,
    env: &'e dyn Env,
    max_results: i32,
    includes_entities: bool,
    current_entity: bool,
    has_distance: bool,
    has_level: bool,
    has: [bool; 8], // x y z dx dy dz rotX rotY
    limited: bool,
    sorted: bool,
    scores: bool,
    advancements: bool,
    name_option: InvertableSet,
    gamemode_option: InvertableSet,
    team_option: InvertableSet,
    type_option: InvertableSet,
    /// 26.1.x only: `type != null` (`isTypeLimited`) and `typeInverse`.
    type_limited: bool,
    type_inverse: bool,
    suggesting: Suggesting,
    start_position: usize,
    /// The reader's cursor when parsing stopped (`fillSuggestions` offsets its builder here).
    end_cursor: usize,
}

impl<'e> EntitySelectorParser<'e> {
    pub fn new(allow_selectors: bool, env: &'e dyn Env) -> Self {
        EntitySelectorParser {
            allow_selectors,
            env,
            max_results: 0,
            includes_entities: false,
            current_entity: false,
            has_distance: false,
            has_level: false,
            has: [false; 8],
            limited: false,
            sorted: false,
            scores: false,
            advancements: false,
            name_option: Default::default(),
            gamemode_option: Default::default(),
            team_option: Default::default(),
            type_option: Default::default(),
            type_limited: false,
            type_inverse: false,
            suggesting: Suggesting::NameOrSelector,
            start_position: 0,
            end_cursor: 0,
        }
    }

    /// `parse()`.
    pub fn parse(&mut self, r: &mut StringReader<'_>) -> Result<Selector, SelectorError> {
        let res = self.parse_inner(r);
        self.end_cursor = r.cursor();
        res.map(|()| Selector { max_results: self.max_results, includes_entities: self.includes_entities, current_entity: self.current_entity })
    }

    fn parse_inner(&mut self, r: &mut StringReader<'_>) -> Result<(), SelectorError> {
        self.start_position = r.cursor();
        self.suggesting = Suggesting::NameOrSelector;
        if r.peek_is('@') {
            if !self.allow_selectors {
                return Err(SelectorError::Other); // ERROR_SELECTORS_NOT_ALLOWED
            }
            r.skip();
            self.parse_selector(r)
        } else {
            self.parse_name_or_uuid(r)
        }
    }

    /// `parseSelector()`.
    fn parse_selector(&mut self, r: &mut StringReader<'_>) -> Result<(), SelectorError> {
        self.suggesting = Suggesting::Selector;
        if !r.can_read() {
            return Err(SelectorError::MissingSelectorType);
        }
        let start = r.cursor();
        let ty = r.read();
        match char::from_u32(ty as u32) {
            Some('a') => {
                self.max_results = i32::MAX;
                self.includes_entities = false;
                self.type_limited = true; // limitToType(PLAYER)
            }
            Some('e') => {
                self.max_results = i32::MAX;
                self.includes_entities = true;
            }
            Some('n') => {
                self.max_results = 1;
                self.includes_entities = true;
            }
            Some('p') | Some('r') => {
                self.max_results = 1;
                self.includes_entities = false;
                self.type_limited = true;
            }
            Some('s') => {
                self.max_results = 1;
                self.includes_entities = true;
                self.current_entity = true;
            }
            _ => {
                r.set_cursor(start);
                return Err(SelectorError::UnknownSelectorType);
            }
        }
        self.suggesting = Suggesting::OpenOptions;
        if r.peek_is('[') {
            r.skip();
            self.suggesting = Suggesting::OptionsKeyOrClose;
            self.parse_options(r)?;
        }
        Ok(())
    }

    /// `parseNameOrUUID()`.
    fn parse_name_or_uuid(&mut self, r: &mut StringReader<'_>) -> Result<(), SelectorError> {
        if r.can_read() {
            self.suggesting = Suggesting::Name;
        }
        let start = r.cursor();
        let name = r.read_string()?;
        if super::is_java_uuid(&String::from_utf16_lossy(&name)) {
            self.includes_entities = true;
        } else {
            if name.is_empty() || name.len() > 16 {
                r.set_cursor(start);
                return Err(SelectorError::Other); // ERROR_INVALID_NAME_OR_UUID
            }
            self.includes_entities = false;
        }
        self.max_results = 1;
        Ok(())
    }

    /// `parseOptions()`.
    fn parse_options(&mut self, r: &mut StringReader<'_>) -> Result<(), SelectorError> {
        self.suggesting = Suggesting::OptionsKey;
        r.skip_whitespace();
        while r.can_read() && !r.peek_is(']') {
            r.skip_whitespace();
            let start = r.cursor();
            let key = String::from_utf16_lossy(&r.read_string()?);
            // EntitySelectorOptions.get(parser, key, start)
            if !OPTION_NAMES[..21].contains(&key.as_str()) || !self.can_use(&key) {
                r.set_cursor(start);
                return Err(SelectorError::Other);
            }
            r.skip_whitespace();
            if !r.peek_is('=') {
                r.set_cursor(start);
                return Err(SelectorError::Other); // ERROR_EXPECTED_OPTION_VALUE
            }
            r.skip();
            r.skip_whitespace();
            self.suggesting = Suggesting::Nothing;
            self.handle(&key, r)?;
            r.skip_whitespace();
            self.suggesting = Suggesting::OptionsNextOrClose;
            if r.can_read() {
                if !r.peek_is(',') {
                    if !r.peek_is(']') {
                        return Err(SelectorError::Other); // ERROR_EXPECTED_END_OF_OPTIONS
                    }
                    break;
                }
                r.skip();
                self.suggesting = Suggesting::OptionsKey;
            }
        }
        if r.can_read() {
            r.skip();
            self.suggesting = Suggesting::Nothing;
            Ok(())
        } else {
            Err(SelectorError::Other) // ERROR_EXPECTED_END_OF_OPTIONS
        }
    }

    /// The `canUse` predicate each option was registered with.
    fn can_use(&self, key: &str) -> bool {
        match key {
            "name" => self.name_option.can_parse_any(),
            "distance" => !self.has_distance,
            "level" => !self.has_level,
            "x" => !self.has[0],
            "y" => !self.has[1],
            "z" => !self.has[2],
            "dx" => !self.has[3],
            "dy" => !self.has[4],
            "dz" => !self.has[5],
            "x_rotation" => !self.has[6],
            "y_rotation" => !self.has[7],
            "limit" => !self.current_entity && !self.limited,
            "sort" => !self.current_entity && !self.sorted,
            "gamemode" => self.gamemode_option.can_parse_any(),
            "team" => self.team_option.can_parse_any(),
            "type" if self.env.legacy_selector_options() => !self.type_limited,
            "type" => self.type_option.can_parse_any(),
            "scores" => !self.scores,
            "advancements" => !self.advancements,
            _ => true, // tag, nbt, predicate: ALWAYS_AVAILABLE
        }
    }

    /// `shouldInvertValue()`.
    fn should_invert_value(r: &mut StringReader<'_>) -> bool {
        r.skip_whitespace();
        if r.peek_is('!') {
            r.skip();
            r.skip_whitespace();
            true
        } else {
            false
        }
    }

    /// `isTag()`.
    fn is_tag(r: &mut StringReader<'_>) -> bool {
        r.skip_whitespace();
        if r.peek_is('#') {
            r.skip();
            r.skip_whitespace();
            true
        } else {
            false
        }
    }

    /// The option's `Modifier.handle(parser)`.
    fn handle(&mut self, key: &str, r: &mut StringReader<'_>) -> Result<(), SelectorError> {
        let rollback = |r: &mut StringReader<'_>, start: usize| -> SelectorError {
            r.set_cursor(start);
            SelectorError::Other
        };
        match key {
            "name" => {
                let start = r.cursor();
                let inverted = Self::should_invert_value(r);
                r.read_string()?;
                if !self.name_option.can_parse_element(inverted) {
                    return Err(rollback(r, start));
                }
                self.name_option.mark_element(inverted);
            }
            "distance" => {
                let start = r.cursor();
                let (min, max) = bounds::doubles(r)?;
                if min.is_some_and(|v| v < 0.0) || max.is_some_and(|v| v < 0.0) {
                    return Err(rollback(r, start)); // ERROR_RANGE_NEGATIVE
                }
                self.has_distance = true;
            }
            "level" => {
                let start = r.cursor();
                let (min, max) = bounds::ints(r)?;
                if min.is_some_and(|v| v < 0) || max.is_some_and(|v| v < 0) {
                    return Err(rollback(r, start)); // ERROR_LEVEL_NEGATIVE
                }
                self.has_level = true;
                self.includes_entities = false;
            }
            "x" | "y" | "z" | "dx" | "dy" | "dz" => {
                r.read_double()?;
                let i = ["x", "y", "z", "dx", "dy", "dz"].iter().position(|k| *k == key).unwrap();
                self.has[i] = true;
            }
            "x_rotation" => {
                bounds::float_degrees(r)?;
                self.has[6] = true;
            }
            "y_rotation" => {
                bounds::float_degrees(r)?;
                self.has[7] = true;
            }
            "limit" => {
                let start = r.cursor();
                let count = r.read_int()?;
                if count < 1 {
                    return Err(rollback(r, start)); // ERROR_LIMIT_TOO_SMALL
                }
                self.max_results = count;
                self.limited = true;
            }
            "sort" => {
                let start = r.cursor();
                let name = String::from_utf16_lossy(r.read_unquoted_string());
                if !matches!(name.as_str(), "nearest" | "furthest" | "random" | "arbitrary") {
                    return Err(rollback(r, start)); // ERROR_SORT_UNKNOWN
                }
                self.sorted = true;
            }
            "gamemode" => {
                self.suggesting = Suggesting::GameMode(self.gamemode_option.can_parse_positive(), self.gamemode_option.can_parse_negative());
                let start = r.cursor();
                let inverted = Self::should_invert_value(r);
                if !self.gamemode_option.can_parse_element(inverted) {
                    return Err(rollback(r, start));
                }
                let name = String::from_utf16_lossy(r.read_unquoted_string());
                if !GAME_MODES.contains(&name.as_str()) {
                    return Err(rollback(r, start)); // ERROR_GAME_MODE_INVALID
                }
                self.includes_entities = false;
                self.gamemode_option.mark_element(inverted);
            }
            "team" => {
                let start = r.cursor();
                let inverted = Self::should_invert_value(r);
                r.read_unquoted_string();
                // 26.1.x has no such check: `team=!a,team=b` parses there.
                if !self.env.legacy_selector_options() && !self.team_option.can_parse_element(inverted) {
                    return Err(rollback(r, start));
                }
                self.team_option.mark_element(inverted);
            }
            "type" if self.env.legacy_selector_options() => {
                self.suggesting = Suggesting::Type;
                let start = r.cursor();
                let inverted = Self::should_invert_value(r);
                if self.type_inverse && !inverted {
                    return Err(rollback(r, start));
                }
                if inverted {
                    self.type_inverse = true;
                    self.type_option.mark_element(true);
                }
                if Self::is_tag(r) {
                    read_identifier(r)?;
                } else {
                    let id = read_identifier(r)?;
                    if !self.env.registry_contains("minecraft:entity_type", &id) {
                        return Err(rollback(r, start));
                    }
                    if id == "minecraft:player" && !inverted {
                        self.includes_entities = false;
                    }
                    if !inverted {
                        self.type_limited = true;
                        self.type_option.mark_element(false);
                    }
                }
            }
            "type" => {
                self.suggesting = Suggesting::Type;
                let start = r.cursor();
                let inverted = Self::should_invert_value(r);
                if Self::is_tag(r) {
                    if !self.type_option.can_parse_negative() {
                        return Err(rollback(r, start));
                    }
                    let id = read_identifier(r)?;
                    if !self.type_option.can_parse_tag(&id) {
                        return Err(rollback(r, start));
                    }
                    self.type_option.mark_tag(id);
                } else {
                    if !self.type_option.can_parse_element(inverted) {
                        return Err(rollback(r, start));
                    }
                    let id = read_identifier(r)?;
                    if !self.env.registry_contains("minecraft:entity_type", &id) {
                        return Err(rollback(r, start)); // ERROR_ENTITY_TYPE_INVALID
                    }
                    if id == "minecraft:player" && !inverted {
                        self.includes_entities = false;
                    }
                    self.type_option.mark_element(inverted);
                }
            }
            "tag" => {
                Self::should_invert_value(r);
                r.read_unquoted_string();
            }
            "nbt" => {
                Self::should_invert_value(r);
                // TagParser.parseCompoundAsArgument
                if snbt::parse(r)? != snbt::Kind::Compound {
                    return Err(SelectorError::Other);
                }
            }
            "scores" => {
                r.expect('{')?;
                r.skip_whitespace();
                while r.can_read() && !r.peek_is('}') {
                    r.skip_whitespace();
                    r.read_unquoted_string();
                    r.skip_whitespace();
                    r.expect('=')?;
                    r.skip_whitespace();
                    bounds::ints(r)?;
                    r.skip_whitespace();
                    if r.peek_is(',') {
                        r.skip();
                    }
                }
                r.expect('}')?;
                self.scores = true;
            }
            "advancements" => {
                r.expect('{')?;
                r.skip_whitespace();
                let mut any = false;
                while r.can_read() && !r.peek_is('}') {
                    any = true;
                    r.skip_whitespace();
                    read_identifier(r)?;
                    r.skip_whitespace();
                    r.expect('=')?;
                    r.skip_whitespace();
                    if r.peek_is('{') {
                        r.skip_whitespace();
                        r.expect('{')?;
                        r.skip_whitespace();
                        while r.can_read() && !r.peek_is('}') {
                            r.skip_whitespace();
                            r.read_unquoted_string();
                            r.skip_whitespace();
                            r.expect('=')?;
                            r.skip_whitespace();
                            r.read_boolean()?;
                            r.skip_whitespace();
                            if r.peek_is(',') {
                                r.skip();
                            }
                        }
                        r.skip_whitespace();
                        r.expect('}')?;
                        r.skip_whitespace();
                    } else {
                        r.read_boolean()?;
                    }
                    r.skip_whitespace();
                    if r.peek_is(',') {
                        r.skip();
                    }
                }
                r.expect('}')?;
                // `setIncludesEntities(false)` is inside the `if (!expected.isEmpty())` block.
                if any {
                    self.includes_entities = false;
                }
                self.advancements = true;
            }
            "predicate" => {
                Self::should_invert_value(r);
                read_identifier(r)?;
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    /// `fillSuggestions(builder, names)`: `names` adds the caller's name suggestions (online
    /// players, or players plus the entity under the crosshair) to the builder it is given.
    pub fn fill_suggestions<'a>(&self, builder: &SuggestionsBuilder<'a>, names: &dyn Fn(&mut SuggestionsBuilder<'a>)) -> crate::command::Suggestions {
        let mut b = builder.create_offset(self.end_cursor);
        let selectors = |b: &mut SuggestionsBuilder<'a>| {
            for s in ["@p", "@a", "@r", "@s", "@e", "@n"] {
                b.suggest(s);
            }
        };
        match &self.suggesting {
            Suggesting::NameOrSelector => {
                names(&mut b);
                if self.allow_selectors {
                    selectors(&mut b);
                }
            }
            Suggesting::Name => {
                let mut sub = b.create_offset(self.start_position);
                names(&mut sub);
                b.add(sub);
            }
            Suggesting::Selector => {
                let mut sub = b.create_offset(b.start.saturating_sub(1));
                selectors(&mut sub);
                b.add(sub);
            }
            Suggesting::OpenOptions => b.suggest("["),
            Suggesting::OptionsKeyOrClose => {
                b.suggest("]");
                self.suggest_names(&mut b);
            }
            Suggesting::OptionsKey => self.suggest_names(&mut b),
            Suggesting::OptionsNextOrClose => {
                b.suggest(",");
                b.suggest("]");
            }
            Suggesting::Nothing => {}
            Suggesting::GameMode(normal, inverted) => {
                let mut prefix = b.remaining_lower();
                let (mut add_normal, mut add_inverted) = (*normal, *inverted);
                if !prefix.is_empty() {
                    if prefix.starts_with('!') {
                        add_normal = false;
                        prefix = prefix[1..].to_owned();
                    } else {
                        add_inverted = false;
                    }
                }
                for name in GAME_MODES {
                    if name.starts_with(&prefix) {
                        if add_inverted {
                            b.suggest(&format!("!{name}"));
                        }
                        if add_normal {
                            b.suggest(name);
                        }
                    }
                }
            }
            Suggesting::Type => {
                let ids = self.env.registry_elements("minecraft:entity_type");
                if self.type_option.can_parse_negative() {
                    b.suggest_resource_prefixed(ids.iter(), "!");
                }
                if self.type_option.can_parse_positive() {
                    b.suggest_resource(ids.iter());
                }
                if self.type_option.can_parse_negative() {
                    let tags: Vec<String> = self.env.registry_tags("minecraft:entity_type").into_iter().filter(|t| self.type_option.can_parse_tag(t)).collect();
                    if !tags.is_empty() {
                        b.suggest_resource_prefixed(tags.iter(), "#");
                        b.suggest_resource_prefixed(tags.iter(), "!#");
                    }
                }
            }
        }
        b.build()
    }

    /// `EntitySelectorOptions.suggestNames(parser, builder)`.
    fn suggest_names(&self, b: &mut SuggestionsBuilder<'_>) {
        let prefix = b.remaining_lower();
        for key in &OPTION_NAMES[..21] {
            if self.can_use(key) && key.starts_with(&prefix) {
                b.suggest(&format!("{key}="));
            }
        }
    }
}
