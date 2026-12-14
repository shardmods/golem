//! Villager trading network types: `ItemCost`, `MerchantOffer`, `MerchantOffers`.

use crate::component::Component;
use crate::net::Wire;
use crate::stack::ItemStack;
use crate::wire_struct;
use golem::version::Version;
use golem::wire::{Rd, Res, Wr};

wire_struct! {
    /// `ItemCost`: item, count and the exact components (`DataComponentExactPredicate`) required.
    pub struct ItemCost {
        pub item: i32,
        pub count: i32,
        pub components: Vec<Component>,
    }
}

/// `MerchantOffer`
#[derive(Clone, Debug, PartialEq)]
pub struct MerchantOffer {
    pub cost_a: ItemCost,
    pub result: ItemStack,
    pub cost_b: Option<ItemCost>,
    pub out_of_stock: bool,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub special_price_diff: i32,
    pub price_multiplier: f32,
    pub demand: i32,
}

impl Wire for MerchantOffer {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        Ok(MerchantOffer {
            cost_a: ItemCost::dec(r, v)?,
            result: ItemStack::decode_non_empty(r, v)?,
            cost_b: Option::dec(r, v)?,
            out_of_stock: r.bool()?,
            uses: r.i32()?,
            max_uses: r.i32()?,
            xp: r.i32()?,
            special_price_diff: r.i32()?,
            price_multiplier: r.f32()?,
            demand: r.i32()?,
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        self.cost_a.enc(w, v);
        self.result.encode(w, v);
        self.cost_b.enc(w, v);
        w.bool(self.out_of_stock);
        w.i32(self.uses);
        w.i32(self.max_uses);
        w.i32(self.xp);
        w.i32(self.special_price_diff);
        w.f32(self.price_multiplier);
        w.i32(self.demand);
    }
}

/// `MerchantOffers`
pub type MerchantOffers = Vec<MerchantOffer>;
