//! Chat and commands: `ClientPacketListener.sendChat` / `sendCommand` / `sendUnattendedCommand`,
//! the secure-chat bookkeeping behind them (`golem_auth::chat::ChatClient`), the server's command
//! tree, and the chat screen (`screen.rs`) with its completion requests.
//!
//! See crates/client/ARCHITECTURE.md for the hook contract.

pub mod screen;

use crate::client::{Client, NetEvent};
use crate::input::InputEvent;
use golem_auth::args::{argument_for, Props};
use golem_auth::chat::{self as ac, ChatClient, CommandPacket, FilterMask, InboundPlayerChat, ReceiveContext, RemoteChatSessionData};
use golem_auth::command::{CommandCheck, CommandTree, Env, NodeKind, PacketNode, ParseSource, Suggestion, Suggestions};
use golem_auth::keys::{ProfileKeyPair, ProfilePublicKeyData, ServicesKeySet};
use golem_auth::util::Instant;
use golem_proto::cb::commands::{self as pc, ParserProps};
use golem_proto::cb::play::player_info_action as pia;
use golem_proto::cb::CbPlayPacket as CP;
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::types as pt;
use golem_proto::Serverbound;
use screen::{ChatScreen, Ctx, Effects};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// `ChatComponent.ChatMethod`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatMethod {
    Message,
    Command,
}

/// What the chat screen handed to `handleChatInput` on Enter (after normalisation): the tape
/// records the same call as an `Input::Chat` / `Input::Command`, so a replay can compare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted {
    Chat(String),
    Command(String),
}

/// A line for whoever watches the chat (`ChatListener`): what arrived and whether it was shown.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    Player { sender: u128, content: String, shown: bool, validation_error: bool },
    /// `sendUnattendedCommand` did not send: vanilla opens a confirmation screen.
    UnattendedCommandNeedsConfirmation { command: String, check: CommandCheck },
}

struct PlayerEntry {
    name: String,
}

/// This subsystem's state, stored in `Client::chat`.
pub struct State {
    /// The play-phase chat state (`ClientPacketListener` fields); `None` outside play.
    client: Option<ChatClient>,
    /// Shared by every connection that received the same commands packet (see [`intern_tree`]).
    commands: Arc<SharedTree>,
    /// `Services.servicesKeySet()`; empty until the driver supplies it.
    services_keys: ServicesKeySet,
    /// `keyPairFuture`: `Some(result)` once the driver answered `NetEvent::PrepareKeyPair`.
    key_pair_future: Option<Option<ProfileKeyPair>>,
    key_pair_requested: bool,
    /// The local player's permission level (entity events 24..=28), 0 until told.
    permission_level: u8,
    players: HashMap<u128, PlayerEntry>,
    custom_completions: Vec<String>,
    levels: Vec<String>,
    /// `scoreboard().getTeamNames()` (the listener's scoreboard, from `set_player_team`).
    teams: Vec<String>,
    /// `ChatComponent.recentChat` (survives reconfiguration and reconnects within a session).
    pub recent_chat: VecDeque<String>,
    /// `ChatComponent.latestDraft`.
    draft: Option<(String, ChatMethod)>,
    screen: Option<ChatScreen>,
    /// The open chat screen is an `InBedChatScreen` (opened by `Gui.tick` while sleeping).
    pub(crate) in_bed: bool,
    screen_serial: u64,
    /// `ClientSuggestionProvider.pendingSuggestionsId`.
    pending_suggestions_id: i32,
    /// The future of the latest request: (token, screen it belongs to).
    pending_future: Option<(u64, u64)>,
    next_token: u64,
    last_submit: Option<Submitted>,
    /// `Instant.now()` minus the monotonic clock, in milliseconds.
    wall_offset_millis: i64,
    /// Options: "Command Suggestions" (default on), "Save chat drafts" (default off),
    /// "Only Show Secure Chat" (default off).
    pub auto_suggestions: bool,
    pub save_chat_drafts: bool,
    pub only_show_secure_chat: bool,
    pub events: Vec<ChatEvent>,
    /// Completion lists skipped because the argument type's suggestions are not ported.
    pub unknown_suggestions: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            client: None,
            commands: empty_tree(),
            services_keys: ServicesKeySet::empty(),
            key_pair_future: None,
            key_pair_requested: false,
            permission_level: 0,
            players: HashMap::new(),
            custom_completions: Vec::new(),
            levels: Vec::new(),
            teams: Vec::new(),
            recent_chat: VecDeque::new(),
            draft: None,
            screen: None,
            in_bed: false,
            screen_serial: 0,
            pending_suggestions_id: -1,
            pending_future: None,
            next_token: 0,
            last_submit: None,
            wall_offset_millis: 0,
            auto_suggestions: true,
            save_chat_drafts: false,
            only_show_secure_chat: false,
            events: Vec::new(),
            unknown_suggestions: 0,
        }
    }
}

impl State {
    /// Is the chat screen open, and what is in its box?
    pub fn screen_text(&self) -> Option<String> {
        self.screen.as_ref().map(|s| s.value())
    }
    /// Is the completion popup showing, and with what?
    pub fn visible_suggestions(&self) -> Option<Vec<String>> {
        self.screen.as_ref().and_then(|s| s.suggestions.as_ref()).map(|l| l.list.iter().map(|x| x.text.clone()).collect())
    }
    /// The last Enter in the chat screen (taken once).
    pub fn take_screen_submission(&mut self) -> Option<Submitted> {
        self.last_submit.take()
    }
    pub fn has_chat_session(&self) -> bool {
        self.client.as_ref().is_some_and(|c| c.has_chat_session())
    }
    pub fn enforces_secure_chat(&self) -> bool {
        self.client.as_ref().is_some_and(|c| c.enforces_secure_chat())
    }
    pub fn permission_level(&self) -> u8 {
        self.permission_level
    }
    /// The Mojang services keys (`GET /publickeys`), fetched by the driver at startup.
    pub fn set_services_keys(&mut self, keys: ServicesKeySet) {
        self.services_keys = keys;
    }
    /// The driver's answer to [`NetEvent::PrepareKeyPair`] (`None`: no key pair available, e.g.
    /// the fetch failed). Applied by the next tick, as vanilla polls `keyPairFuture` there.
    pub fn key_pair_ready(&mut self, pair: Option<ProfileKeyPair>) {
        self.key_pair_future = Some(pair);
    }
}

impl Client {
    /// Tell the client what `Instant.now()` is (epoch milliseconds) at the current
    /// `set_time_nanos` time. Chat timestamps and message expiry use it.
    pub fn set_wall_clock_millis(&mut self, epoch_millis: i64) {
        self.chat.wall_offset_millis = epoch_millis - self.now_millis();
    }
    /// `ClientPacketListener.prepareKeyPair()`: the driver calls this when its
    /// `ProfileKeyPairManager` says a refresh is due (`chat.has_chat_session()` and
    /// `should_refresh_key_pair`); the login path calls it itself.
    pub fn prepare_key_pair(&mut self) {
        self.chat.key_pair_future = None;
        self.chat.key_pair_requested = true;
        self.net_events.push(NetEvent::PrepareKeyPair);
    }
}

fn now(c: &Client) -> Instant {
    Instant::from_millis(c.now_millis() + c.chat.wall_offset_millis)
}

// ───────────────────────────── the command source ─────────────────────────────

/// `ClientSuggestionProvider` + the client's registries.
pub(crate) struct ChatEnv<'a> {
    c: &'a Client,
}

fn short(key: &str) -> &str {
    key.strip_prefix("minecraft:").unwrap_or(key)
}

impl Env for ChatEnv<'_> {
    fn all_teams(&self) -> Vec<String> {
        self.c.chat.teams.clone()
    }
    fn block_has_entity(&self, block: &str) -> bool {
        let d = golem::data::get(self.c.v);
        d.default_state(block).is_some_and(|s| d.state(s).flags.has_block_entity())
    }
    fn registry_tag_elements(&self, key: &str, tag: &str) -> Vec<String> {
        let names = self.registry_elements(key);
        self.c.tags.ids(self.c.v, key, tag).into_iter().filter_map(|i| names.get(i as usize).cloned()).collect()
    }
    fn has_registry(&self, key: &str) -> bool {
        self.c.registries.has(key) || golem::data::get(self.c.v).registry(short(key)).is_some()
    }
    fn registry_contains(&self, key: &str, id: &str) -> bool {
        match self.c.registries.elements(key) {
            Some(e) => e.iter().any(|x| x == id),
            None => golem::data::get(self.c.v).registry_id(short(key), id).is_some(),
        }
    }
    fn registry_has_tag(&self, key: &str, tag: &str) -> bool {
        self.c.tags.has_tag(self.c.v, key, tag)
    }
    fn registry_elements(&self, key: &str) -> Vec<String> {
        match self.c.registries.elements(key) {
            Some(e) => e.to_vec(),
            None => golem::data::get(self.c.v).registry(short(key)).map(|r| r.names().iter().map(|s| s.to_string()).collect()).unwrap_or_default(),
        }
    }
    fn registry_tags(&self, key: &str) -> Vec<String> {
        self.c.tags.tag_names(self.c.v, key)
    }
    fn online_player_names(&self) -> Vec<String> {
        self.c.chat.players.values().map(|p| p.name.clone()).collect()
    }
    fn custom_tab_suggestions(&self) -> Vec<String> {
        let mut v = self.online_player_names();
        for s in &self.c.chat.custom_completions {
            if !v.contains(s) {
                v.push(s.clone());
            }
        }
        v
    }
    fn levels(&self) -> Vec<String> {
        self.c.chat.levels.clone()
    }
    fn summonable_entities(&self) -> Vec<String> {
        let d = golem::data::get(self.c.v);
        let reg = d.entity_type_registry();
        d.entity_types().iter().enumerate().filter(|(_, e)| e.can_summon()).filter_map(|(i, _)| reg.name_of(i as u32)).map(|s| s.to_string()).collect()
    }
    fn available_sounds(&self) -> Vec<String> {
        // SoundManager.getAvailableSounds(): the sound events of the loaded resource packs. The
        // vanilla pack defines one per registered sound event.
        self.registry_elements("minecraft:sound_event")
    }
    fn legacy_selector_options(&self) -> bool {
        self.c.v == golem_proto::Version::V26_1
    }
    fn block_properties(&self, block: &str) -> Vec<(String, Vec<String>)> {
        let d = golem::data::get(self.c.v);
        match d.block_by_name(block) {
            Some(b) => d.block_props(b).iter().map(|p| (p.name.to_string(), d.prop_values(p).iter().map(|v| v.to_string()).collect())).collect(),
            None => Vec::new(),
        }
    }
}

/// `ClientPacketListener.suggestionsProvider`: restricted nodes allowed, selectors with
/// `Permissions.COMMANDS_ENTITY_SELECTORS` (permission level 2, gamemasters).
fn source<'a>(env: &'a ChatEnv<'a>) -> ParseSource<'a> {
    ParseSource { allows_restricted: true, allow_selectors: env.c.chat.permission_level >= 2, env }
}

/// A built command tree with the packet it came from (to tell identical packets apart exactly).
/// Immutable after construction.
pub(crate) struct SharedTree {
    packet: Option<pc::Commands>,
    pub(crate) tree: CommandTree,
}

fn empty_tree() -> Arc<SharedTree> {
    static EMPTY: OnceLock<Arc<SharedTree>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::new(SharedTree { packet: None, tree: CommandTree::empty() })).clone()
}

/// Content hash of a commands packet (cheap compared with building the tree).
fn hash_packet(p: &pc::Commands) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.root_index.hash(&mut h);
    p.nodes.len().hash(&mut h);
    for n in &p.nodes {
        n.flags.hash(&mut h);
        n.children.hash(&mut h);
        n.redirect.hash(&mut h);
        match &n.kind {
            pc::NodeKind::Root => 0u8.hash(&mut h),
            pc::NodeKind::Literal(l) => {
                1u8.hash(&mut h);
                l.hash(&mut h);
            }
            pc::NodeKind::Argument { name, parser_id, suggestions, .. } => {
                // props are left to the equality check
                2u8.hash(&mut h);
                name.hash(&mut h);
                parser_id.hash(&mut h);
                suggestions.hash(&mut h);
            }
        }
    }
    h.finish()
}

/// `ClientboundCommandsPacket.getRoot(...)`, interned: a server sends its players much the same
/// tree and a built tree is large (~650 kB), so connections in this process that receive an
/// identical packet share one immutable copy. An entry goes away with its last user.
fn intern_tree(p: &pc::Commands) -> Option<Arc<SharedTree>> {
    static TREES: OnceLock<Mutex<HashMap<u64, Vec<Weak<SharedTree>>>>> = OnceLock::new();
    let key = hash_packet(p);
    let trees = TREES.get_or_init(Default::default);
    {
        let map = trees.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(found) = map.get(&key).into_iter().flatten().filter_map(Weak::upgrade).find(|t| t.packet.as_ref() == Some(p)) {
            return Some(found);
        }
    }
    // Built outside the lock: two threads racing on a new tree may both build it; both are valid.
    let shared = Arc::new(SharedTree { packet: Some(p.clone()), tree: build_tree(p)? });
    let mut map = trees.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, v| {
        v.retain(|w| w.strong_count() > 0);
        !v.is_empty()
    });
    map.entry(key).or_default().push(Arc::downgrade(&shared));
    Some(shared)
}

/// `ClientboundCommandsPacket.getRoot(...)`.
fn build_tree(p: &pc::Commands) -> Option<CommandTree> {
    let mut nodes = Vec::with_capacity(p.nodes.len());
    for n in &p.nodes {
        let kind = match &n.kind {
            pc::NodeKind::Root => NodeKind::Root,
            pc::NodeKind::Literal(s) => NodeKind::Literal(s.clone()),
            pc::NodeKind::Argument { name, parser, props, suggestions, .. } => {
                let props = match props {
                    ParserProps::None => Props::None,
                    ParserProps::Float { min, max } => Props::Float { min: *min, max: *max },
                    ParserProps::Double { min, max } => Props::Double { min: *min, max: *max },
                    ParserProps::Integer { min, max } => Props::Integer { min: *min, max: *max },
                    ParserProps::Long { min, max } => Props::Long { min: *min, max: *max },
                    ParserProps::String(k) => Props::String(*k),
                    ParserProps::Entity(f) => Props::Entity(*f),
                    ParserProps::ScoreHolder(f) => Props::ScoreHolder(*f),
                    ParserProps::Time(t) => Props::Time(*t),
                    ParserProps::Registry(r) => Props::Registry(r.clone()),
                };
                // Identifier.parse normalises `ask_server` to `minecraft:ask_server`.
                let suggestions = suggestions.as_ref().map(|s| golem_auth::args::parse_identifier(s).unwrap_or_else(|| s.clone()));
                NodeKind::Argument { name: name.clone(), parser: argument_for(parser, &props)?, suggestions }
            }
        };
        nodes.push(PacketNode {
            kind,
            executable: n.executable(),
            restricted: n.restricted(),
            children: n.children.iter().map(|&c| c as usize).collect(),
            redirect: n.redirect.map(|r| r as usize),
        });
    }
    CommandTree::from_packet(nodes, p.root_index as usize).ok()
}

// ───────────────────────────── sending ─────────────────────────────

fn proto_sig(s: &ac::MessageSignature) -> pt::MessageSignature {
    pt::MessageSignature(Box::new(s.0))
}
fn proto_update(u: &ac::LastSeenUpdate) -> pt::LastSeenUpdate {
    pt::LastSeenUpdate { offset: u.offset, acknowledged: u.acknowledged, checksum: u.checksum }
}

/// `ClientPacketListener.sendChat(content)`.
pub(crate) fn send_chat(c: &mut Client, content: &str) {
    let t = now(c);
    let Some(chat) = &mut c.chat.client else { return };
    let p = chat.sign_chat(content, t, ac::random_salt());
    c.send(Serverbound::Play(SP::Chat(sb::Chat { message: p.message, timestamp: p.timestamp_millis, salt: p.salt, signature: p.signature.as_ref().map(proto_sig), last_seen: proto_update(&p.last_seen) })));
}

/// `ClientPacketListener.sendCommand(command)` (no leading slash).
pub(crate) fn send_command(c: &mut Client, command: &str) {
    let t = now(c);
    let parsed = {
        let env = ChatEnv { c };
        c.chat.commands.tree.parse(command, &source(&env))
    };
    let Some(chat) = &mut c.chat.client else { return };
    match chat.sign_command_with(command, &parsed.signable_arguments, t, ac::random_salt()) {
        Ok(CommandPacket::Unsigned { command }) => c.send(Serverbound::Play(SP::ChatCommand(sb::ChatCommand { command }))),
        Ok(CommandPacket::Signed(s)) => c.send(Serverbound::Play(SP::ChatCommandSigned(sb::ChatCommandSigned {
            command: s.command,
            timestamp: s.timestamp_millis,
            salt: s.salt,
            argument_signatures: s.argument_signatures.iter().map(|(name, sig)| pt::ArgumentSignature { name: name.clone(), signature: proto_sig(sig) }).collect(),
            last_seen: proto_update(&s.last_seen),
        }))),
        // Vanilla throws while encoding (more than 8 signed arguments): the connection dies.
        Err(e) => c.net_events.push(NetEvent::Disconnected(e.to_string())),
    }
}

/// `ClientPacketListener.sendUnattendedCommand(command, screenAfterCommand)`.
pub(crate) fn send_unattended_command(c: &mut Client, command: &str) {
    let check = {
        let env = ChatEnv { c };
        c.chat.commands.tree.verify_command(command, &source(&env))
    };
    if check == CommandCheck::NoIssues {
        c.send(Serverbound::Play(SP::ChatCommand(sb::ChatCommand { command: command.to_owned() })));
    } else {
        c.chat.events.push(ChatEvent::UnattendedCommandNeedsConfirmation { command: command.to_owned(), check });
    }
}

/// `ChatScreen.handleChatInput(msg, addToRecent)`.
fn handle_chat_input(c: &mut Client, msg: &str, add_to_recent: bool) -> Option<Submitted> {
    let msg = ac::normalize_chat_message(msg);
    if msg.is_empty() {
        return None;
    }
    if add_to_recent {
        // ChatComponent.addRecentChat
        if c.chat.recent_chat.back() != Some(&msg) {
            if c.chat.recent_chat.len() >= 100 {
                c.chat.recent_chat.pop_front();
            }
            c.chat.recent_chat.push_back(msg.clone());
        }
    }
    Some(match msg.strip_prefix('/') {
        Some(cmd) => {
            send_command(c, cmd);
            Submitted::Command(cmd.to_owned())
        }
        None => {
            send_chat(c, &msg);
            Submitted::Chat(msg)
        }
    })
}

// ───────────────────────────── the chat screen ─────────────────────────────

/// Run `f` on the open chat screen with everything `CommandSuggestions` reads, then perform
/// what it asks for.
fn with_screen(c: &mut Client, f: impl FnOnce(&mut ChatScreen, &mut Ctx<'_>) -> Effects) {
    let Some(mut scr) = c.chat.screen.take() else { return };
    let serial = c.chat.screen_serial;
    let recent: Vec<String> = c.chat.recent_chat.iter().cloned().collect();
    let tree = c.chat.commands.clone();
    let mut asked: Vec<u64> = Vec::new();
    let mut next = c.chat.next_token;
    let fx = {
        let env = ChatEnv { c };
        let mut next_token = || {
            next += 1;
            asked.push(next);
            next
        };
        let mut ctx = Ctx { tree: &tree.tree, source: source(&env), recent: &recent, next_token: &mut next_token, auto_suggestions: c.chat.auto_suggestions };
        f(&mut scr, &mut ctx)
    };
    c.chat.next_token = next;
    c.chat.unknown_suggestions += std::mem::take(&mut scr.unknown_suggestions);
    c.chat.screen = Some(scr);
    apply(c, fx, &asked, serial);
}

fn apply(c: &mut Client, fx: Effects, asked: &[u64], serial: u64) {
    for (text, token) in fx.ask_server.iter().zip(asked) {
        // ClientSuggestionProvider.customSuggestion
        c.chat.pending_suggestions_id += 1;
        c.chat.pending_future = Some((*token, serial));
        let id = c.chat.pending_suggestions_id;
        c.send(Serverbound::Play(SP::CommandSuggestion(sb::CommandSuggestion { id, command: text.clone() })));
    }
    if let Some(text) = fx.submit {
        c.chat.last_submit = handle_chat_input(c, &text, true);
        // exitReason = DONE
        close_screen(c, true, true);
    } else if fx.close && c.chat.in_bed {
        // InBedChatScreen.onClose(): sendWakeUp(); the screen stays until the player wakes
        if let Some(scr) = c.chat.screen.as_mut() {
            scr.closed_intentionally = false;
        }
        send_wake_up(c);
    } else if fx.close {
        close_screen(c, true, true);
    }
}

/// `Gui.openChatScreen(method)` -> `ChatComponent.openScreen`.
pub(crate) fn open_chat_screen(c: &mut Client, method: ChatMethod) {
    if c.play.is_none() || c.chat.screen.is_some() {
        return;
    }
    // createScreen: a restorable draft wins over the method's prefix.
    let (initial, is_draft) = match &c.chat.draft {
        Some((text, m)) if method == ChatMethod::Message || *m == method => (text.clone(), true),
        _ => (if method == ChatMethod::Command { "/".to_owned() } else { String::new() }, false),
    };
    open_with(c, &initial, is_draft);
}

/// `Gui.tick`: `chat.openScreen(MESSAGE, InBedChatScreen::new)` while the player sleeps.
pub(crate) fn open_in_bed(c: &mut Client) {
    if c.play.is_none() || c.chat.screen.is_some() {
        return;
    }
    open_chat_screen(c, ChatMethod::Message);
    c.chat.in_bed = c.chat.screen.is_some();
}

/// `Gui.tick`: `InBedChatScreen.onPlayerWokeUp()` once the player no longer sleeps.
pub(crate) fn player_woke_up(c: &mut Client) {
    let Some(scr) = &c.chat.screen else { return };
    if !c.chat.in_bed {
        return;
    }
    let (text, is_draft) = (scr.value(), scr.is_draft);
    if !is_draft && !text.is_empty() {
        // exitReason = DONE; setScreen(new ChatScreen(text, false))
        close_screen(c, true, false);
        open_with(c, &text, false);
    } else {
        // exitReason = INTERRUPTED; setScreen(null)
        close_screen(c, false, true);
    }
}

/// `InBedChatScreen.sendWakeUp()`: `ServerboundPlayerCommandPacket(STOP_SLEEPING)`.
fn send_wake_up(c: &mut Client) {
    let Some(id) = c.play.as_ref().map(|pl| pl.player_id) else { return };
    c.send(Serverbound::Play(SP::PlayerCommand(sb::PlayerCommand { id, action: sb::PlayerCommandAction::StopSleeping, data: 0 })));
}

/// `new ChatScreen(initial, isDraft)` (+ `init`) becomes the screen.
fn open_with(c: &mut Client, initial: &str, is_draft: bool) {
    let initial = initial.to_owned();
    c.chat.screen_serial += 1;
    let serial = c.chat.screen_serial;
    let recent: Vec<String> = c.chat.recent_chat.iter().cloned().collect();
    let tree = c.chat.commands.clone();
    let mut asked: Vec<u64> = Vec::new();
    let mut next = c.chat.next_token;
    let (scr, fx) = {
        let env = ChatEnv { c };
        let mut next_token = || {
            next += 1;
            asked.push(next);
            next
        };
        let mut ctx = Ctx { tree: &tree.tree, source: source(&env), recent: &recent, next_token: &mut next_token, auto_suggestions: c.chat.auto_suggestions };
        ChatScreen::open(&initial, is_draft, &mut ctx)
    };
    c.chat.next_token = next;
    c.chat.screen = Some(scr);
    crate::interact::set_screen(c, true);
    apply(c, fx, &asked, serial);
}

/// `ChatScreen.removed()`. `discard_draft` = `shouldDiscardDraft()`.
fn close_screen(c: &mut Client, discard_draft: bool, tell_input: bool) {
    let Some(scr) = c.chat.screen.take() else { return };
    c.chat.in_bed = false;
    let text = scr.value();
    let blank = text.encode_utf16().all(golem_auth::command::StringReader::is_whitespace);
    if discard_draft && !c.chat.save_chat_drafts || blank {
        c.chat.draft = None;
    } else if !scr.is_draft {
        let method = if text.starts_with('/') { ChatMethod::Command } else { ChatMethod::Message };
        c.chat.draft = Some((text, method));
    }
    if tell_input {
        crate::interact::set_screen(c, false);
    }
}

/// `Gui.handleKeybinds()`: the chat and command keys. Called from `Minecraft.handleKeybinds`
/// (crate::interact) at the place vanilla calls `gui.handleKeybinds()`.
pub(crate) fn handle_keybinds(c: &mut Client) {
    use crate::interact::keys::Key;
    while c.interact.keys.consume_click(Key::Chat) {
        open_chat_screen(c, ChatMethod::Message);
    }
    if !c.interact.screen_open && c.interact.keys.consume_click(Key::Command) {
        open_chat_screen(c, ChatMethod::Command);
    }
}

/// The platform layer's key numbering as `KeyEvent` sees it (GLFW key codes and modifier bits).
fn normalize_key(c: &Client, key: i32, mods: u32) -> (i32, u32) {
    if c.v < golem_proto::Version::V26_3 {
        return (key, mods);
    }
    // 26.3 runs on SDL: the tape holds scancodes and SDL modifier bits; `InputConstants`
    // translates them to the same key constants the screens compare against.
    use screen::key as k;
    let key = match key {
        40 => k::ENTER,
        88 => k::KP_ENTER,
        41 => k::ESCAPE,
        42 => k::BACKSPACE,
        43 => k::TAB,
        76 => k::DELETE,
        79 => k::RIGHT,
        80 => k::LEFT,
        81 => k::DOWN,
        82 => k::UP,
        75 => k::PAGE_UP,
        78 => k::PAGE_DOWN,
        74 => k::HOME,
        77 => k::END,
        4 => k::A,
        6 => 67,
        25 => 86,
        27 => k::X,
        _ => -1,
    };
    let mut m = 0;
    if mods & 0x3 != 0 {
        m |= k::SHIFT;
    }
    if mods & 0xc0 != 0 {
        m |= k::CONTROL;
    }
    if mods & 0x300 != 0 {
        m |= k::ALT;
    }
    (key, m)
}

/// Called for every input event. Return true if this subsystem consumed it.
pub(crate) fn on_input(c: &mut Client, ev: &InputEvent) -> bool {
    match ev {
        InputEvent::Chat(text) => {
            send_chat(c, text);
            true
        }
        InputEvent::Command(cmd) => {
            send_command(c, cmd);
            true
        }
        InputEvent::UnattendedCommand(cmd) => {
            send_unattended_command(c, cmd);
            true
        }
        InputEvent::Key { action, key, mods, .. } if c.chat.screen.is_some() => {
            if *action != 0 {
                let (k, m) = normalize_key(c, *key, *mods);
                with_screen(c, |s, ctx| s.key_pressed(k, m, ctx));
            }
            true
        }
        InputEvent::Char { codepoint } if c.chat.screen.is_some() => {
            let cp = *codepoint;
            with_screen(c, |s, ctx| s.char_typed(cp, ctx));
            true
        }
        // The server resource pack prompt was answered (crate::session; the screen itself is
        // tracked from the tape's Screen records like every other screen).
        InputEvent::Gui { name, ints, .. } if name == "packPrompt" => {
            c.answer_pack_prompt(ints.first().is_some_and(|&a| a != 0));
            true
        }
        // InBedChatScreen: the "Leave Bed" button (width / 2 - 100, height - 40, 200x20)
        InputEvent::MouseButton { action: 1, button, x, y, .. } if c.chat.in_bed && crate::inventory::screens::leave_bed_hit(c, *button, *x, *y) => {
            send_wake_up(c);
            true
        }
        // The chat screen swallows clicks and scrolling (chat scroll, clickable text).
        InputEvent::MouseButton { .. } | InputEvent::Scroll { .. } if c.chat.screen.is_some() => true,
        InputEvent::Screen { class, .. } => {
            // A recorded `Gui.setScreen`. Our own screen changes already happened at the same
            // point; anything else replacing the chat screen is `removed()` with INTERRUPTED.
            let is_chat = class.ends_with(".ChatScreen") || class.ends_with(".InBedChatScreen");
            if is_chat {
                if class.ends_with(".InBedChatScreen") {
                    open_in_bed(c);
                    c.chat.in_bed = c.chat.screen.is_some();
                } else if c.chat.screen.is_none() {
                    open_chat_screen(c, ChatMethod::Message);
                }
                true
            } else {
                if c.chat.screen.is_some() {
                    close_screen(c, false, false);
                }
                false
            }
        }
        _ => false,
    }
}

// ───────────────────────────── packets ─────────────────────────────

/// The play phase begins (`new ClientPacketListener`): fresh chat state for this listener.
pub(crate) fn on_enter_play(c: &mut Client) {
    c.chat.client = Some(ChatClient::new(c.v, c.profile_id, c.chat.services_keys.clone()));
    c.chat.commands = empty_tree();
    c.chat.players.clear();
    c.chat.custom_completions.clear();
    c.chat.teams.clear();
    c.chat.key_pair_future = None;
    c.chat.key_pair_requested = false;
    c.chat.pending_suggestions_id = -1;
    c.chat.pending_future = None;
    c.chat.permission_level = 0;
}

fn disconnect(c: &mut Client, why: ac::ChatDisconnect) {
    c.net_events.push(NetEvent::Disconnected(why.english().to_owned()));
}

/// Called for every play-phase clientbound packet, before the core handler.
pub(crate) fn on_packet(c: &mut Client, p: &CP) {
    match p {
        CP::Login(p) => {
            // handleLogin
            c.chat.levels = p.levels.iter().map(|l| l.to_string()).collect();
            let online = match &mut c.chat.client {
                Some(chat) => chat.on_login(p.online_mode, p.enforces_secure_chat),
                None => false,
            };
            if online {
                c.prepare_key_pair();
            }
        }
        CP::Commands(p) => match intern_tree(p) {
            Some(t) => c.chat.commands = t,
            None => {
                c.decode_errors += 1;
                c.last_decode_error = Some("commands: unknown argument type or malformed tree".into());
            }
        },
        CP::CommandSuggestions(p) => {
            // ClientSuggestionProvider.completeCustomSuggestions
            if p.id == c.chat.pending_suggestions_id {
                let fut = c.chat.pending_future.take();
                c.chat.pending_suggestions_id = -1;
                if let Some((token, serial)) = fut {
                    if c.chat.screen.is_some() && c.chat.screen_serial == serial {
                        // ClientboundCommandSuggestionsPacket.toSuggestions()
                        let (start, end) = (p.start as usize, (p.start + p.length) as usize);
                        let s = Suggestions { start, end, list: p.suggestions.iter().map(|x| Suggestion { start, end, text: x.text.clone(), int: None }).collect() };
                        let auto = c.chat.auto_suggestions;
                        if let Some(scr) = &mut c.chat.screen {
                            scr.server_suggestions(token, s, auto);
                        }
                    }
                }
            }
        }
        CP::CustomChatCompletions(p) => {
            use golem_proto::cb::play::ChatCompletionAction as A;
            let list = &mut c.chat.custom_completions;
            match p.action {
                A::Add => {
                    for e in &p.entries {
                        if !list.contains(e) {
                            list.push(e.clone());
                        }
                    }
                }
                A::Remove => list.retain(|e| !p.entries.contains(e)),
                A::Set => {
                    list.clear();
                    for e in &p.entries {
                        if !list.contains(e) {
                            list.push(e.clone());
                        }
                    }
                }
            }
        }
        CP::EntityEvent(p) => {
            // LocalPlayer.handleEntityEvent: 24..=28 set the permission level 0..=4.
            if (24..=28).contains(&p.event_id) && c.play.as_ref().is_some_and(|pl| pl.player_id == p.entity_id) {
                c.chat.permission_level = (p.event_id - 24) as u8;
            }
        }
        // handleSetPlayerTeamPacket: only the team names matter here (team completions).
        CP::SetPlayerTeam(p) => match p.method {
            0 => {
                if !c.chat.teams.contains(&p.name) {
                    c.chat.teams.push(p.name.clone());
                }
            }
            1 => c.chat.teams.retain(|t| *t != p.name),
            _ => {}
        },
        CP::PlayerInfoUpdate(p) => {
            let Some(chat) = &mut c.chat.client else { return };
            if p.actions & pia::ADD_PLAYER != 0 {
                for e in &p.entries {
                    if let Some((name, _)) = &e.profile {
                        chat.player_added(e.profile_id);
                        c.chat.players.entry(e.profile_id).or_insert(PlayerEntry { name: name.clone() });
                    }
                }
            }
            if p.actions & pia::INITIALIZE_CHAT != 0 {
                for e in &p.entries {
                    if let Some(session) = &e.chat_session {
                        let data = session.as_ref().map(|s| RemoteChatSessionData {
                            session_id: s.session_id,
                            public_key: ProfilePublicKeyData { expires_at: Instant::from_millis(s.expires_at), key_der: s.public_key.clone(), key_signature: s.key_signature.clone() },
                        });
                        chat.player_chat_session(e.profile_id, data.as_ref());
                    }
                }
            }
        }
        CP::PlayerInfoRemove(p) => {
            for id in &p.profile_ids {
                if let Some(chat) = &mut c.chat.client {
                    chat.player_removed(*id);
                }
                c.chat.players.remove(id);
            }
        }
        CP::PlayerChat(p) => {
            // handlePlayerChat + ChatListener (chat delay 0)
            let t = now(c);
            let only_secure = c.chat.only_show_secure_chat;
            let visibility_full = c.cfg.information.chat_visibility == pt::ChatVisibility::Full;
            let Some(chat) = &mut c.chat.client else { return };
            let packed = |s: &pt::PackedSignature| match s {
                pt::PackedSignature::Id(i) => ac::PackedSignature::Id(*i),
                pt::PackedSignature::Full(s) => ac::PackedSignature::Full(ac::MessageSignature(*s.0)),
            };
            let inbound = InboundPlayerChat {
                global_index: p.global_index,
                sender: p.sender,
                index: p.index,
                signature: p.signature.as_ref().map(|s| ac::MessageSignature(*s.0)),
                content: p.body.content.clone(),
                timestamp_millis: p.body.timestamp,
                salt: p.body.salt,
                last_seen: p.body.last_seen.iter().map(packed).collect(),
                unsigned_content: p.unsigned_content.as_ref().map(|t| format!("{t:?}").into_bytes()),
                filter_mask: match &p.filter_mask {
                    pt::FilterMask::PassThrough => FilterMask::PassThrough,
                    pt::FilterMask::FullyFiltered => FilterMask::FullyFiltered,
                    pt::FilterMask::PartiallyFiltered(w) => FilterMask::PartiallyFiltered(w.clone()),
                },
            };
            let ctx = ReceiveContext { only_show_secure_chat: only_secure, can_receive_player_messages: visibility_full, ..ReceiveContext::at(t) };
            match chat.on_player_chat(&inbound, &ctx) {
                Ok(r) => {
                    c.chat.events.push(ChatEvent::Player {
                        sender: p.sender,
                        content: p.body.content.clone(),
                        shown: r.disposition == ac::ChatDisposition::Shown,
                        validation_error: r.disposition == ac::ChatDisposition::ValidationError,
                    });
                    if let Some(offset) = r.ack {
                        c.send(Serverbound::Play(SP::ChatAck(sb::ChatAck { offset })));
                    }
                }
                Err(why) => disconnect(c, why),
            }
        }
        CP::DeleteChat(p) => {
            let packed = match &p.message_signature {
                pt::PackedSignature::Id(i) => ac::PackedSignature::Id(*i),
                pt::PackedSignature::Full(s) => ac::PackedSignature::Full(ac::MessageSignature(*s.0)),
            };
            let r = c.chat.client.as_mut().map(|chat| chat.on_delete_chat(&packed));
            if let Some(Err(why)) = r {
                disconnect(c, why);
            }
        }
        CP::StartConfiguration(_) => {
            // handleConfigurationStart: chatListener.flushQueue(); sendChatAcknowledgement();
            // the screen is replaced by ServerReconfigScreen (chat screen removed, INTERRUPTED).
            if let Some(offset) = c.chat.client.as_mut().and_then(|chat| chat.on_configuration_start()) {
                c.send(Serverbound::Play(SP::ChatAck(sb::ChatAck { offset })));
            }
            close_screen(c, false, true);
            c.chat.client = None;
            c.chat.commands = empty_tree();
        }
        // system_chat, disguised_chat: display only, nothing is acknowledged.
        _ => {}
    }
}

/// `ClientPacketListener.tick()` chat work: apply a finished key pair fetch.
pub(crate) fn tick(c: &mut Client) {
    if c.chat.key_pair_requested {
        if let Some(result) = c.chat.key_pair_future.take() {
            c.chat.key_pair_requested = false;
            // setKeyPair: only for the profile this client is logged in as.
            if let (Some(pair), true) = (result, c.profile_id == c.cfg.uuid) {
                if let Some(u) = c.chat.client.as_mut().and_then(|chat| chat.set_key_pair(&pair)) {
                    c.send(Serverbound::Play(SP::ChatSessionUpdate(sb::ChatSessionUpdate {
                        chat_session: pt::ChatSessionData { session_id: u.session_id, expires_at: u.expires_at_millis, public_key: u.public_key_der, key_signature: u.key_signature },
                    })));
                }
            }
        }
    }
}

#[cfg(test)]
mod intern_tests {
    use super::*;

    fn packet(literal: &str) -> pc::Commands {
        pc::Commands {
            nodes: vec![
                pc::CommandNode { flags: 0, children: vec![1], redirect: None, kind: pc::NodeKind::Root },
                pc::CommandNode {
                    flags: pc::FLAG_EXECUTABLE,
                    children: vec![2],
                    redirect: None,
                    kind: pc::NodeKind::Literal(literal.into()),
                },
                pc::CommandNode {
                    flags: 2 | pc::FLAG_EXECUTABLE,
                    children: vec![],
                    redirect: None,
                    kind: pc::NodeKind::Argument { name: "message".into(), parser_id: 0, parser: "minecraft:message", props: ParserProps::None, suggestions: None },
                },
            ],
            root_index: 0,
        }
    }

    #[test]
    fn identical_packets_share_one_tree() {
        let a = intern_tree(&packet("say")).unwrap();
        let b = intern_tree(&packet("say")).unwrap();
        let c = intern_tree(&packet("me")).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &c));
        // the shared tree behaves like a freshly built one
        let env = golem_auth::command::NoEnv;
        let src = ParseSource { allows_restricted: true, allow_selectors: false, env: &env };
        assert_eq!(a.tree.parse("say hi", &src).signable_arguments.len(), 1);
        assert!(c.tree.parse("say hi", &src).signable_arguments.is_empty());
        // entries are dropped with their last user
        drop((a, b));
        let d = intern_tree(&packet("say")).unwrap();
        assert_eq!(Arc::strong_count(&d), 1);
    }
}
