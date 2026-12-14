//! `LastSeenMessages`, `LastSeenMessages.Update` and the client's `LastSeenMessagesTracker`.

use super::signature::MessageSignature;

/// `LastSeenMessages.LAST_SEEN_MESSAGES_MAX_LENGTH`.
pub const LAST_SEEN_MESSAGES_MAX_LENGTH: usize = 20;

/// `LastSeenMessages.computeChecksum()`: `h = 31*h + Arrays.hashCode(sig)` from 1, truncated to a
/// byte, with 0 replaced by 1 (0 on the wire means "don't check").
pub fn compute_checksum(entries: &[MessageSignature]) -> i8 {
    let mut checksum: i32 = 1;
    for e in entries {
        checksum = checksum.wrapping_mul(31).wrapping_add(e.checksum());
    }
    let b = checksum as i8;
    if b == 0 {
        1
    } else {
        b
    }
}

/// `LastSeenMessages.Update`, the acknowledgement carried by `ServerboundChatPacket` and
/// `ServerboundChatCommandSignedPacket`.
///
/// Wire form (all three versions): `varint offset`, 3 bytes fixed bit set (20 bits, bit `i` is
/// `acknowledged[i / 8] >> (i % 8) & 1`), 1 byte checksum.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LastSeenUpdate {
    /// How many messages the client has processed since its previous update / ack.
    pub offset: i32,
    /// `BitSet.toByteArray()` padded to `ceil(20 / 8)` bytes, i.e. `writeFixedBitSet(…, 20)`.
    pub acknowledged: [u8; 3],
    pub checksum: i8,
}

impl LastSeenUpdate {
    pub fn is_acknowledged(&self, i: usize) -> bool {
        i < LAST_SEEN_MESSAGES_MAX_LENGTH && self.acknowledged[i / 8] >> (i % 8) & 1 != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct TrackedEntry {
    signature: MessageSignature,
    pending: bool,
}

/// `LastSeenMessagesTracker`: a ring of the last 20 processed signed messages.
#[derive(Clone)]
pub struct LastSeenMessagesTracker {
    tracked: Vec<Option<TrackedEntry>>,
    tail: usize,
    offset: i32,
    last_tracked: Option<MessageSignature>,
}

impl Default for LastSeenMessagesTracker {
    fn default() -> Self {
        Self::new(LAST_SEEN_MESSAGES_MAX_LENGTH)
    }
}

impl LastSeenMessagesTracker {
    pub fn new(last_seen_count: usize) -> Self {
        LastSeenMessagesTracker { tracked: vec![None; last_seen_count], tail: 0, offset: 0, last_tracked: None }
    }

    /// `addPending(message, wasShown)`. Returns false (and changes nothing) when `message` equals
    /// the most recently tracked signature. A message that was not shown still occupies a slot
    /// (as an empty one) and still counts towards the offset.
    pub fn add_pending(&mut self, message: &MessageSignature, was_shown: bool) -> bool {
        if self.last_tracked.as_ref() == Some(message) {
            return false;
        }
        self.last_tracked = Some(*message);
        let index = self.tail;
        self.tail = (index + 1) % self.tracked.len();
        self.offset += 1;
        self.tracked[index] = was_shown.then_some(TrackedEntry { signature: *message, pending: true });
        true
    }

    /// `ignorePending`: forget a message the server deleted before we acknowledged it.
    pub fn ignore_pending(&mut self, message: &MessageSignature) {
        for slot in self.tracked.iter_mut() {
            if matches!(slot, Some(e) if e.pending && e.signature == *message) {
                *slot = None;
                break;
            }
        }
    }

    pub fn get_and_clear_offset(&mut self) -> i32 {
        std::mem::take(&mut self.offset)
    }

    /// `generateAndApplyUpdate`: the last-seen list to sign over plus the update to send; marks
    /// every listed entry as acknowledged.
    pub fn generate_and_apply_update(&mut self) -> (Vec<MessageSignature>, LastSeenUpdate) {
        let offset = self.get_and_clear_offset();
        let n = self.tracked.len();
        let mut acknowledged = [0u8; 3];
        let mut last_seen = Vec::with_capacity(n);
        for i in 0..n {
            let index = (self.tail + i) % n;
            if let Some(e) = self.tracked[index].as_mut() {
                if i < 24 {
                    acknowledged[i / 8] |= 1 << (i % 8);
                }
                last_seen.push(e.signature);
                e.pending = false;
            }
        }
        let checksum = compute_checksum(&last_seen);
        (last_seen, LastSeenUpdate { offset, acknowledged, checksum })
    }

    pub fn offset(&self) -> i32 {
        self.offset
    }
}
