//! `ItemStack` / `ItemStackTemplate` / `DataComponentPatch` as the network sees them, plus the
//! client-side stack semantics inventory prediction needs.

use crate::component::{Component, Value};
use crate::defaults;
use crate::hash::{HVal, MapB};
use crate::kind_gen::Kind;
use crate::net::{HashCx, Hv, Wire};
use crate::reg::Reg;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

/// `DataComponentPatch`: components set on top of (or removed from) the item's defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Patch {
    pub added: Vec<Component>,
    pub removed: Vec<Kind>,
}

impl Patch {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
    pub fn get_added(&self, kind: Kind) -> Option<&Value> {
        self.added.iter().find(|c| c.kind == kind).map(|c| &c.value)
    }
    #[inline]
    pub fn is_removed(&self, kind: Kind) -> bool {
        self.removed.contains(&kind)
    }
    fn drop_kind(&mut self, kind: Kind) {
        self.added.retain(|c| c.kind != kind);
        self.removed.retain(|k| *k != kind);
    }

    fn read_kind(r: &mut Rd, v: Version) -> Res<Kind> {
        let id = r.varint()?;
        Kind::from_id(v, id).ok_or_else(|| WireError::BadOwned(format!("unknown data component type id {id}")))
    }

    /// `DataComponentPatch.STREAM_CODEC` (`delimited = false`) or `DELIMITED_STREAM_CODEC`
    /// (each value length-prefixed; the serverbound "untrusted" form).
    pub fn decode(r: &mut Rd, v: Version, delimited: bool) -> Res<Patch> {
        let added_n = r.len()?;
        let removed_n = r.len()?;
        if added_n == 0 && removed_n == 0 {
            return Ok(Patch::default());
        }
        let _depth = crate::net::DepthGuard::enter()?;
        let mut p = Patch { added: Vec::with_capacity(added_n.min(r.remaining()).min(64)), removed: Vec::with_capacity(removed_n.min(r.remaining()).min(64)) };
        for _ in 0..added_n {
            let kind = Self::read_kind(r, v)?;
            let value = if delimited {
                let body = r.bytes()?;
                let mut sub = Rd::new(body);
                Component::decode_value(kind, &mut sub, v)?
            } else {
                Component::decode_value(kind, r, v)?
            };
            p.added.push(Component { kind, value });
        }
        for _ in 0..removed_n {
            p.removed.push(Self::read_kind(r, v)?);
        }
        Ok(p)
    }

    pub fn encode(&self, w: &mut Wr, v: Version, delimited: bool) {
        w.varint(self.added.len() as i32);
        w.varint(self.removed.len() as i32);
        let mut scratch = Wr { buf: Vec::new() };
        for c in &self.added {
            w.varint(c.kind.id(v).unwrap_or(-1));
            if delimited {
                scratch.clear();
                c.encode_value(&mut scratch, v);
                w.bytes(&scratch.buf);
            } else {
                c.encode_value(w, v);
            }
        }
        for k in &self.removed {
            w.varint(k.id(v).unwrap_or(-1));
        }
    }
}

impl Hv for Patch {
    /// `DataComponentPatch.CODEC`: `{"ns:type": value, "!ns:type": {}}`, transient types skipped.
    fn hv(&self, cx: &HashCx) -> HVal {
        let mut m = Vec::with_capacity(self.added.len() + self.removed.len());
        for c in &self.added {
            if !c.kind.is_transient() {
                m.push((HVal::str(c.kind.key()), c.hv(cx)));
            }
        }
        for k in &self.removed {
            if !k.is_transient() {
                m.push((HVal::str(format!("!minecraft:{}", k.name())), HVal::empty_map()));
            }
        }
        HVal::Map(m)
    }
}

/// `ItemStackTemplate`: a non-empty stack description nested inside components
/// (bundle/container contents, use remainders, ...). Its patch is kept verbatim.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemStackTemplate {
    pub item: i32,
    pub count: i32,
    pub patch: Patch,
}

impl Wire for ItemStackTemplate {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(ItemStackTemplate { item: r.varint()?, count: r.varint()?, patch: Patch::decode(r, v, false)? })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        w.varint(self.item);
        w.varint(self.count);
        self.patch.encode(w, v, false);
    }
}

impl ItemStackTemplate {
    /// `ItemStackTemplate.MAP_CODEC`
    pub fn fields(&self, cx: &HashCx) -> MapB {
        MapB::new()
            .f("id", cx.reg(Reg::ITEM, self.item))
            .def("count", self.count == 1, || HVal::Int(self.count))
            .def("components", self.patch.is_empty(), || self.patch.hv(cx))
    }
    pub fn to_stack(&self) -> ItemStack {
        ItemStack { item: self.item, count: self.count, patch: if self.patch.is_empty() { None } else { Some(Box::new(self.patch.clone())) } }
    }
}

impl Hv for ItemStackTemplate {
    fn hv(&self, cx: &HashCx) -> HVal {
        self.fields(cx).build()
    }
}

/// An item stack. The common case (no component patch) holds no heap allocation.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemStack {
    /// Network id in `minecraft:item` (0 = air).
    pub item: i32,
    pub count: i32,
    pub patch: Option<Box<Patch>>,
}

impl Default for ItemStack {
    fn default() -> Self {
        ItemStack::EMPTY
    }
}

static EMPTY_PATCH: Patch = Patch { added: Vec::new(), removed: Vec::new() };

impl ItemStack {
    pub const EMPTY: ItemStack = ItemStack { item: 0, count: 0, patch: None };

    #[inline]
    pub fn new(item: i32, count: i32) -> ItemStack {
        ItemStack { item, count, patch: None }
    }
    #[inline]
    pub fn patch(&self) -> &Patch {
        match &self.patch {
            Some(p) => p,
            None => &EMPTY_PATCH,
        }
    }
    fn patch_mut(&mut self) -> &mut Patch {
        self.patch.get_or_insert_with(Default::default)
    }
    fn normalize_patch(&mut self) {
        if self.patch.as_ref().is_some_and(|p| p.is_empty()) {
            self.patch = None;
        }
    }

    // ------------------------------------------------------------ network

    /// `ItemStack.OPTIONAL_STREAM_CODEC`
    #[inline]
    pub fn decode(r: &mut Rd, v: Version) -> Res<ItemStack> {
        Self::decode_with(r, v, false)
    }
    /// `ItemStack.OPTIONAL_UNTRUSTED_STREAM_CODEC` (serverbound: creative slot, ...).
    #[inline]
    pub fn decode_untrusted(r: &mut Rd, v: Version) -> Res<ItemStack> {
        Self::decode_with(r, v, true)
    }
    /// `ItemStack.STREAM_CODEC`: empty stacks are rejected.
    pub fn decode_non_empty(r: &mut Rd, v: Version) -> Res<ItemStack> {
        let s = Self::decode_with(r, v, false)?;
        if s.is_empty() {
            return Err(WireError::Bad("Empty ItemStack not allowed"));
        }
        Ok(s)
    }
    pub fn decode_with(r: &mut Rd, v: Version, delimited: bool) -> Res<ItemStack> {
        let count = r.varint()?;
        if count <= 0 {
            return Ok(ItemStack::EMPTY);
        }
        let item = r.varint()?;
        // Fast path: no patch (two zero varints) -> no allocation.
        let rest = r.peek_rest();
        if rest.len() >= 2 && rest[0] == 0 && rest[1] == 0 {
            r.pos += 2;
            return Ok(ItemStack { item, count, patch: None });
        }
        let patch = Patch::decode(r, v, delimited)?;
        Ok(ItemStack { item, count, patch: if patch.is_empty() { None } else { Some(Box::new(patch)) } })
    }
    #[inline]
    pub fn encode(&self, w: &mut Wr, v: Version) {
        self.encode_with(w, v, false)
    }
    #[inline]
    pub fn encode_untrusted(&self, w: &mut Wr, v: Version) {
        self.encode_with(w, v, true)
    }
    pub fn encode_with(&self, w: &mut Wr, v: Version, delimited: bool) {
        if self.is_empty() {
            w.varint(0);
            return;
        }
        w.varint(self.count);
        w.varint(self.item);
        match &self.patch {
            None => {
                w.u8(0);
                w.u8(0);
            }
            Some(p) => p.encode(w, v, delimited),
        }
    }
    /// `ItemStack.OPTIONAL_LIST_STREAM_CODEC`
    pub fn decode_list(r: &mut Rd, v: Version) -> Res<Vec<ItemStack>> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            out.push(ItemStack::decode(r, v)?);
        }
        Ok(out)
    }
    pub fn encode_list(list: &[ItemStack], w: &mut Wr, v: Version) {
        w.varint(list.len() as i32);
        for s in list {
            s.encode(w, v);
        }
    }

    // ------------------------------------------------------------ components

    /// `PatchedDataComponentMap.get`: the patch wins, then the item's default components.
    /// `ItemStack.get(type)` through `getComponents()`, which is `DataComponentMap.EMPTY` for an
    /// empty stack (also one split down to count 0 that still names its item).
    pub fn get(&self, kind: Kind, v: Version) -> Option<&Value> {
        if self.is_empty() {
            return None;
        }
        if let Some(p) = &self.patch {
            if let Some(val) = p.get_added(kind) {
                return Some(val);
            }
            if p.is_removed(kind) {
                return None;
            }
        }
        defaults::default_value(v, self.item, kind)
    }
    #[inline]
    pub fn has(&self, kind: Kind, v: Version) -> bool {
        self.get(kind, v).is_some()
    }
    pub fn get_int_or(&self, kind: Kind, v: Version, default: i32) -> i32 {
        self.get(kind, v).and_then(|x| x.as_int()).unwrap_or(default)
    }
    /// `PatchedDataComponentMap.set`: setting the default value clears the patch entry.
    pub fn set(&mut self, kind: Kind, value: Value, v: Version) {
        let is_default = defaults::default_value(v, self.item, kind) == Some(&value);
        let p = self.patch_mut();
        if is_default {
            p.drop_kind(kind);
        } else if let Some(c) = p.added.iter_mut().find(|c| c.kind == kind) {
            c.value = value;
        } else {
            p.removed.retain(|k| *k != kind);
            p.added.push(Component { kind, value });
        }
        self.normalize_patch();
    }
    /// `PatchedDataComponentMap.remove`
    pub fn remove(&mut self, kind: Kind, v: Version) {
        let has_default = defaults::default_value(v, self.item, kind).is_some();
        let p = self.patch_mut();
        p.added.retain(|c| c.kind != kind);
        if has_default {
            if !p.removed.contains(&kind) {
                p.removed.push(kind);
            }
        } else {
            p.removed.retain(|k| *k != kind);
        }
        self.normalize_patch();
    }
    /// What `new ItemStack(item, count, patch)` does to a received patch
    /// (`PatchedDataComponentMap.fromPatch`): entries equal to the item's defaults, and removals
    /// of components the item does not have, are dropped. Vanilla servers never send such
    /// entries; this is what the client would hold (and hash) if a server did.
    pub fn sanitize(&mut self, v: Version) {
        let item = self.item;
        if let Some(p) = &mut self.patch {
            p.added.retain(|c| defaults::default_value(v, item, c.kind) != Some(&c.value));
            p.removed.retain(|k| defaults::default_value(v, item, *k).is_some());
        }
        self.normalize_patch();
    }
    pub fn is_sanitized(&self, v: Version) -> bool {
        match &self.patch {
            None => true,
            Some(p) => {
                p.added.iter().all(|c| defaults::default_value(v, self.item, c.kind) != Some(&c.value))
                    && p.removed.iter().all(|k| defaults::default_value(v, self.item, *k).is_some())
            }
        }
    }

    // ------------------------------------------------------------ semantics

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.item == 0 || self.count <= 0
    }
    pub fn max_stack_size(&self, v: Version) -> i32 {
        self.get_int_or(Kind::MaxStackSize, v, 1)
    }
    pub fn max_damage(&self, v: Version) -> i32 {
        self.get_int_or(Kind::MaxDamage, v, 0)
    }
    pub fn damage_value(&self, v: Version) -> i32 {
        self.get_int_or(Kind::Damage, v, 0).clamp(0, self.max_damage(v).max(0))
    }
    pub fn set_damage_value(&mut self, value: i32, v: Version) {
        let clamped = value.clamp(0, self.max_damage(v).max(0));
        self.set(Kind::Damage, Value::Int(clamped), v);
    }
    pub fn is_damageable_item(&self, v: Version) -> bool {
        self.has(Kind::MaxDamage, v) && !self.has(Kind::Unbreakable, v) && self.has(Kind::Damage, v)
    }
    pub fn is_damaged(&self, v: Version) -> bool {
        self.is_damageable_item(v) && self.damage_value(v) > 0
    }
    pub fn is_stackable(&self, v: Version) -> bool {
        self.max_stack_size(v) > 1 && (!self.is_damageable_item(v) || !self.is_damaged(v))
    }
    pub fn is_broken(&self, v: Version) -> bool {
        self.is_damageable_item(v) && self.damage_value(v) >= self.max_damage(v)
    }
    /// `ItemStack.copy()` (empty stacks collapse to `EMPTY`).
    pub fn copy(&self) -> ItemStack {
        if self.is_empty() {
            ItemStack::EMPTY
        } else {
            self.clone()
        }
    }
    pub fn copy_with_count(&self, count: i32) -> ItemStack {
        if self.is_empty() {
            return ItemStack::EMPTY;
        }
        let mut c = self.clone();
        c.count = count;
        c
    }
    pub fn split(&mut self, amount: i32) -> ItemStack {
        let real = amount.min(self.count);
        let out = self.copy_with_count(real);
        self.shrink(real);
        out
    }
    pub fn copy_and_clear(&mut self) -> ItemStack {
        if self.is_empty() {
            return ItemStack::EMPTY;
        }
        let out = self.clone();
        self.count = 0;
        out
    }
    #[inline]
    pub fn grow(&mut self, amount: i32) {
        self.count += amount;
    }
    #[inline]
    pub fn shrink(&mut self, amount: i32) {
        self.count -= amount;
    }
    pub fn limit_size(&mut self, max: i32) {
        if !self.is_empty() && self.count > max {
            self.count = max;
        }
    }
    /// `ItemStack.isSameItem`
    pub fn is_same_item(a: &ItemStack, b: &ItemStack) -> bool {
        a.item_or_air() == b.item_or_air()
    }
    /// `ItemStack.isSameItemSameComponents`. Patches compare as maps (order-insensitive).
    pub fn is_same_item_same_components(a: &ItemStack, b: &ItemStack) -> bool {
        if a.item_or_air() != b.item_or_air() {
            return false;
        }
        if a.is_empty() && b.is_empty() {
            return true;
        }
        crate::eq::patch_eq(a.patch(), b.patch())
    }
    /// `ItemStack.matches`
    pub fn matches(a: &ItemStack, b: &ItemStack) -> bool {
        a.count == b.count && Self::is_same_item_same_components(a, b)
    }
    /// `getItem()`: an empty stack is air.
    #[inline]
    pub fn item_or_air(&self) -> i32 {
        if self.is_empty() {
            0
        } else {
            self.item
        }
    }
    /// Level of an enchantment (by network id) in `minecraft:enchantments`, 0 if absent.
    pub fn enchantment_level(&self, enchantment: i32, v: Version) -> i32 {
        match self.get(Kind::Enchantments, v) {
            Some(Value::Enchantments(e)) => e.iter().find(|(id, _)| *id == enchantment).map(|(_, l)| *l).unwrap_or(0),
            _ => 0,
        }
    }
    pub fn is_enchanted(&self, v: Version) -> bool {
        matches!(self.get(Kind::Enchantments, v), Some(Value::Enchantments(e)) if !e.is_empty())
    }
    /// `minecraft:custom_name`, else `minecraft:item_name`, as plain text.
    pub fn display_name(&self, v: Version) -> Option<String> {
        self.get(Kind::CustomName, v).or_else(|| self.get(Kind::ItemName, v)).and_then(|x| x.as_text()).map(|t| t.plain())
    }
    pub fn to_template(&self) -> Option<ItemStackTemplate> {
        if self.is_empty() {
            None
        } else {
            Some(ItemStackTemplate { item: self.item, count: self.count, patch: self.patch().clone() })
        }
    }
}

