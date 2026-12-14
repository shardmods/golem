//! Payload encodings (everything after the packet id) of the packets this crate produces, plus
//! readers for the chat-specific pieces of inbound packets. The serverbound encoders are checked
//! byte for byte against the real packet codecs of all three versions (the wire format of these
//! packets did not change between 26.1 and 26.3).

use crate::chat::{ChatSessionUpdate, CommandPacket, LastSeenUpdate, MessageSignature, PackedSignature, RemoteChatSessionData, SignedChat, SignedCommand};
use crate::keys::ProfilePublicKeyData;
use crate::util::Instant;
use golem::wire::{Rd, Res, WireError, Wr};

/// `LastSeenMessages.Update`: varint offset, `writeFixedBitSet(acknowledged, 20)`, byte checksum.
pub fn write_last_seen_update(w: &mut Wr, u: &LastSeenUpdate) {
    w.varint(u.offset);
    w.raw(&u.acknowledged);
    w.i8(u.checksum);
}

/// `ServerboundChatPacket`.
pub fn write_chat(w: &mut Wr, p: &SignedChat) {
    w.str(&p.message);
    w.i64(p.timestamp_millis);
    w.i64(p.salt);
    match &p.signature {
        Some(s) => {
            w.bool(true);
            w.raw(&s.0);
        }
        None => w.bool(false),
    }
    write_last_seen_update(w, &p.last_seen);
}

/// `ServerboundChatCommandSignedPacket`.
pub fn write_signed_command(w: &mut Wr, p: &SignedCommand) {
    w.str(&p.command);
    w.i64(p.timestamp_millis);
    w.i64(p.salt);
    w.varint(p.argument_signatures.len() as i32);
    for (name, sig) in &p.argument_signatures {
        w.str(name);
        w.raw(&sig.0);
    }
    write_last_seen_update(w, &p.last_seen);
}

/// `ServerboundChatCommandPacket` or `ServerboundChatCommandSignedPacket`; returns true for the signed one.
pub fn write_command(w: &mut Wr, p: &CommandPacket) -> bool {
    match p {
        CommandPacket::Unsigned { command } => {
            w.str(command);
            false
        }
        CommandPacket::Signed(s) => {
            write_signed_command(w, s);
            true
        }
    }
}

/// `ServerboundChatAckPacket`.
pub fn write_chat_ack(w: &mut Wr, offset: i32) {
    w.varint(offset);
}

/// `ServerboundChatSessionUpdatePacket`.
pub fn write_chat_session_update(w: &mut Wr, p: &ChatSessionUpdate) {
    w.uuid(p.session_id);
    w.i64(p.expires_at_millis);
    w.bytes(&p.public_key_der);
    w.bytes(&p.key_signature);
}

/// `MessageSignature.Packed`: `varint(id + 1)`, then 256 bytes if that varint was 0.
pub fn read_packed_signature(r: &mut Rd<'_>) -> Res<PackedSignature> {
    let id = r.varint()?.wrapping_sub(1);
    if id == -1 {
        Ok(PackedSignature::Full(read_signature(r)?))
    } else {
        Ok(PackedSignature::Id(id))
    }
}

pub fn read_signature(r: &mut Rd<'_>) -> Res<MessageSignature> {
    MessageSignature::from_slice(r.take(256)?).ok_or(WireError::Bad("signature"))
}

/// `LastSeenMessages.Packed`: at most 20 packed signatures.
pub fn read_packed_last_seen(r: &mut Rd<'_>) -> Res<Vec<PackedSignature>> {
    let n = r.len()?;
    if n > 20 {
        return Err(WireError::TooLong { len: n, max: 20 });
    }
    (0..n).map(|_| read_packed_signature(r)).collect()
}

/// `RemoteChatSession.Data` (player info `INITIALIZE_CHAT`, after its presence boolean).
/// The key is kept as sent; it is parsed and re-encoded when validated.
pub fn read_remote_chat_session(r: &mut Rd<'_>) -> Res<RemoteChatSessionData> {
    let session_id = r.uuid()?;
    let expires_at = Instant::from_millis(r.i64()?);
    let key = r.bytes()?;
    if key.len() > 512 {
        return Err(WireError::TooLong { len: key.len(), max: 512 });
    }
    let sig = r.bytes()?;
    if sig.len() > 4096 {
        return Err(WireError::TooLong { len: sig.len(), max: 4096 });
    }
    // Vanilla decodes the bytes into a PublicKey and later signs over `getEncoded()`.
    let key_der = crate::keys::parse_public_key_der(key).map_err(|_| WireError::Bad("public key"))?.1;
    Ok(RemoteChatSessionData { session_id, public_key: ProfilePublicKeyData { expires_at, key_der, key_signature: sig.to_vec() } })
}
