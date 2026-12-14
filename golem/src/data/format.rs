//! Container format of `golem/data/<ver>.bin`: a section directory plus little-endian readers.
//! The layout is documented in `extractor/README.md`.

pub const MAGIC: &[u8; 8] = b"GOLEMDAT";
pub const FORMAT_VERSION: u32 = 2;

pub struct File {
    bytes: &'static [u8],
    sections: Vec<([u8; 4], usize, usize)>,
}

impl File {
    pub fn open(bytes: &'static [u8]) -> Result<File, String> {
        if bytes.len() < 16 || &bytes[..8] != MAGIC {
            return Err("not a golem data file (bad magic)".into());
        }
        let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        if u32_at(8) != FORMAT_VERSION {
            return Err(format!("format version {} (this build reads {FORMAT_VERSION}); re-run the extractor", u32_at(8)));
        }
        let n = u32_at(12) as usize;
        if bytes.len() < 16 + n * 12 {
            return Err("truncated section directory".into());
        }
        let mut sections = Vec::with_capacity(n);
        for i in 0..n {
            let o = 16 + i * 12;
            let (off, len) = (u32_at(o + 4) as usize, u32_at(o + 8) as usize);
            if off.checked_add(len).is_none_or(|end| end > bytes.len()) {
                return Err("section out of bounds".into());
            }
            sections.push((bytes[o..o + 4].try_into().unwrap(), off, len));
        }
        Ok(File { bytes, sections })
    }

    pub fn section(&self, tag: &str) -> Result<Reader, String> {
        self.sections
            .iter()
            .find(|s| s.0 == tag.as_bytes())
            .map(|&(_, off, len)| Reader { bytes: &self.bytes[off..off + len], pos: 0 })
            .ok_or_else(|| format!("missing section {tag}"))
    }

    pub fn strings(&self) -> Result<Strings, String> {
        let mut r = self.section("STRS")?;
        let n = r.u32() as usize;
        let offsets = r.bytes((n + 1) * 4);
        let blob = std::str::from_utf8(r.rest()).map_err(|e| format!("string table is not UTF-8: {e}"))?;
        let offsets: Vec<u32> = offsets.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        if offsets.windows(2).any(|w| w[0] > w[1])
            || offsets.last().copied() != Some(blob.len() as u32)
            || offsets.iter().any(|&o| !blob.is_char_boundary(o as usize))
        {
            return Err("corrupt string table".into());
        }
        Ok(Strings { blob, offsets })
    }
}

pub struct Strings {
    blob: &'static str,
    offsets: Vec<u32>,
}

impl Strings {
    pub fn get(&self, id: u32) -> &'static str {
        &self.blob[self.offsets[id as usize] as usize..self.offsets[id as usize + 1] as usize]
    }
}

/// Little-endian cursor. Reading past the end panics (the data is embedded at build time, so a
/// short section is a build defect, and `GameData::parse` callers get a clear panic message).
pub struct Reader {
    bytes: &'static [u8],
    pos: usize,
}

impl Reader {
    #[inline]
    pub fn bytes(&mut self, n: usize) -> &'static [u8] {
        let b = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        b
    }
    #[inline]
    pub fn u8(&mut self) -> u8 {
        self.bytes(1)[0]
    }
    #[inline]
    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes(2).try_into().unwrap())
    }
    #[inline]
    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap())
    }
    #[inline]
    pub fn f32(&mut self) -> f32 {
        f32::from_bits(self.u32())
    }
    #[inline]
    pub fn f64(&mut self) -> f64 {
        f64::from_bits(u64::from_le_bytes(self.bytes(8).try_into().unwrap()))
    }
    pub fn rest(&mut self) -> &'static [u8] {
        let b = &self.bytes[self.pos..];
        self.pos = self.bytes.len();
        b
    }
    /// Every section must be consumed exactly: catches reader/writer layout drift.
    pub fn finish(&self, tag: &str) -> Result<(), String> {
        if self.pos == self.bytes.len() {
            Ok(())
        } else {
            Err(format!("section {tag}: {} trailing bytes", self.bytes.len() - self.pos))
        }
    }
}
