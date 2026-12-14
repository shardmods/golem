//! What the configuration phase gives the client beyond packets: the synchronised registries
//! (`ClientboundRegistryDataPacket`), the tags (`ClientboundUpdateTagsPacket`, configuration and
//! play), the enabled feature flags, and the small pieces of `CommonListenerCookie` state.

use crate::simworld::StateTable;
use golem::version::Version;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// One registry's tags: tag -> sorted network ids. Immutable once built, so connections that
/// received identical tags share one copy (thousands of bots on one server).
type TagMap = HashMap<String, Vec<u32>>;

/// Every live `TagMap`, by a hash of its contents; a hit is confirmed by full equality.
fn intern_tags(map: TagMap) -> Arc<TagMap> {
    use std::hash::{Hash, Hasher};
    static POOL: OnceLock<Mutex<HashMap<u64, Vec<Weak<TagMap>>>>> = OnceLock::new();
    let mut keys: Vec<(&String, &Vec<u32>)> = map.iter().collect();
    keys.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let mut h = std::collections::hash_map::DefaultHasher::new();
    keys.hash(&mut h);
    let hash = h.finish();
    let mut pool = POOL.get_or_init(Default::default).lock().unwrap();
    let bucket = pool.entry(hash).or_default();
    bucket.retain(|w| w.strong_count() > 0);
    if let Some(found) = bucket.iter().filter_map(|w| w.upgrade()).find(|t| **t == map) {
        return found;
    }
    let arc = Arc::new(map);
    bucket.push(Arc::downgrade(&arc));
    arc
}

fn full(key: &str) -> String {
    if key.contains(':') {
        key.to_owned()
    } else {
        format!("minecraft:{key}")
    }
}
fn short(key: &str) -> &str {
    key.strip_prefix("minecraft:").unwrap_or(key)
}

/// The registries the server sent element lists for (`RegistryDataCollector.contents`).
#[derive(Default)]
pub struct Registries {
    by_key: HashMap<String, Vec<String>>,
}

impl Registries {
    pub(crate) fn set(&mut self, key: &str, ids: Vec<String>) {
        self.by_key.insert(full(key), ids.iter().map(|i| full(i)).collect());
    }
    pub(crate) fn clear(&mut self) {
        self.by_key.clear();
    }
    pub fn has(&self, key: &str) -> bool {
        self.by_key.contains_key(&full(key))
    }
    /// Element ids in network-id order.
    pub fn elements(&self, key: &str) -> Option<&[String]> {
        self.by_key.get(&full(key)).map(|v| v.as_slice())
    }
    pub fn name_of(&self, key: &str, id: u32) -> Option<&str> {
        self.elements(key)?.get(id as usize).map(|s| s.as_str())
    }
    pub fn id_of(&self, key: &str, name: &str) -> Option<u32> {
        let name = full(name);
        self.elements(key)?.iter().position(|e| *e == name).map(|i| i as u32)
    }
}

/// The tags as the client currently has them. A registry the server never sent tags for answers
/// from the vanilla datapack (what `golem::data` extracted), which is also what the server sends
/// when it runs the vanilla datapack.
#[derive(Default)]
pub struct Tags {
    /// registry -> tag -> sorted network ids (shared between connections, see `intern_tags`)
    server: HashMap<String, Arc<TagMap>>,
    /// The movement tables rebuilt for the server's block tags; `None` while they match vanilla.
    state_table: Option<Box<StateTable>>,
}

/// The block tags `StateTable` derives per-state flags from.
const SIM_BLOCK_TAGS: [&str; 6] = ["climbable", "fences", "walls", "suppresses_bounce", "can_glide_through", "fall_damage_resetting"];

impl Tags {
    /// `ClientboundUpdateTagsPacket`: every registry in the packet has all of its tags replaced
    /// (`Registry.prepareTagReload` + `apply`).
    pub(crate) fn apply(&mut self, v: Version, packet: &[(String, Vec<(String, Vec<i32>)>)]) {
        let mut blocks_changed = false;
        for (registry, tags) in packet {
            let key = full(registry);
            blocks_changed |= key == "minecraft:block";
            let mut map = HashMap::with_capacity(tags.len());
            for (name, ids) in tags {
                let mut ids: Vec<u32> = ids.iter().map(|&i| i as u32).collect();
                ids.sort_unstable();
                map.insert(full(name), ids);
            }
            self.server.insert(key, intern_tags(map));
        }
        if blocks_changed {
            self.rebuild_state_table(v);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.server.clear();
        self.state_table = None;
    }

    /// Is entry `id` (network id) of `registry` in `tag`? Names with or without `minecraft:`.
    pub fn contains(&self, v: Version, registry: &str, tag: &str, id: u32) -> bool {
        match self.server.get(&full(registry)) {
            Some(tags) => tags.get(&full(tag)).is_some_and(|ids| ids.binary_search(&id).is_ok()),
            None => golem::data::get(v).vanilla_tag_contains(short(registry), short(tag), id),
        }
    }
    /// Network ids in a tag (sorted when it came from the server, datapack order otherwise).
    pub fn ids(&self, v: Version, registry: &str, tag: &str) -> Vec<u32> {
        match self.server.get(&full(registry)) {
            Some(tags) => tags.get(&full(tag)).cloned().unwrap_or_default(),
            None => golem::data::get(v).tag(short(registry), short(tag)).map(|t| t.to_vec()).unwrap_or_default(),
        }
    }
    pub fn has_tag(&self, v: Version, registry: &str, tag: &str) -> bool {
        match self.server.get(&full(registry)) {
            Some(tags) => tags.contains_key(&full(tag)),
            None => golem::data::get(v).tag(short(registry), short(tag)).is_some(),
        }
    }
    /// Tag ids of a registry as `namespace:path`.
    pub fn tag_names(&self, v: Version, registry: &str) -> Vec<String> {
        match self.server.get(&full(registry)) {
            Some(tags) => {
                let mut n: Vec<String> = tags.keys().cloned().collect();
                n.sort();
                n
            }
            None => golem::data::get(v).tag_names(short(registry)).iter().map(|t| full(t)).collect(),
        }
    }
    /// Did the server send tags for this registry?
    pub fn from_server(&self, registry: &str) -> bool {
        self.server.contains_key(&full(registry))
    }

    /// The per-state movement table for this connection.
    pub fn state_table(&self, v: Version) -> &StateTable {
        match &self.state_table {
            Some(t) => t,
            None => StateTable::get(v),
        }
    }

    fn rebuild_state_table(&mut self, v: Version) {
        let d = golem::data::get(v);
        let Some(blocks) = self.server.get("minecraft:block") else {
            self.state_table = None;
            return;
        };
        // Tags that can change a flag: the fixed list plus whatever the data's tag rules name.
        let mut names: Vec<&str> = SIM_BLOCK_TAGS.to_vec();
        names.push("blocks_fluid_flow");
        for s in 0..d.states().len() as u32 {
            for (tag, _) in d.tag_rule(s) {
                if !names.contains(&short(tag)) {
                    names.push(short(tag));
                }
            }
        }
        // Cheap test first: the usual server sends exactly the vanilla sets.
        let same = names.iter().all(|t| {
            let mut vanilla: Vec<u32> = d.tag("block", t).map(|x| x.to_vec()).unwrap_or_default();
            vanilla.sort_unstable();
            blocks.get(&full(t)).map(|x| x.as_slice()).unwrap_or(&[]) == vanilla.as_slice()
        });
        if same {
            self.state_table = None;
            return;
        }
        let in_tag = |tag: &str, block: u32| blocks.get(&full(tag)).is_some_and(|ids| ids.binary_search(&block).is_ok());
        self.state_table = Some(Box::new(StateTable::build_with_tags(d, &in_tag)));
    }
}
