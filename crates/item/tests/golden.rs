//! Golden tests against data produced by the real game (`golden/run.sh`):
//!  (a) every sample stack decodes and re-encodes byte-exactly (optional + untrusted forms),
//!  (b) every component hash and every `HashedStack` equals the real client's.

use golem::version::Version;
use golem::wire::{Rd, Wr};
use golem_item::hashed::component_hash;
use golem_item::{HashCx, HashedStack, Hv, ItemStack, Kind, Registries};
use std::collections::BTreeMap;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn data(v: Version, file: &str) -> String {
    let dir = match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    };
    std::fs::read_to_string(format!("{}/data/{dir}/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Optional debug dump written next to the harness build (not checked in): sample index + type id -> NbtOps rendering.
fn debug_dump(v: Version) -> BTreeMap<(usize, i32), String> {
    let dir = match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    };
    let mut m = BTreeMap::new();
    if let Ok(s) = std::fs::read_to_string(format!("{}/golden/build/{dir}/debug/stacks.debug.txt", env!("CARGO_MANIFEST_DIR"))) {
        for line in s.lines() {
            let f: Vec<&str> = line.splitn(5, '\t').collect();
            if f.len() == 5 {
                m.insert((f[0].parse().unwrap_or(0), f[1].parse().unwrap_or(0)), f[4].to_owned());
            }
        }
    }
    m
}

struct Tally {
    samples: usize,
    codec_ok: usize,
    untrusted_ok: usize,
    comps: usize,
    comp_hash_ok: usize,
    stacks_hash_ok: usize,
    stacks_hashable: usize,
    codec_fail_kinds: BTreeMap<String, usize>,
    hash_fail_kinds: BTreeMap<String, usize>,
}

fn run(v: Version) -> Tally {
    let regs = Registries::vanilla(v);
    let dbg = debug_dump(v);
    let mut t = Tally {
        samples: 0,
        codec_ok: 0,
        untrusted_ok: 0,
        comps: 0,
        comp_hash_ok: 0,
        stacks_hash_ok: 0,
        stacks_hashable: 0,
        codec_fail_kinds: BTreeMap::new(),
        hash_fail_kinds: BTreeMap::new(),
    };
    let mut shown = 0;
    let verbose: usize = std::env::var("GOLDEN_VERBOSE").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
    let only = std::env::var("GOLDEN_KIND").ok();
    for (idx, line) in data(v, "stacks.txt").lines().enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        assert!(f.len() >= 4, "bad golden line {idx}");
        // Raw samples (hand-assembled bytes) have no untrusted form: the real client would re-encode its sanitised stack.
        let raw = f[2] == "-";
        let (label, opt, untrusted, hashed) = (f[0], unhex(f[1]), if raw { Vec::new() } else { unhex(f[2]) }, f[3]);
        let comps = f.get(4).copied().unwrap_or("");
        t.samples += 1;

        // (a) codec round trip
        let mut r = Rd::new(&opt);
        let mut stack = match ItemStack::decode(&mut r, v) {
            Ok(s) if r.remaining() == 0 => s,
            other => {
                // attribute the failure to the first component type of the sample
                let kind = comps.split(';').next().and_then(|c| c.split(':').next()).and_then(|i| i.parse().ok()).and_then(|i| Kind::from_id(v, i));
                *t.codec_fail_kinds.entry(format!("{kind:?}")).or_default() += 1;
                if shown < verbose {
                    shown += 1;
                    eprintln!("[{v:?}] DECODE FAIL {label}: {:?} (remaining {})\n   {}", other.err(), r.remaining(), f[1]);
                }
                continue;
            }
        };
        let mut w = Wr::new();
        stack.encode(&mut w, v);
        if w.buf == opt {
            t.codec_ok += 1;
        } else {
            *t.codec_fail_kinds.entry("re-encode".into()).or_default() += 1;
            if shown < verbose {
                shown += 1;
                eprintln!("[{v:?}] REENCODE MISMATCH {label}\n   want {}\n   got  {}", f[1], hex(&w.buf));
            }
        }
        let mut w = Wr::new();
        stack.encode_untrusted(&mut w, v);
        let mut r = Rd::new(&untrusted);
        let from_untrusted = ItemStack::decode_untrusted(&mut r, v);
        if raw {
            // must at least survive our own untrusted round trip
            let mut r2 = Rd::new(&w.buf);
            if ItemStack::decode_untrusted(&mut r2, v).as_ref().ok() == Some(&stack) {
                t.untrusted_ok += 1;
            }
            // what the client holds after PatchedDataComponentMap.fromPatch
            stack.sanitize(v);
        } else if w.buf == untrusted && from_untrusted.as_ref().ok() == Some(&stack) && r.remaining() == 0 {
            t.untrusted_ok += 1;
        } else if shown < verbose {
            shown += 1;
            eprintln!("[{v:?}] UNTRUSTED MISMATCH {label}\n   want {}\n   got  {}", f[2], hex(&w.buf));
        }

        // (b) hashes
        let mut all_ok = true;
        let wanted: BTreeMap<i32, &str> = comps.split(';').filter_map(|c| c.split_once(':')).map(|(i, h)| (i.parse().unwrap(), h)).collect();
        assert_eq!(wanted.len(), stack.patch().added.len(), "component count mismatch in {label}");
        for c in stack.patch().added.iter() {
            let want = *wanted.get(&c.kind.id(v).unwrap()).unwrap_or_else(|| panic!("component {} missing from golden line {label}", c.kind.name()));
            if let Some(k) = &only {
                if c.kind.name() != k {
                    continue;
                }
            }
            t.comps += 1;
            let got = component_hash(c, regs);
            let ok = match (&got, want) {
                (Err(_), "!") => true,
                (Ok(h), w) => w.parse::<i32>().ok() == Some(*h),
                _ => false,
            };
            if ok {
                t.comp_hash_ok += 1;
            } else {
                all_ok = false;
                *t.hash_fail_kinds.entry(c.kind.name().to_owned()).or_default() += 1;
                if shown < verbose {
                    shown += 1;
                    let cx = HashCx::new(regs);
                    let hv = c.hv(&cx);
                    eprintln!(
                        "[{v:?}] HASH MISMATCH {label} / {}: want {want} got {got:?}\n   ours: {}\n   game: {}",
                        c.kind.name(),
                        hv.dump(),
                        dbg.get(&(idx, c.kind.id(v).unwrap())).map(|s| s.as_str()).unwrap_or("<no debug dump>")
                    );
                }
            }
        }
        if hashed != "!" {
            t.stacks_hashable += 1;
            match HashedStack::create(&stack, regs) {
                Ok(h) => {
                    let mut w = Wr::new();
                    h.clone().sorted(v).encode(&mut w, v);
                    let want = unhex(hashed);
                    let mut r = Rd::new(&want);
                    let decoded = HashedStack::decode(&mut r, v).unwrap();
                    if w.buf == want && decoded == h.clone().sorted(v) && h.matches(&stack, regs) {
                        t.stacks_hash_ok += 1;
                    } else if all_ok && shown < verbose {
                        shown += 1;
                        eprintln!("[{v:?}] HASHED STACK MISMATCH {label}\n   want {hashed}\n   got  {}", hex(&w.buf));
                    }
                }
                Err(e) => {
                    if all_ok && shown < verbose {
                        shown += 1;
                        eprintln!("[{v:?}] HASHED STACK ERROR {label}: {e}");
                    }
                }
            }
        } else if HashedStack::create(&stack, regs).is_err() {
            // the real client fails to hash this stack too
        } else {
            *t.hash_fail_kinds.entry("should-fail".into()).or_default() += 1;
        }
    }
    eprintln!(
        "[{v:?}] samples {}  codec {}/{}  untrusted {}/{}  component hashes {}/{}  hashed stacks {}/{}",
        t.samples, t.codec_ok, t.samples, t.untrusted_ok, t.samples, t.comp_hash_ok, t.comps, t.stacks_hash_ok, t.stacks_hashable
    );
    if !t.codec_fail_kinds.is_empty() {
        eprintln!("[{v:?}] codec failures by first component: {:?}", t.codec_fail_kinds);
    }
    if !t.hash_fail_kinds.is_empty() {
        eprintln!("[{v:?}] hash failures by component: {:?}", t.hash_fail_kinds);
    }
    t
}

fn check(v: Version) {
    let t = run(v);
    assert_eq!(t.codec_ok, t.samples, "codec round trip");
    assert_eq!(t.untrusted_ok, t.samples, "untrusted round trip");
    assert_eq!(t.comp_hash_ok, t.comps, "component hashes");
    assert_eq!(t.stacks_hash_ok, t.stacks_hashable, "hashed stacks");
}

#[test]
fn golden_26_2() {
    check(Version::V26_2);
}
#[test]
fn golden_26_1() {
    check(Version::V26_1);
}
#[test]
fn golden_26_3() {
    check(Version::V26_3);
}

/// Adjacent network types: decode -> re-encode must be byte-exact.
fn check_misc(v: Version) {
    use golem_item::chat::{ChatTypeBound, NumberFormat};
    use golem_item::display::{RecipeDisplay, RecipeDisplayEntry, SlotDisplay};
    use golem_item::particle::Particle;
    use golem_item::trade::{ItemCost, MerchantOffer, MerchantOffers};
    use golem_item::{HolderSet, Wire};
    fn rt<T: Wire>(bytes: &[u8], v: Version) -> Result<(), String> {
        let mut r = Rd::new(bytes);
        let x = T::dec(&mut r, v).map_err(|e| format!("decode: {e}"))?;
        if r.remaining() != 0 {
            return Err(format!("{} trailing bytes", r.remaining()));
        }
        let mut w = Wr::new();
        x.enc(&mut w, v);
        if w.buf != bytes {
            return Err(format!("re-encode differs: {}", hex(&w.buf)));
        }
        Ok(())
    }
    let mut total: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut shown = 0;
    for line in data(v, "misc.txt").lines() {
        let (kind, h) = line.split_once('\t').unwrap();
        let b = unhex(h);
        let res = match kind {
            "particle" => rt::<Particle>(&b, v),
            "recipe_display" => rt::<RecipeDisplay>(&b, v),
            "recipe_display_entry" => rt::<RecipeDisplayEntry>(&b, v),
            "slot_display" => rt::<SlotDisplay>(&b, v),
            "ingredient" => rt::<HolderSet>(&b, v),
            "item_cost" => rt::<ItemCost>(&b, v),
            "merchant_offer" => rt::<MerchantOffer>(&b, v),
            "merchant_offers" => rt::<MerchantOffers>(&b, v),
            "number_format" => rt::<NumberFormat>(&b, v),
            "chat_type_bound" => rt::<ChatTypeBound>(&b, v),
            other => Err(format!("unknown golden kind {other}")),
        };
        let e = total.entry(kind.to_owned()).or_default();
        e.1 += 1;
        match res {
            Ok(()) => e.0 += 1,
            Err(msg) => {
                if shown < 8 {
                    shown += 1;
                    eprintln!("[{v:?}] MISC FAIL {kind}: {msg}\n   {h}");
                }
            }
        }
    }
    eprintln!("[{v:?}] misc: {}", total.iter().map(|(k, (ok, n))| format!("{k} {ok}/{n}")).collect::<Vec<_>>().join("  "));
    assert!(!total.is_empty(), "no misc samples");
    for (k, (ok, n)) in &total {
        assert_eq!(ok, n, "{k}");
    }
}

#[test]
fn misc_26_2() {
    check_misc(Version::V26_2);
}
#[test]
fn misc_26_1() {
    check_misc(Version::V26_1);
}
#[test]
fn misc_26_3() {
    check_misc(Version::V26_3);
}
