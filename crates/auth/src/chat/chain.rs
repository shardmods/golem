//! `SignedMessageLink`, `SignedMessageBody`, the exact byte sequence that gets signed, and the
//! outbound `SignedMessageChain.Encoder`.

use super::signature::MessageSignature;
use crate::util::Instant;
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};
use sha2::{Digest, Sha256};

/// `SignedMessageLink(index, sender, sessionId)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SignedMessageLink {
    pub index: i32,
    pub sender: u128,
    pub session_id: u128,
}

impl SignedMessageLink {
    pub fn root(sender: u128, session_id: u128) -> Self {
        SignedMessageLink { index: 0, sender, session_id }
    }
    /// `SignedMessageLink.unsigned(sender)`: session id is the nil UUID.
    pub fn unsigned(sender: u128) -> Self {
        Self::root(sender, 0)
    }
    pub fn is_descendant_of(&self, o: &SignedMessageLink) -> bool {
        self.index > o.index && self.sender == o.sender && self.session_id == o.session_id
    }
    /// `advance()`: `None` once the index would overflow.
    pub fn advance(&self) -> Option<SignedMessageLink> {
        (self.index != i32::MAX).then(|| SignedMessageLink { index: self.index + 1, ..*self })
    }
}

/// The byte sequence `PlayerChatMessage.updateSignature(output, link, body)` feeds to
/// `SHA256withRSA`:
///
/// ```text
/// int32   1                         (signature version)
/// uuid    link.sender               (16 bytes, big endian)
/// uuid    link.sessionId
/// int32   link.index
/// int64   body.salt
/// int64   body.timeStamp.getEpochSecond()   (seconds, NOT the millis that go on the wire)
/// int32   utf8(content).length
/// bytes   utf8(content)
/// int32   lastSeen.size()
/// bytes   256 * lastSeen.size()     (each signature in full, oldest first)
/// ```
pub fn signature_payload(link: &SignedMessageLink, content: &str, time_stamp: Instant, salt: i64, last_seen: &[MessageSignature]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 36 + 16 + 4 + content.len() + 4 + 256 * last_seen.len());
    out.extend_from_slice(&1i32.to_be_bytes());
    out.extend_from_slice(&link.sender.to_be_bytes());
    out.extend_from_slice(&link.session_id.to_be_bytes());
    out.extend_from_slice(&link.index.to_be_bytes());
    out.extend_from_slice(&salt.to_be_bytes());
    out.extend_from_slice(&time_stamp.epoch_second().to_be_bytes());
    out.extend_from_slice(&(content.len() as i32).to_be_bytes());
    out.extend_from_slice(content.as_bytes());
    out.extend_from_slice(&(last_seen.len() as i32).to_be_bytes());
    for s in last_seen {
        out.extend_from_slice(&s.0);
    }
    out
}

/// `Signature.getInstance("SHA256withRSA")` (RSASSA-PKCS1-v1_5, deterministic).
pub fn sha256_with_rsa_sign(key: &RsaPrivateKey, payload: &[u8]) -> Result<Vec<u8>, rsa::Error> {
    key.sign(Pkcs1v15Sign::new::<Sha256>(), &Sha256::digest(payload))
}
pub fn sha256_with_rsa_verify(key: &RsaPublicKey, payload: &[u8], signature: &[u8]) -> bool {
    key.verify(Pkcs1v15Sign::new::<Sha256>(), &Sha256::digest(payload), signature).is_ok()
}
/// `SHA1withRSA`, used by the services key that signs profile public keys.
pub fn sha1_with_rsa_verify(key: &RsaPublicKey, payload: &[u8], signature: &[u8]) -> bool {
    use sha1::Sha1;
    key.verify(Pkcs1v15Sign::new::<Sha1>(), &Sha1::digest(payload), signature).is_ok()
}

/// The sending half of `SignedMessageChain`: `chain.encoder(Signer.from(privateKey, "SHA256withRSA"))`.
///
/// Every `pack` consumes one link index, **including each signed command argument**.
pub struct SignedMessageEncoder {
    next_link: Option<SignedMessageLink>,
    key: RsaPrivateKey,
}

impl SignedMessageEncoder {
    pub fn new(profile_id: u128, session_id: u128, key: RsaPrivateKey) -> Self {
        SignedMessageEncoder { next_link: Some(SignedMessageLink::root(profile_id, session_id)), key }
    }
    pub fn next_link(&self) -> Option<SignedMessageLink> {
        self.next_link
    }
    /// `Encoder.pack(body)`. `None` once the chain index is exhausted (after `i32::MAX` messages),
    /// exactly like vanilla, which then sends unsigned.
    ///
    /// Panics if the key is not a 2048-bit RSA key: vanilla's `MessageSignature` constructor throws
    /// for any signature that is not 256 bytes. [`crate::keys::ProfileKeyPair`] rejects such keys
    /// up front.
    pub fn pack(&mut self, content: &str, time_stamp: Instant, salt: i64, last_seen: &[MessageSignature]) -> Option<MessageSignature> {
        let link = self.next_link?;
        self.next_link = link.advance();
        let payload = signature_payload(&link, content, time_stamp, salt, last_seen);
        let sig = sha256_with_rsa_sign(&self.key, &payload).expect("RSA signing failed");
        Some(MessageSignature::from_slice(&sig).expect("Invalid message signature size"))
    }
}
