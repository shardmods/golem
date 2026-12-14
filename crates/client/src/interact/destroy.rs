//! Block breaking rules: `BlockBehaviour.getDestroyProgress`, `Player.getDestroySpeed`,
//! `Player.hasCorrectToolForDrops`, `Player.blockActionRestricted`, the `Tool` component.

use super::world::Table;
use crate::client::Client;
use golem_item::{HolderSet, Kind, Value};
use golem_math::BlockPos;
use golem_proto::item::ItemStack;
use golem_proto::Version;
use golem_sim::{Attribute, GameMode as GameType};

/// `state.is(holderSet)` for a block holder set.
pub fn block_in_set(t: &Table, state: u16, set: &HolderSet) -> bool {
    let block = t.d.state(state as u32).block as u32;
    match set {
        HolderSet::Tag(tag) => t.d.vanilla_tag_contains("block", tag, block) || t.d.vanilla_tag_contains("block", tag.strip_prefix("minecraft:").unwrap_or(tag), block),
        HolderSet::Ids(ids) => ids.contains(&(block as i32)),
    }
}

/// `Item.getDestroySpeed(stack, state)` → `Tool.getMiningSpeed(state)`
pub fn item_destroy_speed(t: &Table, v: Version, stack: &ItemStack, state: u16) -> f32 {
    // itemStack.get(TOOL) reads getComponents(), which is EMPTY for an empty stack (also one split
    // down to count 0 that still names its item)
    if stack.is_empty() {
        return 1.0;
    }
    match stack.get(Kind::Tool, v) {
        Some(Value::Tool(tool)) => {
            for rule in &tool.rules {
                if let Some(speed) = rule.speed {
                    if block_in_set(t, state, &rule.blocks) {
                        return speed;
                    }
                }
            }
            tool.default_mining_speed
        }
        _ => 1.0,
    }
}

/// `Item.isCorrectToolForDrops(stack, state)` → `Tool.isCorrectForDrops(state)`
pub fn is_correct_tool_for_drops(t: &Table, v: Version, stack: &ItemStack, state: u16) -> bool {
    // an empty stack has no components (getComponents() is EMPTY)
    if stack.is_empty() {
        return false;
    }
    match stack.get(Kind::Tool, v) {
        Some(Value::Tool(tool)) => {
            for rule in &tool.rules {
                if let Some(correct) = rule.correct_for_drops {
                    if block_in_set(t, state, &rule.blocks) {
                        return correct;
                    }
                }
            }
            false
        }
        _ => false,
    }
}

/// `Player.hasCorrectToolForDrops(state)`
pub fn has_correct_tool_for_drops(c: &Client, state: u16) -> bool {
    let t = Table::get(c.v);
    !t.flags(state).requires_correct_tool() || is_correct_tool_for_drops(t, c.v, crate::interact::hand::main_hand(c), state)
}

/// `Player.getDestroySpeed(state)`
pub fn player_destroy_speed(c: &mut Client, state: u16) -> f32 {
    let t = Table::get(c.v);
    let v = c.v;
    let mut speed = item_destroy_speed(t, v, crate::interact::hand::main_hand(c), state);
    let haste = c.interact.effect_amplifier("minecraft:haste", v);
    let conduit = c.interact.effect_amplifier("minecraft:conduit_power", v);
    let fatigue = c.interact.effect_amplifier("minecraft:mining_fatigue", v);
    let Some(pl) = c.play.as_mut() else { return speed };
    let p = &mut pl.player;
    if speed > 1.0 {
        speed += p.get_attribute_value(Attribute::MiningEfficiency) as f32;
    }
    // MobEffectUtil.hasDigSpeed / getDigSpeedAmplification
    if haste.is_some() || conduit.is_some() {
        let mut dig = 0;
        let mut conduit_amp = 0;
        if let Some(a) = haste {
            dig = a;
        }
        if let Some(a) = conduit {
            conduit_amp = a;
        }
        let amplification = dig.max(conduit_amp);
        speed *= 1.0f32 + (amplification + 1) as f32 * 0.2f32;
    }
    if let Some(amp) = fatigue {
        let scale: f32 = match amp {
            0 => 0.3,
            1 => 0.09,
            2 => 0.0027,
            _ => 8.1E-4,
        };
        speed *= scale;
    }
    speed *= p.get_attribute_value(Attribute::BlockBreakSpeed) as f32;
    // isEyeInFluid(FluidTags.WATER)
    if p.is_eye_in_water() {
        speed *= p.get_attribute_value(Attribute::SubmergedMiningSpeed) as f32;
    }
    if !p.on_ground() {
        speed /= 5.0f32;
    }
    speed
}

/// `BlockBehaviour.getDestroyProgress(state, player, level, pos)`
pub fn get_destroy_progress(c: &mut Client, state: u16) -> f32 {
    let t = Table::get(c.v);
    let destroy_speed = t.d.state(state as u32).destroy_speed;
    if destroy_speed == -1.0 {
        return 0.0;
    }
    let modifier = if has_correct_tool_for_drops(c, state) { 30 } else { 100 };
    player_destroy_speed(c, state) / destroy_speed / modifier as f32
}

/// `AdventureModePredicate.test(new BlockInWorld(level, pos, false))` for `CAN_BREAK` /
/// `CAN_PLACE_ON`. Block sets and state properties are checked; predicates on block entity NBT or
/// components (which need block entity data) do not match.
pub fn adventure_predicate_test(c: &Client, stack: &ItemStack, kind: Kind, pos: BlockPos) -> bool {
    let t = Table::get(c.v);
    let Some(pl) = c.play.as_ref() else { return false };
    let state = pl.level.get(pos.x, pos.y, pos.z);
    let Some(Value::Adventure(predicates)) = stack.get(kind, c.v) else { return false };
    predicates.iter().any(|p| {
        if let Some(blocks) = &p.blocks {
            if !block_in_set(t, state, blocks) {
                return false;
            }
        }
        if p.nbt.is_some() {
            return false;
        }
        match &p.properties {
            Some(props) => super::blocks::properties_match(t, state, props),
            None => true,
        }
    })
}

/// `Player.blockActionRestricted(level, pos, gameType)`
pub fn block_action_restricted(c: &Client, pos: BlockPos) -> bool {
    let Some(pl) = c.play.as_ref() else { return true };
    let game_type = pl.player.game_mode();
    // GameType.isBlockPlacingRestricted()
    if !matches!(game_type, GameType::Adventure | GameType::Spectator) {
        return false;
    }
    if game_type == GameType::Spectator {
        return true;
    }
    if pl.player.abilities().may_build {
        return false;
    }
    let stack = crate::interact::hand::main_hand(c);
    stack.is_empty() || !adventure_predicate_test(c, stack, Kind::CanBreak, pos)
}

/// `Item.canDestroyBlock(stack, state, level, pos, player)`
pub fn can_destroy_block(c: &Client, stack: &ItemStack) -> bool {
    match stack.get(Kind::Tool, c.v) {
        Some(Value::Tool(tool)) if !tool.can_destroy_blocks_in_creative => !c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false),
        _ => true,
    }
}

/// `Player.canUseGameMasterBlocks()`: `abilities.instabuild && permissions().hasPermission(COMMANDS_GAMEMASTER)`.
pub fn can_use_game_master_blocks(c: &Client) -> bool {
    c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false) && c.interact.permission_level >= 2
}

/// `ItemStack.canPlaceOnBlockInAdventureMode(new BlockInWorld(level, pos, false))`
pub fn can_place_on_block_in_adventure_mode(c: &Client, stack: &ItemStack, pos: BlockPos) -> bool {
    adventure_predicate_test(c, stack, Kind::CanPlaceOn, pos)
}
