//! Codec-form NBT -> `HVal`.
//!
//! A few things reach the client as the NBT their *Codec* produced rather than through a typed
//! stream codec: components without a network codec (`lock`, `recipes`, `map_decorations`, ...),
//! partial component predicates inside `can_break` / `can_place_on`, and item stacks inside text
//! hover events. The client decodes that NBT with the Codec and, when hashing, encodes it again.
//!
//! For NBT that the game itself produced, that round trip is the identity except where NBT
//! cannot express the type: booleans (bytes in NBT) and text components (which go through the
//! lenient text decoder). This module walks the NBT with just enough schema to fix those spots;
//! everything else converts structurally (`NbtOps.convertTo`). NBT hand-crafted by a third-party
//! server in a non-canonical form (other numeric widths, omitted-vs-default fields) is outside
//! what this models.

use crate::hash::{unwrap_list_element, HVal, MapB};
use crate::kind_gen::Kind;
use crate::net::{hstr, ident, normalize_ident, HashCx};
use crate::reg::Reg;
use crate::text::text_hv;
use golem::nbt::Tag;

fn nbt_bool(t: &Tag) -> HVal {
    match t.as_i64() {
        Some(v) if !matches!(t, Tag::String(_)) => HVal::Bool(v as i8 != 0),
        _ => HVal::from_nbt(t),
    }
}

/// Converts a compound, overriding selected keys; other keys convert structurally.
fn map_with(t: &Tag, mut f: impl FnMut(&str, &Tag) -> Option<HVal>) -> HVal {
    match t {
        Tag::Compound(m) => HVal::Map(m.iter().map(|(k, v)| (hstr(k), f(k, v).unwrap_or_else(|| HVal::from_nbt(v)))).collect()),
        other => HVal::from_nbt(other),
    }
}

fn list_with(t: &Tag, mut f: impl FnMut(&Tag) -> HVal) -> HVal {
    match t {
        Tag::List(l) => HVal::List(l.iter().map(|e| f(unwrap_list_element(e))).collect()),
        other => HVal::from_nbt(other),
    }
}

fn bools(t: &Tag, keys: &[&str]) -> HVal {
    map_with(t, |k, v| keys.contains(&k).then(|| nbt_bool(v)))
}

fn kind_by_name(name: &str) -> Option<Kind> {
    let n = normalize_ident(name);
    let path = n.strip_prefix("minecraft:")?;
    Kind::NAMES.iter().position(|x| *x == path).map(|i| unsafe { std::mem::transmute::<u8, Kind>(i as u8) })
}

/// `MobEffectInstance.CODEC`
fn effect(t: &Tag) -> HVal {
    map_with(t, |k, v| match k {
        "ambient" | "show_particles" | "show_icon" => Some(nbt_bool(v)),
        "hidden_effect" => Some(effect(v)),
        _ => None,
    })
}

/// `ConsumeEffect.CODEC`
fn consume_effect(t: &Tag) -> HVal {
    map_with(t, |k, v| match (k, v) {
        ("directional_particles", _) => Some(nbt_bool(v)),
        ("effects", Tag::List(l)) if l.iter().all(|e| matches!(e, Tag::Compound(_))) => Some(list_with(v, effect)),
        _ => None,
    })
}

fn firework_explosion(t: &Tag) -> HVal {
    bools(t, &["has_trail", "has_twinkle"])
}

/// `ItemStackTemplate.CODEC`: a bare item id, or `{id, count?, components?}`.
pub fn item_template(t: &Tag, cx: &HashCx) -> HVal {
    match t {
        // The alternative form decodes to a template that re-encodes as a map.
        Tag::String(id) => MapB::new().f("id", ident(id)).build(),
        _ => item_template_fields(t, cx).build(),
    }
}

/// `ItemStackTemplate.MAP_CODEC` read from a compound (other keys of the compound are ignored).
pub fn item_template_fields(t: &Tag, cx: &HashCx) -> MapB {
    let id = match t.get("id").and_then(|x| x.as_str()) {
        Some(id) => {
            let n = normalize_ident(id).into_owned();
            if cx.regs.id(Reg::ITEM, &n).is_none() {
                cx.fail(format!("unknown item {n}"))
            } else {
                HVal::str(n)
            }
        }
        None => cx.fail("item stack without id"),
    };
    let count = t.get("count").and_then(|c| c.as_i64()).map(|c| c as i32).unwrap_or(1);
    let comps = t.get("components").filter(|c| !matches!(c, Tag::Compound(m) if m.is_empty()));
    MapB::new().f("id", id).def("count", count == 1, || HVal::Int(count)).opt("components", comps.map(|c| patch_map(c, cx)))
}

/// `DataComponentPatch.CODEC`
pub fn patch_map(t: &Tag, cx: &HashCx) -> HVal {
    match t {
        Tag::Compound(m) => {
            // Keyed by component type in the decoded patch: a type that is both set and removed
            // keeps only one entry (the later one).
            let mut out: Vec<(Option<Kind>, (HVal, HVal))> = Vec::with_capacity(m.len());
            for (k, v) in m {
                let (kind, entry) = match k.strip_prefix('!') {
                    Some(removed) => (kind_by_name(removed), (HVal::str(format!("!{}", normalize_ident(removed))), HVal::empty_map())),
                    None => (kind_by_name(k), component_entry(k, v, cx)),
                };
                match out.iter_mut().find(|(k2, _)| kind.is_some() && *k2 == kind) {
                    Some(e) => e.1 = entry,
                    None => out.push((kind, entry)),
                }
            }
            HVal::Map(out.into_iter().map(|(_, e)| e).collect())
        }
        other => HVal::from_nbt(other),
    }
}

fn component_entry(name: &str, v: &Tag, cx: &HashCx) -> (HVal, HVal) {
    match kind_by_name(name) {
        Some(kind) if kind.id(cx.v).is_some() => (HVal::str(kind.key()), component_value(kind, v, cx)),
        _ => (cx.fail(format!("No component with type: '{name}'")), HVal::Empty),
    }
}

/// `DataComponentType.VALUE_MAP_CODEC` (exact component predicates).
fn components_map(t: &Tag, cx: &HashCx) -> HVal {
    match t {
        Tag::Compound(m) => HVal::Map(m.iter().map(|(k, v)| component_entry(k, v, cx)).collect()),
        other => HVal::from_nbt(other),
    }
}

/// `ItemPredicate.CODEC` / the `DataComponentMatchers` part of a block predicate.
fn item_predicate(t: &Tag, cx: &HashCx) -> HVal {
    map_with(t, |k, v| match k {
        "components" => Some(components_map(v, cx)),
        "predicates" => Some(predicates_map(v, cx)),
        _ => None,
    })
}

fn predicates_map(t: &Tag, cx: &HashCx) -> HVal {
    match t {
        Tag::Compound(m) => HVal::Map(
            m.iter()
                .map(|(k, v)| {
                    let name = normalize_ident(k).into_owned();
                    let val = predicate_value(&name, v, cx);
                    (HVal::str(name), val)
                })
                .collect(),
        ),
        other => HVal::from_nbt(other),
    }
}

/// `CollectionPredicate<T, P>`: `{contains: [P], count: [{test: P, count}], size}`.
fn collection(t: &Tag, elem: &dyn Fn(&Tag) -> HVal) -> HVal {
    map_with(t, |k, v| match k {
        "contains" => Some(list_with(v, elem)),
        "count" => Some(list_with(v, |e| map_with(e, |k2, v2| (k2 == "test").then(|| elem(v2))))),
        _ => None,
    })
}

/// The Codec value of one partial data-component predicate, by predicate type key.
pub fn predicate_value(name: &str, t: &Tag, cx: &HashCx) -> HVal {
    match name {
        "minecraft:firework_explosion" => firework_explosion(t),
        "minecraft:fireworks" => map_with(t, |k, v| (k == "explosions").then(|| collection(v, &firework_explosion))),
        "minecraft:written_book_content" => map_with(t, |k, v| match k {
            "resolved" => Some(nbt_bool(v)),
            "pages" => Some(collection(v, &|p| text_hv(p, cx))),
            _ => None,
        }),
        "minecraft:container" | "minecraft:bundle_contents" => map_with(t, |k, v| (k == "items").then(|| collection(v, &|p| item_predicate(p, cx)))),
        // 26.3: `{potions?, effects?: collection of {effect: {amplifier, duration, ambient?, visible?}}}`
        "minecraft:potion_contents" => deep_bools(t, &["ambient", "visible"]),
        _ => HVal::from_nbt(t),
    }
}

/// Structural conversion where every value under one of `keys`, at any depth, is a boolean.
fn deep_bools(t: &Tag, keys: &[&str]) -> HVal {
    match t {
        Tag::Compound(m) => HVal::Map(m.iter().map(|(k, v)| (hstr(k), if keys.contains(&k.as_str()) { nbt_bool(v) } else { deep_bools(v, keys) })).collect()),
        Tag::List(l) => HVal::List(l.iter().map(|e| deep_bools(unwrap_list_element(e), keys)).collect()),
        other => HVal::from_nbt(other),
    }
}

/// The Codec value of a data component given as the NBT that Codec produced.
pub fn component_value(kind: Kind, t: &Tag, cx: &HashCx) -> HVal {
    use Kind as K;
    let stack = |x: &Tag| item_template(x, cx);
    match kind {
        K::CustomName | K::ItemName => text_hv(t, cx),
        K::Lore => list_with(t, |e| text_hv(e, cx)),
        K::EnchantmentGlintOverride => nbt_bool(t),
        K::UseEffects => bools(t, &["can_sprint", "interact_vibrations"]),
        K::CanPlaceOn | K::CanBreak => match t {
            Tag::List(_) => list_with(t, |e| item_predicate(e, cx)),
            _ => item_predicate(t, cx),
        },
        K::Lock => item_predicate(t, cx),
        K::AttributeModifiers => list_with(t, |e| {
            map_with(e, |k, v| (k == "display").then(|| map_with(v, |k2, v2| (k2 == "value").then(|| text_hv(v2, cx)))))
        }),
        K::CustomModelData => map_with(t, |k, v| (k == "flags").then(|| list_with(v, nbt_bool))),
        K::TooltipDisplay => bools(t, &["hide_tooltip"]),
        K::Food => bools(t, &["can_always_eat"]),
        K::Consumable => map_with(t, |k, v| match k {
            "has_consume_particles" => Some(nbt_bool(v)),
            "on_consume_effects" => Some(list_with(v, consume_effect)),
            _ => None,
        }),
        K::DeathProtection => map_with(t, |k, v| (k == "death_effects").then(|| list_with(v, consume_effect))),
        K::UseRemainder | K::SulfurCubeContent => stack(t),
        K::ChargedProjectiles | K::BundleContents => list_with(t, stack),
        K::Container => list_with(t, |e| map_with(e, |k, v| (k == "item").then(|| stack(v)))),
        K::PotDecorations if matches!(t, Tag::Compound(_)) => map_with(t, |_, v| Some(stack(v))),
        K::Tool => map_with(t, |k, v| match k {
            "can_destroy_blocks_in_creative" => Some(nbt_bool(v)),
            "rules" => Some(list_with(v, |r| bools(r, &["correct_for_drops"]))),
            _ => None,
        }),
        K::Equippable => bools(t, &["dispensable", "swappable", "damage_on_hurt", "equip_on_interact", "can_be_sheared"]),
        K::PiercingWeapon => bools(t, &["deals_knockback", "dismounts"]),
        K::PotionContents => match t {
            // Alternative form: a bare potion id decodes to contents that re-encode as a map.
            Tag::String(p) => MapB::new().f("potion", ident(p)).build(),
            _ => map_with(t, |k, v| (k == "custom_effects").then(|| list_with(v, effect))),
        },
        K::WritableBookContent => map_with(t, |k, v| {
            (k == "pages").then(|| {
                list_with(v, |p| match p {
                    Tag::String(s) => MapB::new().f("raw", hstr(s)).build(),
                    other => HVal::from_nbt(other),
                })
            })
        }),
        K::WrittenBookContent => map_with(t, |k, v| match k {
            "resolved" => Some(nbt_bool(v)),
            "title" => Some(match v {
                Tag::String(s) => MapB::new().f("raw", hstr(s)).build(),
                other => HVal::from_nbt(other),
            }),
            "pages" => Some(list_with(v, |p| match p {
                Tag::Compound(_) if p.get("raw").is_some() => map_with(p, |_, x| Some(text_hv(x, cx))),
                other => MapB::new().f("raw", text_hv(other, cx)).build(),
            })),
            _ => None,
        }),
        K::Trim => map_with(t, |_, v| match v {
            Tag::Compound(_) => Some(map_with(v, |k2, v2| match k2 {
                "description" => Some(text_hv(v2, cx)),
                "decal" => Some(nbt_bool(v2)),
                _ => None,
            })),
            _ => None,
        }),
        K::ProvidesTrimMaterial | K::Instrument => match t {
            Tag::Compound(_) => map_with(t, |k, v| (k == "description").then(|| text_hv(v, cx))),
            other => HVal::from_nbt(other),
        },
        K::LodestoneTracker => bools(t, &["tracked"]),
        K::FireworkExplosion => firework_explosion(t),
        K::Fireworks => map_with(t, |k, v| (k == "explosions").then(|| list_with(v, firework_explosion))),
        K::SignTextFront | K::SignTextBack => map_with(t, |k, v| match k {
            "messages" | "filtered_messages" => Some(list_with(v, |m| text_hv(m, cx))),
            "has_glowing_text" => Some(nbt_bool(v)),
            _ => None,
        }),
        // No booleans, text or nested stacks in the Codec of these: structural conversion is exact.
        _ => HVal::from_nbt(t),
    }
}
