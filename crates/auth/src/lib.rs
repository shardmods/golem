//! # golem-auth
//!
//! Accounts, authentication and secure chat for golem, ported from the 26.1.2 / 26.2 / 26.3
//! client and its authlib (7.0.63 / 9.0.75 / 10.0.77). Everything is synchronous and
//! thread-agnostic; the caller owns threading, clocks and secret storage.
//!
//! | Need | Entry point |
//! |---|---|
//! | Log a Microsoft account in from a terminal | [`msa::MsaClient::login`] |
//! | Use a token from elsewhere | [`msa::MinecraftSession::from_token`] |
//! | Tell Mojang we are joining a server (login phase) | [`services::MinecraftServices::authenticate_server`] |
//! | Profile key pair + refresh timing | [`services::MinecraftServices::fetch_profile_key_pair`], [`keys::ProfileKeyPairManager`] |
//! | Chat session, signing, acknowledgements, inbound validation | [`chat::ChatClient`] |
//! | Which command arguments are signed | [`command::CommandTree`] |
//!
//! The login-phase key exchange and server hash live in `golem-client`'s `crypto` module.
//!
//! ## A connection, in vanilla order
//!
//! 1. Login phase, on `ClientboundHello` with `shouldAuthenticate`: compute the server hash, then
//!    `services.authenticate_server(&session.access_token, session.uuid, &hash)`; on error
//!    disconnect with the returned reason (LAN servers: log and continue).
//! 2. Play phase, on `ClientboundLogin`: `chat.on_login(online_mode, enforces_secure_chat)`. If it
//!    returns true, ask the [`keys::ProfileKeyPairManager`] to `prepare_key_pair`; when a pair is
//!    available call `chat.set_key_pair(&pair)` and send the returned session update.
//! 3. Every tick: if `chat.has_chat_session() && manager.should_refresh_key_pair(now)`, prepare again.
//! 4. `ClientboundPlayerInfoUpdate` → `player_added` / `player_chat_session`;
//!    `ClientboundPlayerChat` → `on_player_chat` (send a chat ack if asked);
//!    `ClientboundDeleteChat` → `on_delete_chat`; `ClientboundStartConfiguration` → `on_configuration_start`.
//! 5. To talk: `chat.sign_chat(...)` / `chat.sign_command(...)` and encode the returned struct.

pub mod args;
pub mod chat;
pub mod command;
pub mod http;
pub mod keys;
pub mod msa;
pub mod services;
pub mod util;
pub mod wire;

pub use golem::version::Version;
pub use util::{Instant, Secret};
