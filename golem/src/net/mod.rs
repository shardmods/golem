//! The byte pipeline between a socket and packets: AES/CFB8, varint21 length framing and
//! zlib compression, exactly as vanilla's netty handlers lay them out. Sans-IO: feed bytes
//! in, get frames out, and the reverse.

use crate::wire::{varint_len, Res, WireError, Wr};
use aes::cipher::{generic_array::GenericArray, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use flate2::{Compress, Compression, FlushCompress, Status};

type Enc = cfb8::Encryptor<aes::Aes128>;
type Dec = cfb8::Decryptor<aes::Aes128>;

pub const MAX_FRAME: usize = 2097151; // 3-byte varint
pub const MAX_UNCOMPRESSED: usize = 8388608;

/// Inbound half: decrypt -> split frames -> decompress.
pub struct Inbound {
    cipher: Option<Dec>,
    /// Decrypted, not yet framed bytes.
    acc: Vec<u8>,
    read: usize,
    threshold: i32,
    /// libdeflate, not zlib: inflated bytes are the same whatever the library, and this is the
    /// biggest cost of a joining bot. Created on the first compressed frame.
    inflater: Option<libdeflater::Decompressor>,
    scratch: Vec<u8>,
}

impl Default for Inbound {
    fn default() -> Self {
        Self::new()
    }
}

impl Inbound {
    pub fn new() -> Self {
        Inbound { cipher: None, acc: Vec::with_capacity(8 << 10), read: 0, threshold: -1, inflater: None, scratch: Vec::new() }
    }
    pub fn set_key(&mut self, key: &[u8; 16]) {
        self.cipher = Some(Dec::new(key.into(), key.into()));
    }
    pub fn set_threshold(&mut self, t: i32) {
        self.threshold = t;
    }
    /// Give back buffer memory beyond `keep` bytes (the largest packet ever seen otherwise stays
    /// allocated). Call when no frame borrowed from `self` is alive.
    pub fn trim(&mut self, keep: usize) {
        if self.read == self.acc.len() {
            self.acc.clear();
            self.read = 0;
        }
        if self.acc.capacity() > keep && self.acc.len() - self.read <= keep {
            self.acc.drain(..self.read);
            self.read = 0;
            self.acc.shrink_to(keep);
        }
        if self.scratch.capacity() > keep {
            self.scratch = Vec::new();
        }
    }
    /// Append bytes read from the socket.
    pub fn feed(&mut self, data: &[u8]) {
        if self.read > 0 && self.read == self.acc.len() {
            self.acc.clear();
            self.read = 0;
        } else if self.read > (1 << 20) {
            self.acc.drain(..self.read);
            self.read = 0;
        }
        let start = self.acc.len();
        self.acc.extend_from_slice(data);
        if let Some(c) = &mut self.cipher {
            for b in self.acc[start..].chunks_mut(1) {
                c.decrypt_block_mut(GenericArray::from_mut_slice(b));
            }
        }
    }
    /// Next complete frame (packet id varint + body), or None if more bytes are needed.
    /// The returned slice is valid until the next call on `self`.
    pub fn next_frame(&mut self) -> Res<Option<&[u8]>> {
        let buf = &self.acc[self.read..];
        // varint21 length
        let mut len = 0usize;
        let mut hdr = 0usize;
        loop {
            if hdr >= buf.len() {
                return Ok(None);
            }
            let b = buf[hdr];
            len |= ((b & 0x7f) as usize) << (7 * hdr);
            hdr += 1;
            if b & 0x80 == 0 {
                break;
            }
            if hdr >= 3 {
                return Err(WireError::Bad("length wider than 21-bit"));
            }
        }
        if buf.len() < hdr + len {
            return Ok(None);
        }
        let start = self.read + hdr;
        self.read = start + len;
        if self.threshold < 0 {
            return Ok(Some(&self.acc[start..start + len]));
        }
        let frame = &self.acc[start..start + len];
        let mut r = crate::wire::Rd::new(frame);
        let ulen = r.varint()?;
        if ulen == 0 {
            return Ok(Some(&self.acc[start + r.pos..start + len]));
        }
        let ulen = ulen as usize;
        if ulen > MAX_UNCOMPRESSED {
            return Err(WireError::TooLong { len: ulen, max: MAX_UNCOMPRESSED });
        }
        // `CompressionDecoder`: inflate into exactly `ulen` bytes; fewer or more is an error.
        self.scratch.clear();
        self.scratch.resize(ulen, 0);
        let inflater = self.inflater.get_or_insert_with(libdeflater::Decompressor::new);
        let n = inflater.zlib_decompress(&frame[r.pos..], &mut self.scratch).map_err(|e| match e {
            libdeflater::DecompressionError::InsufficientSpace => WireError::Bad("badly compressed packet"),
            e => WireError::BadOwned(format!("inflate: {e}")),
        })?;
        if n != ulen {
            return Err(WireError::Bad("badly compressed packet"));
        }
        Ok(Some(&self.scratch))
    }
}

/// Outbound half: compress -> frame -> encrypt.
pub struct Outbound {
    cipher: Option<Enc>,
    threshold: i32,
    /// Created on the first packet that is compressed: it is reset before every packet, so when
    /// it was created does not change a byte, and most clients never send a packet that large.
    deflater: Option<Compress>,
    tmp: Vec<u8>,
}

impl Default for Outbound {
    fn default() -> Self {
        Self::new()
    }
}

impl Outbound {
    pub fn new() -> Self {
        // java.util.zip.Deflater(): DEFAULT_COMPRESSION, zlib wrapper. flate2's "zlib" backend is
        // stock zlib, the same library the JDK uses, so compressed bytes match too.
        Outbound { cipher: None, threshold: -1, deflater: None, tmp: Vec::new() }
    }
    pub fn set_key(&mut self, key: &[u8; 16]) {
        self.cipher = Some(Enc::new(key.into(), key.into()));
    }
    pub fn set_threshold(&mut self, t: i32) {
        self.threshold = t;
    }
    /// Append one wire-ready packet to `out` given its frame (packet id varint + body).
    pub fn write(&mut self, frame: &[u8], out: &mut Vec<u8>) {
        let start = out.len();
        let mut w = Wr { buf: std::mem::take(out) };
        if self.threshold < 0 {
            w.varint(frame.len() as i32);
            w.raw(frame);
        } else if (frame.len() as i32) < self.threshold {
            w.varint(frame.len() as i32 + 1);
            w.varint(0);
            w.raw(frame);
        } else {
            self.tmp.clear();
            self.tmp.reserve(frame.len() / 2 + 64);
            let deflater = self.deflater.get_or_insert_with(|| Compress::new(Compression::default(), true));
            deflater.reset();
            let mut input = frame;
            loop {
                let before = deflater.total_in();
                if self.tmp.capacity() - self.tmp.len() < 1024 {
                    self.tmp.reserve(8192);
                }
                let st = deflater.compress_vec(input, &mut self.tmp, FlushCompress::Finish).expect("deflate");
                input = &input[(deflater.total_in() - before) as usize..];
                if st == Status::StreamEnd {
                    break;
                }
            }
            w.varint((varint_len(frame.len() as i32) + self.tmp.len()) as i32);
            w.varint(frame.len() as i32);
            w.raw(&self.tmp);
        }
        *out = w.buf;
        if let Some(c) = &mut self.cipher {
            for b in out[start..].chunks_mut(1) {
                c.encrypt_block_mut(GenericArray::from_mut_slice(b));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_all_modes() {
        let key = [7u8; 16];
        let mut o = Outbound::new();
        let mut i = Inbound::new();
        let small = vec![1u8, 2, 3];
        let big: Vec<u8> = (0..5000u32).map(|x| (x % 17) as u8).collect();
        let mut wire = Vec::new();
        o.write(&small, &mut wire);
        i.feed(&wire);
        assert_eq!(i.next_frame().unwrap().unwrap(), &small[..]);
        o.set_threshold(256);
        i.set_threshold(256);
        o.set_key(&key);
        i.set_key(&key);
        wire.clear();
        o.write(&small, &mut wire);
        o.write(&big, &mut wire);
        o.write(&small, &mut wire);
        // feed in awkward pieces
        for c in wire.chunks(7) {
            i.feed(c);
        }
        assert_eq!(i.next_frame().unwrap().unwrap(), &small[..]);
        assert_eq!(i.next_frame().unwrap().unwrap(), &big[..]);
        assert_eq!(i.next_frame().unwrap().unwrap(), &small[..]);
        assert!(i.next_frame().unwrap().is_none());
    }
}
