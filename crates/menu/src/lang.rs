//! The client's language as far as GUIs read names: en_us item and block names
//! (`data/<ver>/en_us.txt`, the `item.*` / `block.*` keys of the client jar's
//! `assets/minecraft/lang/en_us.json`) and `Component.getString()`.
//!
//! The anvil compares and fills its name box with `ItemStack.getHoverName().getString()`, so a
//! translated item name decides whether `ServerboundRenameItemPacket` is sent and what it says.

use golem::nbt::Tag;
use golem::version::Version;
use golem_item::{ItemStack, Kind};
use std::collections::HashMap;
use std::sync::OnceLock;

static LANG: [OnceLock<HashMap<&'static str, String>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

fn table(v: Version) -> &'static HashMap<&'static str, String> {
    LANG[v.idx()].get_or_init(|| {
        let src: &'static str = match v {
            Version::V26_1 => include_str!("../data/26.1.2/en_us.txt"),
            Version::V26_2 => include_str!("../data/26.2/en_us.txt"),
            Version::V26_3 => include_str!("../data/26.3/en_us.txt"),
        };
        src.lines()
            .filter_map(|l| {
                let (k, val) = l.split_once('\t')?;
                Some((k, val.replace("\\n", "\n").replace("\\\\", "\\")))
            })
            .collect()
    })
}

/// `Language.getInstance().getOrDefault(key, fallback)` for item and block keys.
pub fn translate<'a>(v: Version, key: &'a str, fallback: &'a str) -> &'a str {
    match table(v).get(key) {
        Some(s) => s.as_str(),
        None => fallback,
    }
}

fn unwrap(t: &Tag) -> &Tag {
    if let Tag::Compound(c) = t {
        if c.len() == 1 && c[0].0.is_empty() {
            return &c[0].1;
        }
    }
    t
}

fn arg_string(t: &Tag, v: Version) -> String {
    match unwrap(t) {
        Tag::Byte(x) => x.to_string(),
        Tag::Short(x) => x.to_string(),
        Tag::Int(x) => x.to_string(),
        Tag::Long(x) => x.to_string(),
        Tag::Float(x) => x.to_string(),
        Tag::Double(x) => x.to_string(),
        other => component_string(other, v),
    }
}

/// `TranslatableContents` formatting: `%s`, `%n$s`, `%%`.
fn format(template: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut next = 0usize;
    let mut it = template.char_indices().peekable();
    while let Some((_, ch)) = it.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        // %% | %s | %<n>$s
        let mut digits = String::new();
        while let Some(&(_, d)) = it.peek() {
            if d.is_ascii_digit() {
                digits.push(d);
                it.next();
            } else {
                break;
            }
        }
        match it.next() {
            Some((_, '%')) if digits.is_empty() => out.push('%'),
            Some((_, 's')) if digits.is_empty() => {
                out.push_str(args.get(next).map(|s| s.as_str()).unwrap_or(""));
                next += 1;
            }
            Some((_, '$')) if !digits.is_empty() => {
                it.next(); // 's'
                let n: usize = digits.parse().unwrap_or(1);
                out.push_str(args.get(n.saturating_sub(1)).map(|s| s.as_str()).unwrap_or(""));
            }
            Some((_, c)) => {
                out.push('%');
                out.push_str(&digits);
                out.push(c);
            }
            None => out.push('%'),
        }
    }
    out
}

/// `Component.getString()` of a text component (as NBT).
pub fn component_string(t: &Tag, v: Version) -> String {
    let mut out = String::new();
    push(unwrap(t), v, &mut out);
    out
}

fn push(t: &Tag, v: Version, out: &mut String) {
    match t {
        Tag::String(s) => out.push_str(s),
        Tag::List(l) => {
            for e in l {
                push(unwrap(e), v, out);
            }
        }
        Tag::Compound(_) => {
            if let Some(s) = t.get("text").and_then(|x| x.as_str()) {
                out.push_str(s);
            } else if let Some(k) = t.get("translate").and_then(|x| x.as_str()) {
                let fallback = t.get("fallback").and_then(|x| x.as_str()).unwrap_or(k);
                let template = translate(v, k, fallback);
                let args: Vec<String> = match t.get("with") {
                    Some(Tag::List(l)) => l.iter().map(|a| arg_string(a, v)).collect(),
                    _ => Vec::new(),
                };
                out.push_str(&format(template, &args));
            } else if let Some(k) = t.get("keybind").and_then(|x| x.as_str()) {
                out.push_str(k);
            } else if let Some(k) = t.get("selector").and_then(|x| x.as_str()) {
                out.push_str(k);
            }
            if let Some(Tag::List(l)) = t.get("extra") {
                for e in l {
                    push(unwrap(e), v, out);
                }
            }
        }
        _ => {}
    }
}

/// `ItemStack.getHoverName().getString()`: the custom name, else the item name component.
pub fn hover_name(s: &ItemStack, v: Version) -> String {
    use golem_item::component::Value;
    // getCustomName(): the custom name, else a written book's (raw) title unless blank
    if let Some(t) = s.get(Kind::CustomName, v).and_then(|x| x.as_text()) {
        return component_string(&t.0, v);
    }
    if let Some(Value::WrittenBook(b)) = s.get(Kind::WrittenBookContent, v) {
        if !b.title.raw.chars().all(char::is_whitespace) {
            return b.title.raw.clone();
        }
    }
    item_name(s, v)
}

/// `DyeColor.getName()` by ordinal.
const DYE_COLORS: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];

/// `ItemStack.getItemName()`: `item.getName(stack)` with the item classes that override it
/// (`PotionItem` and its throwable subclasses, `TippedArrowItem`, `ShieldItem`, `CompassItem`,
/// `PlayerHeadItem`; the same set in 26.1.2, 26.2 and 26.3), else the `item_name` component.
pub fn item_name(s: &ItemStack, v: Version) -> String {
    use golem_item::component::Value;
    let regs = golem_item::Registries::vanilla(v);
    let id = regs.name(golem_item::Reg::ITEM, s.item).unwrap_or("");
    let path = id.strip_prefix("minecraft:").unwrap_or(id);
    let tr = |key: &str| translate(v, key, key).to_owned();
    match path {
        // PotionContents.getName(descriptionId + ".effect."): the custom name, else the potion's
        // name (its id without long_ / strong_), else "empty"
        "potion" | "splash_potion" | "lingering_potion" | "tipped_arrow" => {
            if let Some(Value::PotionContents(p)) = s.get(Kind::PotionContents, v) {
                let suffix = match (&p.custom_name, p.potion) {
                    (Some(n), _) => n.clone(),
                    (None, Some(pid)) => {
                        let n = regs.name(golem_item::Reg::POTION, pid).unwrap_or("empty");
                        let n = n.strip_prefix("minecraft:").unwrap_or(n);
                        n.strip_prefix("long_").or_else(|| n.strip_prefix("strong_")).unwrap_or(n).to_owned()
                    }
                    (None, None) => "empty".to_owned(),
                };
                return tr(&format!("item.minecraft.{path}.effect.{suffix}"));
            }
        }
        "shield" => {
            if let Some(Value::Id(c)) = s.get(Kind::BaseColor, v) {
                if let Some(color) = DYE_COLORS.get(*c as usize) {
                    return tr(&format!("item.minecraft.shield.{color}"));
                }
            }
        }
        "compass" => {
            if s.has(Kind::LodestoneTracker, v) {
                return tr("item.minecraft.lodestone_compass");
            }
        }
        "player_head" => {
            if let Some(Value::Profile(p)) = s.get(Kind::Profile, v) {
                let name = match &p.id {
                    golem_item::profile::ProfileId::Full { name, .. } => Some(name.clone()),
                    golem_item::profile::ProfileId::Partial { name, .. } => name.clone(),
                };
                if let Some(name) = name {
                    return format(&tr("block.minecraft.player_head.named"), &[name]);
                }
            }
        }
        _ => {}
    }
    match s.get(Kind::ItemName, v).and_then(|x| x.as_text()) {
        Some(t) => component_string(&t.0, v),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_names() {
        for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
            let regs = golem_item::Registries::vanilla(v);
            let id = |n: &str| regs.id(golem_item::Reg::ITEM, n).unwrap();
            assert_eq!(hover_name(&ItemStack::new(id("iron_sword"), 1), v), "Iron Sword");
            assert_eq!(hover_name(&ItemStack::new(id("oak_planks"), 1), v), "Oak Planks");
            // PotionItem / TippedArrowItem: the potion's name (long_ / strong_ dropped)
            let potion = |item: &str, p: &str| {
                let mut st = ItemStack::new(id(item), 1);
                let pid = regs.id(golem_item::Reg::POTION, p).unwrap();
                st.set(Kind::PotionContents, golem_item::component::Value::PotionContents(Box::new(golem_item::types::PotionContents { potion: Some(pid), custom_color: None, custom_effects: vec![], custom_name: None })), v);
                hover_name(&st, v)
            };
            assert_eq!(potion("potion", "healing"), "Potion of Healing");
            assert_eq!(potion("potion", "strong_healing"), "Potion of Healing");
            assert_eq!(potion("splash_potion", "long_swiftness"), "Splash Potion of Swiftness");
            assert_eq!(potion("tipped_arrow", "poison"), "Arrow of Poison");
            assert_eq!(potion("lingering_potion", "water"), "Lingering Water Bottle");
            let mut shield = ItemStack::new(id("shield"), 1);
            shield.set(Kind::BaseColor, golem_item::component::Value::Id(14), v);
            assert_eq!(hover_name(&shield, v), "Red Shield");
        }
        assert_eq!(format("%s of %s", &["a".into(), "b".into()]), "a of b");
        assert_eq!(format("%2$s %1$s %%", &["a".into(), "b".into()]), "b a %");
    }
}
