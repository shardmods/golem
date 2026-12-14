//! `InteractionResult`.

use golem_proto::item::ItemStack;

/// `InteractionResult.SwingSource`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swing {
    None,
    Client,
    Server,
}

/// `InteractionResult`
#[derive(Clone, Debug, PartialEq)]
pub enum IResult {
    /// `Success(swingSource, ItemContext(wasItemInteraction, heldItemTransformedTo))`
    Success { swing: Swing, was_item_interaction: bool, transformed: Option<ItemStack> },
    Fail,
    Pass,
    /// `TRY_WITH_EMPTY_HAND`
    TryEmptyHand,
}

impl IResult {
    pub const SUCCESS: IResult = IResult::Success { swing: Swing::Client, was_item_interaction: true, transformed: None };
    pub const SUCCESS_SERVER: IResult = IResult::Success { swing: Swing::Server, was_item_interaction: true, transformed: None };
    pub const CONSUME: IResult = IResult::Success { swing: Swing::None, was_item_interaction: true, transformed: None };

    /// `consumesAction()`
    pub fn consumes_action(&self) -> bool {
        matches!(self, IResult::Success { .. })
    }

    /// `Success.heldItemTransformedTo(stack)`
    pub fn held_item_transformed_to(self, stack: ItemStack) -> IResult {
        match self {
            IResult::Success { swing, .. } => IResult::Success { swing, was_item_interaction: true, transformed: Some(stack) },
            o => o,
        }
    }

    /// `Success.withoutItem()`
    pub fn without_item(self) -> IResult {
        match self {
            IResult::Success { swing, .. } => IResult::Success { swing, was_item_interaction: false, transformed: None },
            o => o,
        }
    }

    /// Short text form used by the golden files: `SUCCESS`, `SUCCESS_SERVER`, `CONSUME`, `FAIL`,
    /// `PASS`, `TRY_WITH_EMPTY_HAND`.
    pub fn name(&self) -> &'static str {
        match self {
            IResult::Success { swing: Swing::Client, .. } => "SUCCESS",
            IResult::Success { swing: Swing::Server, .. } => "SUCCESS_SERVER",
            IResult::Success { swing: Swing::None, .. } => "CONSUME",
            IResult::Fail => "FAIL",
            IResult::Pass => "PASS",
            IResult::TryEmptyHand => "TRY_WITH_EMPTY_HAND",
        }
    }
}
