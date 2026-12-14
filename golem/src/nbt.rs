//! NBT as it appears on the network (nameless root, `NbtAccounter`-free), with a fast
//! skip path for payloads nobody looks at.

use crate::wire::{Rd, Res, WireError, Wr};

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<Tag>),
    /// Insertion-ordered, like the wire. Lookups are linear; compounds are small.
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::End => 0,
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(v) => v.iter().find(|(k, _)| k == key).map(|(_, t)| t),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Tag::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Tag::Byte(v) => Some(*v as i64),
            Tag::Short(v) => Some(*v as i64),
            Tag::Int(v) => Some(*v as i64),
            Tag::Long(v) => Some(*v),
            Tag::Float(v) => Some(*v as i64),
            Tag::Double(v) => Some(*v as i64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Tag::Byte(v) => Some(*v as f64),
            Tag::Short(v) => Some(*v as f64),
            Tag::Int(v) => Some(*v as f64),
            Tag::Long(v) => Some(*v as f64),
            Tag::Float(v) => Some(*v as f64),
            Tag::Double(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Tag]> {
        match self {
            Tag::List(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_compound(&self) -> Option<&[(String, Tag)]> {
        match self {
            Tag::Compound(v) => Some(v),
            _ => None,
        }
    }
}

const MAX_DEPTH: usize = 512;

/// Java "modified UTF-8" (`DataInput.readUTF`): u16 length, NUL as C0 80, astral chars as
/// CESU-8 surrogate pairs.
fn read_mutf8(r: &mut Rd) -> Res<String> {
    let n = r.u16()? as usize;
    let b = r.take(n)?;
    if b.is_ascii() {
        // SAFETY: ASCII is valid UTF-8.
        return Ok(unsafe { std::str::from_utf8_unchecked(b) }.to_owned());
    }
    let mut units: Vec<u16> = Vec::with_capacity(n);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            units.push(c as u16);
            i += 1;
        } else if c >> 5 == 0b110 && i + 1 < b.len() {
            units.push(((c as u16 & 0x1f) << 6) | (b[i + 1] as u16 & 0x3f));
            i += 2;
        } else if c >> 4 == 0b1110 && i + 2 < b.len() {
            units.push(((c as u16 & 0x0f) << 12) | ((b[i + 1] as u16 & 0x3f) << 6) | (b[i + 2] as u16 & 0x3f));
            i += 3;
        } else {
            return Err(WireError::BadUtf8);
        }
    }
    Ok(String::from_utf16_lossy(&units))
}

fn write_mutf8(w: &mut Wr, s: &str) {
    if s.is_ascii() && !s.as_bytes().contains(&0) {
        w.u16(s.len() as u16);
        w.raw(s.as_bytes());
        return;
    }
    let mut out = Vec::with_capacity(s.len() + 8);
    for u in s.encode_utf16() {
        if u != 0 && u < 0x80 {
            out.push(u as u8);
        } else if u < 0x800 {
            out.push(0xC0 | (u >> 6) as u8);
            out.push(0x80 | (u & 0x3f) as u8);
        } else {
            out.push(0xE0 | (u >> 12) as u8);
            out.push(0x80 | ((u >> 6) & 0x3f) as u8);
            out.push(0x80 | (u & 0x3f) as u8);
        }
    }
    w.u16(out.len() as u16);
    w.raw(&out);
}

fn read_payload(r: &mut Rd, id: u8, depth: usize) -> Res<Tag> {
    if depth > MAX_DEPTH {
        return Err(WireError::Bad("nbt too deep"));
    }
    Ok(match id {
        0 => Tag::End,
        1 => Tag::Byte(r.i8()?),
        2 => Tag::Short(r.i16()?),
        3 => Tag::Int(r.i32()?),
        4 => Tag::Long(r.i64()?),
        5 => Tag::Float(r.f32()?),
        6 => Tag::Double(r.f64()?),
        7 => {
            let n = r.i32()?.max(0) as usize;
            Tag::ByteArray(r.take(n)?.iter().map(|b| *b as i8).collect())
        }
        8 => Tag::String(read_mutf8(r)?),
        9 => {
            let et = r.u8()?;
            let n = r.i32()?.max(0) as usize;
            if et == 0 && n > 0 {
                return Err(WireError::Bad("nbt list of end tags"));
            }
            let mut v = Vec::with_capacity(n.min(r.remaining()));
            for _ in 0..n {
                v.push(read_payload(r, et, depth + 1)?);
            }
            Tag::List(v)
        }
        10 => {
            let mut v = Vec::new();
            loop {
                let t = r.u8()?;
                if t == 0 {
                    break;
                }
                let name = read_mutf8(r)?;
                let val = read_payload(r, t, depth + 1)?;
                // Java's CompoundTag is a map: a repeated key replaces the earlier value.
                if let Some(e) = v.iter_mut().find(|(k, _): &&mut (String, Tag)| *k == name) {
                    e.1 = val;
                } else {
                    v.push((name, val));
                }
            }
            Tag::Compound(v)
        }
        11 => {
            let n = r.i32()?.max(0) as usize;
            let mut v = Vec::with_capacity(n.min(r.remaining() / 4));
            for _ in 0..n {
                v.push(r.i32()?);
            }
            Tag::IntArray(v)
        }
        12 => {
            let n = r.i32()?.max(0) as usize;
            let mut v = Vec::with_capacity(n.min(r.remaining() / 8));
            for _ in 0..n {
                v.push(r.i64()?);
            }
            Tag::LongArray(v)
        }
        _ => return Err(WireError::Bad("bad nbt tag id")),
    })
}

fn skip_payload(r: &mut Rd, id: u8, depth: usize) -> Res<()> {
    if depth > MAX_DEPTH {
        return Err(WireError::Bad("nbt too deep"));
    }
    match id {
        0 => {}
        1 => {
            r.take(1)?;
        }
        2 => {
            r.take(2)?;
        }
        3 | 5 => {
            r.take(4)?;
        }
        4 | 6 => {
            r.take(8)?;
        }
        7 => {
            let n = r.i32()?.max(0) as usize;
            r.take(n)?;
        }
        8 => {
            let n = r.u16()? as usize;
            r.take(n)?;
        }
        9 => {
            let et = r.u8()?;
            let n = r.i32()?.max(0) as usize;
            let fixed = match et {
                1 => 1,
                2 => 2,
                3 | 5 => 4,
                4 | 6 => 8,
                _ => 0,
            };
            if fixed != 0 {
                r.take(n.checked_mul(fixed).ok_or(WireError::Bad("nbt list too long"))?)?;
            } else {
                for _ in 0..n {
                    skip_payload(r, et, depth + 1)?;
                }
            }
        }
        10 => loop {
            let t = r.u8()?;
            if t == 0 {
                break;
            }
            let n = r.u16()? as usize;
            r.take(n)?;
            skip_payload(r, t, depth + 1)?;
        },
        11 => {
            let n = r.i32()?.max(0) as usize;
            r.take(n.checked_mul(4).ok_or(WireError::Bad("nbt array too long"))?)?;
        }
        12 => {
            let n = r.i32()?.max(0) as usize;
            r.take(n.checked_mul(8).ok_or(WireError::Bad("nbt array too long"))?)?;
        }
        _ => return Err(WireError::Bad("bad nbt tag id")),
    }
    Ok(())
}

fn write_payload(w: &mut Wr, t: &Tag) {
    match t {
        Tag::End => {}
        Tag::Byte(v) => w.i8(*v),
        Tag::Short(v) => w.i16(*v),
        Tag::Int(v) => w.i32(*v),
        Tag::Long(v) => w.i64(*v),
        Tag::Float(v) => w.f32(*v),
        Tag::Double(v) => w.f64(*v),
        Tag::ByteArray(v) => {
            w.i32(v.len() as i32);
            for b in v {
                w.i8(*b);
            }
        }
        Tag::String(s) => write_mutf8(w, s),
        Tag::List(v) => {
            // Java writes the element type of the first element (lists are homogeneous once
            // built through ListTag; heterogeneous lists are wrapped into compounds by the game).
            w.u8(v.first().map(|t| t.id()).unwrap_or(0));
            w.i32(v.len() as i32);
            for t in v {
                write_payload(w, t);
            }
        }
        Tag::Compound(v) => {
            for (k, t) in v {
                w.u8(t.id());
                write_mutf8(w, k);
                write_payload(w, t);
            }
            w.u8(0);
        }
        Tag::IntArray(v) => {
            w.i32(v.len() as i32);
            for x in v {
                w.i32(*x);
            }
        }
        Tag::LongArray(v) => {
            w.i32(v.len() as i32);
            for x in v {
                w.i64(*x);
            }
        }
    }
}

pub trait NbtRd {
    /// Network NBT: tag id then payload, no root name. `End` means "null".
    fn nbt(&mut self) -> Res<Tag>;
    /// Advance past one network NBT value without building it.
    fn skip_nbt(&mut self) -> Res<()>;
    /// The raw bytes of one network NBT value.
    fn nbt_raw(&mut self) -> Res<&[u8]>;
}

impl<'a> NbtRd for Rd<'a> {
    fn nbt(&mut self) -> Res<Tag> {
        let id = self.u8()?;
        read_payload(self, id, 0)
    }
    fn skip_nbt(&mut self) -> Res<()> {
        let id = self.u8()?;
        skip_payload(self, id, 0)
    }
    fn nbt_raw(&mut self) -> Res<&[u8]> {
        let start = self.pos;
        self.skip_nbt()?;
        Ok(&self.buf[start..self.pos])
    }
}

pub fn write_nbt(w: &mut Wr, t: &Tag) {
    w.u8(t.id());
    write_payload(w, t);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let t = Tag::Compound(vec![
            ("a".into(), Tag::Int(5)),
            ("s".into(), Tag::String("héllo \u{1F600}".into())),
            ("l".into(), Tag::List(vec![Tag::Double(1.5), Tag::Double(-2.0)])),
            ("la".into(), Tag::LongArray(vec![1, 2, 3])),
            ("c".into(), Tag::Compound(vec![("x".into(), Tag::Byte(1))])),
        ]);
        let mut w = Wr::new();
        write_nbt(&mut w, &t);
        let mut r = Rd::new(&w.buf);
        assert_eq!(r.nbt().unwrap(), t);
        assert_eq!(r.remaining(), 0);
        let mut r = Rd::new(&w.buf);
        r.skip_nbt().unwrap();
        assert_eq!(r.remaining(), 0);
    }
}
