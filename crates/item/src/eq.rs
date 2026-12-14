//! The game's equality of component values (`Object.equals` of the decoded Java objects), as
//! `ItemStack.isSameItemSameComponents` uses it. The derived `PartialEq` of [`Value`] is structural
//! (wire order included); these functions are not:
//!
//! * `ItemEnchantments` (`enchantments`, `stored_enchantments`) is an `Object2IntOpenHashMap`: a
//!   map (a repeated enchantment keeps its last level).
//! * `CompoundTag` is a `HashMap`: compounds compare as maps at every depth (custom data, entity
//!   data, NBT predicates, components that travel as NBT); lists stay ordered.
//! * `BlockItemStateProperties` is a `Map<String, String>`.
//! * `TooltipDisplay.hiddenComponents` is a `SequencedSet`: `Set.equals` ignores order.
//! * `PropertyMap` (profiles) is an `ImmutableListMultimap`: a map from property name to the
//!   ordered list of properties with that name.
//! * `DataComponentMatchers.partial` is a `Map` keyed by predicate type.
//! * Nested stacks (`ItemStackTemplate`: containers, bundles, charged projectiles, pot stacks, use
//!   remainders) compare their `DataComponentPatch` as a map, recursively.

use crate::component::{Component, Value};
use crate::profile::{Profile, ProfileId, Property};
use crate::stack::{ItemStackTemplate, Patch};
use crate::types::{BlockPredicate, ComponentMatchers, TypedEntityData};
use golem::nbt::Tag;

/// `DataComponentPatch.equals`: the same components set and removed, values by [`value_eq`].
pub fn patch_eq(a: &Patch, b: &Patch) -> bool {
    a.added.len() == b.added.len()
        && a.removed.len() == b.removed.len()
        && a.added.iter().all(|c| b.get_added(c.kind).is_some_and(|v| value_eq(&c.value, v)))
        && a.removed.iter().all(|k| b.removed.contains(k))
}

/// `ItemStackTemplate.equals` (a record: item, count, patch).
pub fn template_eq(a: &ItemStackTemplate, b: &ItemStackTemplate) -> bool {
    a.item == b.item && a.count == b.count && patch_eq(&a.patch, &b.patch)
}

/// `Tag.equals`: compounds as maps (the last of a repeated key wins, as decoding into the
/// `HashMap` does), everything else structurally.
pub fn tag_eq(a: &Tag, b: &Tag) -> bool {
    match (a, b) {
        (Tag::Compound(x), Tag::Compound(y)) => {
            let x = last_wins(x);
            let y = last_wins(y);
            x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && tag_eq(v, v2)))
        }
        (Tag::List(x), Tag::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| tag_eq(p, q)),
        _ => a == b,
    }
}

/// Entries of a map decoded from a list of pairs: one per key, the last value.
fn last_wins<K: PartialEq, V>(pairs: &[(K, V)]) -> Vec<(&K, &V)> {
    let mut out: Vec<(&K, &V)> = Vec::with_capacity(pairs.len());
    for (k, v) in pairs {
        match out.iter_mut().find(|(k2, _)| *k2 == k) {
            Some(e) => e.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

fn map_eq<K: PartialEq, V>(a: &[(K, V)], b: &[(K, V)], eq: impl Fn(&V, &V) -> bool) -> bool {
    let (x, y) = (last_wins(a), last_wins(b));
    x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && eq(v, v2)))
}

fn set_eq<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.iter().all(|x| b.contains(x)) && b.iter().all(|x| a.contains(x))
}

fn entity_data_eq(a: &TypedEntityData, b: &TypedEntityData) -> bool {
    a.kind == b.kind && tag_eq(&a.tag, &b.tag)
}

/// `PropertyMap.equals`: name -> ordered list of properties.
fn properties_eq(a: &[Property], b: &[Property]) -> bool {
    fn group(ps: &[Property]) -> Vec<(&str, Vec<&Property>)> {
        let mut g: Vec<(&str, Vec<&Property>)> = Vec::new();
        for p in ps {
            match g.iter_mut().find(|(n, _)| *n == p.name) {
                Some(e) => e.1.push(p),
                None => g.push((&p.name, vec![p])),
            }
        }
        g
    }
    let (x, y) = (group(a), group(b));
    x.len() == y.len() && x.iter().all(|(n, l)| y.iter().any(|(n2, l2)| n == n2 && l == l2))
}

fn profile_eq(a: &Profile, b: &Profile) -> bool {
    let id = match (&a.id, &b.id) {
        (ProfileId::Full { id: i1, name: n1, properties: p1 }, ProfileId::Full { id: i2, name: n2, properties: p2 }) => i1 == i2 && n1 == n2 && properties_eq(p1, p2),
        (ProfileId::Partial { name: n1, id: i1, properties: p1 }, ProfileId::Partial { name: n2, id: i2, properties: p2 }) => i1 == i2 && n1 == n2 && properties_eq(p1, p2),
        _ => false,
    };
    id && a.skin == b.skin
}

/// `DataComponentMatchers.equals`: `exact` an ordered list, `partial` a map by predicate type.
fn matchers_eq(a: &ComponentMatchers, b: &ComponentMatchers) -> bool {
    let exact = a.exact.len() == b.exact.len() && a.exact.iter().zip(&b.exact).all(|(x, y)| component_eq(x, y));
    let pa: Vec<_> = a.partial.iter().map(|p| (p.kind, &p.value)).collect();
    let pb: Vec<_> = b.partial.iter().map(|p| (p.kind, &p.value)).collect();
    exact && map_eq(&pa, &pb, |x, y| tag_eq(x, y))
}

fn block_predicate_eq(a: &BlockPredicate, b: &BlockPredicate) -> bool {
    let nbt = match (&a.nbt, &b.nbt) {
        (Some(x), Some(y)) => tag_eq(x, y),
        (None, None) => true,
        _ => false,
    };
    a.blocks == b.blocks && a.properties == b.properties && nbt && matchers_eq(&a.components, &b.components)
}

/// `TypedDataComponent.equals`: same type and equal values.
pub fn component_eq(a: &Component, b: &Component) -> bool {
    a.kind == b.kind && value_eq(&a.value, &b.value)
}

/// `Objects.equals` of two component values of the same type.
pub fn value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Enchantments(x), Value::Enchantments(y)) => map_eq(x, y, |p, q| p == q),
        (Value::Nbt(x), Value::Nbt(y)) => tag_eq(x, y),
        (Value::EntityData(x), Value::EntityData(y)) => entity_data_eq(x, y),
        (Value::BlockState(x), Value::BlockState(y)) => map_eq(x, y, |p, q| p == q),
        (Value::TooltipDisplay(x), Value::TooltipDisplay(y)) => x.hide_tooltip == y.hide_tooltip && set_eq(&x.hidden_components, &y.hidden_components),
        (Value::Profile(x), Value::Profile(y)) => profile_eq(x, y),
        (Value::Stack(x), Value::Stack(y)) => template_eq(x, y),
        (Value::Stacks(x), Value::Stacks(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| template_eq(p, q)),
        (Value::Container(x), Value::Container(y)) => {
            x.len() == y.len()
                && x.iter().zip(y).all(|(p, q)| match (p, q) {
                    (Some(p), Some(q)) => template_eq(p, q),
                    (None, None) => true,
                    _ => false,
                })
        }
        (Value::PotStacks(x), Value::PotStacks(y)) => x.iter().zip(y.iter()).all(|(p, q)| match (p, q) {
            (Some(p), Some(q)) => template_eq(p, q),
            (None, None) => true,
            _ => false,
        }),
        (Value::Bees(x), Value::Bees(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| entity_data_eq(&p.entity_data, &q.entity_data) && p.ticks_in_hive == q.ticks_in_hive && p.min_ticks_in_hive == q.min_ticks_in_hive)
        }
        (Value::Adventure(x), Value::Adventure(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| block_predicate_eq(p, q)),
        _ => a == b,
    }
}
