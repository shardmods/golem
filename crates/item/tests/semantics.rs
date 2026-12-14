//! Client-side stack semantics over real per-item defaults.

use golem::version::Version;
use golem::wire::{Rd, Wr};
use golem_item::component::Value;
use golem_item::text::Text;
use golem_item::{HashedStack, ItemStack, Kind, Reg, Registries, Wire};

fn item(v: Version, name: &str) -> i32 {
    Registries::vanilla(v).id(Reg::ITEM, name).unwrap_or_else(|| panic!("no item {name}"))
}

#[test]
fn defaults_and_stack_rules() {
    for v in Version::ALL {
        let stone = ItemStack::new(item(v, "stone"), 10);
        assert_eq!(stone.max_stack_size(v), 64);
        assert!(stone.is_stackable(v));
        assert!(!stone.is_damageable_item(v));
        assert_eq!(stone.max_damage(v), 0);

        let pearl = ItemStack::new(item(v, "ender_pearl"), 1);
        assert_eq!(pearl.max_stack_size(v), 16);

        let mut sword = ItemStack::new(item(v, "diamond_sword"), 1);
        assert_eq!(sword.max_stack_size(v), 1);
        assert!(sword.is_damageable_item(v));
        assert_eq!(sword.max_damage(v), 1561);
        assert!(!sword.is_damaged(v));
        assert!(sword.patch.is_none());
        sword.set_damage_value(5, v);
        assert!(sword.is_damaged(v) && !sword.is_stackable(v));
        assert_eq!(sword.patch().added.len(), 1);
        // back to the default value: the patch entry disappears (PatchedDataComponentMap.set)
        sword.set_damage_value(0, v);
        assert!(sword.patch.is_none());
        sword.set_damage_value(99999, v);
        assert_eq!(sword.damage_value(v), 1561);
        assert!(sword.is_broken(v));
        // unbreakable items are not damageable
        sword.set(Kind::Unbreakable, Value::Unit, v);
        assert!(!sword.is_damageable_item(v));

        // removing a default component records a removal; removing a non-default one is a no-op
        let mut bread = ItemStack::new(item(v, "bread"), 3);
        assert!(bread.has(Kind::Food, v));
        bread.remove(Kind::Food, v);
        assert!(!bread.has(Kind::Food, v));
        assert_eq!(bread.patch().removed, vec![Kind::Food]);
        bread.remove(Kind::Damage, v);
        assert_eq!(bread.patch().removed, vec![Kind::Food]);

        assert!(ItemStack::EMPTY.is_empty());
        assert!(ItemStack::new(item(v, "stone"), 0).is_empty());
        assert!(ItemStack::new(0, 5).is_empty());
        assert_eq!(ItemStack::new(item(v, "stone"), 0).copy(), ItemStack::EMPTY);
    }
}

#[test]
fn split_merge_compare() {
    let v = Version::V26_2;
    let mut a = ItemStack::new(item(v, "stone"), 40);
    let b = a.split(15);
    assert_eq!((a.count, b.count), (25, 15));
    assert!(ItemStack::is_same_item_same_components(&a, &b));
    assert!(!ItemStack::matches(&a, &b));
    let c = a.split(100);
    assert_eq!((a.count, c.count), (0, 25));
    assert!(a.is_empty());
    // an emptied stack is "air" for comparisons
    assert!(ItemStack::is_same_item(&a, &ItemStack::EMPTY));
    assert!(ItemStack::matches(&ItemStack::new(0, 3), &ItemStack::new(0, 3)));

    let mut named = b.copy_with_count(15);
    named.set(Kind::CustomName, Value::Text(Text::literal("Rock")), v);
    assert!(!ItemStack::is_same_item_same_components(&named, &b));
    assert_eq!(named.display_name(v).as_deref(), Some("Rock"));
    // patch comparison is order-insensitive
    let mut x = ItemStack::new(item(v, "diamond_sword"), 1);
    x.set(Kind::Damage, Value::Int(3), v);
    x.set(Kind::RepairCost, Value::Int(2), v);
    let mut y = ItemStack::new(item(v, "diamond_sword"), 1);
    y.set(Kind::RepairCost, Value::Int(2), v);
    y.set(Kind::Damage, Value::Int(3), v);
    assert!(ItemStack::matches(&x, &y));
    assert_ne!(x, y);

    let mut e = ItemStack::new(item(v, "diamond_sword"), 1);
    let regs = Registries::vanilla(v);
    let sharp = regs.id(Reg::ENCHANTMENT, "sharpness").unwrap();
    assert_eq!(e.enchantment_level(sharp, v), 0);
    assert!(!e.is_enchanted(v));
    e.set(Kind::Enchantments, Value::Enchantments(vec![(sharp, 4)]), v);
    assert_eq!(e.enchantment_level(sharp, v), 4);
    assert!(e.is_enchanted(v));
}

#[test]
fn no_patch_fast_path_and_hashed() {
    let v = Version::V26_2;
    let regs = Registries::vanilla(v);
    let s = ItemStack::new(item(v, "stone"), 64);
    let mut w = Wr::new();
    s.encode(&mut w, v);
    assert_eq!(w.buf.len(), 4);
    let back = ItemStack::decode(&mut Rd::new(&w.buf), v).unwrap();
    assert_eq!(back, s);
    assert!(back.patch.is_none());
    assert_eq!(std::mem::size_of::<ItemStack>(), 16);

    let h = HashedStack::create(&s, regs).unwrap();
    assert!(h.matches(&s, regs));
    assert!(!h.matches(&ItemStack::new(item(v, "stone"), 63), regs));
    assert!(HashedStack::create(&ItemStack::EMPTY, regs).unwrap().matches(&ItemStack::new(0, 0), regs));
    let mut w = Wr::new();
    h.encode(&mut w, v);
    assert_eq!(HashedStack::decode(&mut Rd::new(&w.buf), v).unwrap(), h);

    // a hash depends on the registry *names* the server announced, not on vanilla ids
    let mut custom = regs.clone();
    let mut ench: Vec<String> = regs.table(Reg::ENCHANTMENT).names.clone();
    ench.swap(0, 1);
    custom.set("minecraft:enchantment", ench);
    let mut e = ItemStack::new(item(v, "diamond_sword"), 1);
    e.set(Kind::Enchantments, Value::Enchantments(vec![(0, 1)]), v);
    assert_ne!(HashedStack::create(&e, regs).unwrap(), HashedStack::create(&e, &custom).unwrap());

    // transient components cannot be hashed (the real client throws)
    let mut t = ItemStack::new(item(v, "stick"), 1);
    t.set(Kind::AdditionalTradeCost, Value::Int(3), v);
    assert!(HashedStack::create(&t, regs).is_err());
    let _ = <ItemStack as Clone>::clone(&t);
    let _ = golem_item::Component { kind: Kind::Damage, value: Value::Int(1) }.enc(&mut Wr::new(), v);
}

#[test]
fn hostile_nesting_is_rejected_not_overflowed() {
    let v = Version::V26_2;
    let bundle = item(v, "bundle");
    let kind = Kind::BundleContents.id(v).unwrap();
    // bundle containing a bundle containing a bundle ... 100k levels deep
    let nested = |levels: usize| {
        let mut w = Wr::new();
        w.varint(1); // count
        w.varint(bundle);
        for _ in 0..levels {
            w.varint(1); // patch: one added component,
            w.varint(0); // none removed
            w.varint(kind);
            w.varint(1); // bundle_contents: one template = item, count, patch
            w.varint(bundle);
            w.varint(1);
        }
        w.varint(0);
        w.varint(0);
        w.buf
    };
    // sane nesting decodes and re-encodes
    let ok = nested(20);
    let s = ItemStack::decode(&mut Rd::new(&ok), v).unwrap();
    let mut w = Wr::new();
    s.encode(&mut w, v);
    assert_eq!(w.buf, ok);
    let w = Wr { buf: nested(100_000) };
    assert!(ItemStack::decode(&mut Rd::new(&w.buf), v).is_err());
    // garbage never panics
    let mut seed = 0x9E3779B97F4A7C15u64;
    for len in 0..300usize {
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 24) as u8 & if len % 3 == 0 { 0x7f } else { 0xff }
            })
            .collect();
        for vv in Version::ALL {
            let _ = ItemStack::decode(&mut Rd::new(&bytes), vv);
            let _ = ItemStack::decode_untrusted(&mut Rd::new(&bytes), vv);
            let _ = golem_item::particle::Particle::decode(&mut Rd::new(&bytes), vv);
            let _ = golem_item::display::RecipeDisplay::dec(&mut Rd::new(&bytes), vv);
            let _ = HashedStack::decode(&mut Rd::new(&bytes), vv);
        }
    }
}

/// `isSameItemSameComponents` compares component values as the game's objects do: maps and sets
/// regardless of order (enchantments, compounds, block-state properties, the tooltip's hidden
/// set, profile properties by name), nested stacks by their patch as a map.
#[test]
fn component_equality_is_the_games() {
    use golem::nbt::Tag;
    use golem_item::profile::{Profile, ProfileId, Property, SkinPatch};
    use golem_item::stack::{ItemStackTemplate, Patch};
    use golem_item::types::TooltipDisplay;
    for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
        let regs = Registries::vanilla(v);
        let sword = item(v, "diamond_sword");
        let with = |kind: Kind, value: Value| {
            let mut s = ItemStack::new(sword, 1);
            s.set(kind, value, v);
            s
        };
        let same = |a: &ItemStack, b: &ItemStack| ItemStack::is_same_item_same_components(a, b);
        let sharp = regs.id(Reg::ENCHANTMENT, "sharpness").unwrap();
        let unb = regs.id(Reg::ENCHANTMENT, "unbreaking").unwrap();
        for kind in [Kind::Enchantments, Kind::StoredEnchantments] {
            let a = with(kind, Value::Enchantments(vec![(sharp, 4), (unb, 2)]));
            let b = with(kind, Value::Enchantments(vec![(unb, 2), (sharp, 4)]));
            assert!(same(&a, &b), "{v:?} {kind:?} order");
            assert_ne!(a, b);
            assert!(!same(&a, &with(kind, Value::Enchantments(vec![(unb, 2), (sharp, 3)]))));
            // a repeated enchantment keeps its last level (Object2IntOpenHashMap.put)
            assert!(same(&with(kind, Value::Enchantments(vec![(sharp, 1), (sharp, 4)])), &with(kind, Value::Enchantments(vec![(sharp, 4)]))));
        }
        let c = |pairs: &[(&str, Tag)]| Tag::Compound(pairs.iter().map(|(k, t)| (k.to_string(), t.clone())).collect());
        let x = c(&[("a", Tag::Int(1)), ("b", c(&[("p", Tag::Byte(1)), ("q", Tag::String("s".into()))]))]);
        let y = c(&[("b", c(&[("q", Tag::String("s".into())), ("p", Tag::Byte(1))])), ("a", Tag::Int(1))]);
        assert!(same(&with(Kind::CustomData, Value::Nbt(x.clone())), &with(Kind::CustomData, Value::Nbt(y.clone()))));
        // lists stay ordered
        let l1 = c(&[("l", Tag::List(vec![Tag::Int(1), Tag::Int(2)]))]);
        let l2 = c(&[("l", Tag::List(vec![Tag::Int(2), Tag::Int(1)]))]);
        assert!(!same(&with(Kind::CustomData, Value::Nbt(l1)), &with(Kind::CustomData, Value::Nbt(l2))));
        let bs = |p: &[(&str, &str)]| Value::BlockState(p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
        assert!(same(&with(Kind::BlockState, bs(&[("lit", "true"), ("facing", "north")])), &with(Kind::BlockState, bs(&[("facing", "north"), ("lit", "true")]))));
        assert!(!same(&with(Kind::BlockState, bs(&[("lit", "true")])), &with(Kind::BlockState, bs(&[("lit", "false")]))));
        let td = |h: Vec<i32>| Value::TooltipDisplay(TooltipDisplay { hide_tooltip: false, hidden_components: h });
        assert!(same(&with(Kind::TooltipDisplay, td(vec![3, 7])), &with(Kind::TooltipDisplay, td(vec![7, 3]))));
        assert!(!same(&with(Kind::TooltipDisplay, td(vec![3, 7])), &with(Kind::TooltipDisplay, td(vec![7]))));
        let prop = |n: &str, val: &str| Property { name: n.into(), value: val.into(), signature: None };
        let skin = SkinPatch { body: None, cape: None, elytra: None, model_slim: None };
        let prof = |ps: Vec<Property>| Value::Profile(Box::new(Profile { id: ProfileId::Full { id: 7, name: "x".into(), properties: ps }, skin: skin.clone() }));
        // names compare as a map, the values under one name in order
        assert!(same(&with(Kind::Profile, prof(vec![prop("a", "1"), prop("b", "2")])), &with(Kind::Profile, prof(vec![prop("b", "2"), prop("a", "1")]))));
        assert!(!same(&with(Kind::Profile, prof(vec![prop("a", "1"), prop("a", "2")])), &with(Kind::Profile, prof(vec![prop("a", "2"), prop("a", "1")]))));
        // nested stacks: their patches as maps
        let inner = |order: bool| {
            let comps = vec![
                golem_item::component::Component { kind: Kind::Enchantments, value: Value::Enchantments(if order { vec![(sharp, 1), (unb, 1)] } else { vec![(unb, 1), (sharp, 1)] }) },
                golem_item::component::Component { kind: Kind::RepairCost, value: Value::Int(3) },
            ];
            let added = if order { comps } else { comps.into_iter().rev().collect() };
            ItemStackTemplate { item: sword, count: 1, patch: Patch { added, removed: vec![] } }
        };
        let shulker = |order: bool| {
            let mut s = ItemStack::new(item(v, "shulker_box"), 1);
            s.set(Kind::Container, Value::Container(vec![Some(inner(order)), None]), v);
            s
        };
        assert!(same(&shulker(true), &shulker(false)));
        let bundle = |order: bool| {
            let mut s = ItemStack::new(item(v, "bundle"), 1);
            s.set(Kind::BundleContents, Value::Stacks(vec![inner(order)]), v);
            s
        };
        assert!(same(&bundle(true), &bundle(false)));
    }
}

/// `getComponents()` is `DataComponentMap.EMPTY` for an empty stack: a count-0 stack that still
/// names its item has no components (no max damage, no tool rule, max stack size 1).
#[test]
fn empty_stack_has_no_components() {
    for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
        let mut s = ItemStack::new(item(v, "iron_shovel"), 1);
        assert!(s.has(Kind::Tool, v) && s.has(Kind::MaxDamage, v));
        s.count = 0;
        assert!(!s.has(Kind::Tool, v) && !s.has(Kind::MaxDamage, v));
        assert_eq!(s.max_stack_size(v), 1);
    }
}
