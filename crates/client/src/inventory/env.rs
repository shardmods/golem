//! `golem_menu::Env` for this connection: the vanilla data the menus need, overwritten with what
//! the server synchronised (tags, `ClientboundUpdateRecipesPacket`, the enchantment registry).

use crate::client::Client;
use golem_menu::env::{IdSet, Tag};
use golem_menu::{Env, MerchantOffer};
use golem_proto::Version;

fn short(s: &str) -> &str {
    s.strip_prefix("minecraft:").unwrap_or(s)
}

/// The environment at `handleLogin`: vanilla data, the tags received during configuration
/// (`crate::registry::Tags`) and the server's enchantment registry order.
pub(crate) fn build(c: &Client) -> Env {
    let v = c.v;
    let mut env = Env::vanilla(v).clone();
    // ClientboundUpdateEnabledFeaturesPacket (configuration)
    env.set_enabled_features(&c.session.enabled_features);
    // Tags: `c.tags` keeps them sorted. Where the server's set equals vanilla's the vanilla
    // (datapack) order is the server's order too; otherwise use what the server sent.
    let keys: Vec<String> = env.tags.keys().cloned().collect();
    for key in keys {
        let Some((reg, name)) = key.split_once('/') else { continue };
        if !c.tags.from_server(reg) {
            continue;
        }
        let server: Vec<i32> = c.tags.ids(v, reg, name).into_iter().map(|i| i as i32).collect();
        let mut vanilla: Vec<i32> = env.tags[&key].ids.clone();
        vanilla.sort_unstable();
        if vanilla != server {
            env.tags.insert(key, Tag::new(server));
        }
    }
    // Enchantments are a synchronised registry: index by the server's network ids.
    if let Some(names) = c.registries.elements("enchantment") {
        let by_name: std::collections::HashMap<&str, &golem_menu::env::EnchantmentDef> = env.enchantments.iter().map(|d| (short(&d.name), d)).collect();
        let reordered: Vec<_> = names.iter().map(|n| by_name.get(short(n)).map(|d| (*d).clone()).unwrap_or_default()).collect();
        env.enchantments = reordered;
    }
    env
}

/// `handleUpdateTags` in play: every registry in the packet has all of its tags replaced.
pub(crate) fn apply_tags(c: &mut Client, tags: &[(String, Vec<(String, Vec<i32>)>)]) {
    let Some(env) = c.inventory.env.as_mut() else { return };
    for (reg, list) in tags {
        let reg = short(reg);
        let prefix = format!("{reg}/");
        env.tags.retain(|k, _| !k.starts_with(&prefix));
        for (name, ids) in list {
            let name = if name.contains(':') { name.clone() } else { format!("minecraft:{name}") };
            env.tags.insert(format!("{reg}/{name}"), Tag::new(ids.clone()));
        }
    }
}

/// `handleUpdateRecipes`: `ClientRecipeContainer(itemSets, stonecutterRecipes)`.
pub(crate) fn apply_recipes(c: &mut Client, p: &golem_proto::cb::UpdateRecipes) {
    let Some(env) = c.inventory.env.as_mut() else { return };
    env.property_sets.clear();
    for (key, ids) in &p.item_sets {
        let key = if key.contains(':') { key.clone() } else { format!("minecraft:{key}") };
        env.property_sets.insert(key, IdSet::from_ids(ids.iter().copied()));
    }
    let mut sc = Vec::with_capacity(p.stonecutter_recipes.len());
    for r in &p.stonecutter_recipes {
        let ids: Vec<i32> = match &r.input {
            golem_proto::HolderSet::Ids(ids) => ids.clone(),
            golem_proto::HolderSet::Tag(t) => env.tag("item", t).map(|t| t.ids.clone()).unwrap_or_default(),
        };
        sc.push(IdSet::from_ids(ids));
    }
    env.stonecutter = sc;
}

/// A `ClientboundMerchantOffersPacket` offer in golem-menu's form (same wire format).
pub(crate) fn merchant_offer(o: &golem_proto::cb::MerchantOffer, v: Version) -> Option<MerchantOffer> {
    let mut w = golem::wire::Wr::new();
    <golem_proto::cb::MerchantOffer as golem_proto::codec::C>::enc(o, &mut w, v);
    MerchantOffer::decode(&mut golem::wire::Rd::new(&w.buf), v).ok()
}
