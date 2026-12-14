//! Secure chat: signatures, the last-seen acknowledgement window, the signature cache and the
//! per-connection state machine ([`ChatClient`]) that ties them together the way
//! `ClientPacketListener` + `ChatListener` do.

pub mod chain;
pub mod client;
pub mod last_seen;
pub mod signature;

pub use chain::{signature_payload, SignedMessageEncoder, SignedMessageLink};
pub use client::*;
pub use last_seen::{compute_checksum, LastSeenMessagesTracker, LastSeenUpdate, LAST_SEEN_MESSAGES_MAX_LENGTH};
pub use signature::{MessageSignature, MessageSignatureCache, PackedSignature};
