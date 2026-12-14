//! Results the client computes itself: anvil (`AnvilMenu.createResult`), grindstone
//! (`GrindstoneMenu.computeResult`) and loom (`LoomMenu.slotsChanged` / `setupResultSlot`),
//! plus the `EnchantmentHelper` bits they use.

use crate::env::Env;
use crate::ext::{enchants, matches, StackExt};
use crate::inventory::{Effect, Player};
use crate::menu::Menu;
use golem::version::Version;
use golem_item::types::BannerLayer;
use golem_item::{Holder, ItemStack, Kind, Text, Value};

/// `EnchantmentHelper.hasAnyEnchantments`
pub fn has_any_enchantments(s: &ItemStack, v: Version) -> bool {
    !enchants(s, Kind::Enchantments, v).is_empty() || !enchants(s, Kind::StoredEnchantments, v).is_empty()
}

/// `EnchantmentHelper.has(stack, PREVENT_ARMOR_CHANGE)`
pub fn has_prevent_armor_change(s: &ItemStack, env: &Env) -> bool {
    enchants(s, Kind::Enchantments, env.version).iter().any(|(id, _)| env.ench(*id).is_some_and(|e| e.prevent_armor_change))
}

/// `EnchantmentHelper.getComponentType`
fn ench_kind(s: &ItemStack, env: &Env) -> Kind {
    if s.is_item(env.items.enchanted_book) {
        Kind::StoredEnchantments
    } else {
        Kind::Enchantments
    }
}

fn level_of(e: &[(i32, i32)], id: i32) -> i32 {
    e.iter().find(|(i, _)| *i == id).map(|(_, l)| *l).unwrap_or(0)
}
/// `ItemEnchantments.Mutable.set`
fn ench_set(e: &mut Vec<(i32, i32)>, id: i32, level: i32) {
    if level <= 0 {
        e.retain(|(i, _)| *i != id);
    } else if let Some(x) = e.iter_mut().find(|(i, _)| *i == id) {
        x.1 = level.min(255);
    } else {
        e.push((id, level.min(255)));
    }
}
/// `ItemEnchantments.Mutable.upgrade`
fn ench_upgrade(e: &mut Vec<(i32, i32)>, id: i32, level: i32) {
    if level > 0 {
        let l = level.min(255);
        if let Some(x) = e.iter_mut().find(|(i, _)| *i == id) {
            x.1 = x.1.max(l);
        } else {
            e.push((id, l));
        }
    }
}

/// `EnchantmentHelper.updateEnchantments`: returns the new enchantments (empty if the stack has
/// no such component, in which case nothing is set).
fn update_enchantments(s: &mut ItemStack, env: &Env, f: impl FnOnce(&mut Vec<(i32, i32)>)) -> Vec<(i32, i32)> {
    let v = env.version;
    let kind = ench_kind(s, env);
    let Some(Value::Enchantments(old)) = s.comp(kind, v) else { return Vec::new() };
    let mut e = old.clone();
    f(&mut e);
    s.set(kind, Value::Enchantments(e.clone()), v);
    e
}

fn is_curse(env: &Env, id: i32) -> bool {
    env.in_tag("enchantment", "curse", id)
}

/// `AnvilMenu.calculateIncreasedRepairCost`
pub fn calculate_increased_repair_cost(base: i32) -> i32 {
    (base as i64 * 2 + 1).min(i32::MAX as i64) as i32
}

/// `ItemStack.transmuteCopy(newItem)`
fn transmute_copy(s: &ItemStack, item: i32, v: Version) -> ItemStack {
    if s.is_empty() {
        return ItemStack::EMPTY;
    }
    let mut out = ItemStack { item, count: s.count, patch: s.patch.clone() };
    out.sanitize(v);
    out
}

fn remove_non_curses_from(mut item: ItemStack, env: &Env) -> ItemStack {
    let v = env.version;
    let new = update_enchantments(&mut item, env, |e| e.retain(|(id, _)| is_curse(env, *id)));
    if item.is_item(env.items.enchanted_book) && new.is_empty() {
        item = transmute_copy(&item, env.items.book, v);
    }
    let mut repair_cost = 0;
    for _ in 0..new.len() {
        repair_cost = calculate_increased_repair_cost(repair_cost);
    }
    item.set(Kind::RepairCost, Value::Int(repair_cost), v);
    item
}

fn merge_items(input: &ItemStack, additional: &ItemStack, env: &Env) -> ItemStack {
    let v = env.version;
    if !input.is_item(additional.item_or_air()) {
        return ItemStack::EMPTY;
    }
    let durability = input.max_dmg(v).max(additional.max_dmg(v));
    let remaining1 = input.max_dmg(v) - input.dmg(v);
    let remaining2 = additional.max_dmg(v) - additional.dmg(v);
    let remaining = remaining1 + remaining2 + durability * 5 / 100;
    let mut count = 1;
    if !input.damageable(v) {
        if input.max(v) < 2 || !matches(input, additional) {
            return ItemStack::EMPTY;
        }
        count = 2;
    }
    let mut new_item = input.copy_with_count(count);
    if new_item.damageable(v) {
        new_item.set(Kind::MaxDamage, Value::Int(durability), v);
        new_item.set_dmg((durability - remaining).max(0), v);
    }
    let src: Vec<(i32, i32)> = enchants(additional, ench_kind(additional, env), v).to_vec();
    update_enchantments(&mut new_item, env, |e| {
        for (id, lvl) in src {
            if !is_curse(env, id) || level_of(e, id) == 0 {
                ench_upgrade(e, id, lvl);
            }
        }
    });
    remove_non_curses_from(new_item, env)
}

/// `GrindstoneMenu.computeResult`
pub fn grindstone_result(input: &ItemStack, additional: &ItemStack, env: &Env) -> ItemStack {
    let v = env.version;
    if input.is_empty() && additional.is_empty() {
        return ItemStack::EMPTY;
    }
    if input.cnt() <= 1 && additional.cnt() <= 1 {
        if input.is_empty() || additional.is_empty() {
            let item = if !input.is_empty() { input } else { additional };
            if !has_any_enchantments(item, v) {
                ItemStack::EMPTY
            } else {
                remove_non_curses_from(item.copy(), env)
            }
        } else {
            merge_items(input, additional, env)
        }
    } else {
        ItemStack::EMPTY
    }
}

/// `StringUtil.isBlank`
fn is_blank(s: &str) -> bool {
    s.chars().all(|c| c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}'))
}

/// What `AnvilMenu.createResult` leaves behind.
struct AnvilOut {
    result: ItemStack,
    cost: i32,
    only_renaming: bool,
    repair_item_count_cost: Option<i32>,
}

fn anvil_compute(input: &ItemStack, addition: &ItemStack, name: Option<&str>, instabuild: bool, env: &Env) -> AnvilOut {
    let v = env.version;
    let fail = |rc: Option<i32>| AnvilOut { result: ItemStack::EMPTY, cost: 0, only_renaming: false, repair_item_count_cost: rc };
    if input.is_empty() || !input.has_c(ench_kind(input, env), v) {
        return fail(None);
    }
    let mut price: i32 = 0;
    let mut naming_cost = 0;
    let mut result = input.copy();
    let mut enchantments: Vec<(i32, i32)> = enchants(&result, ench_kind(&result, env), v).to_vec();
    let tax: i64 = input.int_c(Kind::RepairCost, v, 0) as i64 + addition.int_c(Kind::RepairCost, v, 0) as i64;
    let mut repair_item_count_cost = 0;
    if !addition.is_empty() {
        let using_book = addition.has_c(Kind::StoredEnchantments, v);
        let valid_repair = match input.comp(Kind::Repairable, v) {
            Some(Value::HolderSet(set)) => env.holder_set_contains("item", set, addition.item),
            _ => false,
        };
        if result.damageable(v) && valid_repair {
            let mut repair_amount = result.dmg(v).min(result.max_dmg(v) / 4);
            if repair_amount <= 0 {
                return fail(Some(0));
            }
            let mut count = 0;
            while repair_amount > 0 && count < addition.cnt() {
                let d = result.dmg(v) - repair_amount;
                result.set_dmg(d, v);
                price += 1;
                repair_amount = result.dmg(v).min(result.max_dmg(v) / 4);
                count += 1;
            }
            repair_item_count_cost = count;
        } else {
            if !using_book && (!result.is_item(addition.item) || !result.damageable(v)) {
                return fail(Some(0));
            }
            if result.damageable(v) && !using_book {
                let remaining1 = input.max_dmg(v) - input.dmg(v);
                let remaining2 = addition.max_dmg(v) - addition.dmg(v);
                let additional = remaining2 + result.max_dmg(v) * 12 / 100;
                let remaining = remaining1 + additional;
                let mut result_damage = result.max_dmg(v) - remaining;
                if result_damage < 0 {
                    result_damage = 0;
                }
                if result_damage < result.dmg(v) {
                    result.set_dmg(result_damage, v);
                    price += 2;
                }
            }
            let additional: Vec<(i32, i32)> = enchants(addition, ench_kind(addition, env), v).to_vec();
            let mut any_compatible = false;
            let mut any_not_compatible = false;
            let empty = crate::env::EnchantmentDef::default();
            for (eid, add_level) in additional {
                let current = level_of(&enchantments, eid);
                let mut level = if current == add_level { add_level + 1 } else { add_level.max(current) };
                let def = env.ench(eid).unwrap_or(&empty);
                let mut compatible = def.supported.contains(input.item);
                if instabuild || input.is_item(env.items.enchanted_book) {
                    compatible = true;
                }
                for (other, _) in &enchantments {
                    if *other != eid {
                        let od = env.ench(*other).unwrap_or(&empty);
                        let are_compatible = !def.exclusive.contains(*other) && !od.exclusive.contains(eid);
                        if !are_compatible {
                            compatible = false;
                            price += 1;
                        }
                    }
                }
                if !compatible {
                    any_not_compatible = true;
                } else {
                    any_compatible = true;
                    if level > def.max_level {
                        level = def.max_level;
                    }
                    ench_set(&mut enchantments, eid, level);
                    let mut fee = def.anvil_cost;
                    if using_book {
                        fee = (fee / 2).max(1);
                    }
                    price = price.wrapping_add(fee.wrapping_mul(level));
                    if input.cnt() > 1 {
                        price = 40;
                    }
                }
            }
            if any_not_compatible && !any_compatible {
                return fail(Some(0));
            }
        }
    }
    match name {
        Some(n) if !is_blank(n) => {
            if n != (env.hover_name)(input, v) {
                naming_cost = 1;
                price += naming_cost;
                result.set(Kind::CustomName, Value::Text(Text::literal(n)), v);
            }
        }
        _ => {
            if input.has_c(Kind::CustomName, v) {
                naming_cost = 1;
                price += naming_cost;
                result.remove(Kind::CustomName, v);
            }
        }
    }
    let mut cost = if price <= 0 { 0 } else { (tax + price as i64).clamp(0, i32::MAX as i64) as i32 };
    let mut only_renaming = false;
    if price <= 0 {
        result = ItemStack::EMPTY;
    }
    if naming_cost == price && naming_cost > 0 {
        if cost >= 40 {
            cost = 39;
        }
        only_renaming = true;
    }
    if cost >= 40 && !instabuild {
        result = ItemStack::EMPTY;
    }
    if !result.is_empty() {
        let mut base_cost = result.int_c(Kind::RepairCost, v, 0);
        let add_cost = addition.int_c(Kind::RepairCost, v, 0);
        if base_cost < add_cost {
            base_cost = add_cost;
        }
        if naming_cost != price || naming_cost == 0 {
            base_cost = calculate_increased_repair_cost(base_cost);
        }
        result.set(Kind::RepairCost, Value::Int(base_cost), v);
        let kind = ench_kind(&result, env);
        result.set(kind, Value::Enchantments(enchantments), v);
    }
    AnvilOut { result, cost, only_renaming, repair_item_count_cost: Some(repair_item_count_cost) }
}

impl Menu {
    /// `AnvilMenu.createResult`
    pub(crate) fn anvil_create_result(&mut self, p: &Player, env: &Env) {
        let out = anvil_compute(&self.conts[0].items[0], &self.conts[0].items[1], self.anvil_item_name.as_deref(), p.instabuild, env);
        self.anvil_only_renaming = out.only_renaming;
        self.data[0] = out.cost;
        if let Some(rc) = out.repair_item_count_cost {
            self.anvil_repair_item_count_cost = rc;
        }
        self.conts[1].items[0] = out.result;
    }
    /// `AnvilMenu.onTake`
    pub(crate) fn anvil_on_take(&mut self, p: &mut Player, env: &Env) {
        if !p.instabuild {
            p.experience_level = p.experience_level.saturating_sub(self.data[0]);
            if p.experience_level < 0 {
                p.experience_level = 0;
            }
        }
        if self.anvil_repair_item_count_cost > 0 {
            let cost = self.anvil_repair_item_count_cost;
            if !self.conts[0].items[1].is_empty() && self.conts[0].items[1].cnt() > cost {
                let mut a = self.conts[0].items[1].take();
                a.count -= cost;
                self.cont_set_item(p, env, 0, 1, a);
            } else {
                self.cont_set_item(p, env, 0, 1, ItemStack::EMPTY);
            }
        } else if !self.anvil_only_renaming {
            self.cont_set_item(p, env, 0, 1, ItemStack::EMPTY);
        }
        self.data[0] = 0;
        self.cont_set_item(p, env, 0, 0, ItemStack::EMPTY);
    }
    /// `AnvilMenu.setItemName(name)`: what the anvil screen calls while the name box changes
    /// (it also sends `ServerboundRenameItemPacket`). Returns the game's return value.
    pub fn anvil_set_item_name(&mut self, p: &Player, env: &Env, name: &str) -> bool {
        let v = env.version;
        // StringUtil.filterText + the 50 (UTF-16) character limit
        let filtered: String = name.chars().filter(|c| *c != '\u{a7}' && *c >= ' ' && *c != '\u{7f}').collect();
        if filtered.encode_utf16().count() > 50 {
            return false;
        }
        if self.anvil_item_name.as_deref() == Some(filtered.as_str()) {
            return false;
        }
        if !self.conts[1].items[0].is_empty() {
            let s = &mut self.conts[1].items[0];
            if is_blank(&filtered) {
                s.remove(Kind::CustomName, v);
            } else {
                s.set(Kind::CustomName, Value::Text(Text::literal(&filtered)), v);
            }
        }
        self.anvil_item_name = Some(filtered);
        self.anvil_create_result(p, env);
        true
    }
    /// `AnvilScreen.subInit` + `menu.addSlotListener(screen)`: the name box starts empty
    /// (`setValue("")` runs the responder) and is editable when slot 0 holds something.
    pub fn anvil_attach_screen(&mut self, p: &mut Player, env: &Env) {
        self.anvil_box = Some(AnvilBox { value: String::new(), editable: false, last_slot0: ItemStack::EMPTY });
        self.anvil_name_changed(p, env, "");
        let has = !self.item(p, 0).is_empty();
        if let Some(b) = &mut self.anvil_box {
            b.editable = has;
        }
        self.screen_listener(p, env);
    }
    /// `AnvilScreen.onNameChanged(name)`: the box's value changed to `name`.
    pub fn anvil_name_changed(&mut self, p: &mut Player, env: &Env, name: &str) {
        if let Some(b) = &mut self.anvil_box {
            b.value = name.to_owned();
        }
        p.effects.push(Effect::AnvilName { name: name.to_owned() });
        let slot = self.item(p, 0);
        if !slot.is_empty() {
            let mut new_name = name.to_owned();
            if !slot.has_c(Kind::CustomName, env.version) && new_name == (env.hover_name)(slot, env.version) {
                new_name = String::new();
            }
            if self.anvil_set_item_name(p, env, &new_name) {
                p.effects.push(Effect::RenameItem { name: new_name });
            }
        }
    }
    /// `AnvilMenu.getCost()`
    pub fn anvil_cost(&self) -> i32 {
        self.data.first().copied().unwrap_or(0)
    }

    /// `GrindstoneMenu.createResult`
    pub(crate) fn grindstone_create_result(&mut self, env: &Env) {
        let r = grindstone_result(&self.conts[0].items[0], &self.conts[0].items[1], env);
        self.conts[1].items[0] = r;
    }

    // ------------------------------------------------------------------ loom

    fn loom_selectable_patterns(pattern: &ItemStack, env: &Env) -> Vec<i32> {
        if pattern.is_empty() {
            return env.tag("banner_pattern", "no_item_required").map(|t| t.ids.clone()).unwrap_or_default();
        }
        match pattern.comp(Kind::ProvidesBannerPatterns, env.version) {
            Some(Value::HolderSet(set)) => env.holder_set_ids("banner_pattern", set),
            _ => Vec::new(),
        }
    }
    /// `LoomMenu.slotsChanged`
    pub(crate) fn loom_slots_changed(&mut self, p: &mut Player, env: &Env) {
        let v = env.version;
        let banner_empty = self.conts[0].items[0].is_empty();
        let dye_empty = self.conts[0].items[1].is_empty();
        if !banner_empty && !dye_empty {
            let selected = self.data[0];
            let valid = selected >= 0 && (selected as usize) < self.loom_patterns.len();
            let previous = std::mem::take(&mut self.loom_patterns);
            self.loom_patterns = Self::loom_selectable_patterns(&self.conts[0].items[2], env);
            let to_display = if self.loom_patterns.len() == 1 {
                self.data[0] = 0;
                Some(self.loom_patterns[0])
            } else if !valid {
                self.data[0] = -1;
                None
            } else {
                let sv = previous[selected as usize];
                match self.loom_patterns.iter().position(|x| *x == sv) {
                    Some(k) => {
                        self.data[0] = k as i32;
                        Some(sv)
                    }
                    None => {
                        self.data[0] = -1;
                        None
                    }
                }
            };
            match to_display {
                Some(pattern) => {
                    let layers = match self.conts[0].items[0].comp(Kind::BannerPatterns, v) {
                        Some(Value::BannerPatterns(l)) => l.len(),
                        _ => 0,
                    };
                    if layers >= 6 {
                        self.data[0] = -1;
                        self.slot_set(p, env, 3, ItemStack::EMPTY);
                    } else {
                        self.loom_setup_result_slot(p, env, pattern);
                    }
                }
                None => self.slot_set(p, env, 3, ItemStack::EMPTY),
            }
        } else {
            self.slot_set(p, env, 3, ItemStack::EMPTY);
            self.loom_patterns = Vec::new();
            self.data[0] = -1;
        }
    }
    /// `LoomMenu.setupResultSlot(pattern)`
    pub(crate) fn loom_setup_result_slot(&mut self, p: &mut Player, env: &Env, pattern: i32) {
        let v = env.version;
        let banner = &self.conts[0].items[0];
        let dye = &self.conts[0].items[1];
        let mut result = ItemStack::EMPTY;
        if !banner.is_empty() && !dye.is_empty() {
            if let Some(color) = dye.comp(Kind::Dye, v).and_then(|x| x.as_int()) {
                result = banner.copy_with_count(1);
                let mut layers: Vec<BannerLayer> = match result.comp(Kind::BannerPatterns, v) {
                    Some(Value::BannerPatterns(l)) => l.clone(),
                    _ => Vec::new(),
                };
                layers.push(BannerLayer { pattern: Holder::Ref(pattern), color });
                result.set(Kind::BannerPatterns, Value::BannerPatterns(layers), v);
            }
        }
        if !matches(&result, &self.conts[1].items[0]) {
            self.slot_set(p, env, 3, result);
        }
    }
}

/// `AnvilScreen.name` (the `EditBox`) as far as the menu sees it, plus the screen's view of slot 0
/// (`AbstractContainerMenu.lastSlots[0]`, which decides when `slotChanged` fires).
#[derive(Clone, Debug)]
pub struct AnvilBox {
    pub value: String,
    pub editable: bool,
    last_slot0: ItemStack,
}

impl Menu {
    /// `broadcastChanges()` -> `ContainerListener.slotChanged` for the screen attached to this
    /// menu. `AnvilScreen.slotChanged(0, stack)`: `name.setValue(stack.isEmpty() ? "" :
    /// stack.getHoverName().getString())`, `name.setEditable(!stack.isEmpty())`.
    pub(crate) fn screen_listener(&mut self, p: &mut Player, env: &Env) {
        let Some(b) = &self.anvil_box else { return };
        let cur = self.item(p, 0);
        if crate::ext::matches(&b.last_slot0, cur) {
            return;
        }
        let cur = cur.copy();
        let name = if cur.is_empty() { String::new() } else { (env.hover_name)(&cur, env.version) };
        if let Some(b) = &mut self.anvil_box {
            b.last_slot0 = cur.clone();
        }
        // EditBox.setValue: maxLength 50 (UTF-16 units)
        let name: String = {
            let u: Vec<u16> = name.encode_utf16().collect();
            String::from_utf16_lossy(&u[..u.len().min(50)])
        };
        self.anvil_name_changed(p, env, &name);
        if let Some(b) = &mut self.anvil_box {
            b.editable = !cur.is_empty();
        }
    }
}
