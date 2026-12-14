//! `MultiPlayerGameMode` (block breaking, item use, entity interaction) and the client level's
//! `BlockStatePredictionHandler`.

use super::hand::Hand;
use super::result::{IResult, Swing};
use super::world::Table;
use super::{blocks, destroy, entity, items, level};
use crate::client::Client;
use golem_math::{BlockPos, Direction, Vec3};
use golem_proto::item::ItemStack;
use golem_proto::sb::{self, PlayerActionKind, SbPlayPacket as SP};
use golem_proto::types::BlockHit;
use golem_proto::Serverbound;
use golem_sim::GameMode as GameType;

/// `MultiPlayerGameMode` fields.
pub struct GameMode {
    pub destroy_block_pos: BlockPos,
    pub destroying_item: ItemStack,
    pub destroy_progress: f32,
    pub destroy_ticks: f32,
    pub destroy_delay: i32,
    pub is_destroying: bool,
    pub carried_index: i32,
    /// 26.3 `destroyDirection`
    pub destroy_direction: Option<Direction>,
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode { destroy_block_pos: BlockPos::new(-1, -1, -1), destroying_item: ItemStack::default(), destroy_progress: 0.0, destroy_ticks: 0.0, destroy_delay: 0, is_destroying: false, carried_index: 0, destroy_direction: None }
    }
}

/// `BlockStatePredictionHandler.ServerVerifiedState`
#[derive(Clone, Copy, Debug)]
struct ServerVerifiedState {
    pos: BlockPos,
    player_pos: Vec3,
    sequence: i32,
    block_state: u16,
}

/// `BlockStatePredictionHandler`
pub struct Prediction {
    /// Vanilla keeps a `Long2ObjectOpenHashMap`; `endPredictionsUpTo` walks it in hash order.
    /// The order only matters when two predictions that both collide with the player are rolled
    /// back by the same ack with different recorded player positions; golem walks in insertion
    /// order.
    states: Vec<ServerVerifiedState>,
    current_sequence_nr: i32,
    is_predicting: bool,
    last_teleport_sequence: i32,
}

impl Default for Prediction {
    fn default() -> Self {
        Prediction { states: Vec::new(), current_sequence_nr: 0, is_predicting: false, last_teleport_sequence: -1 }
    }
}

impl Prediction {
    /// `retainKnownServerState`
    pub fn retain_known_server_state(&mut self, pos: BlockPos, state: u16, player_pos: Vec3) {
        let seq = self.current_sequence_nr;
        match self.states.iter_mut().find(|s| s.pos == pos) {
            Some(s) => s.sequence = seq,
            None => self.states.push(ServerVerifiedState { pos, player_pos, sequence: seq, block_state: state }),
        }
    }
    /// `updateKnownServerState`
    pub fn update_known_server_state(&mut self, pos: BlockPos, state: u16) -> bool {
        match self.states.iter_mut().find(|s| s.pos == pos) {
            Some(s) => {
                s.block_state = state;
                true
            }
            None => false,
        }
    }
    pub fn is_predicting(&self) -> bool {
        self.is_predicting
    }
    /// `onTeleport`
    pub fn on_teleport(&mut self) {
        self.last_teleport_sequence = self.current_sequence_nr;
    }
    pub fn current_sequence(&self) -> i32 {
        self.current_sequence_nr
    }
}

/// `ClientLevel.handleBlockChangedAck` → `BlockStatePredictionHandler.endPredictionsUpTo`
pub(crate) fn handle_block_changed_ack(c: &mut Client, sequence: i32) {
    let pred = &mut c.interact.pred;
    let (done, keep): (Vec<_>, Vec<_>) = pred.states.drain(..).partition(|s| s.sequence <= sequence);
    pred.states = keep;
    let teleported = !(pred.last_teleport_sequence < sequence);
    for s in done {
        level::sync_block_state(c, s.pos, s.block_state, if teleported { None } else { Some(s.player_pos) });
    }
}

/// `MultiPlayerGameMode.startPrediction`: runs `action` with the next sequence number while the
/// level records the server state of every block it changes, then sends the packet it returns.
fn start_prediction(c: &mut Client, action: impl FnOnce(&mut Client, i32) -> SP) {
    c.interact.pred.current_sequence_nr += 1;
    c.interact.pred.is_predicting = true;
    let sequence = c.interact.pred.current_sequence_nr;
    let packet = action(c, sequence);
    c.send(Serverbound::Play(packet));
    c.interact.pred.is_predicting = false;
}

fn proto_dir(d: Direction) -> golem_proto::types::Direction {
    use golem_proto::types::Direction as D;
    match d {
        Direction::Down => D::Down,
        Direction::Up => D::Up,
        Direction::North => D::North,
        Direction::South => D::South,
        Direction::West => D::West,
        Direction::East => D::East,
    }
}

fn wire_pos(p: BlockPos) -> golem_proto::BlockPos {
    golem_proto::BlockPos { x: p.x, y: p.y, z: p.z }
}

fn player_action(action: PlayerActionKind, pos: BlockPos, direction: Direction, sequence: i32) -> SP {
    SP::PlayerAction(sb::PlayerAction { action, pos: wire_pos(pos), direction: proto_dir(direction), sequence })
}

pub(crate) fn send_player_action(c: &mut Client, action: PlayerActionKind, pos: BlockPos, direction: Direction) {
    c.send(Serverbound::Play(player_action(action, pos, direction, 0)));
}

/// `ensureHasSentCarriedItem`
pub(crate) fn ensure_has_sent_carried_item(c: &mut Client) {
    let index = crate::interact::hand::selected(c);
    if index != c.interact.gm.carried_index {
        c.interact.gm.carried_index = index;
        c.send(Serverbound::Play(SP::SetCarriedItem(sb::SetCarriedItem { slot: index as i16 })));
    }
}

/// `sameDestroyTarget`
fn same_destroy_target(c: &Client, pos: BlockPos) -> bool {
    pos == c.interact.gm.destroy_block_pos && ItemStack::is_same_item_same_components(crate::interact::hand::main_hand(c), &c.interact.gm.destroying_item)
}

fn world_border_contains(c: &Client, pos: BlockPos) -> bool {
    c.play.as_ref().map(|pl| pl.border.is_within_bounds(pos.x as f64, pos.z as f64, 0.0)).unwrap_or(true)
}

/// `MultiPlayerGameMode.destroyBlock(pos)`
pub(crate) fn destroy_block(c: &mut Client, pos: BlockPos) -> bool {
    let t = Table::get(c.v);
    if destroy::block_action_restricted(c, pos) {
        return false;
    }
    let Some(pl) = c.play.as_ref() else { return false };
    let old_state = pl.level.get(pos.x, pos.y, pos.z);
    // getMainHandItem().canDestroyBlock(...)  (Item.canDestroyBlock: TOOL.canDestroyBlocksInCreative)
    if !destroy::can_destroy_block(c, crate::interact::hand::main_hand(c)) {
        return false;
    }
    // GameMasterBlock && !canUseGameMasterBlocks()
    if blocks::is_game_master_block(t, old_state) && !destroy::can_use_game_master_blocks(c) {
        return false;
    }
    if t.is_air(old_state) {
        return false;
    }
    // playerWillDestroy: particles/sounds; block-specific client effects have no state.
    // level.setBlock(pos, fluidState.createLegacyBlock(), 11)
    let fluid = t.d.state_fluid(old_state as u32);
    let legacy = if fluid.is_empty() { t.air } else { fluid.legacy_block_state as u16 };
    level::set_block(c, pos, legacy, 11)
    // oldBlock.destroy(level, pos, oldState): no client state
}

/// `MultiPlayerGameMode.startDestroyBlock(pos, direction)`
pub(crate) fn start_destroy_block(c: &mut Client, pos: BlockPos, direction: Direction) -> bool {
    let t = Table::get(c.v);
    if destroy::block_action_restricted(c, pos) {
        return false;
    }
    if !world_border_contains(c, pos) {
        return false;
    }
    let instabuild = c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false);
    if instabuild {
        start_prediction(c, |c, sequence| {
            destroy_block(c, pos);
            player_action(PlayerActionKind::StartDestroyBlock, pos, direction, sequence)
        });
        c.interact.gm.destroy_delay = 5;
    } else if !c.interact.gm.is_destroying || !same_destroy_target(c, pos) {
        if c.interact.gm.is_destroying {
            let old = c.interact.gm.destroy_block_pos;
            send_player_action(c, PlayerActionKind::AbortDestroyBlock, old, direction);
        }
        let state = c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)).unwrap_or(t.air);
        start_prediction(c, |c, sequence| {
            let not_air = !t.is_air(state);
            if not_air && c.interact.gm.destroy_progress == 0.0 {
                // state.attack(level, pos, player)
                blocks::attack(c, state, pos);
            }
            if not_air && destroy::get_destroy_progress(c, state) >= 1.0 {
                destroy_block(c, pos);
            } else {
                let destroying_item = crate::interact::hand::main_hand(c).clone();
                let gm = &mut c.interact.gm;
                gm.is_destroying = true;
                gm.destroy_block_pos = pos;
                gm.destroy_direction = Some(direction);
                gm.destroying_item = destroying_item;
                gm.destroy_progress = 0.0;
                gm.destroy_ticks = 0.0;
            }
            player_action(PlayerActionKind::StartDestroyBlock, pos, direction, sequence)
        });
    }
    true
}

/// `MultiPlayerGameMode.stopDestroyBlock()`
pub(crate) fn stop_destroy_block(c: &mut Client) {
    if c.interact.gm.is_destroying {
        let pos = c.interact.gm.destroy_block_pos;
        send_player_action(c, PlayerActionKind::AbortDestroyBlock, pos, Direction::Down);
        c.interact.gm.is_destroying = false;
        c.interact.gm.destroy_progress = 0.0;
        c.interact.reset_attack_strength_ticker();
    }
}

/// `MultiPlayerGameMode.continueDestroyBlock(pos, direction)`
pub(crate) fn continue_destroy_block(c: &mut Client, pos: BlockPos, direction: Direction) -> bool {
    let t = Table::get(c.v);
    ensure_has_sent_carried_item(c);
    if c.interact.gm.destroy_delay > 0 {
        c.interact.gm.destroy_delay -= 1;
        return true;
    }
    let instabuild = c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false);
    if instabuild && world_border_contains(c, pos) {
        c.interact.gm.destroy_delay = 5;
        start_prediction(c, |c, sequence| {
            destroy_block(c, pos);
            player_action(PlayerActionKind::StartDestroyBlock, pos, direction, sequence)
        });
        true
    } else if same_destroy_target(c, pos) {
        let state = c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)).unwrap_or(t.air);
        if t.is_air(state) {
            c.interact.gm.is_destroying = false;
            return false;
        }
        let progress = destroy::get_destroy_progress(c, state);
        let gm = &mut c.interact.gm;
        gm.destroy_progress += progress;
        gm.destroy_ticks += 1.0;
        if gm.destroy_progress >= 1.0 {
            gm.is_destroying = false;
            start_prediction(c, |c, sequence| {
                destroy_block(c, pos);
                player_action(PlayerActionKind::StopDestroyBlock, pos, direction, sequence)
            });
            let gm = &mut c.interact.gm;
            gm.destroy_direction = None;
            gm.destroy_progress = 0.0;
            gm.destroy_ticks = 0.0;
            gm.destroy_delay = 5;
        } else if c.v >= golem_proto::Version::V26_3 && c.interact.gm.destroy_direction != Some(direction) {
            // 26.3: a changed face while destroying is reported
            c.interact.gm.destroy_direction = Some(direction);
            send_player_action(c, PlayerActionKind::ChangeDestroyDirection, pos, direction);
        }
        true
    } else {
        start_destroy_block(c, pos, direction)
    }
}

/// `MultiPlayerGameMode.useItemOn(player, hand, blockHit)`
pub(crate) fn use_item_on(c: &mut Client, hand: Hand, pos: BlockPos, direction: Direction, location: Vec3, inside: bool) -> IResult {
    let r = use_item_on_(c, hand, pos, direction, location, inside);
    trace_result(c, "on", &r);
    r
}

fn use_item_on_(c: &mut Client, hand: Hand, pos: BlockPos, direction: Direction, location: Vec3, inside: bool) -> IResult {
    ensure_has_sent_carried_item(c);
    if !world_border_contains(c, pos) {
        return IResult::Fail;
    }
    let mut result = IResult::Pass;
    start_prediction(c, |c, sequence| {
        result = perform_use_item_on(c, hand, pos, direction, location, inside);
        let block_hit = BlockHit::from_location(wire_pos(pos), proto_dir(direction), [location.x, location.y, location.z], inside, false);
        SP::UseItemOn(sb::UseItemOn { hand: hand.proto(), block_hit, sequence })
    });
    result
}

fn trace_result(c: &mut Client, what: &str, r: &IResult) {
    if let Some(t) = &mut c.interact.golden_results {
        t.push(format!("{what}:{}", r.name()));
    }
}

/// `MultiPlayerGameMode.performUseItemOn`
fn perform_use_item_on(c: &mut Client, hand: Hand, pos: BlockPos, direction: Direction, location: Vec3, inside: bool) -> IResult {
    let t = Table::get(c.v);
    let Some(pl) = c.play.as_ref() else { return IResult::Pass };
    if pl.player.game_mode() == GameType::Spectator {
        return IResult::CONSUME;
    }
    let have_something_in_our_hands = !crate::interact::hand::held(c, Hand::Main).is_empty() || !crate::interact::hand::held(c, Hand::Off).is_empty();
    // Player.isSecondaryUseActive() = isShiftKeyDown()
    let suppress_using_block = pl.player.is_shift_key_down() && have_something_in_our_hands;
    let hit = blocks::UseHit { pos, direction, location, inside };
    if !suppress_using_block {
        let block_state = pl.level.get(pos.x, pos.y, pos.z);
        // connection.isFeatureEnabled(block.requiredFeatures()): vanilla feature set only.
        let stack = crate::interact::hand::held(c, hand).clone();
        let item_use = blocks::use_item_on(c, block_state, &stack, hand, &hit);
        if item_use.consumes_action() {
            return item_use;
        }
        if matches!(item_use, IResult::TryEmptyHand) && hand == Hand::Main {
            let use_ = blocks::use_without_item(c, block_state, &hit);
            if use_.consumes_action() {
                return use_;
            }
        }
    }
    let item_stack = crate::interact::hand::held(c, hand).clone();
    if !item_stack.is_empty() && !c.interact.cooldowns.is_on_cooldown(&item_stack, c.v) {
        let infinite = c.play.as_ref().map(|p| p.player.abilities().instabuild).unwrap_or(false);
        if infinite {
            let count = item_stack.count;
            let success = items::use_on(c, hand, &hit);
            // itemStack.setCount(count): the same stack object the hand still holds
            let held = crate::interact::hand::held_mut(c, hand);
            if held.item == item_stack.item {
                held.count = count;
            }
            success
        } else {
            let result = items::use_on(c, hand, &hit);
            if c.v >= golem_proto::Version::V26_3 {
                // 26.3: requireNonNullElseGet(success.heldItemTransformedTo(), getItemInHand(hand));
                // set when it is another stack object
                if let IResult::Success { transformed: Some(stack), .. } = &result {
                    crate::interact::hand::set_held(c, hand, stack.clone());
                }
            }
            result
        }
    } else {
        let _ = t;
        IResult::Pass
    }
}

/// `MultiPlayerGameMode.useItem(player, hand)`
pub(crate) fn use_item(c: &mut Client, hand: Hand) -> IResult {
    let r = use_item_(c, hand);
    trace_result(c, "use", &r);
    r
}

fn use_item_(c: &mut Client, hand: Hand) -> IResult {
    let Some(pl) = c.play.as_ref() else { return IResult::Pass };
    if pl.player.game_mode() == GameType::Spectator {
        return IResult::Pass;
    }
    ensure_has_sent_carried_item(c);
    let mut interaction_result = IResult::Pass;
    start_prediction(c, |c, sequence| {
        let (y_rot, x_rot) = c.play.as_ref().map(|pl| (pl.player.get_y_rot(), pl.player.get_x_rot())).unwrap_or((0.0, 0.0));
        let packet = SP::UseItem(sb::UseItem { hand: hand.proto(), sequence, y_rot, x_rot });
        let item_stack = crate::interact::hand::held(c, hand).clone();
        if c.interact.cooldowns.is_on_cooldown(&item_stack, c.v) {
            interaction_result = IResult::Pass;
            return packet;
        }
        let result_holder = items::use_(c, hand);
        if let IResult::Success { transformed: Some(result), .. } = &result_holder {
            // player.setItemInHand(hand, result) when it is a different stack object
            crate::interact::hand::set_held(c, hand, result.clone());
        }
        interaction_result = result_holder;
        packet
    });
    interaction_result
}

/// `MultiPlayerGameMode.attack(player, entity)`
pub(crate) fn attack(c: &mut Client, entity_id: i32) {
    ensure_has_sent_carried_item(c);
    c.send(Serverbound::Play(SP::Attack(sb::Attack { entity_id })));
    entity::player_attack(c, entity_id);
    c.interact.reset_attack_strength_ticker();
    if c.v >= golem_proto::Version::V26_3 && c.play.as_ref().is_some_and(|p| p.player.abilities().instabuild) {
        c.interact.gm.destroy_delay = 5;
    }
}

/// 26.3 `MultiPlayerGameMode.dropItem(player, all)` (before 26.3: `LocalPlayer.drop`)
pub(crate) fn drop_item(c: &mut Client, all: bool) {
    let action = if all { PlayerActionKind::DropAllItems } else { PlayerActionKind::DropItem };
    let _prediction = crate::interact::hand::remove_from_selected(c, all);
    ensure_has_sent_carried_item(c);
    send_player_action(c, action, BlockPos::ZERO, Direction::Down);
    // if (!prediction.isEmpty()) player.swing(MAIN_HAND, DEFAULT, false): no packet in 26.3
}

/// `MultiPlayerGameMode.spectate(entity)` / `spectatorNoAction()`
pub(crate) fn spectator_action(c: &mut Client, entity_id: Option<i32>) {
    entity::send_spectator_action(c, entity_id);
}

/// `MultiPlayerGameMode.interact(player, entity, hitResult, hand)`
pub(crate) fn interact(c: &mut Client, entity_id: i32, hit_location: Vec3, hand: Hand) -> IResult {
    ensure_has_sent_carried_item(c);
    let Some(epos) = entity::position(c, entity_id) else { return IResult::Pass };
    let location = hit_location.subtract3(epos.x, epos.y, epos.z);
    let Some(pl) = c.play.as_ref() else { return IResult::Pass };
    let shift = pl.player.is_shift_key_down();
    let spectator = pl.player.game_mode() == GameType::Spectator;
    entity::send_interact(c, entity_id, hand, location, shift);
    let r = if spectator { IResult::Pass } else { entity::player_interact_on(c, entity_id, hand, location) };
    trace_result(c, "ent", &r);
    r
}

/// `MultiPlayerGameMode.releaseUsingItem(player)`
pub(crate) fn release_using_item(c: &mut Client) {
    ensure_has_sent_carried_item(c);
    send_player_action(c, PlayerActionKind::ReleaseUseItem, BlockPos::ZERO, Direction::Down);
    items::release_using_item(c);
}

/// `MultiPlayerGameMode.piercingAttack(weapon)`
pub(crate) fn piercing_attack(c: &mut Client) {
    ensure_has_sent_carried_item(c);
    send_player_action(c, PlayerActionKind::Stab, BlockPos::ZERO, Direction::Down);
    // player.onAttack(): resetOnlyAttackStrengthTicker(); LivingEntity.onAttack (no client state)
    c.interact.attack_strength_ticker = 0;
    // player.postPiercingAttack(): lunge enchantment effects run server side
}

pub(crate) fn swing_result(r: &IResult) -> Option<Swing> {
    match r {
        IResult::Success { swing, .. } => Some(*swing),
        _ => None,
    }
}
