//! Interaction subsystem: the keyboard/mouse model, `Minecraft.tick`'s pick + `handleKeybinds`,
//! `MultiPlayerGameMode` and client-side prediction of block and item use.
//! (Hook contract: crates/client/ARCHITECTURE.md; coverage: crates/client/INTERACT_COVERAGE.md.)
//!
//! * [`keys`] — `KeyMapping` / `ToggleKeyMapping` / `Options` key list.
//! * [`pick`] — `LocalPlayer.raycastHitResult` (block clip; entity pick behind a seam).
//! * [`gamemode`] — `MultiPlayerGameMode` and `BlockStatePredictionHandler`.
//! * [`level`], [`shape_update`] — `ClientLevel.setBlock`, neighbour shape updates, roll-back.
//! * [`destroy`] — destroy progress and tool rules.
//! * [`blocks`], [`items`], [`place`] — per-class client behaviour of blocks and items.
//! * [`hand`] — `InteractionHand` and the held items / inventory, read from `crate::inventory`.
//! * [`entity`] — attack / interact; the seam to `crate::entities`.
//! * [`light`], [`lighting`], [`weather`] — the client level's light (the client's own
//!   `LevelLightEngine` fed by the server's light data and the level's block changes) and rain
//!   (`Level.isRainingAt`: rain level, biomes, heightmap, climate).

pub mod block_entities;
pub mod blocks;
pub mod destroy;
pub mod entity;
pub mod gamemode;
pub mod hand;
#[cfg(test)]
mod golden;
pub mod items;
pub mod keys;
pub mod level;
pub mod light;
pub mod lighting;
pub mod pick;
pub mod place;
pub mod result;
pub mod shape_update;
pub mod weather;
pub mod world;

use crate::client::Client;
use crate::input::InputEvent;
use golem_item::{Kind, Value};
use golem_math::{BlockPos, Direction};
use golem_proto::cb::CbPlayPacket;
use golem_proto::item::ItemStack;
use golem_proto::sb::{self, PlayerActionKind, SbPlayPacket as SP};
use golem_proto::{Serverbound, Version};
use golem_sim::{Attribute, GameMode as GameType};
use hand::Hand;
use keys::Key;
use pick::Hit;
use result::{IResult, Swing};
use std::collections::HashMap;

/// `ItemCooldowns`
#[derive(Default)]
pub struct Cooldowns {
    /// group → (startTime, endTime)
    cooldowns: HashMap<String, (i32, i32)>,
    tick_count: i32,
}

impl Cooldowns {
    /// `getCooldownGroup(stack)`
    pub fn group(stack: &ItemStack, v: Version) -> String {
        let default_group = golem::data::get(v).item_registry().name_of(stack.item_or_air() as u32).unwrap_or("minecraft:air").to_owned();
        match stack.get(Kind::UseCooldown, v) {
            Some(Value::UseCooldown(u)) => u.cooldown_group.clone().unwrap_or(default_group),
            _ => default_group,
        }
    }
    /// `isOnCooldown(stack)`: `getCooldownPercent(stack, 0.0F) > 0.0F`
    pub fn is_on_cooldown(&self, stack: &ItemStack, v: Version) -> bool {
        if self.cooldowns.is_empty() {
            return false;
        }
        match self.cooldowns.get(&Self::group(stack, v)) {
            Some(&(start, end)) => {
                let duration = (end - start) as f32;
                let remaining = end as f32 - (self.tick_count as f32 + 0.0f32);
                golem_math::mth::clampf(remaining / duration, 0.0, 1.0) > 0.0
            }
            None => false,
        }
    }
    pub fn add_cooldown(&mut self, group: &str, time: i32) {
        self.cooldowns.insert(group.to_owned(), (self.tick_count, self.tick_count + time));
    }
    pub fn remove_cooldown(&mut self, group: &str) {
        self.cooldowns.remove(group);
    }
    /// `tick()`
    pub fn tick(&mut self) {
        self.tick_count += 1;
        if !self.cooldowns.is_empty() {
            let now = self.tick_count;
            self.cooldowns.retain(|_, c| c.1 > now);
        }
    }
}

/// `TickThrottler`
#[derive(Clone, Copy, Debug)]
pub struct TickThrottler {
    increment_step: i32,
    threshold: i32,
    count: i32,
}

impl TickThrottler {
    pub const fn new(increment_step: i32, threshold: i32) -> Self {
        TickThrottler { increment_step, threshold, count: 0 }
    }
    pub fn increment(&mut self) {
        self.count += self.increment_step;
    }
    pub fn tick(&mut self) {
        if self.count > 0 {
            self.count -= 1;
        }
    }
    pub fn is_under_threshold(&self) -> bool {
        self.threshold <= 0 || self.count < self.threshold
    }
}

/// This subsystem's state, stored in `Client::interact`.
pub struct State {
    /// `KeyMapping`s (`Options`).
    pub keys: keys::Keys,
    /// `MouseHandler.mouseGrabbed`
    pub mouse_grabbed: bool,
    /// `Window.focused` (`Minecraft.isWindowActive()`)
    pub window_active: bool,
    /// `gui.screen() != null`
    pub screen_open: bool,
    scroll: keys::ScrollWheelHandler,
    /// `options.mouseWheelSensitivity()`, `options.discreteMouseScroll()`
    pub mouse_wheel_sensitivity: f64,
    pub discrete_mouse_scroll: bool,
    /// `Minecraft.hitResult` (None before the first pick of a level).
    pub hit: Option<Hit>,
    /// `Minecraft.rightClickDelay`, `Minecraft.missTime`
    pub right_click_delay: i32,
    pub miss_time: i32,
    pub gm: gamemode::GameMode,
    pub pred: gamemode::Prediction,
    /// What `hand::held_mut` hands out before the player exists.
    pub(crate) no_inventory: ItemStack,
    /// The client level's block entities (`block_entities.rs`).
    pub block_entities: block_entities::BlockEntities,
    /// The client light engine and its queue (`light.rs`, `lighting/`).
    pub light: light::Light,
    /// Rain level, biomes, sea level (`weather.rs`).
    pub weather: weather::Weather,
    /// `level.dimension()` of the client level (the login / respawn packet's dimension key).
    pub dimension: String,
    /// `Player.attackStrengthTicker`
    pub attack_strength_ticker: i32,
    /// `Player.lastItemInMainHand`
    last_item_in_main_hand: ItemStack,
    pub cooldowns: Cooldowns,
    /// `LocalPlayer.dropSpamThrottler`
    pub drop_spam_throttler: TickThrottler,
    /// `LivingEntity.useItem`, `useItemRemaining`, `LocalPlayer.usingItemHand`
    pub use_item: ItemStack,
    pub use_item_remaining: i32,
    pub using_item_hand: Hand,
    /// The local player's active mob effects: effect registry id → amplifier.
    effects: HashMap<i32, i32>,
    /// `LocalPlayer.permissions()` as a level (entity events 24..28).
    pub permission_level: u8,
    /// `LocalPlayer.handsBusy` (rowing a boat). Set by the vehicle code.
    pub hands_busy: bool,
    /// `LivingEntity.yHeadRotO` of the local player: `yHeadRot` as `LivingEntity.baseTick` took
    /// it at the start of the last player tick (taken in `before_player_tick`); the sim player
    /// does not keep it. Read by `pick::view_rot_0` (`getViewVector(0.0F)` while riding).
    pub y_head_rot_o: f32,
    /// When set, every `InteractionResult` `MultiPlayerGameMode.useItemOn` / `useItem` returns
    /// is recorded here as `on:NAME` / `use:NAME` (golden replays).
    pub(crate) golden_results: Option<Vec<String>>,
}

impl Default for State {
    fn default() -> Self {
        State {
            keys: Default::default(),
            mouse_grabbed: false,
            window_active: true,
            screen_open: true,
            scroll: Default::default(),
            mouse_wheel_sensitivity: 1.0,
            discrete_mouse_scroll: false,
            hit: None,
            right_click_delay: 0,
            miss_time: 0,
            gm: Default::default(),
            pred: Default::default(),
            attack_strength_ticker: 0,
            last_item_in_main_hand: ItemStack::default(),
            cooldowns: Default::default(),
            drop_spam_throttler: TickThrottler::new(20, 1280),
            use_item: ItemStack::default(),
            use_item_remaining: 0,
            using_item_hand: Hand::Main,
            effects: HashMap::new(),
            permission_level: 0,
            hands_busy: false,
            y_head_rot_o: 0.0,
            golden_results: None,
            no_inventory: ItemStack::default(),
            block_entities: Default::default(),
            light: Default::default(),
            weather: Default::default(),
            dimension: "minecraft:overworld".to_owned(),
        }
    }
}

impl State {
    /// `getEffect(effect).getAmplifier()` by registry name.
    pub fn effect_amplifier(&self, name: &str, v: Version) -> Option<i32> {
        if self.effects.is_empty() {
            return None;
        }
        let id = golem::data::get(v).effect_id(name)?;
        self.effects.get(&(id as i32)).copied()
    }

    /// `Player.resetAttackStrengthTicker()` (the item swap ticker is render-only)
    pub fn reset_attack_strength_ticker(&mut self) {
        self.attack_strength_ticker = 0;
    }

    /// `Player.getAttackStrengthScale(a)`
    pub(crate) fn get_attack_strength_scale(&self, c: &Client, a: f32) -> f32 {
        golem_math::mth::clampf((self.attack_strength_ticker as f32 + a) / current_item_attack_strength_delay(c), 0.0, 1.0)
    }
}

/// `Player.getCurrentItemAttackStrengthDelay()`
fn current_item_attack_strength_delay(c: &Client) -> f32 {
    // getAttributeValue needs &mut for its cache; read through a clone of the instance.
    let speed = c.play.as_ref().map(|pl| pl.player.attributes().instance(Attribute::AttackSpeed).clone().value()).unwrap_or(4.0);
    (1.0 / speed * 20.0) as f32
}

// ───────────────────────────── packets ─────────────────────────────

/// Called for every play-phase clientbound packet, before the core handler.
pub(crate) fn on_packet(c: &mut Client, p: &CbPlayPacket) {
    use CbPlayPacket as CP;
    block_entities::on_packet(c, p);
    light::on_packet(c, p);
    weather::on_packet(c, p);
    match p {
        CP::Login(p) => {
            // A new MultiPlayerGameMode, ClientLevel and LocalPlayer.
            let st = &mut c.interact;
            st.dimension = p.spawn_info.dimension.clone();
            st.gm = Default::default();
            st.pred = Default::default();
            st.hit = None;
            st.attack_strength_ticker = 0;
            st.last_item_in_main_hand = ItemStack::default();
            st.cooldowns = Default::default();
            st.use_item = ItemStack::default();
            st.use_item_remaining = 0;
            st.effects.clear();
            st.permission_level = 0;
            st.hands_busy = false;
            st.y_head_rot_o = 0.0;
        }
        CP::Respawn(p) => {
            // handleRespawn: a new LocalPlayer (fresh inventory, selected slot 0); a new
            // ClientLevel only when the dimension changed (its BlockStatePredictionHandler with it:
            // on a same-dimension respawn the prediction sequence carries on); the game mode
            // object stays.
            let st = &mut c.interact;
            if st.dimension != p.spawn_info.dimension {
                st.pred = Default::default();
            }
            st.dimension = p.spawn_info.dimension.clone();
            st.attack_strength_ticker = 0;
            st.last_item_in_main_hand = ItemStack::default();
            st.cooldowns = Default::default();
            st.use_item = ItemStack::default();
            st.use_item_remaining = 0;
            st.effects.clear();
            st.hands_busy = false;
            st.y_head_rot_o = 0.0;
        }
        CP::BlockChangedAck(p) => gamemode::handle_block_changed_ack(c, p.sequence),
        CP::PlayerPosition(_) => c.interact.pred.on_teleport(),
        CP::Cooldown(p) => {
            if p.duration == 0 {
                c.interact.cooldowns.remove_cooldown(&p.cooldown_group);
            } else {
                c.interact.cooldowns.add_cooldown(&p.cooldown_group, p.duration);
            }
        }
        CP::UpdateMobEffect(p) => {
            if c.play.as_ref().map(|pl| pl.player_id) == Some(p.entity_id) {
                c.interact.effects.insert(p.effect, p.amplifier);
            }
        }
        CP::RemoveMobEffect(p) => {
            if c.play.as_ref().map(|pl| pl.player_id) == Some(p.entity_id) {
                c.interact.effects.remove(&p.effect);
            }
        }
        CP::SetEntityData(p) => {
            if c.play.as_ref().map(|pl| pl.player_id) == Some(p.id) {
                for item in &p.items {
                    if let (crate::entities::entity::data_id::LIVING_ENTITY_FLAGS, golem_proto::cb::entity_data::EntityData::Byte(b)) = (item.id, &item.value) {
                        on_living_entity_flags(c, *b as u8);
                    }
                }
            }
        }
        CP::EntityEvent(p) => {
            if c.play.as_ref().map(|pl| pl.player_id) == Some(p.entity_id) {
                match p.event_id {
                    // LocalPlayer.handleEntityEvent: permission levels
                    24..=28 => c.interact.permission_level = (p.event_id - 24) as u8,
                    // LivingEntity.handleEntityEvent(9): completeUsingItem()
                    9 => items::complete_using_item(c),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// The end of `ClientPacketListener.handleMovePlayer`, after the teleport is accepted: 26.3
/// stops destroying (`if (gameMode != null) gameMode.stopDestroyBlock()`), so a block being mined
/// is aborted (`ABORT_DESTROY_BLOCK`) on every teleport. Earlier versions do not.
pub(crate) fn after_move_player(c: &mut Client) {
    if c.v >= Version::V26_3 {
        gamemode::stop_destroy_block(c);
    }
}

/// `LocalPlayer.onSyncedDataUpdated(DATA_LIVING_ENTITY_FLAGS)` (fires on every assignment, changed
/// or not). The entities module already ran the sim's `handle_living_entity_flags`, which does the
/// `!serverUsingItem && startedUsingItem → stopUsingItem()` branch on the sim player.
fn on_living_entity_flags(c: &mut Client, flags: u8) {
    let Some(pl) = c.play.as_ref() else { return };
    let started = pl.player.is_using_item();
    // LivingEntity.onSyncedDataUpdated
    if started && c.interact.use_item.is_empty() {
        let hand = c.interact.using_item_hand;
        let stack = hand::held(c, hand).clone();
        c.interact.use_item = stack.clone();
        if !stack.is_empty() {
            c.interact.use_item_remaining = items::get_use_duration(&stack, c.v);
        }
    } else if !started && !c.interact.use_item.is_empty() {
        c.interact.use_item = ItemStack::default();
        c.interact.use_item_remaining = 0;
    }
    // LocalPlayer: serverUsingItem && !startedUsingItem → startUsingItem(serverUsingHand)
    let server_using = flags & 1 != 0;
    let started = c.play.as_ref().is_some_and(|pl| pl.player.is_using_item());
    if server_using && !started {
        let hand = if flags & 2 != 0 { Hand::Off } else { Hand::Main };
        items::start_using_item(c, hand);
    } else if !server_using && started {
        items::stop_using_item(c);
    }
}

/// `ClientLevel.setServerVerifiedBlockState`: the core calls this for every block update from
/// the server. Returns true when the update went to the state remembered behind a running
/// prediction (the level is left alone); otherwise the state is set (`setBlock(pos, state, 19)`).
pub(crate) fn set_server_verified_block_state(c: &mut Client, x: i32, y: i32, z: i32, state: u16) -> bool {
    let pos = BlockPos::new(x, y, z);
    let retained = level::set_server_verified_block_state(c, pos, state);
    if !retained {
        // setBlock(pos, state, 19) → LevelChunk.setBlockState: light, block entity creation / removal
        if let Some(old) = level::chunk_set_block_state(c, pos, state) {
            block_entities::on_block_changed(c, pos, old, state);
        }
    }
    retained
}

// ───────────────────────────── input ─────────────────────────────

/// The movement keys as `KeyboardInput.tick` reads them.
fn sync_movement_keys(c: &mut Client) {
    let k = &c.interact.keys;
    c.keys = golem_sim::Input {
        forward: k.is_down(Key::Forward),
        backward: k.is_down(Key::Back),
        left: k.is_down(Key::Left),
        right: k.is_down(Key::Right),
        jump: k.is_down(Key::Jump),
        shift: k.is_down(Key::Sneak),
        sprint: k.is_down(Key::Sprint),
    };
}

/// `MouseHandler.grabMouse()`
fn grab_mouse(c: &mut Client) {
    let st = &mut c.interact;
    if st.window_active && !st.mouse_grabbed {
        // InputQuirks.RESTORE_KEY_STATE_AFTER_MOUSE_GRAB (not macOS)
        st.keys.set_all();
        st.mouse_grabbed = true;
        // gui.setScreen(null) is a no-op re-entry; missTime = 10000
        st.miss_time = 10000;
    }
    sync_movement_keys(c);
}

/// `Gui.setScreen(screen)` as far as input state goes. `open` = a screen is now shown.
/// The screen owner (`crate::inventory`, `crate::chat`, the tape's `Gui::Screen` record) calls
/// this whenever the screen changes.
pub(crate) fn set_screen(c: &mut Client, open: bool) {
    let in_level = c.play.is_some();
    let st = &mut c.interact;
    st.screen_open = open;
    if open {
        // mouseHandler.releaseMouse(); KeyMapping.releaseAll()
        st.mouse_grabbed = false;
        st.keys.release_all();
        sync_movement_keys(c);
    } else {
        if in_level {
            st.keys.restore_toggle_states_on_screen_closed();
        }
        grab_mouse(c);
    }
}

/// Called for every input event. Return true if this subsystem consumed it.
pub(crate) fn on_input(c: &mut Client, ev: &InputEvent) -> bool {
    crate::inventory::sync(c);
    match ev {
        // KeyboardHandler.keyPress
        InputEvent::Key { action, mappings, .. } => {
            if c.interact.screen_open {
                // The screen sees the key first. A press never reaches the key mappings while a
                // screen is open; a release falls through to KeyMapping.set(key, false).
                if *action == 0 {
                    c.interact.keys.set(mappings, false);
                    sync_movement_keys(c);
                }
                return false;
            }
            if *action == 0 {
                c.interact.keys.set(mappings, false);
            } else {
                // press and repeat: KeyMapping.set(key, true); KeyMapping.click(key)
                c.interact.keys.set(mappings, true);
                c.interact.keys.click(mappings);
            }
            sync_movement_keys(c);
            true
        }
        // MouseHandler.onButton
        InputEvent::MouseButton { action, mappings, .. } => {
            if c.interact.screen_open {
                return false;
            }
            let pressed = *action == 1;
            if !c.interact.mouse_grabbed && pressed {
                grab_mouse(c);
            }
            c.interact.keys.set(mappings, pressed);
            if pressed {
                c.interact.keys.click(mappings);
            }
            sync_movement_keys(c);
            true
        }
        // MouseHandler.onScroll
        InputEvent::Scroll { dx, dy } => {
            if c.interact.screen_open || c.play.is_none() {
                return false;
            }
            let st = &mut c.interact;
            let sx = (if st.discrete_mouse_scroll { keys::SIGNUM(*dx) } else { *dx }) * st.mouse_wheel_sensitivity;
            let sy = (if st.discrete_mouse_scroll { keys::SIGNUM(*dy) } else { *dy }) * st.mouse_wheel_sensitivity;
            let (wheel_x, wheel_y) = st.scroll.on_mouse_scroll(sx, sy);
            if wheel_x == 0 && wheel_y == 0 {
                return true;
            }
            let wheel = if wheel_y == 0 { -wheel_x } else { wheel_y };
            let spectator = c.play.as_ref().map(|pl| pl.player.is_spectator()).unwrap_or(false);
            if spectator {
                // spectatorGui.isMenuActive(): the spectator menu (opened by the hotbar keys in
                // spectator mode) is not modelled; with it closed the wheel changes the flying speed:
                // Mth.clamp(abilities.getFlyingSpeed() + wheelXY.y * 0.005F, 0.0F, 0.2F)
                if let Some(pl) = c.play.as_mut() {
                    let a = *pl.player.abilities();
                    let speed = golem_math::mth::clampf(a.flying_speed + wheel_y as f32 * 0.005f32, 0.0, 0.2);
                    pl.player.handle_player_abilities(a.invulnerable, a.flying, a.mayfly, a.instabuild, speed, a.walking_speed);
                }
            } else {
                let cur = crate::interact::hand::selected(c);
                let next = keys::ScrollWheelHandler::get_next_scroll_wheel_selection(wheel as f64, cur, 9);
                crate::interact::hand::set_selected_slot(c, next);
            }
            true
        }
        InputEvent::Focus { focused } => {
            c.interact.window_active = *focused;
            true
        }
        InputEvent::Screen { class, .. } => {
            set_screen(c, !class.is_empty());
            // Not consumed: the screen's owner still has to see it.
            false
        }
        InputEvent::Gui { name, .. } => {
            // Records of calls this module makes itself; nothing to replay.
            matches!(name.as_str(), "pickItemFromBlock" | "pickItemFromEntity" | "releaseUsingItem")
        }
        _ => false,
    }
}

// ───────────────────────────── ticking ─────────────────────────────

/// `Minecraft.tick()` up to `gameMode.tick()`: `rightClickDelay--`, `ensureHasSentCarriedItem`.
pub(crate) fn tick_game_mode(c: &mut Client) {
    crate::inventory::sync(c);
    if c.interact.right_click_delay > 0 {
        c.interact.right_click_delay -= 1;
    }
    gamemode::ensure_has_sent_carried_item(c);
}

/// `Minecraft.pick(1.0F)`, the screen's effect on `missTime`, `handleKeybinds()`.
pub(crate) fn tick_keybinds(c: &mut Client) {
    crate::inventory::sync(c);
    c.interact.hit = pick::raycast_hit_result(c);
    if c.interact.screen_open {
        c.interact.miss_time = 10000;
    }
    // gui.overlay() == null && gui.screen() == null
    if !c.interact.screen_open {
        handle_keybinds(c);
        if c.interact.miss_time > 0 {
            c.interact.miss_time -= 1;
        }
    }
}

/// `LocalPlayer.tick()` parts that live outside the movement sim; the core calls this right
/// before the sim's player tick (`Player.tick`: cooldowns, attack strength; `LivingEntity.tick`:
/// `updatingUsingItem`; `LocalPlayer.tick`: `dropSpamThrottler`).
pub(crate) fn before_player_tick(c: &mut Client) {
    crate::inventory::sync(c);
    c.interact.drop_spam_throttler.tick();
    c.interact.attack_strength_ticker += 1;
    // LivingEntity.baseTick: yHeadRotO = yHeadRot
    if let Some(pl) = c.play.as_ref() {
        c.interact.y_head_rot_o = pl.player.y_head_rot;
    }
    // Player.tick: a different item in the main hand resets the attack strength ticker
    let main = hand::held(c, Hand::Main).clone();
    let matches = (main.is_empty() && c.interact.last_item_in_main_hand.is_empty()) || ItemStack::matches(&c.interact.last_item_in_main_hand, &main);
    if !matches {
        if !ItemStack::is_same_item(&c.interact.last_item_in_main_hand, &main) {
            c.interact.reset_attack_strength_ticker();
        }
        c.interact.last_item_in_main_hand = main;
    }
    c.interact.cooldowns.tick();
    items::updating_using_item(c);
}

/// `options.getCameraType().isFirstPerson() && player.isScoping()` (`MouseHandler.turnPlayer`):
/// `Player.isScoping()` = `isUsingItem() && getUseItem().is(Items.SPYGLASS)`; golem's camera is
/// always first person.
pub(crate) fn is_scoping(c: &Client) -> bool {
    is_using_item(c) && items::item_is(c, &c.interact.use_item, "minecraft:spyglass")
}

fn is_using_item(c: &Client) -> bool {
    c.play.as_ref().map(|pl| pl.player.is_using_item()).unwrap_or(false)
}

/// `LocalPlayer.swing(hand)`: `LivingEntity.swing` (animation only) + the packet.
pub(crate) fn swing(c: &mut Client, hand: Hand) {
    match c.v {
        // 26.3: ServerboundSwingPacket is gone; see `punch`.
        Version::V26_3 => swing_26_3(c, hand),
        _ => c.send(Serverbound::Play(SP::Swing(sb::Swing { hand: hand.proto() }))),
    }
}

/// 26.3 `LivingEntity.swing(hand, animation, false)`: LocalPlayer no longer overrides it, so a
/// swing sends nothing (attacks send `ServerboundPunchPacket` themselves, see `start_attack`).
fn swing_26_3(_c: &mut Client, _hand: Hand) {}

/// `Minecraft.handleKeybinds()`
fn handle_keybinds(c: &mut Client) {
    // keyTogglePerspective, keySmoothCamera, gui.handleKeybinds() (chat/command/social keys,
    // owned by the chat module), keyToggleSpectatorShaderEffects: no gameplay state here.
    while c.interact.keys.consume_click(Key::TogglePerspective) {}
    while c.interact.keys.consume_click(Key::SmoothCamera) {}
    // gui.handleKeybinds(): the chat and command keys open the chat screen.
    crate::chat::handle_keybinds(c);
    while c.interact.keys.consume_click(Key::ToggleSpectatorShaderEffects) {}

    let (spectator, infinite) = match c.play.as_ref() {
        Some(pl) => (pl.player.is_spectator(), pl.player.abilities().instabuild),
        None => return,
    };
    for i in 0..9 {
        let save_pressed = c.interact.keys.is_down(Key::SaveToolbarActivator);
        let load_pressed = c.interact.keys.is_down(Key::LoadToolbarActivator);
        if c.interact.keys.consume_click(Key::hotbar(i)) {
            if spectator {
                // gui.hud.getSpectatorGui().onHotbarSelected(i): spectator menu, TODO
            } else if !infinite || c.interact.screen_open || !load_pressed && !save_pressed {
                crate::interact::hand::set_selected_slot(c, i as i32);
            } else {
                // CreativeModeInventoryScreen.handleHotbarLoadOrSave: saved toolbars, inventory module
            }
        }
    }

    while c.interact.keys.consume_click(Key::Inventory) {
        // gameMode.isServerControlledInventory() ? player.sendOpenInventory() : setScreen(new InventoryScreen)
        open_inventory(c);
    }

    while c.interact.keys.consume_click(Key::QuickActions) {}

    while c.interact.keys.consume_click(Key::SwapOffhand) {
        if !spectator {
            gamemode::send_player_action(c, PlayerActionKind::SwapItemWithOffhand, BlockPos::ZERO, Direction::Down);
        }
    }

    while c.interact.keys.consume_click(Key::Drop) {
        if c.v >= Version::V26_3 {
            // 26.3: gameMode.dropItem(player, hasControlDown())
            if !spectator {
                let all = c.interact.keys.has_control_down();
                gamemode::drop_item(c, all);
            }
        } else if !spectator && player_drop(c, c.interact.keys.has_control_down()) {
            swing(c, Hand::Main);
        }
    }

    let mut instant_attack = false;
    if is_using_item(c) {
        if !c.interact.keys.is_down(Key::Use) {
            gamemode::release_using_item(c);
        }
        while c.interact.keys.consume_click(Key::Attack) {}
        while c.interact.keys.consume_click(Key::Use) {}
        while c.interact.keys.consume_click(Key::PickItem) {}
    } else {
        while c.interact.keys.consume_click(Key::Attack) {
            instant_attack |= start_attack(c);
        }
        while c.interact.keys.consume_click(Key::Use) {
            start_use_item(c);
        }
        while c.interact.keys.consume_click(Key::PickItem) {
            pick_block_or_entity(c);
        }
        if spectator {
            while c.interact.keys.consume_click(Key::SpectatorHotbar) {}
        }
    }

    if c.interact.keys.is_down(Key::Use) && c.interact.right_click_delay == 0 && !is_using_item(c) {
        start_use_item(c);
    }

    let down = !c.interact.screen_open && !instant_attack && c.interact.keys.is_down(Key::Attack) && c.interact.mouse_grabbed;
    continue_attack(c, down);
}

/// The inventory key: `player.sendOpenInventory()` when riding something with its own inventory
/// screen, otherwise `gui.setScreen(new InventoryScreen(player))`.
/// SEAM (inventory.rs): the screen itself belongs to the inventory module; opening it releases
/// all keys, which is what the rest of this tick's `handleKeybinds` sees.
fn open_inventory(c: &mut Client) {
    crate::inventory::open_inventory_key(c);
}

/// `LocalPlayer.drop(all)`
fn player_drop(c: &mut Client, all: bool) -> bool {
    let action = if all { PlayerActionKind::DropAllItems } else { PlayerActionKind::DropItem };
    let prediction = crate::interact::hand::remove_from_selected(c, all);
    gamemode::send_player_action(c, action, BlockPos::ZERO, Direction::Down);
    !prediction.is_empty()
}

/// `Minecraft.pickBlockOrEntity()`
fn pick_block_or_entity(c: &mut Client) {
    let include_data = c.interact.keys.has_control_down();
    match c.interact.hit {
        Some(Hit::Block { pos, .. }) => c.send(Serverbound::Play(SP::PickItemFromBlock(sb::PickItemFromBlock { pos: golem_proto::BlockPos { x: pos.x, y: pos.y, z: pos.z }, include_data }))),
        Some(Hit::Entity { id, .. }) => c.send(Serverbound::Play(SP::PickItemFromEntity(sb::PickItemFromEntity { id, include_data }))),
        _ => {}
    }
}

fn block_at(c: &Client, pos: BlockPos) -> u16 {
    c.play.as_ref().map(|pl| pl.level.get(pos.x, pos.y, pos.z)).unwrap_or(0)
}

/// `Minecraft.continueAttack(down)`
fn continue_attack(c: &mut Client, down: bool) {
    if !down {
        c.interact.miss_time = 0;
    }
    if c.interact.miss_time <= 0 && !is_using_item(c) {
        let v = c.v;
        if !crate::interact::hand::main_hand(c).has(Kind::PiercingWeapon, v) {
            match c.interact.hit {
                Some(Hit::Block { pos, direction, .. }) if down => {
                    let t = world::Table::get(v);
                    if !t.is_air(block_at(c, pos)) && gamemode::continue_destroy_block(c, pos, direction) {
                        // level.addBreakingBlockEffect: particles
                        swing(c, Hand::Main);
                        if v >= Version::V26_3 {
                            c.send(Serverbound::Play(SP::Punch(sb::Punch {})));
                        }
                    }
                }
                _ => gamemode::stop_destroy_block(c),
            }
        }
    }
}

/// `Player.cannotAttackWithItem(stack, tolerance)`
fn cannot_attack_with_item(c: &Client, stack: &ItemStack, tolerance: i32) -> bool {
    let required_strength = match stack.get(Kind::MinimumAttackCharge, c.v) {
        Some(Value::Float(f)) => *f,
        _ => 0.0,
    };
    let optimistic_strength = (c.interact.attack_strength_ticker + tolerance) as f32 / current_item_attack_strength_delay(c);
    required_strength > 0.0 && optimistic_strength < required_strength
}

/// `Minecraft.startAttack()`
fn start_attack(c: &mut Client) -> bool {
    if c.interact.miss_time > 0 {
        return false;
    }
    let Some(hit) = c.interact.hit else { return false };
    if c.interact.hands_busy {
        return false;
    }
    let Some(pl) = c.play.as_ref() else { return false };
    let game_type = pl.player.game_mode();
    if game_type == GameType::Spectator {
        match hit {
            Hit::Entity { id, .. } => gamemode::spectator_action(c, Some(id)),
            _ => gamemode::spectator_action(c, None),
        }
        return true;
    }
    let held_item = crate::interact::hand::main_hand(c).clone();
    // heldItem.isItemEnabled(enabledFeatures): vanilla feature set
    if cannot_attack_with_item(c, &held_item, 0) {
        return false;
    }
    let mut end_attack = false;
    if held_item.has(Kind::PiercingWeapon, c.v) {
        // 26.3: piercingAttack(attackAnimation, weapon) swings inside (no packet either way)
        gamemode::piercing_attack(c);
        swing(c, Hand::Main);
        return true;
    }
    // gameMode.hasMissTime()
    let has_miss_time = game_type != GameType::Creative;
    let mut miss = false;
    match hit {
        Hit::Entity { id, .. } => {
            // heldItem.get(ATTACK_RANGE) == null || customItemRange.isInRange(player, location)
            gamemode::attack(c, id);
        }
        Hit::Block { pos, direction, .. } => {
            let t = world::Table::get(c.v);
            if !t.is_air(block_at(c, pos)) {
                gamemode::start_destroy_block(c, pos, direction);
                if t.is_air(block_at(c, pos)) {
                    end_attack = true;
                }
            } else {
                miss = true;
            }
        }
        Hit::Miss { .. } => miss = true,
    }
    if miss {
        if has_miss_time {
            c.interact.miss_time = 10;
        }
        c.interact.reset_attack_strength_ticker();
    }
    swing(c, Hand::Main);
    if c.v >= Version::V26_3 {
        // player.connection.send(ServerboundPunchPacket.INSTANCE)
        c.send(Serverbound::Play(SP::Punch(sb::Punch {})));
    }
    end_attack
}

/// `Minecraft.startUseItem()`
fn start_use_item(c: &mut Client) {
    if c.interact.gm.is_destroying {
        return;
    }
    c.interact.right_click_delay = 4;
    if c.interact.hands_busy {
        return;
    }
    for hand in Hand::VALUES {
        let held_item = crate::interact::hand::held(c, hand).clone();
        // heldItem.isItemEnabled(enabledFeatures): vanilla feature set
        match c.interact.hit {
            Some(Hit::Entity { id, location }) => {
                let (Some(pos), Some(bb)) = (entity::position(c, id), c.entities.bounding_box(id)) else { return };
                let Some(pl) = c.play.as_mut() else { return };
                // if (!level.getWorldBorder().isWithinBounds(entity.blockPosition())) return;
                if !pl.border.is_within_bounds(pos.x.floor(), pos.z.floor(), 0.0) {
                    return;
                }
                // player.isWithinEntityInteractionRange(entity, 0.0):
                // aabb.distanceToSqr(eyePosition) < entityInteractionRange^2 (else fall through to useItem)
                let range = pl.player.get_attribute_value(golem_sim::Attribute::EntityInteractionRange);
                let in_range = bb.distance_to_sqr(pl.player.get_eye_position()) < range * range;
                if in_range {
                    let r = gamemode::interact(c, id, location, hand);
                    if let IResult::Success { swing: s, .. } = r {
                        if s == Swing::Client {
                            swing(c, hand);
                        }
                        return;
                    }
                }
            }
            Some(Hit::Block { pos, direction, location, inside }) => {
                let use_result = gamemode::use_item_on(c, hand, pos, direction, location, inside);
                match use_result {
                    IResult::Success { swing: s, .. } => {
                        if s == Swing::Client {
                            swing(c, hand);
                        }
                        return;
                    }
                    IResult::Fail => return,
                    _ => {}
                }
            }
            _ => {}
        }
        if !held_item.is_empty() {
            if let IResult::Success { swing: s, .. } = gamemode::use_item(c, hand) {
                if s == Swing::Client {
                    swing(c, hand);
                }
                return;
            }
        }
    }
}
