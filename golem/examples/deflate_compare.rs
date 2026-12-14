//! Compression byte-identity check, Rust side: compresses every sample with
//! `golem::net::Outbound` and compares with what the JDK's `Deflater` produced
//! (`crates/driver/tools/DeflateRef.java`). Run through `crates/driver/tools/compression_check.py`.
//!
//!   deflate_compare samples.bin java-out.bin
use golem::net::Outbound;
use golem::wire::Rd;

fn read_all(path: &str) -> Vec<Vec<u8>> {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let n = u32::from_be_bytes(b[0..4].try_into().unwrap()) as usize;
    let mut p = 4;
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        let len = u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize;
        v.push(b[p + 4..p + 4 + len].to_vec());
        p += 4 + len;
    }
    v
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let samples = read_all(&a[1]);
    let java = read_all(&a[2]);
    assert_eq!(samples.len(), java.len());
    let mut out = Outbound::new();
    out.set_threshold(0); // compress everything, one reused deflater as in CompressionEncoder
    let (mut same, mut differ, mut bytes_in, mut bytes_out) = (0usize, 0usize, 0usize, 0usize);
    let mut first: Option<String> = None;
    for (k, (s, j)) in samples.iter().zip(&java).enumerate() {
        let mut wire = Vec::new();
        out.write(s, &mut wire);
        // wire = varint(total) varint(uncompressed length) deflated
        let mut r = Rd::new(&wire);
        let total = r.varint().unwrap() as usize;
        let start = r.pos;
        let ulen = r.varint().unwrap() as usize;
        assert_eq!(ulen, s.len());
        let ours = &wire[r.pos..start + total];
        bytes_in += s.len();
        bytes_out += ours.len();
        if ours == &j[..] {
            same += 1;
        } else {
            differ += 1;
            if first.is_none() {
                let at = ours.iter().zip(j.iter()).position(|(x, y)| x != y).unwrap_or(ours.len().min(j.len()));
                first = Some(format!("sample {k}: {} bytes in, golem {} bytes out, java {} bytes out, first difference at byte {at}", s.len(), ours.len(), j.len()));
            }
        }
    }
    println!("samples {}  identical {same}  different {differ}  ({bytes_in} bytes in, {bytes_out} bytes out)", samples.len());
    if let Some(f) = first {
        println!("first difference: {f}");
        std::process::exit(1);
    }
}
