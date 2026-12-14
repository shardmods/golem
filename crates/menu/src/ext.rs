//! Java-exact `ItemStack` helpers the menu port needs on top of `golem-item`.
//!
//! A Rust stack with `count <= 0` but a real item id is the analogue of a Java stack object that
//! was emptied in place (it can be revived by `grow`, exactly like the Java object);
//! `ItemStack::EMPTY` (item 0) is the analogue of the `ItemStack.EMPTY` singleton.

use golem::version::Version;
use golem_item::{ItemStack, Kind, Value};

pub trait StackExt {
    /// `getCount()`: 0 for empty stacks.
    fn cnt(&self) -> i32;
    /// `setCount`
    fn set_cnt(&mut self, n: i32);
    /// `split(amount)` with Java's `min(amount, getCount())`.
    fn split_j(&mut self, amount: i32) -> ItemStack;
    /// `is(item)`: empty stacks are air (0).
    fn is_item(&self, item: i32) -> bool;
    /// `getMaxStackSize()`
    fn max(&self, v: Version) -> i32;
    /// `limitSize`
    fn limit(&mut self, max: i32);
    /// Moves the stack out, leaving `ItemStack::EMPTY`.
    fn take(&mut self) -> ItemStack;
    /// `get(type)`: an empty stack has no components at all (not even its item's defaults).
    fn comp(&self, kind: Kind, v: Version) -> Option<&Value>;
    fn has_c(&self, kind: Kind, v: Version) -> bool;
    fn int_c(&self, kind: Kind, v: Version, default: i32) -> i32;
    fn max_dmg(&self, v: Version) -> i32;
    fn dmg(&self, v: Version) -> i32;
    fn set_dmg(&mut self, value: i32, v: Version);
    fn damageable(&self, v: Version) -> bool;
    fn damaged(&self, v: Version) -> bool;
    fn stackable(&self, v: Version) -> bool;
    fn enchanted(&self, v: Version) -> bool;
}

impl StackExt for ItemStack {
    #[inline]
    fn cnt(&self) -> i32 {
        if self.is_empty() {
            0
        } else {
            self.count
        }
    }
    #[inline]
    fn set_cnt(&mut self, n: i32) {
        self.count = n;
    }
    fn split_j(&mut self, amount: i32) -> ItemStack {
        let real = amount.min(self.cnt());
        let out = self.copy_with_count(real);
        self.count -= real;
        out
    }
    #[inline]
    fn is_item(&self, item: i32) -> bool {
        self.item_or_air() == item
    }
    #[inline]
    fn max(&self, v: Version) -> i32 {
        self.int_c(Kind::MaxStackSize, v, 1)
    }
    #[inline]
    fn comp(&self, kind: Kind, v: Version) -> Option<&Value> {
        if self.is_empty() {
            None
        } else {
            self.get(kind, v)
        }
    }
    #[inline]
    fn has_c(&self, kind: Kind, v: Version) -> bool {
        self.comp(kind, v).is_some()
    }
    #[inline]
    fn int_c(&self, kind: Kind, v: Version, default: i32) -> i32 {
        self.comp(kind, v).and_then(|x| x.as_int()).unwrap_or(default)
    }
    fn max_dmg(&self, v: Version) -> i32 {
        self.int_c(Kind::MaxDamage, v, 0)
    }
    fn dmg(&self, v: Version) -> i32 {
        // Mth.clamp(value, 0, max): min wins when max < 0
        let max = self.max_dmg(v);
        let x = self.int_c(Kind::Damage, v, 0);
        if x < 0 {
            0
        } else {
            x.min(max)
        }
    }
    fn set_dmg(&mut self, value: i32, v: Version) {
        let max = self.max_dmg(v);
        let x = if value < 0 { 0 } else { value.min(max) };
        self.set(Kind::Damage, Value::Int(x), v);
    }
    fn damageable(&self, v: Version) -> bool {
        self.has_c(Kind::MaxDamage, v) && !self.has_c(Kind::Unbreakable, v) && self.has_c(Kind::Damage, v)
    }
    fn damaged(&self, v: Version) -> bool {
        self.damageable(v) && self.dmg(v) > 0
    }
    fn stackable(&self, v: Version) -> bool {
        self.max(v) > 1 && (!self.damageable(v) || !self.damaged(v))
    }
    fn enchanted(&self, v: Version) -> bool {
        matches!(self.comp(Kind::Enchantments, v), Some(Value::Enchantments(e)) if !e.is_empty())
    }
    #[inline]
    fn limit(&mut self, max: i32) {
        if !self.is_empty() && self.count > max {
            self.count = max;
        }
    }
    #[inline]
    fn take(&mut self) -> ItemStack {
        std::mem::replace(self, ItemStack::EMPTY)
    }
}

/// `ItemStack.isSameItemSameComponents` (a bundle's selection is not part of `BundleContents`
/// equality: see `bundle::SELECTION`).
pub fn same(a: &ItemStack, b: &ItemStack) -> bool {
    if crate::bundle::has_marker(a) || crate::bundle::has_marker(b) {
        return same_unmarked(&crate::bundle::strip(a), &crate::bundle::strip(b));
    }
    same_unmarked(a, b)
}

fn same_unmarked(a: &ItemStack, b: &ItemStack) -> bool {
    ItemStack::is_same_item_same_components(a, b)
}

/// `ItemStack.matches`
pub fn matches(a: &ItemStack, b: &ItemStack) -> bool {
    a.cnt() == b.cnt() && same(a, b)
}

/// `ItemStack.isSameItem`
#[inline]
pub fn same_item(a: &ItemStack, b: &ItemStack) -> bool {
    a.item_or_air() == b.item_or_air()
}

/// `(enchantment id, level)` list of a component, empty if absent.
pub fn enchants(s: &ItemStack, kind: Kind, v: Version) -> &[(i32, i32)] {
    match s.comp(kind, v) {
        Some(Value::Enchantments(e)) => e,
        _ => &[],
    }
}
