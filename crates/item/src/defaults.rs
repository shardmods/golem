//! Default (prototype) components of every item, per version. Loaded from `data/<ver>/defaults.bin`,
//! which the golden harness dumps from the real game with the game's own network codecs.

use crate::component::{Component, Value};
use crate::kind_gen::Kind;
use crate::net::Wire;
use golem::version::Version;
use golem::wire::Rd;
use std::sync::OnceLock;

pub struct Defaults {
    /// Distinct typed components; items reference them by index.
    pub blobs: Vec<Component>,
    /// Per item id: indices into `blobs`.
    pub items: Vec<Vec<u32>>,
}

static DEFAULTS: [OnceLock<Defaults>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

fn load(v: Version) -> Defaults {
    let bytes: &[u8] = match v {
        Version::V26_1 => include_bytes!("../data/26.1.2/defaults.bin"),
        Version::V26_2 => include_bytes!("../data/26.2/defaults.bin"),
        Version::V26_3 => include_bytes!("../data/26.3/defaults.bin"),
    };
    let mut r = Rd::new(bytes);
    let parse = |r: &mut Rd| -> golem::wire::Res<Defaults> {
        let n = r.len()?;
        let mut blobs = Vec::with_capacity(n);
        for _ in 0..n {
            let b = r.bytes()?;
            let mut br = Rd::new(b);
            let c = Component::dec(&mut br, v).map_err(|e| golem::wire::WireError::BadOwned(format!("default component {b:02x?}: {e}")))?;
            if br.remaining() != 0 {
                return Err(golem::wire::WireError::BadOwned(format!("trailing bytes in default component {} {b:02x?}", c.kind.name())));
            }
            blobs.push(c);
        }
        let n = r.len()?;
        let mut items = Vec::with_capacity(n);
        for _ in 0..n {
            let k = r.len()?;
            let mut idx = Vec::with_capacity(k);
            for _ in 0..k {
                idx.push(r.varint()? as u32);
            }
            items.push(idx);
        }
        Ok(Defaults { blobs, items })
    };
    parse(&mut r).expect("embedded defaults.bin is valid")
}

pub fn defaults(v: Version) -> &'static Defaults {
    DEFAULTS[v.idx()].get_or_init(|| load(v))
}

/// Default components of an item (empty for unknown ids).
pub fn item_defaults(v: Version, item: i32) -> impl Iterator<Item = &'static Component> {
    let d = defaults(v);
    d.items.get(item as u32 as usize).map(|x| x.as_slice()).unwrap_or(&[]).iter().map(move |i| &d.blobs[*i as usize])
}

/// The item's default value of one component type.
pub fn default_value(v: Version, item: i32, kind: Kind) -> Option<&'static Value> {
    item_defaults(v, item).find(|c| c.kind == kind).map(|c| &c.value)
}
