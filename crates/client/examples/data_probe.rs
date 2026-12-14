//! Scratch queries against the game data (development aid for the interact module).
use golem::data::{self, ShapeKind, StateFlags};
use golem::version::Version;
use std::collections::BTreeMap;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let v = match args.get(2).map(|s| s.as_str()) {
        Some("26.1.2") => Version::V26_1,
        Some("26.3") => Version::V26_3,
        _ => Version::V26_2,
    };
    let d = data::get(v);
    match args.get(1).map(|s| s.as_str()) {
        Some("outline") => {
            let mut m: BTreeMap<(String, u32), (usize, String)> = BTreeMap::new();
            for s in 0..d.num_states() as u32 {
                let st = d.state(s);
                let f = st.flags.0 & (StateFlags::OUTLINE_DYNAMIC | StateFlags::HAS_OFFSET);
                let inter = d.state_shape_id(s, ShapeKind::Interaction);
                if f != 0 || inter != 0 {
                    let b = d.state_block(s);
                    let e = m.entry((d.class_name(b.class).to_owned(), f | if inter != 0 { 1 } else { 0 })).or_default();
                    e.0 += 1;
                    if !e.1.contains(b.name) && e.1.len() < 80 {
                        e.1.push_str(b.name);
                        e.1.push(' ');
                    }
                }
            }
            for ((c, f), (n, names)) in m {
                println!("{c:30} ctx={} level={} pos={} off={} interaction={} states={n} {names}", f & StateFlags::OUTLINE_CTX != 0, f & StateFlags::OUTLINE_LEVEL != 0, f & StateFlags::OUTLINE_POS != 0, f & StateFlags::HAS_OFFSET != 0, f & 1);
            }
        }
        Some("classes") => {
            let mut m: BTreeMap<String, (usize, String)> = BTreeMap::new();
            for b in d.blocks() {
                let e = m.entry(d.class_name(b.class).to_owned()).or_default();
                e.0 += 1;
                if e.1.len() < 60 {
                    e.1.push_str(b.name.trim_start_matches("minecraft:"));
                    e.1.push(' ');
                }
            }
            println!("# block classes: {}", m.len());
            for (c, (n, names)) in &m {
                println!("B {c:40} {n:4} {names}");
            }
            let mut m: BTreeMap<String, (usize, String)> = BTreeMap::new();
            for it in d.items() {
                let e = m.entry(d.class_name(it.class).to_owned()).or_default();
                e.0 += 1;
                if e.1.len() < 60 {
                    e.1.push_str(it.name.trim_start_matches("minecraft:"));
                    e.1.push(' ');
                }
            }
            println!("# item classes: {}", m.len());
            for (c, (n, names)) in &m {
                println!("I {c:40} {n:4} {names}");
            }
        }
        _ => eprintln!("usage: data_probe outline|classes [version]"),
    }
}
