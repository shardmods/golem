//! `BlockStateParser` and `ItemParser` (26.1.2, 26.2 and 26.3 are identical): one state machine
//! that both parses and remembers which completion list applies where the parse stopped
//! (`this.suggestions = ...`), so `fillSuggestions` is the parse plus that list.

use super::{read_identifier, snbt};
use crate::command::{ParseSource, StringReader, Suggest, SuggestionsBuilder, SyntaxError};

type R<T> = Result<T, SyntaxError>;

/// `DataComponentType.isTransient()` (no persistent codec) in every supported version.
pub const TRANSIENT_COMPONENTS: [&str; 3] = ["minecraft:creative_slot_lock", "minecraft:additional_trade_cost", "minecraft:map_post_processing"];

fn is_transient(id: &str) -> bool {
    TRANSIENT_COMPONENTS.contains(&id)
}

/// `Property.getValue(raw)`: integer properties use `Integer.parseInt` (a leading `+`/`-` and
/// leading zeros are accepted) and then the allowed set; the others match by name.
fn property_value(values: &[String], raw: &str) -> Option<String> {
    if is_int_property(values) {
        let v = java_parse_int(raw)?;
        let s = v.to_string();
        return values.contains(&s).then_some(s);
    }
    values.iter().find(|v| *v == raw).cloned()
}

fn is_int_property(values: &[String]) -> bool {
    !values.is_empty() && values.iter().all(|v| v.parse::<i32>().is_ok())
}

fn java_parse_int(s: &str) -> Option<i32> {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<i32>().ok().or_else(|| if s.starts_with('+') { s[1..].parse().ok() } else { None })
}

/// `addSuggestions(builder, property)`: integers as `IntegerSuggestion`s.
fn add_values(b: &mut SuggestionsBuilder<'_>, values: &[String]) {
    if is_int_property(values) {
        for v in values {
            b.suggest_int(v.parse().unwrap());
        }
    } else {
        for v in values {
            b.suggest(v);
        }
    }
}

#[derive(Clone)]
enum BlockSugg {
    Nothing,
    Item,
    BlockIdOrTag,
    Tag,
    OpenVaguePropertiesOrNbt,
    OpenNbt,
    OpenPropertiesOrNbt,
    PropertyNameOrEnd,
    VaguePropertyNameOrEnd,
    PropertyName,
    VaguePropertyName,
    Equals,
    Values(Vec<String>),
    NextPropertyOrEnd,
    VagueValue(String),
}

const BLOCK: &str = "minecraft:block";

/// `BlockStateParser`.
pub struct BlockParser<'s, 'e> {
    source: &'s ParseSource<'e>,
    for_testing: bool,
    allow_nbt: bool,
    id: String,
    /// `definition.getProperties()`: name -> values.
    definition: Option<Vec<(String, Vec<String>)>>,
    properties: Vec<String>,
    vague_properties: Vec<String>,
    tag: Option<Vec<String>>,
    suggestions: BlockSugg,
}

impl<'s, 'e> BlockParser<'s, 'e> {
    pub fn new(source: &'s ParseSource<'e>, for_testing: bool, allow_nbt: bool) -> Self {
        BlockParser { source, for_testing, allow_nbt, id: String::new(), definition: None, properties: Vec::new(), vague_properties: Vec::new(), tag: None, suggestions: BlockSugg::Nothing }
    }

    /// `parseForBlock` / `parseForTesting`: the cursor goes back to the start on failure.
    pub fn parse(mut self, r: &mut StringReader<'_>) -> R<()> {
        let cursor = r.cursor();
        let res = self.run(r);
        if res.is_err() {
            r.set_cursor(cursor);
        }
        res
    }

    /// `fillSuggestions(blocks, builder, forTesting, allowNbt)`.
    pub fn fill_suggestions(mut self, b: &SuggestionsBuilder<'_>) -> Suggest {
        let mut r = StringReader::new(b.input);
        r.set_cursor(b.start);
        let _ = self.run(&mut r);
        let mut o = b.create_offset(r.cursor());
        self.suggest(&mut o);
        Suggest::Local(o.build())
    }

    fn run(&mut self, r: &mut StringReader<'_>) -> R<()> {
        self.suggestions = if self.for_testing { BlockSugg::BlockIdOrTag } else { BlockSugg::Item };
        if r.peek_is('#') {
            self.read_tag(r)?;
            self.suggestions = BlockSugg::OpenVaguePropertiesOrNbt;
            if r.peek_is('[') {
                self.read_vague_properties(r)?;
                self.suggestions = BlockSugg::OpenNbt;
            }
        } else {
            self.read_block(r)?;
            self.suggestions = BlockSugg::OpenPropertiesOrNbt;
            if r.peek_is('[') {
                self.read_properties(r)?;
                self.suggestions = BlockSugg::OpenNbt;
            }
        }
        if self.allow_nbt && r.peek_is('{') {
            self.suggestions = BlockSugg::Nothing;
            snbt::parse_compound(r)?;
        }
        Ok(())
    }

    fn read_block(&mut self, r: &mut StringReader<'_>) -> R<()> {
        let start = r.cursor();
        self.id = read_identifier(r)?;
        if !self.source.env.registry_contains(BLOCK, &self.id) {
            r.set_cursor(start);
            return Err(SyntaxError);
        }
        self.definition = Some(self.source.env.block_properties(&self.id));
        Ok(())
    }

    fn read_tag(&mut self, r: &mut StringReader<'_>) -> R<()> {
        if !self.for_testing {
            return Err(SyntaxError);
        }
        let start = r.cursor();
        r.expect('#')?;
        self.suggestions = BlockSugg::Tag;
        let id = read_identifier(r)?;
        if !self.source.env.registry_has_tag(BLOCK, &id) {
            r.set_cursor(start);
            return Err(SyntaxError);
        }
        self.tag = Some(self.source.env.registry_tag_elements(BLOCK, &id));
        Ok(())
    }

    fn read_properties(&mut self, r: &mut StringReader<'_>) -> R<()> {
        r.skip();
        self.suggestions = BlockSugg::PropertyNameOrEnd;
        r.skip_whitespace();
        let def = self.definition.clone().unwrap_or_default();
        while r.can_read() && !r.peek_is(']') {
            r.skip_whitespace();
            let key_start = r.cursor();
            let key = String::from_utf16_lossy(&r.read_string()?);
            let Some((_, values)) = def.iter().find(|(n, _)| *n == key) else {
                r.set_cursor(key_start);
                return Err(SyntaxError); // ERROR_UNKNOWN_PROPERTY
            };
            if self.properties.contains(&key) {
                r.set_cursor(key_start);
                return Err(SyntaxError); // ERROR_DUPLICATE_PROPERTY
            }
            r.skip_whitespace();
            self.suggestions = BlockSugg::Equals;
            if !r.peek_is('=') {
                return Err(SyntaxError); // ERROR_EXPECTED_VALUE
            }
            r.skip();
            r.skip_whitespace();
            self.suggestions = BlockSugg::Values(values.clone());
            let start = r.cursor();
            let raw = String::from_utf16_lossy(&r.read_string()?);
            if property_value(values, &raw).is_none() {
                r.set_cursor(start);
                return Err(SyntaxError); // ERROR_INVALID_VALUE
            }
            self.properties.push(key);
            self.suggestions = BlockSugg::NextPropertyOrEnd;
            r.skip_whitespace();
            if r.can_read() {
                if !r.peek_is(',') {
                    if !r.peek_is(']') {
                        return Err(SyntaxError);
                    }
                    break;
                }
                r.skip();
                self.suggestions = BlockSugg::PropertyName;
            }
        }
        if r.can_read() {
            r.skip();
            Ok(())
        } else {
            Err(SyntaxError) // ERROR_EXPECTED_END_OF_PROPERTIES
        }
    }

    fn read_vague_properties(&mut self, r: &mut StringReader<'_>) -> R<()> {
        r.skip();
        self.suggestions = BlockSugg::VaguePropertyNameOrEnd;
        let mut value_start: Option<usize> = None;
        r.skip_whitespace();
        while r.can_read() && !r.peek_is(']') {
            r.skip_whitespace();
            let key_start = r.cursor();
            let key = String::from_utf16_lossy(&r.read_string()?);
            if self.vague_properties.contains(&key) {
                r.set_cursor(key_start);
                return Err(SyntaxError);
            }
            r.skip_whitespace();
            if !r.peek_is('=') {
                r.set_cursor(key_start);
                return Err(SyntaxError);
            }
            r.skip();
            r.skip_whitespace();
            self.suggestions = BlockSugg::VagueValue(key.clone());
            value_start = Some(r.cursor());
            r.read_string()?;
            self.vague_properties.push(key);
            r.skip_whitespace();
            if r.can_read() {
                value_start = None;
                if !r.peek_is(',') {
                    if !r.peek_is(']') {
                        return Err(SyntaxError);
                    }
                    break;
                }
                r.skip();
                self.suggestions = BlockSugg::VaguePropertyName;
            }
        }
        if r.can_read() {
            r.skip();
            Ok(())
        } else {
            if let Some(v) = value_start {
                r.set_cursor(v);
            }
            Err(SyntaxError)
        }
    }

    fn tag_blocks(&self) -> Vec<(Vec<(String, Vec<String>)>, bool)> {
        let env = self.source.env;
        self.tag.iter().flatten().map(|b| (env.block_properties(b), env.block_has_entity(b))).collect()
    }

    fn has_block_entity(&self) -> bool {
        if self.definition.is_some() {
            return self.source.env.block_has_entity(&self.id);
        }
        self.tag_blocks().iter().any(|(_, e)| *e)
    }

    fn suggest(&self, b: &mut SuggestionsBuilder<'_>) {
        let env = self.source.env;
        let empty = b.remaining_units().is_empty();
        let prefix = b.remaining_lower();
        let def = self.definition.clone().unwrap_or_default();
        let property_name = |b: &mut SuggestionsBuilder<'_>| {
            for (name, _) in &def {
                if !self.properties.contains(name) && name.starts_with(&prefix) {
                    b.suggest(&format!("{name}="));
                }
            }
        };
        let vague_property_name = |b: &mut SuggestionsBuilder<'_>| {
            for (props, _) in self.tag_blocks() {
                for (name, _) in props {
                    if !self.vague_properties.contains(&name) && name.starts_with(&prefix) {
                        b.suggest(&format!("{name}="));
                    }
                }
            }
        };
        match &self.suggestions {
            BlockSugg::Nothing => {}
            BlockSugg::Item => b.suggest_resource(env.registry_elements(BLOCK)),
            BlockSugg::Tag => b.suggest_resource_prefixed(env.registry_tags(BLOCK), "#"),
            BlockSugg::BlockIdOrTag => {
                b.suggest_resource_prefixed(env.registry_tags(BLOCK), "#");
                b.suggest_resource(env.registry_elements(BLOCK));
            }
            BlockSugg::PropertyNameOrEnd => {
                if empty {
                    b.suggest("]");
                }
                property_name(b);
            }
            BlockSugg::VaguePropertyNameOrEnd => {
                if empty {
                    b.suggest("]");
                }
                vague_property_name(b);
            }
            BlockSugg::PropertyName => property_name(b),
            BlockSugg::VaguePropertyName => vague_property_name(b),
            BlockSugg::OpenNbt => {
                if empty && self.has_block_entity() {
                    b.suggest("{");
                }
            }
            BlockSugg::Equals => {
                if empty {
                    b.suggest("=");
                }
            }
            BlockSugg::NextPropertyOrEnd => {
                if empty {
                    b.suggest("]");
                }
                if empty && self.properties.len() < def.len() {
                    b.suggest(",");
                }
            }
            BlockSugg::Values(values) => add_values(b, values),
            BlockSugg::VagueValue(key) => {
                let mut has_more = false;
                for (props, _) in self.tag_blocks() {
                    if let Some((_, values)) = props.iter().find(|(n, _)| n == key) {
                        add_values(b, values);
                    }
                    if !has_more && props.iter().any(|(n, _)| !self.vague_properties.contains(n)) {
                        has_more = true;
                    }
                }
                if has_more {
                    b.suggest(",");
                }
                b.suggest("]");
            }
            BlockSugg::OpenVaguePropertiesOrNbt => {
                if empty && self.tag.is_some() {
                    let blocks = self.tag_blocks();
                    if blocks.iter().any(|(p, _)| !p.is_empty()) {
                        b.suggest("[");
                    }
                    if blocks.iter().any(|(_, e)| *e) {
                        b.suggest("{");
                    }
                }
            }
            BlockSugg::OpenPropertiesOrNbt => {
                if empty {
                    if !def.is_empty() {
                        b.suggest("[");
                    }
                    if env.block_has_entity(&self.id) {
                        b.suggest("{");
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum ItemSugg {
    Nothing,
    Item,
    StartComponents,
    ComponentAssignmentOrRemoval,
    Component,
    Assignment,
    NextOrEndComponents,
}

/// `ItemParser.State` driven by a `SuggestionsVisitor` (or the plain parse).
struct ItemState<'s, 'e> {
    source: &'s ParseSource<'e>,
    suggestions: ItemSugg,
}

const COMPONENT: &str = "minecraft:data_component_type";

impl ItemState<'_, '_> {
    fn parse(&mut self, r: &mut StringReader<'_>) -> R<()> {
        self.suggestions = ItemSugg::Item;
        // readItem
        let cursor = r.cursor();
        let id = read_identifier(r)?;
        if !self.source.env.registry_contains("minecraft:item", &id) {
            r.set_cursor(cursor);
            return Err(SyntaxError); // ERROR_UNKNOWN_ITEM
        }
        self.suggestions = ItemSugg::StartComponents;
        if r.peek_is('[') {
            self.suggestions = ItemSugg::Nothing;
            self.read_components(r)?;
        }
        Ok(())
    }

    fn read_component_type(&self, r: &mut StringReader<'_>) -> R<String> {
        if !r.can_read() {
            return Err(SyntaxError); // ERROR_EXPECTED_COMPONENT
        }
        let cursor = r.cursor();
        let id = read_identifier(r)?;
        if self.source.env.registry_contains(COMPONENT, &id) && !is_transient(&id) {
            return Ok(id);
        }
        r.set_cursor(cursor);
        Err(SyntaxError) // ERROR_UNKNOWN_COMPONENT
    }

    fn read_components(&mut self, r: &mut StringReader<'_>) -> R<()> {
        r.expect('[')?;
        self.suggestions = ItemSugg::ComponentAssignmentOrRemoval;
        let mut visited: Vec<String> = Vec::new();
        while r.can_read() && !r.peek_is(']') {
            r.skip_whitespace();
            if r.peek_is('!') {
                r.skip();
                self.suggestions = ItemSugg::Component;
                let t = self.read_component_type(r)?;
                if visited.contains(&t) {
                    return Err(SyntaxError); // ERROR_REPEATED_COMPONENT
                }
                visited.push(t);
                self.suggestions = ItemSugg::Nothing;
                r.skip_whitespace();
            } else {
                let t = self.read_component_type(r)?;
                if visited.contains(&t) {
                    return Err(SyntaxError);
                }
                visited.push(t);
                self.suggestions = ItemSugg::Assignment;
                r.skip_whitespace();
                r.expect('=')?;
                self.suggestions = ItemSugg::Nothing;
                r.skip_whitespace();
                // readComponent: TagParser.parseAsArgument (the codec check is not ported)
                snbt::parse(r)?;
                r.skip_whitespace();
            }
            self.suggestions = ItemSugg::NextOrEndComponents;
            if !r.peek_is(',') {
                break;
            }
            r.skip();
            r.skip_whitespace();
            self.suggestions = ItemSugg::ComponentAssignmentOrRemoval;
            if !r.can_read() {
                return Err(SyntaxError); // ERROR_EXPECTED_COMPONENT
            }
        }
        r.expect(']')?;
        self.suggestions = ItemSugg::Nothing;
        Ok(())
    }

    fn suggest(&self, b: &mut SuggestionsBuilder<'_>) {
        let env = self.source.env;
        let empty = b.remaining_units().is_empty();
        let component = |b: &mut SuggestionsBuilder<'_>, suffix: &str| {
            // filterResources over BuiltInRegistries.DATA_COMPONENT_TYPE, codec != null
            let ids: Vec<String> = env.registry_elements(COMPONENT).into_iter().filter(|id| !is_transient(id)).collect();
            let mut matched = Vec::new();
            crate::command::suggest_resource_filtered(ids, &b.remaining_lower(), |id| matched.push(format!("{id}{suffix}")));
            for m in matched {
                b.suggest(&m);
            }
        };
        match self.suggestions {
            ItemSugg::Nothing => {}
            ItemSugg::Item => b.suggest_resource(env.registry_elements("minecraft:item")),
            ItemSugg::StartComponents => {
                if empty {
                    b.suggest("[");
                }
            }
            ItemSugg::NextOrEndComponents => {
                if empty {
                    b.suggest(",");
                    b.suggest("]");
                }
            }
            ItemSugg::Assignment => {
                if empty {
                    b.suggest("=");
                }
            }
            ItemSugg::ComponentAssignmentOrRemoval => {
                b.suggest("!");
                component(b, "=");
            }
            ItemSugg::Component => component(b, ""),
        }
    }
}

/// `ItemParser.parse(reader, visitor)`: the cursor goes back to the start on failure.
pub fn parse_item(r: &mut StringReader<'_>, source: &ParseSource<'_>) -> R<()> {
    let cursor = r.cursor();
    let res = ItemState { source, suggestions: ItemSugg::Nothing }.parse(r);
    if res.is_err() {
        r.set_cursor(cursor);
    }
    res
}

/// `ItemParser.fillSuggestions(builder)`.
pub fn item_suggestions(b: &SuggestionsBuilder<'_>, source: &ParseSource<'_>) -> Suggest {
    let mut r = StringReader::new(b.input);
    r.set_cursor(b.start);
    let mut st = ItemState { source, suggestions: ItemSugg::Nothing };
    let _ = st.parse(&mut r);
    let mut o = b.create_offset(r.cursor());
    st.suggest(&mut o);
    Suggest::Local(o.build())
}
