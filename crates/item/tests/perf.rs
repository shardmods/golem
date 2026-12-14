//! Size and throughput sanity checks (`cargo test -p golem-item --test perf -- --nocapture`).

use golem::version::Version;
use golem::wire::{Rd, Wr};
use golem_item::component::{Component, Value};
use golem_item::{HashedStack, ItemStack, Registries};
use std::time::Instant;

#[test]
fn sizes() {
    eprintln!(
        "size_of: ItemStack {}  Component {}  Value {}",
        std::mem::size_of::<ItemStack>(),
        std::mem::size_of::<Component>(),
        std::mem::size_of::<Value>()
    );
    assert!(std::mem::size_of::<ItemStack>() <= 16);
    assert!(std::mem::size_of::<Value>() <= 56, "keep big component payloads boxed");
}

#[test]
fn throughput() {
    let v = Version::V26_2;
    let regs = Registries::vanilla(v);
    let text = std::fs::read_to_string(format!("{}/data/26.2/stacks.txt", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let unhex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect() };
    let samples: Vec<Vec<u8>> = text.lines().map(|l| unhex(l.split('\t').nth(1).unwrap())).collect();
    let plain: Vec<&Vec<u8>> = samples.iter().filter(|b| b.len() <= 5).collect();
    let bytes: usize = samples.iter().map(|b| b.len()).sum();

    let t = Instant::now();
    let rounds = 20;
    let mut n = 0usize;
    for _ in 0..rounds {
        for b in &samples {
            let s = ItemStack::decode(&mut Rd::new(b), v).unwrap();
            n += s.count as usize;
        }
    }
    let dt = t.elapsed();
    eprintln!("decode: {} stacks, {:.1} MB/s, {:.0} ns/stack (mixed, mostly patched)", samples.len() * rounds, (bytes * rounds) as f64 / 1e6 / dt.as_secs_f64(), dt.as_nanos() as f64 / (samples.len() * rounds) as f64);

    let t = Instant::now();
    let rounds = 2000;
    for _ in 0..rounds {
        for b in &plain {
            let s = ItemStack::decode(&mut Rd::new(b), v).unwrap();
            n += s.count as usize;
        }
    }
    let dt = t.elapsed();
    eprintln!("decode (no patch): {:.1} ns/stack over {} stacks", dt.as_nanos() as f64 / (plain.len() * rounds) as f64, plain.len());

    let stacks: Vec<ItemStack> = samples.iter().map(|b| ItemStack::decode(&mut Rd::new(b), v).unwrap()).collect();
    let t = Instant::now();
    let mut w = Wr::new();
    for _ in 0..20 {
        for s in &stacks {
            w.clear();
            s.encode(&mut w, v);
            n += w.buf.len();
        }
    }
    let dt = t.elapsed();
    eprintln!("encode: {:.0} ns/stack", dt.as_nanos() as f64 / (stacks.len() * 20) as f64);

    let t = Instant::now();
    let mut ok = 0;
    for s in &stacks {
        if HashedStack::create(s, regs).is_ok() {
            ok += 1;
        }
    }
    let dt = t.elapsed();
    eprintln!("hash: {:.0} ns/stack ({} hashable)", dt.as_nanos() as f64 / stacks.len() as f64, ok);
    assert!(n > 0);
}
