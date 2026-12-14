//! `MessageSignature`, its packed wire form and the 128-entry `MessageSignatureCache`.

use std::collections::{HashSet, VecDeque};
use std::fmt;

/// `net.minecraft.network.chat.MessageSignature`: always exactly 256 bytes (an RSA-2048 signature).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MessageSignature(pub [u8; 256]);

impl MessageSignature {
    pub const BYTES: usize = 256;

    pub fn from_slice(b: &[u8]) -> Option<MessageSignature> {
        Some(MessageSignature(b.try_into().ok()?))
    }
    pub fn bytes(&self) -> &[u8; 256] {
        &self.0
    }
    /// `MessageSignature.checksum()` = `Arrays.hashCode(byte[])`: `h = 31*h + (signed byte)`, seed 1.
    pub fn checksum(&self) -> i32 {
        let mut h: i32 = 1;
        for &b in &self.0 {
            h = h.wrapping_mul(31).wrapping_add(b as i8 as i32);
        }
        h
    }
}

impl fmt::Debug for MessageSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MessageSignature({}…)", crate::util::hex(&self.0[..6]))
    }
}

/// `MessageSignature.Packed`: on the wire `varint(id + 1)`, followed by the 256 raw bytes when the
/// varint is 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackedSignature {
    /// Index into the receiver's [`MessageSignatureCache`].
    Id(i32),
    Full(MessageSignature),
}

/// `MessageSignatureCache`: the sliding table both sides keep so that recently seen signatures
/// travel as small ids. The client's instance is updated once per inbound `ClientboundPlayerChat`.
#[derive(Clone)]
pub struct MessageSignatureCache {
    entries: Vec<Option<MessageSignature>>,
}

impl Default for MessageSignatureCache {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

impl MessageSignatureCache {
    pub const DEFAULT_CAPACITY: usize = 128;

    pub fn new(capacity: usize) -> Self {
        MessageSignatureCache { entries: vec![None; capacity] }
    }
    pub fn entries(&self) -> &[Option<MessageSignature>] {
        &self.entries
    }
    /// `pack`: index of `signature`, or -1.
    pub fn pack(&self, signature: &MessageSignature) -> i32 {
        self.entries.iter().position(|e| e.as_ref() == Some(signature)).map_or(-1, |i| i as i32)
    }
    /// `unpack(id)`. Vanilla indexes the array directly, so an out-of-range id would throw (and
    /// kill the connection); here it is simply "not found", which callers turn into the same
    /// invalid-packet disconnect.
    pub fn unpack(&self, id: i32) -> Option<MessageSignature> {
        if id < 0 {
            return None;
        }
        self.entries.get(id as usize).copied().flatten()
    }
    /// `MessageSignature.Packed.unpack(cache)`.
    pub fn resolve(&self, packed: &PackedSignature) -> Option<MessageSignature> {
        match packed {
            PackedSignature::Full(s) => Some(*s),
            PackedSignature::Id(id) => self.unpack(*id),
        }
    }
    /// `push(body, signature)`: the body's last-seen list followed by the message's own signature
    /// are moved to the front (newest first); displaced entries shift back unless they are among
    /// the pushed ones.
    pub fn push(&mut self, last_seen: &[MessageSignature], signature: Option<&MessageSignature>) {
        let mut queue: VecDeque<MessageSignature> = VecDeque::with_capacity(last_seen.len() + 1);
        queue.extend(last_seen.iter().copied());
        if let Some(s) = signature {
            queue.push_back(*s);
        }
        let new_entries: HashSet<MessageSignature> = queue.iter().copied().collect();
        let mut i = 0;
        while i < self.entries.len() {
            let Some(next) = queue.pop_back() else { break };
            let old = self.entries[i].replace(next);
            if let Some(old) = old {
                if !new_entries.contains(&old) {
                    queue.push_front(old);
                }
            }
            i += 1;
        }
    }
}
