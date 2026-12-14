//! `BundleContents` / `BundleContents.Mutable` and the weight arithmetic
//! (`org.apache.commons.lang3.math.Fraction`).

use crate::env::Env;
use crate::ext::{same, StackExt};
use golem::version::Version;
use golem_item::{ItemStack, ItemStackTemplate, Kind, Value};

/// A reduced fraction with `i32` parts. Arithmetic fails (the game: `ArithmeticException`) on overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fraction {
    pub n: i32,
    pub d: i32,
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

impl Fraction {
    pub const ZERO: Fraction = Fraction { n: 0, d: 1 };
    pub const ONE: Fraction = Fraction { n: 1, d: 1 };

    fn reduced(n: i128, d: i128) -> Option<Fraction> {
        if d == 0 {
            return None;
        }
        if n == 0 {
            return Some(Fraction::ZERO);
        }
        let (mut n, mut d) = (n, d);
        if d < 0 {
            n = -n;
            d = -d;
        }
        let mut a = n.abs();
        let mut b = d;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        n /= a;
        d /= a;
        if n > i32::MAX as i128 || n < i32::MIN as i128 || d > i32::MAX as i128 {
            return None;
        }
        Some(Fraction { n: n as i32, d: d as i32 })
    }
    pub fn new(n: i32, d: i32) -> Fraction {
        Fraction { n, d }
    }
    pub fn add(self, o: Fraction) -> Option<Fraction> {
        Self::reduced(self.n as i128 * o.d as i128 + o.n as i128 * self.d as i128, self.d as i128 * o.d as i128)
    }
    pub fn sub(self, o: Fraction) -> Option<Fraction> {
        Self::reduced(self.n as i128 * o.d as i128 - o.n as i128 * self.d as i128, self.d as i128 * o.d as i128)
    }
    pub fn mul(self, o: Fraction) -> Option<Fraction> {
        if self.n == 0 || o.n == 0 {
            return Some(Fraction::ZERO);
        }
        // commons-lang cross-reduces first and then checks both products for int overflow
        let d1 = gcd(self.n as i64, o.d as i64);
        let d2 = gcd(o.n as i64, self.d as i64);
        let n = (self.n as i64 / d1) * (o.n as i64 / d2);
        let d = (self.d as i64 / d2) * (o.d as i64 / d1);
        if n > i32::MAX as i64 || n < i32::MIN as i64 || d > i32::MAX as i64 {
            return None;
        }
        Self::reduced(n as i128, d as i128)
    }
    pub fn mul_int(self, k: i32) -> Option<Fraction> {
        self.mul(Fraction { n: k, d: 1 })
    }
    pub fn div(self, o: Fraction) -> Option<Fraction> {
        if o.n == 0 {
            return None;
        }
        let inv = if o.n < 0 { Fraction { n: -o.d, d: -o.n } } else { Fraction { n: o.d, d: o.n } };
        self.mul(inv)
    }
    pub fn int_value(self) -> i32 {
        self.n / self.d
    }
    pub fn cmp(self, o: Fraction) -> std::cmp::Ordering {
        (self.n as i64 * o.d as i64).cmp(&(o.n as i64 * self.d as i64))
    }
}

fn bundle_of<'a>(patch_get: Option<&'a Value>) -> Option<&'a [ItemStackTemplate]> {
    match patch_get {
        Some(Value::Stacks(v)) => Some(v),
        _ => None,
    }
}

/// `BundleContents.getWeight(item)`; `None` is the game's `DataResult.error`.
pub fn weight_of(s: &ItemStack, v: Version) -> Option<Fraction> {
    if let Some(items) = bundle_of(s.comp(Kind::BundleContents, v)) {
        return content_weight(items, v)?.add(Fraction::new(1, 16));
    }
    if let Some(Value::Bees(b)) = s.comp(Kind::Bees, v) {
        if !b.is_empty() {
            return Some(Fraction::ONE);
        }
    }
    Some(Fraction::new(1, s.max(v)))
}

/// `BundleContents.computeContentWeight`
pub fn content_weight(items: &[ItemStackTemplate], v: Version) -> Option<Fraction> {
    let mut w = Fraction::ZERO;
    for t in items {
        let s = t.to_stack();
        // templates are never "empty" for component lookups, even with count 0
        let probe = ItemStack { item: s.item, count: 1, patch: s.patch };
        let iw = weight_of(&probe, v)?;
        w = w.add(iw.mul_int(t.count)?)?;
    }
    Some(w)
}

fn template_max(t: &ItemStackTemplate, v: Version) -> i32 {
    ItemStack { item: t.item, count: 1, patch: if t.patch.is_empty() { None } else { Some(Box::new(t.patch.clone())) } }.max(v)
}

/// `ItemStack.validateStrict`
pub fn validate_strict(s: &ItemStack, v: Version) -> bool {
    // validateComponents reads the component map, which is empty for an empty stack
    if s.has_c(Kind::MaxDamage, v) && s.max(v) > 1 {
        return false;
    }
    let sizes_ok = |items: &mut dyn Iterator<Item = &ItemStackTemplate>| -> bool {
        for t in items {
            if t.count > template_max(t, v) {
                return false;
            }
        }
        true
    };
    if let Some(Value::Container(c)) = s.comp(Kind::Container, v) {
        if !sizes_ok(&mut c.iter().flatten()) {
            return false;
        }
    }
    if let Some(Value::Stacks(b)) = s.comp(Kind::BundleContents, v) {
        if !sizes_ok(&mut b.iter()) || content_weight(b, v).is_none() {
            return false;
        }
    }
    if let Some(Value::Stacks(c)) = s.comp(Kind::ChargedProjectiles, v) {
        if !sizes_ok(&mut c.iter()) {
            return false;
        }
    }
    s.cnt() <= s.max(v)
}

/// `ItemStackTemplate.create()`: `EMPTY` when the result fails strict validation.
pub fn template_create(t: &ItemStackTemplate, v: Version) -> ItemStack {
    let mut s = t.to_stack();
    s.sanitize(v);
    if validate_strict(&s, v) {
        s
    } else {
        ItemStack::EMPTY
    }
}

/// `BundleContents.canItemBeInBundle`
pub fn can_item_be_in_bundle(s: &ItemStack, env: &Env) -> bool {
    !s.is_empty() && !env.no_fit.contains(s.item)
}

/// The game threw (`IllegalStateException` / `ArithmeticException`) inside bundle logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundleError;

/// `BundleContents.Mutable`
#[derive(Clone, Debug)]
pub struct Mutable {
    pub items: Vec<ItemStack>,
    pub weight: Fraction,
    pub selected: i32,
}

impl Mutable {
    /// `contents.asMutable()` (26.3) / `new Mutable(contents)`; `selected` is the component's
    /// transient selected index.
    pub fn of(items: &[ItemStackTemplate], selected: i32, v: Version) -> Mutable {
        match content_weight(items, v) {
            None => Mutable { items: Vec::new(), weight: Fraction::ZERO, selected: -1 },
            Some(weight) => Mutable { items: items.iter().map(|t| template_create(t, v)).collect(), weight, selected },
        }
    }
    fn find_stack_index(&self, s: &ItemStack, v: Version) -> Option<usize> {
        if !s.stackable(v) {
            return None;
        }
        self.items.iter().position(|i| same(i, s))
    }
    /// `getMaxAmountToAdd`
    pub fn max_amount_to_add(&self, w: Fraction) -> Result<i32, BundleError> {
        let rem = Fraction::ONE.sub(self.weight).ok_or(BundleError)?;
        Ok(rem.div(w).ok_or(BundleError)?.int_value().max(0))
    }
    /// `tryInsert(itemsToAdd)`: shrinks `s` by what went in.
    pub fn try_insert(&mut self, s: &mut ItemStack, env: &Env) -> Result<i32, BundleError> {
        let v = env.version;
        if !can_item_be_in_bundle(s, env) {
            return Ok(0);
        }
        let Some(w) = weight_of(s, v) else { return Ok(0) };
        let amount = s.cnt().min(self.max_amount_to_add(w)?);
        if amount == 0 {
            return Ok(0);
        }
        self.weight = self.weight.add(w.mul_int(amount).ok_or(BundleError)?).ok_or(BundleError)?;
        if let Some(i) = self.find_stack_index(s, v) {
            let removed = self.items.remove(i);
            let merged = removed.copy_with_count(removed.cnt() + amount);
            s.count -= amount;
            self.items.insert(0, merged);
        } else {
            self.items.insert(0, s.split_j(amount));
        }
        Ok(amount)
    }
    fn out_of_bounds(&self, i: i32) -> bool {
        i < 0 || i as usize >= self.items.len()
    }
    /// `toggleSelectedItem`
    pub fn toggle_selected(&mut self, i: i32) {
        self.selected = if self.selected != i && !self.out_of_bounds(i) { i } else { -1 };
    }
    /// `removeOne()`
    pub fn remove_one(&mut self, v: Version) -> Result<Option<ItemStack>, BundleError> {
        if self.items.is_empty() {
            return Ok(None);
        }
        let idx = if self.out_of_bounds(self.selected) { 0 } else { self.selected as usize };
        let stack = self.items.remove(idx).copy();
        let w = weight_of(&stack, v).ok_or(BundleError)?;
        self.weight = self.weight.sub(w.mul_int(stack.cnt()).ok_or(BundleError)?).ok_or(BundleError)?;
        self.toggle_selected(-1);
        Ok(Some(stack))
    }
    /// `toImmutable()`: the component value and its selected index. Fails where
    /// `ItemStackTemplate.fromNonEmptyStack` throws.
    pub fn to_immutable(&self) -> Result<(Value, i32), BundleError> {
        let mut out = Vec::with_capacity(self.items.len());
        for s in &self.items {
            match s.to_template() {
                Some(t) => out.push(t),
                None => return Err(BundleError),
            }
        }
        Ok((Value::Stacks(out), self.selected))
    }
}

// ------------------------------------------------------------------ the selected item

/// The component golem-menu uses to keep `BundleContents.selectedItem` on the stack itself (the
/// game stores it in the component object, so it travels with every copy of the stack, and
/// `BundleContents.equals`/hashing/encoding ignore it). `golem_item::Value::Stacks` has no room
/// for it, so it is kept as this component, which no menu logic reads; [`strip`] removes it
/// wherever a stack leaves golem-menu (packets, hashes, effects).
pub const SELECTION: Kind = Kind::OminousBottleAmplifier;

/// `BundleItem.getSelectedItemIndex(stack)`
pub fn selected(s: &ItemStack) -> i32 {
    match s.patch.as_ref().and_then(|p| p.get_added(SELECTION)) {
        Some(Value::Int(k)) => *k,
        _ => -1,
    }
}

/// Sets the transient selection (-1 clears it).
pub fn set_selected(s: &mut ItemStack, k: i32) {
    if s.is_empty() {
        return;
    }
    if k == -1 && s.patch.is_none() {
        return;
    }
    let p = s.patch.get_or_insert_with(Default::default);
    p.added.retain(|c| c.kind != SELECTION);
    if k != -1 {
        p.added.push(golem_item::Component { kind: SELECTION, value: Value::Int(k) });
    }
}

/// Does the stack (or a stack inside its bundle contents) carry a selection marker?
pub fn has_marker(s: &ItemStack) -> bool {
    match &s.patch {
        None => false,
        Some(p) => p.added.iter().any(|c| c.kind == SELECTION || matches!(&c.value, Value::Stacks(items) if items.iter().any(|t| t.patch.added.iter().any(|c| c.kind == SELECTION || matches!(c.value, Value::Stacks(_)))))),
    }
}

fn strip_patch(p: &mut golem_item::Patch) {
    p.added.retain(|c| c.kind != SELECTION);
    for c in &mut p.added {
        if let Value::Stacks(items) = &mut c.value {
            for t in items.iter_mut() {
                strip_patch(&mut t.patch);
            }
        }
    }
}

/// The stack as the game would encode, hash and compare it: without selection markers.
pub fn strip(s: &ItemStack) -> ItemStack {
    if !has_marker(s) {
        return s.clone();
    }
    let mut out = s.clone();
    if let Some(p) = &mut out.patch {
        strip_patch(p);
    }
    out
}
