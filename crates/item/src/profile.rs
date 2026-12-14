//! `ResolvableProfile` (player heads, text `player` objects) and `GameProfile` properties.

use crate::hash::{HVal, MapB};
use crate::net::{hstr, ident, uuid_ints, HashCx, Hv, Wire};
use crate::reg::En;
use crate::wire_struct;
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{parse_uuid, Rd, Res, Wr};

wire_struct! {
    /// One `com.mojang.authlib.properties.Property`.
    pub struct Property {
        pub name: String,
        pub value: String,
        pub signature: Option<String>,
    }
}

impl Hv for Property {
    fn hv(&self, _: &HashCx) -> HVal {
        MapB::new().f("name", hstr(&self.name)).f("value", hstr(&self.value)).opt("signature", self.signature.as_deref().map(hstr)).build()
    }
}

/// `Either<GameProfile, ResolvableProfile.Partial>` as `ResolvableProfile.unpack()` sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum ProfileId {
    /// A complete `GameProfile`.
    Full { id: u128, name: String, properties: Vec<Property> },
    Partial { name: Option<String>, id: Option<u128>, properties: Vec<Property> },
}

wire_struct! {
    /// `PlayerSkin.Patch`
    pub struct SkinPatch {
        pub body: Option<String>,
        pub cape: Option<String>,
        pub elytra: Option<String>,
        /// `PlayerModelType` as its stream codec writes it: `true` = slim.
        pub model_slim: Option<bool>,
    }
}

/// `ResolvableProfile`
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: ProfileId,
    pub skin: SkinPatch,
}

impl Wire for Profile {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = if r.bool()? {
            ProfileId::Full { id: r.uuid()?, name: r.string()?, properties: Vec::dec(r, v)? }
        } else {
            ProfileId::Partial { name: Option::dec(r, v)?, id: Option::dec(r, v)?, properties: Vec::dec(r, v)? }
        };
        Ok(Profile { id, skin: SkinPatch::dec(r, v)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        match &self.id {
            ProfileId::Full { id, name, properties } => {
                w.bool(true);
                w.uuid(*id);
                w.str(name);
                properties.enc(w, v);
            }
            ProfileId::Partial { name, id, properties } => {
                w.bool(false);
                name.enc(w, v);
                id.enc(w, v);
                properties.enc(w, v);
            }
        }
        self.skin.enc(w, v);
    }
}

impl Hv for Profile {
    /// `ResolvableProfile.CODEC` always encodes through `FULL_CODEC`.
    fn hv(&self, cx: &HashCx) -> HVal {
        // PropertyMap is an ImmutableMultimap: values() iterates grouped by name, names in first-seen order.
        let props = |p: &Vec<Property>| {
            let mut names: Vec<&str> = Vec::new();
            for x in p {
                if !names.contains(&x.name.as_str()) {
                    names.push(&x.name);
                }
            }
            HVal::List(names.iter().flat_map(|n| p.iter().filter(move |x| x.name == *n)).map(|x| x.hv(cx)).collect())
        };
        let mut m = match &self.id {
            ProfileId::Full { id, name, properties } => {
                MapB::new().f("id", uuid_ints(*id)).f("name", hstr(name)).def("properties", properties.is_empty(), || props(properties))
            }
            ProfileId::Partial { name, id, properties } => MapB::new()
                .opt("name", name.as_deref().map(hstr))
                .opt("id", id.map(uuid_ints))
                .def("properties", properties.is_empty(), || props(properties)),
        };
        let s = &self.skin;
        m = m
            .opt("texture", s.body.as_deref().map(ident))
            .opt("cape", s.cape.as_deref().map(ident))
            .opt("elytra", s.elytra.as_deref().map(ident))
            .opt("model", s.model_slim.map(|b| cx.en(En::PlayerModelType, b as i32)));
        m.build()
    }
}

impl Profile {
    pub fn name(&self) -> Option<&str> {
        match &self.id {
            ProfileId::Full { name, .. } => Some(name),
            ProfileId::Partial { name, .. } => name.as_deref(),
        }
    }
    pub fn uuid(&self) -> Option<u128> {
        match &self.id {
            ProfileId::Full { id, .. } => Some(*id),
            ProfileId::Partial { id, .. } => *id,
        }
    }

    /// `ResolvableProfile.CODEC.parse(NbtOps, tag)` (text `player` objects carry this form).
    pub fn from_nbt(t: &Tag, cx: &HashCx) -> Option<Profile> {
        let empty_skin = SkinPatch { body: None, cape: None, elytra: None, model_slim: None };
        match t {
            Tag::String(s) => Some(Profile { id: ProfileId::Partial { name: Some(s.clone()), id: None, properties: vec![] }, skin: empty_skin }),
            Tag::Compound(_) => {
                let name = t.get("name").and_then(|x| x.as_str()).map(|s| s.to_owned());
                let id = t.get("id").and_then(uuid_from_nbt);
                let properties = match t.get("properties") {
                    Some(Tag::List(l)) => l
                        .iter()
                        .filter_map(|p| {
                            Some(Property {
                                name: p.get("name")?.as_str()?.to_owned(),
                                value: p.get("value")?.as_str()?.to_owned(),
                                signature: p.get("signature").and_then(|s| s.as_str()).map(|s| s.to_owned()),
                            })
                        })
                        .collect(),
                    Some(Tag::Compound(m)) => {
                        let mut out = Vec::new();
                        for (k, vals) in m {
                            for val in vals.as_list().unwrap_or(&[]) {
                                if let Some(s) = val.as_str() {
                                    out.push(Property { name: k.clone(), value: s.to_owned(), signature: None });
                                }
                            }
                        }
                        out
                    }
                    _ => vec![],
                };
                let tex = |k: &str| t.get(k).and_then(|x| x.as_str()).map(|s| s.to_owned());
                let skin = SkinPatch {
                    body: tex("texture"),
                    cape: tex("cape"),
                    elytra: tex("elytra"),
                    model_slim: t.get("model").and_then(|x| x.as_str()).and_then(|s| cx.regs.enum_id(En::PlayerModelType, s)).map(|i| i != 0),
                };
                let pid = match (&name, id) {
                    (Some(n), Some(i)) => ProfileId::Full { id: i, name: n.clone(), properties },
                    _ => ProfileId::Partial { name, id, properties },
                };
                Some(Profile { id: pid, skin })
            }
            _ => None,
        }
    }
}

/// `UUIDUtil.LENIENT_CODEC` over NBT: int array of 4 (or list of 4 ints), or a string.
pub fn uuid_from_nbt(t: &Tag) -> Option<u128> {
    let ints: Vec<i32> = match t {
        Tag::IntArray(a) => a.clone(),
        Tag::List(l) => l.iter().filter_map(|x| x.as_i64().map(|v| v as i32)).collect(),
        Tag::String(s) => return parse_uuid(s),
        _ => return None,
    };
    if ints.len() != 4 {
        return None;
    }
    Some(((ints[0] as u32 as u128) << 96) | ((ints[1] as u32 as u128) << 64) | ((ints[2] as u32 as u128) << 32) | (ints[3] as u32 as u128))
}
