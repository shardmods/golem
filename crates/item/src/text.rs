//! Text `Component`s. On the wire they are NBT (`ComponentSerialization.STREAM_CODEC` is the
//! Codec run through `NbtOps`), so [`Text`] keeps the `Tag` verbatim for byte-exact re-encoding.
//!
//! Hashing needs what the *client* would encode: it decodes the NBT leniently into a `Component`
//! and re-encodes canonically (plain strings collapse, lists become `extra`, colours are
//! re-serialized, unknown keys vanish, booleans become real booleans). [`Text::hv`] models that
//! decode -> encode round trip.

use crate::hash::{unwrap_list_element, HVal, MapB};
use crate::net::{hstr, ident, uuid_ints, HashCx, Hv, Wire};
use crate::profile::{uuid_from_nbt, Profile};
use crate::reg::Reg;
use golem::nbt::{write_nbt, NbtRd, Tag};
use golem::version::Version;
use golem::wire::{Rd, Res, Wr};

/// A text component in network (NBT) form.
#[derive(Clone, Debug, PartialEq)]
pub struct Text(pub Tag);

impl Wire for Text {
    #[inline]
    fn dec(r: &mut Rd, _: Version) -> Res<Self> {
        Ok(Text(r.nbt()?))
    }
    #[inline]
    fn enc(&self, w: &mut Wr, _: Version) {
        write_nbt(w, &self.0)
    }
}

impl Text {
    pub fn literal(s: &str) -> Text {
        Text(Tag::String(s.to_owned()))
    }
    /// Unformatted text: literals verbatim, translatables as their fallback or key (no language
    /// file here), other content kinds as their source string.
    pub fn plain(&self) -> String {
        let mut s = String::new();
        plain_into(&self.0, &mut s);
        s
    }
}

impl Hv for Text {
    fn hv(&self, cx: &HashCx) -> HVal {
        text_hv(&self.0, cx)
    }
}

fn plain_into(t: &Tag, out: &mut String) {
    match t {
        Tag::String(s) => out.push_str(s),
        Tag::List(l) => {
            for e in l {
                plain_into(unwrap_list_element(e), out);
            }
        }
        Tag::Compound(_) => {
            if let Some(s) = t.get("text").and_then(|x| x.as_str()) {
                out.push_str(s);
            } else if let Some(k) = t.get("translate").and_then(|x| x.as_str()) {
                out.push_str(t.get("fallback").and_then(|x| x.as_str()).unwrap_or(k));
            } else if let Some(k) = t.get("keybind").and_then(|x| x.as_str()) {
                out.push_str(k);
            } else if let Some(k) = t.get("selector").and_then(|x| x.as_str()) {
                out.push_str(k);
            }
            if let Some(Tag::List(l)) = t.get("extra") {
                for e in l {
                    plain_into(unwrap_list_element(e), out);
                }
            }
        }
        _ => {}
    }
}

const NAMED_COLORS: [&str; 16] = [
    "black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red",
    "light_purple", "yellow", "white",
];

/// `TextColor.parseColor(s).serialize()`
fn color_hv(s: &str, cx: &HashCx) -> HVal {
    if let Some(hex) = s.strip_prefix('#') {
        match i32::from_str_radix(hex, 16) {
            Ok(v) if (0..=0xFF_FFFF).contains(&v) => HVal::str(format!("#{v:06X}")),
            _ => cx.fail(format!("invalid color {s}")),
        }
    } else if NAMED_COLORS.contains(&s) {
        hstr(s)
    } else {
        cx.fail(format!("invalid color {s}"))
    }
}

/// `Codec.BOOL` through `NbtOps`: any numeric tag, non-zero byte value.
fn nbt_bool(t: &Tag) -> Option<bool> {
    match t {
        Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_) | Tag::Float(_) | Tag::Double(_) => Some(t.as_i64().map(|v| v as i8 != 0).unwrap_or(false)),
        _ => None,
    }
}

/// `Codec.INT` through `NbtOps`: any numeric tag, `Number.intValue()`.
fn nbt_int(t: &Tag) -> Option<i32> {
    match t {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => Some(*v as i32),
        Tag::Float(v) => Some(*v as i32),
        Tag::Double(v) => Some(*v as i32),
        _ => None,
    }
}

fn nbt_f32(t: &Tag) -> Option<f32> {
    match t {
        Tag::Float(v) => Some(*v),
        _ => t.as_f64().map(|v| v as f32),
    }
}

/// `ARGB.colorFromFloat(a, r, g, b)`
fn argb_from_float(a: f32, r: f32, g: f32, b: f32) -> i32 {
    let c = |x: f32| ((x * 255.0).floor() as i32) & 0xFF;
    (c(a) << 24) | (c(r) << 16) | (c(g) << 8) | c(b)
}

struct Decoded {
    /// Content fields as the content's own MapCodec encodes them.
    contents: MapB,
    /// `Some(text)` when the contents are plain text.
    plain: Option<String>,
    siblings: Vec<HVal>,
    style: MapB,
}

impl Decoded {
    fn encode(self) -> HVal {
        // Component.tryCollapseToString
        if let (Some(text), true, true) = (&self.plain, self.siblings.is_empty(), self.style.0.is_empty()) {
            return HVal::str(text.clone());
        }
        let mut m = self.contents;
        if !self.siblings.is_empty() {
            m = m.f("extra", HVal::List(self.siblings));
        }
        m.merge(self.style).build()
    }
}

/// `ComponentSerialization.CODEC`: decode from NBT, re-encode into `HashOps`.
pub fn text_hv(t: &Tag, cx: &HashCx) -> HVal {
    match decode(t, cx) {
        Some(d) => d.encode(),
        None => cx.fail("undecodable text component"),
    }
}

fn decode(t: &Tag, cx: &HashCx) -> Option<Decoded> {
    match t {
        Tag::String(s) => Some(Decoded { contents: MapB::new().f("text", hstr(s)), plain: Some(s.clone()), siblings: vec![], style: MapB::new() }),
        Tag::List(l) => {
            // createFromList: the first element, with the rest appended as siblings.
            let mut it = l.iter().map(unwrap_list_element);
            let mut first = decode(it.next()?, cx)?;
            for e in it {
                first.siblings.push(decode(e, cx)?.encode());
            }
            Some(first)
        }
        Tag::Compound(_) => {
            let (contents, plain) = contents(t, cx)?;
            let mut siblings = Vec::new();
            if let Some(extra) = t.get("extra") {
                for e in extra.as_list()? {
                    siblings.push(decode(unwrap_list_element(e), cx)?.encode());
                }
            }
            Some(Decoded { contents, plain, siblings, style: style(t, cx) })
        }
        _ => None,
    }
}

fn text_field(t: &Tag, key: &str, cx: &HashCx) -> Option<HVal> {
    t.get(key).map(|x| text_hv(x, cx))
}

fn contents(t: &Tag, cx: &HashCx) -> Option<(MapB, Option<String>)> {
    let s = |k: &str| t.get(k).and_then(|x| x.as_str());
    let typed = s("type");
    let is = |name: &str, present: bool| match typed {
        Some(ty) => ty == name,
        None => present,
    };
    // FuzzyCodec order: text, translatable, keybind, score, selector, nbt, object.
    if is("text", s("text").is_some()) {
        let text = s("text")?;
        return Some((MapB::new().f("text", hstr(text)), Some(text.to_owned())));
    }
    if is("translatable", s("translate").is_some()) {
        let mut m = MapB::new().f("translate", hstr(s("translate")?)).opt("fallback", s("fallback").map(hstr));
        if let Some(with) = t.get("with") {
            let mut args = Vec::new();
            let mut push = |a: &Tag| -> Option<()> {
                args.push(match a {
                    // ExtraCodecs.JAVA: numbers keep their type, strings stay strings.
                    Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) | Tag::Long(_) | Tag::Float(_) | Tag::Double(_) | Tag::String(_) => HVal::from_nbt(a),
                    // A component argument; one that collapses to a string is stored as a String.
                    _ => decode(a, cx)?.encode(),
                });
                Some(())
            };
            match with {
                Tag::List(l) => {
                    for a in l {
                        push(unwrap_list_element(a))?;
                    }
                }
                Tag::ByteArray(a) => a.iter().for_each(|x| args.push(HVal::Byte(*x))),
                Tag::IntArray(a) => a.iter().for_each(|x| args.push(HVal::Int(*x))),
                Tag::LongArray(a) => a.iter().for_each(|x| args.push(HVal::Long(*x))),
                _ => return None,
            }
            if !args.is_empty() {
                m = m.f("with", HVal::List(args));
            }
        }
        return Some((m, None));
    }
    if is("keybind", s("keybind").is_some()) {
        return Some((MapB::new().f("keybind", hstr(s("keybind")?)), None));
    }
    if is("score", t.get("score").is_some()) {
        let sc = t.get("score")?;
        let inner = MapB::new().f("name", hstr(sc.get("name")?.as_str()?)).f("objective", hstr(sc.get("objective")?.as_str()?)).build();
        return Some((MapB::new().f("score", inner), None));
    }
    if is("selector", s("selector").is_some()) {
        return Some((MapB::new().f("selector", hstr(s("selector")?)).opt("separator", text_field(t, "separator", cx)), None));
    }
    if is("nbt", s("nbt").is_some()) {
        let flag = |k: &str| t.get(k).and_then(nbt_bool).unwrap_or(false);
        let mut m = MapB::new()
            .f("nbt", hstr(s("nbt")?))
            .def("interpret", !flag("interpret"), || HVal::Bool(true))
            .def("plain", !flag("plain"), || HVal::Bool(true))
            .opt("separator", text_field(t, "separator", cx));
        let source = s("source");
        let src = |name: &str, present: bool| match source {
            Some(x) => x == name,
            None => present,
        };
        if src("entity", s("entity").is_some()) {
            m = m.f("entity", hstr(s("entity")?));
        } else if src("block", s("block").is_some()) {
            m = m.f("block", hstr(s("block")?));
        } else if src("storage", s("storage").is_some()) {
            m = m.f("storage", ident(s("storage")?));
        } else {
            return None;
        }
        return Some((m, None));
    }
    // object: atlas sprite or player sprite
    let object = s("object");
    let obj = |name: &str, present: bool| match object {
        Some(x) => x == name,
        None => present,
    };
    let mut m = if obj("atlas", s("sprite").is_some()) {
        let atlas = s("atlas").map(|a| crate::net::normalize_ident(a).into_owned()).unwrap_or_else(|| "minecraft:blocks".to_owned());
        MapB::new().def("atlas", atlas == "minecraft:blocks", || HVal::str(atlas.clone())).f("sprite", ident(s("sprite")?))
    } else if obj("player", t.get("player").is_some()) {
        let p = Profile::from_nbt(t.get("player")?, cx)?;
        let hat = t.get("hat").and_then(nbt_bool).unwrap_or(true);
        MapB::new().f("player", p.hv(cx)).def("hat", hat, || HVal::Bool(false))
    } else {
        return None;
    };
    m = m.opt("fallback", text_field(t, "fallback", cx));
    Some((m, None))
}

fn style(t: &Tag, cx: &HashCx) -> MapB {
    let mut m = MapB::new();
    if let Some(c) = t.get("color") {
        m = m.f("color", match c.as_str() {
            Some(s) => color_hv(s, cx),
            None => cx.fail("color is not a string"),
        });
    }
    if let Some(c) = t.get("shadow_color") {
        let v = match c {
            Tag::List(l) if l.len() == 4 => {
                let f: Vec<f32> = l.iter().filter_map(nbt_f32).collect();
                if f.len() == 4 {
                    Some(argb_from_float(f[3], f[0], f[1], f[2]))
                } else {
                    None
                }
            }
            other => nbt_int(other),
        };
        m = m.f("shadow_color", match v {
            Some(v) => HVal::Int(v),
            None => cx.fail("bad shadow_color"),
        });
    }
    for key in ["bold", "italic", "underlined", "strikethrough", "obfuscated"] {
        if let Some(b) = t.get(key) {
            m = m.f(key, match nbt_bool(b) {
                Some(b) => HVal::Bool(b),
                None => cx.fail("style flag is not a boolean"),
            });
        }
    }
    if let Some(ce) = t.get("click_event") {
        m = m.f("click_event", click_event(ce, cx));
    }
    if let Some(he) = t.get("hover_event") {
        m = m.f("hover_event", hover_event(he, cx));
    }
    if let Some(i) = t.get("insertion") {
        m = m.f("insertion", match i.as_str() {
            Some(s) => hstr(s),
            None => cx.fail("insertion is not a string"),
        });
    }
    if let Some(f) = t.get("font") {
        m = m.f("font", match f.as_str() {
            Some(s) => ident(s),
            None => cx.fail("font is not a string"),
        });
    }
    m
}

fn click_event(t: &Tag, cx: &HashCx) -> HVal {
    let s = |k: &str| t.get(k).and_then(|x| x.as_str());
    let Some(action) = s("action") else { return cx.fail("click_event without action") };
    let m = MapB::new().f("action", hstr(action));
    let req = |k: &'static str| match s(k) {
        Some(v) => hstr(v),
        None => cx.fail(format!("click_event missing {k}")),
    };
    match action {
        "open_url" => m.f("url", req("url")),
        "open_file" => m.f("path", req("path")),
        "run_command" | "suggest_command" => m.f("command", req("command")),
        "copy_to_clipboard" => m.f("value", req("value")),
        "change_page" => m.f("page", match t.get("page").and_then(nbt_int) {
            Some(p) => HVal::Int(p),
            None => cx.fail("click_event missing page"),
        }),
        "show_dialog" => m.f("dialog", match t.get("dialog") {
            // Holder<Dialog>: a registry key, or an inline dialog definition.
            Some(Tag::String(id)) => ident(id),
            Some(inline) => {
                cx.mark_inexact();
                HVal::from_nbt(inline)
            }
            None => cx.fail("click_event missing dialog"),
        }),
        "custom" => m
            .f("id", match s("id") {
                Some(v) => ident(v),
                None => cx.fail("click_event missing id"),
            })
            .opt("payload", t.get("payload").map(HVal::from_nbt)),
        other => return cx.fail(format!("unknown click_event action {other}")),
    }
    .build()
}

fn hover_event(t: &Tag, cx: &HashCx) -> HVal {
    let s = |k: &str| t.get(k).and_then(|x| x.as_str());
    let Some(action) = s("action") else { return cx.fail("hover_event without action") };
    let m = MapB::new().f("action", hstr(action));
    match action {
        "show_text" => m.f("value", match t.get("value") {
            Some(v) => text_hv(v, cx),
            None => cx.fail("show_text without value"),
        }),
        "show_item" => m.merge(crate::nbtcodec::item_template_fields(t, cx)),
        "show_entity" => m
            .f("id", match s("id") {
                Some(v) => {
                    let n = crate::net::normalize_ident(v).into_owned();
                    if cx.regs.id(Reg::ENTITY_TYPE, &n).is_none() {
                        cx.fail(format!("unknown entity type {n}"))
                    } else {
                        HVal::str(n)
                    }
                }
                None => cx.fail("show_entity without id"),
            })
            .f("uuid", match t.get("uuid").and_then(uuid_from_nbt) {
                Some(u) => uuid_ints(u),
                None => cx.fail("show_entity without uuid"),
            })
            .opt("name", text_field(t, "name", cx)),
        other => return cx.fail(format!("unknown hover_event action {other}")),
    }
    .build()
}
