//! `ClientboundCommandsPacket`: the Brigadier command tree with every argument parser.

use crate::codec::{bad, C};
use crate::gen::COMMAND_ARGUMENT_TYPE;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

pub const FLAG_EXECUTABLE: u8 = 4;
pub const FLAG_REDIRECT: u8 = 8;
pub const FLAG_CUSTOM_SUGGESTIONS: u8 = 16;
pub const FLAG_RESTRICTED: u8 = 32;

/// Properties of an argument parser, as serialized by its `ArgumentTypeInfo`.
#[derive(Clone, Debug, PartialEq)]
pub enum ParserProps {
    /// Parsers without properties (the vast majority).
    None,
    Float { min: Option<f32>, max: Option<f32> },
    Double { min: Option<f64>, max: Option<f64> },
    Integer { min: Option<i32>, max: Option<i32> },
    Long { min: Option<i64>, max: Option<i64> },
    /// `brigadier:string`: 0 single word, 1 quotable phrase, 2 greedy phrase.
    String(i32),
    /// `minecraft:entity`: bit 0 single, bit 1 players only.
    Entity(u8),
    /// `minecraft:score_holder`: bit 0 multiple.
    ScoreHolder(u8),
    /// `minecraft:time`: minimum ticks.
    Time(i32),
    /// `resource_or_tag`, `resource_or_tag_key`, `resource`, `resource_key`,
    /// `resource_selector`: the registry key.
    Registry(String),
}

/// What a tree node is.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Root,
    Literal(String),
    Argument {
        name: String,
        /// Id into `minecraft:command_argument_type`.
        parser_id: i32,
        /// Registry name of the parser, e.g. `brigadier:integer`, `minecraft:entity`.
        parser: &'static str,
        props: ParserProps,
        /// Present when `FLAG_CUSTOM_SUGGESTIONS` is set, e.g. `minecraft:ask_server`.
        suggestions: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandNode {
    pub flags: u8,
    pub children: Vec<i32>,
    pub redirect: Option<i32>,
    pub kind: NodeKind,
}
impl CommandNode {
    pub fn executable(&self) -> bool {
        self.flags & FLAG_EXECUTABLE != 0
    }
    pub fn restricted(&self) -> bool {
        self.flags & FLAG_RESTRICTED != 0
    }
}

/// `ClientboundCommandsPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct Commands {
    pub nodes: Vec<CommandNode>,
    pub root_index: i32,
}

fn num_flags<T>(min: &Option<T>, max: &Option<T>) -> u8 {
    min.is_some() as u8 | (max.is_some() as u8) << 1
}

fn dec_props(parser: &str, r: &mut Rd) -> Res<ParserProps> {
    macro_rules! num {
        ($var:ident, $rd:ident) => {{
            let flags = r.u8()?;
            let min = if flags & 1 != 0 { Some(r.$rd()?) } else { None };
            let max = if flags & 2 != 0 { Some(r.$rd()?) } else { None };
            ParserProps::$var { min, max }
        }};
    }
    Ok(match parser {
        "brigadier:float" => num!(Float, f32),
        "brigadier:double" => num!(Double, f64),
        "brigadier:integer" => num!(Integer, i32),
        "brigadier:long" => num!(Long, i64),
        "brigadier:string" => ParserProps::String(r.varint()?),
        "minecraft:entity" => ParserProps::Entity(r.u8()?),
        "minecraft:score_holder" => ParserProps::ScoreHolder(r.u8()?),
        "minecraft:time" => ParserProps::Time(r.i32()?),
        "minecraft:resource_or_tag"
        | "minecraft:resource_or_tag_key"
        | "minecraft:resource"
        | "minecraft:resource_key"
        | "minecraft:resource_selector" => ParserProps::Registry(r.str()?.to_owned()),
        _ => ParserProps::None,
    })
}

fn enc_props(p: &ParserProps, w: &mut Wr) {
    macro_rules! num {
        ($min:ident, $max:ident, $wr:ident) => {{
            w.u8(num_flags($min, $max));
            if let Some(x) = $min {
                w.$wr(*x);
            }
            if let Some(x) = $max {
                w.$wr(*x);
            }
        }};
    }
    match p {
        ParserProps::None => {}
        ParserProps::Float { min, max } => num!(min, max, f32),
        ParserProps::Double { min, max } => num!(min, max, f64),
        ParserProps::Integer { min, max } => num!(min, max, i32),
        ParserProps::Long { min, max } => num!(min, max, i64),
        ParserProps::String(k) => w.varint(*k),
        ParserProps::Entity(f) | ParserProps::ScoreHolder(f) => w.u8(*f),
        ParserProps::Time(t) => w.i32(*t),
        ParserProps::Registry(s) => w.str(s),
    }
}

impl C for Commands {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let table = COMMAND_ARGUMENT_TYPE[v.idx()];
        let n = r.len()?;
        let mut nodes = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            let flags = r.u8()?;
            let children = r.vec(|r| r.varint())?;
            let redirect = if flags & FLAG_REDIRECT != 0 { Some(r.varint()?) } else { None };
            let kind = match flags & 3 {
                2 => {
                    let name = r.str()?.to_owned();
                    let parser_id = r.varint()?;
                    let parser = *usize::try_from(parser_id)
                        .ok()
                        .and_then(|i| table.get(i))
                        .ok_or_else(|| WireError::BadOwned(format!("unknown command argument type {parser_id}")))?;
                    let props = dec_props(parser, r)?;
                    let suggestions = if flags & FLAG_CUSTOM_SUGGESTIONS != 0 { Some(r.str()?.to_owned()) } else { None };
                    NodeKind::Argument { name, parser_id, parser, props, suggestions }
                }
                1 => NodeKind::Literal(r.str()?.to_owned()),
                0 => NodeKind::Root,
                _ => return bad("bad command node type"),
            };
            nodes.push(CommandNode { flags, children, redirect, kind });
        }
        Ok(Commands { nodes, root_index: r.varint()? })
    }
    fn enc(t: &Self, w: &mut Wr, _v: Version) {
        w.varint(t.nodes.len() as i32);
        for n in &t.nodes {
            w.u8(n.flags);
            w.vec(&n.children, |w, c| w.varint(*c));
            if n.flags & FLAG_REDIRECT != 0 {
                w.varint(n.redirect.unwrap_or(0));
            }
            match &n.kind {
                NodeKind::Root => {}
                NodeKind::Literal(s) => w.str(s),
                NodeKind::Argument { name, parser_id, props, suggestions, .. } => {
                    w.str(name);
                    w.varint(*parser_id);
                    enc_props(props, w);
                    if let Some(s) = suggestions {
                        w.str(s);
                    }
                }
            }
        }
        w.varint(t.root_index);
    }
}
