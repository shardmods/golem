//! The play-phase chat state of one connection.
//!
//! One [`ChatClient`] corresponds to one `ClientPacketListener` (a new one is created every time
//! the connection enters the play phase, including after a reconfiguration). Feed it the chat
//! related packets in the order they arrive; it returns plain structs holding every field of the
//! packets the client must send back.

use super::chain::{sha256_with_rsa_verify, signature_payload, SignedMessageEncoder, SignedMessageLink};
use super::last_seen::{LastSeenMessagesTracker, LastSeenUpdate};
use super::signature::{MessageSignature, MessageSignatureCache, PackedSignature};
use crate::command::{CommandTree, ParseSource, SignableArgument};
use crate::keys::{ProfileKeyPair, ProfilePublicKeyData, ServicesKeySet, EXPIRY_GRACE_PERIOD_SECS};
use crate::util::Instant;
use golem::version::Version;
use rsa::RsaPublicKey;
use std::collections::HashMap;
use std::fmt;

/// `ClientPacketListener.markMessageAsProcessed`: a standalone `ServerboundChatAckPacket` is sent
/// once more than this many messages have been processed since the last update.
pub const CHAT_ACK_OFFSET_THRESHOLD: i32 = 64;
/// `PlayerChatMessage.MESSAGE_EXPIRES_AFTER_CLIENT` (5 + 2 minutes).
pub const MESSAGE_EXPIRES_AFTER_CLIENT_SECS: i64 = 7 * 60;
/// `ArgumentSignatures.MAX_ARGUMENT_COUNT` / `MAX_ARGUMENT_NAME_LENGTH` (wire limits of the codec).
pub const MAX_SIGNED_ARGUMENTS: usize = 8;
pub const MAX_SIGNED_ARGUMENT_NAME_LENGTH: usize = 16;

/// `Crypt.SaltSupplier.getLong()`: `SecureRandom.nextLong()`, the full signed 64-bit range.
pub fn random_salt() -> i64 {
    use rand::RngCore;
    rand::rngs::OsRng.next_u64() as i64
}

/// `ChatScreen.normalizeChatMessage`: `trim()`, collapse whitespace runs (`StringUtils.normalizeSpace`),
/// cut to 256 UTF-16 units. This is what the vanilla chat box does before `sendChat`/`sendCommand`
/// (an empty result is not sent; a leading `/` makes it a command, sent without the slash).
pub fn normalize_chat_message(message: &str) -> String {
    // String.trim(): strip code points <= U+0020 at both ends.
    let trimmed = message.trim_matches(|c: char| c <= ' ');
    // normalizeSpace: Character.isWhitespace runs → one space, strip ends, NBSP → space.
    let mut out = String::with_capacity(trimmed.len());
    let mut pending_space = false;
    for ch in trimmed.chars() {
        let ws = (ch as u32) < 0x10000 && crate::command::StringReader::is_whitespace(ch as u16);
        if ws {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(if ch == '\u{a0}' { ' ' } else { ch });
        }
    }
    // truncateStringIfNecessary(…, 256, false) counts UTF-16 units and may split a surrogate pair;
    // a split pair cannot be represented in a Rust string, so the dangling half is dropped.
    let mut units = 0;
    let mut end = out.len();
    for (i, ch) in out.char_indices() {
        if units + ch.len_utf16() > 256 {
            end = i;
            break;
        }
        units += ch.len_utf16();
    }
    out.truncate(end);
    out
}

/// `ServerboundChatSessionUpdatePacket` = `RemoteChatSession.Data`:
/// `uuid sessionId`, `int64 expiresAt (epoch millis)`, `byte[] X.509 public key`, `byte[] keySignature`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ChatSessionUpdate {
    pub session_id: u128,
    pub expires_at_millis: i64,
    pub public_key_der: Vec<u8>,
    pub key_signature: Vec<u8>,
}

/// `ServerboundChatPacket(message, timeStamp, salt, signature, lastSeenMessages)`.
///
/// Wire: `string(256) message`, `int64 timestamp millis`, `int64 salt`, `bool + 256 bytes`
/// optional signature, then the [`LastSeenUpdate`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignedChat {
    pub message: String,
    /// `timeStamp.toEpochMilli()`.
    pub timestamp_millis: i64,
    pub salt: i64,
    pub signature: Option<MessageSignature>,
    pub last_seen: LastSeenUpdate,
}

/// `ServerboundChatCommandSignedPacket(command, timeStamp, salt, argumentSignatures, lastSeenMessages)`.
///
/// Wire: `string command`, `int64 timestamp millis`, `int64 salt`, `varint count` (≤ 8) of
/// `string(16) name` + 256 bytes, then the [`LastSeenUpdate`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SignedCommand {
    pub command: String,
    pub timestamp_millis: i64,
    pub salt: i64,
    pub argument_signatures: Vec<(String, MessageSignature)>,
    pub last_seen: LastSeenUpdate,
}

/// What `sendCommand` puts on the wire.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CommandPacket {
    /// `ServerboundChatCommandPacket(command)`: the command has no signable arguments.
    Unsigned { command: String },
    /// `ServerboundChatCommandSignedPacket`. Sent whenever the command *has* signable arguments,
    /// even without a key, in which case `argument_signatures` is empty.
    Signed(SignedCommand),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// More than 8 signed arguments or an argument name longer than 16: vanilla fails while
    /// encoding the packet.
    Unencodable,
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::Unencodable => f.write_str("signed command exceeds the packet's argument limits"),
        }
    }
}
impl std::error::Error for CommandError {}

/// `FilterMask` as carried by `ClientboundPlayerChatPacket` (enum id, plus a `BitSet` for partial).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum FilterMask {
    #[default]
    PassThrough,
    FullyFiltered,
    /// The `long[]` of the bit set, as read from the wire.
    PartiallyFiltered(Vec<u64>),
}

impl FilterMask {
    fn normalized(&self) -> FilterMask {
        match self {
            // BitSet equality ignores trailing zero words.
            FilterMask::PartiallyFiltered(w) => {
                let mut w = w.clone();
                while w.last() == Some(&0) {
                    w.pop();
                }
                FilterMask::PartiallyFiltered(w)
            }
            other => other.clone(),
        }
    }
}

/// `ClientboundPlayerChatPacket`, minus the chat type (which only affects rendering).
#[derive(Clone, Debug)]
pub struct InboundPlayerChat {
    pub global_index: i32,
    pub sender: u128,
    pub index: i32,
    pub signature: Option<MessageSignature>,
    pub content: String,
    pub timestamp_millis: i64,
    pub salt: i64,
    pub last_seen: Vec<PackedSignature>,
    /// The optional unsigned (server-decorated) content. Only its presence and equality matter
    /// here; pass the raw encoded component bytes.
    pub unsigned_content: Option<Vec<u8>>,
    pub filter_mask: FilterMask,
}

/// Client-side circumstances that decide whether a valid message is *shown*, which in turn decides
/// whether it is acknowledged as seen (`ChatListener.showMessageToPlayer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiveContext {
    /// `Instant.now()` when the packet is handled. Used for message expiry (trust level) and for
    /// the sender's key expiry.
    pub received: Instant,
    /// Option "Only Show Secure Chat" (default off).
    pub only_show_secure_chat: bool,
    /// `Minecraft.isBlocked(sender)`: the social-interactions block list / hidden players.
    pub sender_blocked: bool,
    /// 26.2+ `Minecraft.isFriendOnlyRestricted(sender)`: the account is limited to chatting with
    /// friends and the sender is not one. Ignored for 26.1.
    pub sender_friend_only_restricted: bool,
    /// `ChatAbilities.canReceivePlayerMessages()`: false when chat visibility is "Commands Only" or
    /// "Hidden", or chat is disabled by the launcher / the account (`UserProperties::chat_allowed`).
    pub can_receive_player_messages: bool,
}

impl ReceiveContext {
    /// Default options, nothing blocked, received now.
    pub fn now() -> Self {
        Self::at(Instant::now())
    }
    pub fn at(received: Instant) -> Self {
        ReceiveContext { received, only_show_secure_chat: false, sender_blocked: false, sender_friend_only_restricted: false, can_receive_player_messages: true }
    }
}

/// `ChatTrustLevel`, as far as it can be told without rendering: `Secure` here covers vanilla's
/// `SECURE` and `MODIFIED` (which differ only in the tag drawn next to the message).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatTrust {
    Secure,
    NotSecure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatDisposition {
    /// Added to the chat HUD.
    Shown,
    /// Valid but not displayed (blocked sender, fully filtered, insecure with "only show secure", …).
    Hidden,
    /// `ChatListener.handleChatMessageError`: unknown sender, bad signature, broken chain, expired
    /// key, or an unsigned sender on a server that enforces secure chat. Vanilla shows a red
    /// "Chat validation error" line instead of the message.
    ValidationError,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerChatResult {
    pub disposition: ChatDisposition,
    /// `None` for validation errors.
    pub trust: Option<ChatTrust>,
    /// The signature the message was tracked under, if any (`None` when the sender has no chat
    /// session and the signature was stripped, or there was none).
    pub tracked_signature: Option<MessageSignature>,
    /// `Some(offset)`: send `ServerboundChatAckPacket(offset)` now.
    pub ack: Option<i32>,
}

/// The server sent something the vanilla client disconnects over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatDisconnect {
    /// `globalIndex` was not the next expected value.
    BadChatIndex,
    /// A packed signature id that is not in the cache.
    InvalidPacket,
}

impl ChatDisconnect {
    pub fn translation_key(self) -> &'static str {
        match self {
            ChatDisconnect::BadChatIndex => "multiplayer.disconnect.bad_chat_index",
            ChatDisconnect::InvalidPacket => "multiplayer.disconnect.invalid_packet",
        }
    }
    pub fn english(self) -> &'static str {
        match self {
            ChatDisconnect::BadChatIndex => "Detected a missed or reordered chat message from the server",
            ChatDisconnect::InvalidPacket => "The server sent an invalid packet",
        }
    }
}

impl fmt::Display for ChatDisconnect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.english())
    }
}
impl std::error::Error for ChatDisconnect {}

/// `RemoteChatSession.Data` from a `ClientboundPlayerInfoUpdatePacket` `INITIALIZE_CHAT` action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteChatSessionData {
    pub session_id: u128,
    pub public_key: ProfilePublicKeyData,
}

/// The message as `SignedMessageValidator.KeyBased` remembers it (`PlayerChatMessage.equals`).
#[derive(Clone, PartialEq, Eq)]
struct SeenMessage {
    link: SignedMessageLink,
    signature: Option<MessageSignature>,
    content: String,
    timestamp_millis: i64,
    salt: i64,
    last_seen: Vec<MessageSignature>,
    unsigned_content: Option<Vec<u8>>,
    filter_mask: FilterMask,
}

/// `SignedMessageValidator`.
enum Validator {
    /// `ACCEPT_UNSIGNED`: strips the signature (`PlayerChatMessage.removeSignature`).
    AcceptUnsigned,
    /// `REJECT_ALL`.
    RejectAll,
    /// Boxed: every `PlayerEntry` (one per player in the tab list, per connection) would otherwise
    /// be the size of this variant (~600 bytes) even when no player has a chat key.
    KeyBased(Box<KeyValidator>),
}

struct KeyValidator {
    key: RsaPublicKey,
    expires_at: Instant,
    last_message: Option<SeenMessage>,
    is_chain_valid: bool,
}

struct PlayerEntry {
    session_id: Option<u128>,
    validator: Validator,
}

struct LocalSession {
    session_id: u128,
    key_pair: ProfileKeyPair,
}

pub struct ChatClient {
    version: Version,
    profile_id: u128,
    services_keys: ServicesKeySet,
    session: Option<LocalSession>,
    encoder: Option<SignedMessageEncoder>,
    next_chat_index: i32,
    last_seen: LastSeenMessagesTracker,
    signature_cache: MessageSignatureCache,
    online_mode: bool,
    server_enforces_secure_chat: bool,
    players: HashMap<u128, PlayerEntry>,
}

impl ChatClient {
    /// `profile_id` is the local game profile's id as confirmed by the server at login.
    /// `services_keys` is the result of `GET /publickeys` ([`ServicesKeySet::empty`] if it failed;
    /// then no other player's key can be validated and secure chat is never considered enforced).
    pub fn new(version: Version, profile_id: u128, services_keys: ServicesKeySet) -> Self {
        ChatClient {
            version,
            profile_id,
            services_keys,
            session: None,
            encoder: None,
            next_chat_index: 0,
            last_seen: LastSeenMessagesTracker::default(),
            signature_cache: MessageSignatureCache::default(),
            online_mode: false,
            server_enforces_secure_chat: false,
            players: HashMap::new(),
        }
    }

    /// `handleLogin` (`ClientboundLoginPacket.enforcesSecureChat`, `.onlineMode`): resets the
    /// session, chain, chat index, tracker and cache. Returns `online_mode`: when true the client
    /// starts preparing the profile key pair (see [`crate::keys::ProfileKeyPairManager`]) and later
    /// calls [`Self::set_key_pair`]; on an offline-mode server it never sends a chat session and
    /// everything stays unsigned.
    pub fn on_login(&mut self, online_mode: bool, enforces_secure_chat: bool) -> bool {
        self.session = None;
        self.encoder = None;
        self.next_chat_index = 0;
        self.last_seen = LastSeenMessagesTracker::default();
        self.signature_cache = MessageSignatureCache::default();
        self.online_mode = online_mode;
        self.server_enforces_secure_chat = enforces_secure_chat;
        online_mode
    }

    pub fn online_mode(&self) -> bool {
        self.online_mode
    }
    /// `enforcesSecureChat()`: the server asks for it *and* the client has services keys to check with.
    pub fn enforces_secure_chat(&self) -> bool {
        self.services_keys.can_validate_profile_keys() && self.server_enforces_secure_chat
    }
    /// True once a chat session has been sent (`chatSession != null`). `ClientPacketListener.tick`
    /// only asks the key manager for a refresh while this is true.
    pub fn has_chat_session(&self) -> bool {
        self.session.is_some()
    }
    pub fn session_id(&self) -> Option<u128> {
        self.session.as_ref().map(|s| s.session_id)
    }
    /// Messages processed since the last update/ack (`lastSeenMessages.offset()`).
    pub fn pending_offset(&self) -> i32 {
        self.last_seen.offset()
    }

    /// `setKeyPair(keyPair)` with a fresh random session id (`LocalChatSession.create`).
    pub fn set_key_pair(&mut self, key_pair: &ProfileKeyPair) -> Option<ChatSessionUpdate> {
        self.set_key_pair_with_session(key_pair, crate::util::random_uuid())
    }

    /// `setKeyPair` with an explicit session id (for deterministic replays). Returns the
    /// `ServerboundChatSessionUpdatePacket` to send, or `None` when the current session already
    /// uses an equal key pair (nothing is sent and the chain continues).
    ///
    /// A new session restarts the signed chain at index 0; the last-seen tracker is untouched.
    pub fn set_key_pair_with_session(&mut self, key_pair: &ProfileKeyPair, session_id: u128) -> Option<ChatSessionUpdate> {
        if self.session.as_ref().is_some_and(|s| s.key_pair == *key_pair) {
            return None;
        }
        self.encoder = Some(SignedMessageEncoder::new(self.profile_id, session_id, key_pair.private_key().clone()));
        self.session = Some(LocalSession { session_id, key_pair: key_pair.clone() });
        Some(ChatSessionUpdate {
            session_id,
            expires_at_millis: key_pair.public_key.expires_at.to_millis(),
            public_key_der: key_pair.public_key.key_der.clone(),
            key_signature: key_pair.public_key.key_signature.clone(),
        })
    }

    /// `sendChat(content)`: `now` is `Instant.now()`, `salt` is [`random_salt`].
    ///
    /// The signature covers `now` in whole **seconds**; the packet carries it in milliseconds.
    /// Without a key (`signature == None`) the last-seen update is still generated and sent.
    pub fn sign_chat(&mut self, message: &str, now: Instant, salt: i64) -> SignedChat {
        let (last_seen, update) = self.last_seen.generate_and_apply_update();
        let signature = self.encoder.as_mut().and_then(|e| e.pack(message, now, salt, &last_seen));
        SignedChat { message: message.to_owned(), timestamp_millis: now.to_millis(), salt, signature, last_seen: update }
    }

    /// `sign_chat` with the current time and a fresh salt.
    pub fn send_chat(&mut self, message: &str) -> SignedChat {
        self.sign_chat(message, Instant::now(), random_salt())
    }

    /// `sendCommand(command)` given the already determined signable arguments
    /// (`SignableCommand.of(parse).arguments()`); `command` has no leading `/`.
    ///
    /// * No signable arguments → [`CommandPacket::Unsigned`]; the tracker is **not** touched and
    ///   `now`/`salt` are unused.
    /// * Otherwise one last-seen update is generated, and each argument's text is signed as its
    ///   own chain message with the shared timestamp, salt and last-seen list.
    pub fn sign_command_with(&mut self, command: &str, signable: &[SignableArgument], now: Instant, salt: i64) -> Result<CommandPacket, CommandError> {
        if signable.is_empty() {
            return Ok(CommandPacket::Unsigned { command: command.to_owned() });
        }
        let (last_seen, update) = self.last_seen.generate_and_apply_update();
        let mut argument_signatures = Vec::new();
        for arg in signable {
            if let Some(sig) = self.encoder.as_mut().and_then(|e| e.pack(&arg.value, now, salt, &last_seen)) {
                argument_signatures.push((arg.name.clone(), sig));
            }
        }
        if argument_signatures.len() > MAX_SIGNED_ARGUMENTS || argument_signatures.iter().any(|(n, _)| n.encode_utf16().count() > MAX_SIGNED_ARGUMENT_NAME_LENGTH) {
            return Err(CommandError::Unencodable);
        }
        Ok(CommandPacket::Signed(SignedCommand { command: command.to_owned(), timestamp_millis: now.to_millis(), salt, argument_signatures, last_seen: update }))
    }

    /// `sendCommand(command)`: parse with the server's command tree, then sign.
    /// `source` is the client's `suggestionsProvider` (restricted nodes allowed; selectors when
    /// the local player has permission level ≥ 2).
    pub fn sign_command(&mut self, tree: &CommandTree, command: &str, source: &ParseSource<'_>, now: Instant, salt: i64) -> Result<CommandPacket, CommandError> {
        let parsed = tree.parse(command, source);
        self.sign_command_with(command, &parsed.signable_arguments, now, salt)
    }

    /// `sendUnattendedCommand` when `verifyCommand` returned `NO_ISSUES`: always the plain packet.
    pub fn unsigned_command(command: &str) -> CommandPacket {
        CommandPacket::Unsigned { command: command.to_owned() }
    }

    // ------------------------------------------------------------------ player list

    fn fallback_validator(&self) -> Validator {
        if self.enforces_secure_chat() {
            Validator::RejectAll
        } else {
            Validator::AcceptUnsigned
        }
    }

    /// `ClientboundPlayerInfoUpdatePacket` action `ADD_PLAYER`: `new PlayerInfo(profile, enforcesSecureChat())`.
    /// (Vanilla keeps an existing entry: `playerInfoMap.putIfAbsent`.)
    pub fn player_added(&mut self, uuid: u128) {
        if !self.players.contains_key(&uuid) {
            let validator = self.fallback_validator();
            self.players.insert(uuid, PlayerEntry { session_id: None, validator });
        }
    }

    /// `ClientboundPlayerInfoRemovePacket`.
    pub fn player_removed(&mut self, uuid: u128) {
        self.players.remove(&uuid);
    }

    /// Action `INITIALIZE_CHAT` (`initializeChatSession`). `session == None` clears the player's
    /// session. Returns whether the player now has a verified chat session. Ignored (false) for a
    /// player that was never added.
    ///
    /// The key must be signed by the services for this profile id; expiry is *not* checked here
    /// (it is checked per message, with an 8-hour grace period).
    pub fn player_chat_session(&mut self, uuid: u128, session: Option<&RemoteChatSessionData>) -> bool {
        if !self.players.contains_key(&uuid) {
            return false;
        }
        let validated = match session {
            Some(s) if self.services_keys.can_validate_profile_keys() && s.public_key.validate_signature(&self.services_keys, uuid) => {
                s.public_key.rsa_key().ok().map(|key| (s.session_id, key, s.public_key.expires_at))
            }
            _ => None,
        };
        let entry = match validated {
            Some((session_id, key, expires_at)) => {
                PlayerEntry { session_id: Some(session_id), validator: Validator::KeyBased(Box::new(KeyValidator { key, expires_at, last_message: None, is_chain_valid: true })) }
            }
            None => PlayerEntry { session_id: None, validator: self.fallback_validator() },
        };
        let ok = entry.session_id.is_some();
        self.players.insert(uuid, entry);
        ok
    }

    /// `PlayerInfo.hasVerifiableChat()`.
    pub fn player_has_verifiable_chat(&self, uuid: u128) -> bool {
        self.players.get(&uuid).is_some_and(|p| p.session_id.is_some())
    }

    // ------------------------------------------------------------------ inbound

    /// `markMessageAsProcessed` + `sendChatAcknowledgement`.
    fn mark_processed(&mut self, signature: &MessageSignature, was_shown: bool) -> Option<i32> {
        if self.last_seen.add_pending(signature, was_shown) && self.last_seen.offset() > CHAT_ACK_OFFSET_THRESHOLD {
            return self.flush_ack();
        }
        None
    }

    /// `sendChatAcknowledgement()`: called on its own by `handleConfigurationStart` (the server is
    /// about to reconfigure). `Some(offset)` = send `ServerboundChatAckPacket(offset)`.
    pub fn flush_ack(&mut self) -> Option<i32> {
        let offset = self.last_seen.get_and_clear_offset();
        (offset > 0).then_some(offset)
    }

    /// `handlePlayerChat` followed by `ChatListener.handlePlayerChatMessage` /
    /// `handleChatMessageError`, with the chat delay option at its default of 0 (messages are
    /// processed immediately).
    ///
    /// On `Err` vanilla disconnects with that reason; note the expected chat index has already
    /// been consumed, as in vanilla.
    pub fn on_player_chat(&mut self, packet: &InboundPlayerChat, ctx: &ReceiveContext) -> Result<PlayerChatResult, ChatDisconnect> {
        let expected = self.next_chat_index;
        self.next_chat_index = self.next_chat_index.wrapping_add(1);
        if packet.global_index != expected {
            return Err(ChatDisconnect::BadChatIndex);
        }
        let mut last_seen = Vec::with_capacity(packet.last_seen.len());
        for p in &packet.last_seen {
            last_seen.push(self.signature_cache.resolve(p).ok_or(ChatDisconnect::InvalidPacket)?);
        }
        self.signature_cache.push(&last_seen, packet.signature.as_ref());

        let error = |this: &mut Self| {
            // handleChatMessageError: the (unverified) signature still counts as processed, not shown.
            let ack = packet.signature.as_ref().and_then(|s| this.mark_processed(s, false));
            PlayerChatResult { disposition: ChatDisposition::ValidationError, trust: None, tracked_signature: packet.signature, ack }
        };

        let Some(player) = self.players.get_mut(&packet.sender) else {
            return Ok(error(self));
        };
        let link = match player.session_id {
            Some(session_id) => SignedMessageLink { index: packet.index, sender: packet.sender, session_id },
            None => SignedMessageLink::unsigned(packet.sender),
        };
        let time_stamp = Instant::from_millis(packet.timestamp_millis);

        // SignedMessageValidator.updateAndValidate
        let signature = match &mut player.validator {
            Validator::RejectAll => return Ok(error(self)),
            Validator::AcceptUnsigned => None,
            Validator::KeyBased(kv) => {
                let KeyValidator { key, expires_at, last_message, is_chain_valid } = &mut **kv;
                let message = SeenMessage {
                    link,
                    signature: packet.signature,
                    content: packet.content.clone(),
                    timestamp_millis: packet.timestamp_millis,
                    salt: packet.salt,
                    last_seen: last_seen.clone(),
                    unsigned_content: packet.unsigned_content.clone(),
                    filter_mask: packet.filter_mask.normalized(),
                };
                if *is_chain_valid {
                    let expired = expires_at.plus_secs(EXPIRY_GRACE_PERIOD_SECS).is_before(ctx.received);
                    let verified = !expired
                        && packet.signature.as_ref().is_some_and(|sig| {
                            let payload = signature_payload(&link, &packet.content, time_stamp, packet.salt, &last_seen);
                            sha256_with_rsa_verify(key, &payload, &sig.0)
                        });
                    let chain_ok = verified
                        && match last_message {
                            Some(last) => *last == message || message.link.is_descendant_of(&last.link),
                            None => true,
                        };
                    *is_chain_valid = chain_ok;
                }
                if !*is_chain_valid {
                    return Ok(error(self));
                }
                *last_message = Some(message);
                packet.signature
            }
        };

        // ChatListener.handlePlayerChatMessage → showMessageToPlayer
        let expired_client = ctx.received.is_after(time_stamp.plus_secs(MESSAGE_EXPIRES_AFTER_CLIENT_SECS));
        // For a stripped message the body was replaced by `SignedMessageBody.unsigned` (timestamp = now),
        // but without a signature it is NOT_SECURE regardless.
        let trust = if signature.is_none() || expired_client { ChatTrust::NotSecure } else { ChatTrust::Secure };
        let friend_only = self.version >= Version::V26_2 && ctx.sender_friend_only_restricted;
        let was_shown = !(ctx.only_show_secure_chat && trust == ChatTrust::NotSecure)
            && !ctx.sender_blocked
            && packet.filter_mask != FilterMask::FullyFiltered
            && !friend_only
            && ctx.can_receive_player_messages;
        let ack = signature.as_ref().and_then(|s| self.mark_processed(s, was_shown));
        Ok(PlayerChatResult { disposition: if was_shown { ChatDisposition::Shown } else { ChatDisposition::Hidden }, trust: Some(trust), tracked_signature: signature, ack })
    }

    /// `handleDeleteChat`: resolves the signature (for the caller to remove the message from its
    /// log) and withdraws it from the pending acknowledgements.
    pub fn on_delete_chat(&mut self, packed: &PackedSignature) -> Result<MessageSignature, ChatDisconnect> {
        let signature = self.signature_cache.resolve(packed).ok_or(ChatDisconnect::InvalidPacket)?;
        self.last_seen.ignore_pending(&signature);
        Ok(signature)
    }

    /// `handleConfigurationStart`: flush the pending acknowledgement before leaving the play phase.
    /// The play-phase state dies with this `ChatClient`; build a new one after reconfiguration.
    pub fn on_configuration_start(&mut self) -> Option<i32> {
        self.flush_ack()
    }
}
