//! `MerchantMenu` / `MerchantContainer` / `MerchantOffer` (client side: `ClientSideMerchant`).

use crate::env::Env;
use crate::ext::{same, StackExt};
use crate::inventory::Player;
use crate::menu::Menu;
use golem::version::Version;
use golem::wire::{Rd, Res};
use golem_item::{Component, ItemStack, Wire};

/// `ItemCost`
#[derive(Clone, Debug, PartialEq)]
pub struct ItemCost {
    pub item: i32,
    pub count: i32,
    /// `DataComponentExactPredicate`: components the stack must carry with exactly these values.
    pub components: Vec<Component>,
}

impl ItemCost {
    pub fn decode(r: &mut Rd, v: Version) -> Res<ItemCost> {
        let item = r.varint()?;
        let count = r.varint()?;
        let n = r.len()?;
        let mut components = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            components.push(Component::dec(r, v)?);
        }
        Ok(ItemCost { item, count, components })
    }
    /// `test(stack)`
    pub fn test(&self, s: &ItemStack, v: Version) -> bool {
        s.is_item(self.item) && self.components.iter().all(|c| s.comp(c.kind, v) == Some(&c.value))
    }
    /// `itemStack()`
    pub fn item_stack(&self, v: Version) -> ItemStack {
        let mut s = ItemStack::new(self.item, self.count);
        for c in &self.components {
            s.set(c.kind, c.value.clone(), v);
        }
        s
    }
}

/// `MerchantOffer`
#[derive(Clone, Debug, PartialEq)]
pub struct MerchantOffer {
    pub cost_a: ItemCost,
    pub cost_b: Option<ItemCost>,
    pub result: ItemStack,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub special_price_diff: i32,
    pub demand: i32,
    pub price_multiplier: f32,
}

impl MerchantOffer {
    /// `MerchantOffer.createFromStream`
    pub fn decode(r: &mut Rd, v: Version) -> Res<MerchantOffer> {
        let cost_a = ItemCost::decode(r, v)?;
        let result = ItemStack::decode_non_empty(r, v)?;
        let cost_b = if r.bool()? { Some(ItemCost::decode(r, v)?) } else { None };
        let exhausted = r.bool()?;
        let mut uses = r.i32()?;
        let max_uses = r.i32()?;
        let xp = r.i32()?;
        let special_price_diff = r.i32()?;
        let price_multiplier = r.f32()?;
        let demand = r.i32()?;
        if exhausted {
            uses = max_uses;
        }
        Ok(MerchantOffer { cost_a, cost_b, result, uses, max_uses, xp, special_price_diff, demand, price_multiplier })
    }
    /// `MerchantOffers.STREAM_CODEC`
    pub fn decode_list(r: &mut Rd, v: Version) -> Res<Vec<MerchantOffer>> {
        let n = r.len()?;
        let mut out = Vec::with_capacity(n.min(r.remaining()));
        for _ in 0..n {
            out.push(MerchantOffer::decode(r, v)?);
        }
        Ok(out)
    }
    /// `getModifiedCostCount`
    fn modified_cost_count(&self, cost: &ItemCost, v: Version) -> i32 {
        let base = cost.count;
        let demand_diff = (((base.wrapping_mul(self.demand)) as f32 * self.price_multiplier).floor() as i32).max(0);
        let x = base + demand_diff + self.special_price_diff;
        let max = cost.item_stack(v).max(v);
        if x < 1 {
            1
        } else {
            x.min(max)
        }
    }
    /// `getCostA().getCount()`
    pub fn cost_a_count(&self, v: Version) -> i32 {
        self.modified_cost_count(&self.cost_a, v)
    }
    pub fn is_out_of_stock(&self) -> bool {
        self.uses >= self.max_uses
    }
    /// `satisfiedBy(buyA, buyB)`
    pub fn satisfied_by(&self, a: &ItemStack, b: &ItemStack, v: Version) -> bool {
        if !self.cost_a.test(a, v) || a.cnt() < self.modified_cost_count(&self.cost_a, v) {
            return false;
        }
        match &self.cost_b {
            None => b.is_empty(),
            Some(c) => c.test(b, v) && b.cnt() >= c.count,
        }
    }
}

/// `MerchantOffers.getRecipeFor`
fn recipe_for(offers: &[MerchantOffer], a: &ItemStack, b: &ItemStack, hint: i32, v: Version) -> Option<usize> {
    if hint > 0 && (hint as usize) < offers.len() {
        return if offers[hint as usize].satisfied_by(a, b, v) { Some(hint as usize) } else { None };
    }
    offers.iter().position(|o| o.satisfied_by(a, b, v))
}

/// State of the trader as the client knows it (`ClientboundMerchantOffersPacket`).
#[derive(Clone, Debug, Default)]
pub struct MerchantState {
    pub offers: Vec<MerchantOffer>,
    /// `MerchantContainer.activeOffer` (index into `offers`).
    pub active_offer: Option<usize>,
    pub selection_hint: i32,
    pub future_xp: i32,
    pub villager_xp: i32,
    pub level: i32,
    pub show_progress: bool,
    pub can_restock: bool,
}

static EMPTY: ItemStack = ItemStack::EMPTY;

impl Menu {
    /// `handleMerchantOffers`: `setOffers`, `setXp`, `setMerchantLevel`, `setShowProgressBar`, `setCanRestock`.
    pub fn merchant_set_offers(&mut self, offers: Vec<MerchantOffer>, villager_xp: i32, level: i32, show_progress: bool, can_restock: bool) {
        self.merchant.offers = offers;
        self.merchant.villager_xp = villager_xp;
        self.merchant.level = level;
        self.merchant.show_progress = show_progress;
        self.merchant.can_restock = can_restock;
    }
    /// `MerchantMenu.setSelectionHint(hint)` (the screen: after `ServerboundSelectTradePacket`).
    pub fn merchant_set_selection_hint(&mut self, p: &mut Player, env: &Env, hint: i32) {
        self.merchant.selection_hint = hint;
        self.merchant_update_sell_item(p, env);
    }
    /// `MerchantContainer.updateSellItem`
    pub(crate) fn merchant_update_sell_item(&mut self, _p: &mut Player, env: &Env) {
        let v = env.version;
        self.merchant.active_offer = None;
        let items = &self.conts[0].items;
        let (a, b) = if items[0].is_empty() { (&items[1], &EMPTY) } else { (&items[0], &items[1]) };
        let set2 = |m: &mut Menu, mut s: ItemStack| {
            s.limit(99.min(s.max(v)));
            m.conts[0].items[2] = s;
        };
        if a.is_empty() {
            set2(self, ItemStack::EMPTY);
            self.merchant.future_xp = 0;
        } else if !self.merchant.offers.is_empty() {
            let hint = self.merchant.selection_hint;
            let offers = &self.merchant.offers;
            let mut offer = recipe_for(offers, a, b, hint, v);
            let mut active = None;
            if offer.is_none_or(|o| offers[o].is_out_of_stock()) {
                active = offer;
                offer = recipe_for(offers, b, a, hint, v);
            }
            match offer {
                Some(o) if !offers[o].is_out_of_stock() => {
                    let (res, xp) = (offers[o].result.copy(), offers[o].xp);
                    self.merchant.active_offer = Some(o);
                    set2(self, res);
                    self.merchant.future_xp = xp;
                }
                _ => {
                    self.merchant.active_offer = active;
                    set2(self, ItemStack::EMPTY);
                    self.merchant.future_xp = 0;
                }
            }
        }
    }
    /// `MerchantResultSlot.mayPickup` (26.3).
    pub(crate) fn merchant_result_may_pickup(&self, _p: &Player, env: &Env) -> bool {
        let v = env.version;
        let Some(o) = self.merchant.active_offer else { return false };
        let offer = &self.merchant.offers[o];
        let items = &self.conts[0].items;
        offer.satisfied_by(&items[0], &items[1], v) || offer.satisfied_by(&items[1], &items[0], v)
    }
    /// `MerchantResultSlot.onTake`
    pub(crate) fn merchant_on_take(&mut self, p: &mut Player, env: &Env) {
        let v = env.version;
        let Some(o) = self.merchant.active_offer else { return };
        let offer = self.merchant.offers[o].clone();
        let cost_a = offer.cost_a_count(v);
        let cost_b = offer.cost_b.as_ref().map(|c| c.item_stack(v).cnt()).unwrap_or(0);
        let items = &mut self.conts[0].items;
        let took = if offer.satisfied_by(&items[0], &items[1], v) {
            items[0].count -= cost_a;
            if cost_b != 0 {
                items[1].count -= cost_b;
            }
            true
        } else if offer.satisfied_by(&items[1], &items[0], v) {
            items[1].count -= cost_a;
            if cost_b != 0 {
                items[0].count -= cost_b;
            }
            true
        } else {
            false
        };
        if took {
            self.merchant.offers[o].uses += 1;
            let a = self.conts[0].items[0].take();
            self.cont_set_item(p, env, 0, 0, a);
            let b = self.conts[0].items[1].take();
            self.cont_set_item(p, env, 0, 1, b);
        }
        self.merchant.villager_xp += offer.xp;
    }
    /// `MerchantMenu.tryMoveItems(index)`: what `MerchantScreen` runs right after
    /// `setSelectionHint(index)` when a trade button is pressed.
    pub fn merchant_try_move_items(&mut self, p: &mut Player, env: &Env, index: i32) {
        if index < 0 || self.merchant.offers.len() as i32 <= index {
            return;
        }
        for slot in 0..2u8 {
            if !self.conts[0].items[slot as usize].is_empty() {
                if !self.move_item_stack_to(p, env, slot as usize, 3, 39, true) {
                    return;
                }
                let s = self.conts[0].items[slot as usize].take();
                self.cont_set_item(p, env, 0, slot, s);
            }
        }
        if self.conts[0].items[0].is_empty() && self.conts[0].items[1].is_empty() {
            let offer = self.merchant.offers[index as usize].clone();
            self.merchant_move_from_inventory(p, env, 0, &offer.cost_a);
            if let Some(b) = &offer.cost_b {
                self.merchant_move_from_inventory(p, env, 1, b);
            }
        }
    }
    fn merchant_move_from_inventory(&mut self, p: &mut Player, env: &Env, payment: u8, cost: &ItemCost) {
        let v = env.version;
        for i in 3..39 {
            let inv = self.item(p, i);
            if !inv.is_empty() && cost.test(inv, v) {
                let cur = &self.conts[0].items[payment as usize];
                if cur.is_empty() || same(inv, cur) {
                    let max = inv.max(v);
                    let move_count = (max - cur.cnt()).min(inv.cnt());
                    let new_payment = inv.copy_with_count(cur.cnt() + move_count);
                    self.item_mut(p, i).count -= move_count;
                    let n = new_payment.cnt();
                    self.cont_set_item(p, env, 0, payment, new_payment);
                    if n >= max {
                        break;
                    }
                }
            }
        }
    }
}
