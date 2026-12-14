//! golem_menu::search against the real client's creative search trees (golden/data/<ver>/search.txt,
//! written by `GOLDEN_CLIENT=1 golden/run.sh <ver> -- 0 0 <dir> search`).

use golem::version::Version;
use golem_item::Reg;
use golem_menu::creative_tabs::{tabs, TabType};
use golem_menu::search::SearchTree;
use golem_menu::Env;

fn check(v: Version, dir: &str) -> (usize, usize) {
    let path = format!("{dir}/{}/search.txt", match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    });
    let Ok(text) = std::fs::read_to_string(&path) else { return (0, 0) };
    let t = tabs(v);
    let search = t.sets[0].iter().find(|x| x.ty == TabType::Search).expect("search tab");
    let env = Env::vanilla(v);
    let names: Vec<Vec<String>> = search.item_index.iter().map(|&i| t.creative_lines[i].clone()).collect();
    let ids: Vec<Vec<String>> = search.items.iter().map(|s| vec![env.regs.name(Reg::ITEM, s.item).unwrap_or("").to_owned()]).collect();
    let tag_ids: Vec<Vec<String>> = search
        .items
        .iter()
        .map(|s| env.tags.iter().filter_map(|(k, tag)| k.strip_prefix("item/").filter(|_| tag.ids.contains(&s.item)).map(str::to_owned)).collect())
        .collect();
    let by_name = SearchTree::full_text(names, ids);
    let by_tag = SearchTree::ids(tag_ids);
    let (mut n, mut bad) = (0, 0);
    for line in text.lines().filter(|l| l.starts_with("Q ")) {
        let mut f = line[2..].split('\t');
        let (kind, query) = (f.next().unwrap(), f.next().unwrap());
        let count: usize = f.next().unwrap().parse().unwrap();
        let hash = u64::from_str_radix(f.next().unwrap(), 16).unwrap();
        let got = if kind == "tag" { by_tag.search(query) } else { by_name.search(query) };
        let mut h: u64 = 0xcbf29ce484222325;
        for i in &got {
            for b in format!("{i},").bytes() {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        n += 1;
        if (got.len(), h) != (count, hash) {
            bad += 1;
            if bad <= 5 {
                eprintln!("{v:?} {kind} {query:?}: vanilla {count} results, golem {} {:?}..", got.len(), &got[..got.len().min(8)]);
            }
        }
    }
    eprintln!("{v:?} search: {}/{n} queries exact", n - bad);
    (n, bad)
}

#[test]
fn search_golden() {
    let dir = std::env::var("GOLDEN_DIR").unwrap_or_else(|_| format!("{}/golden/data", env!("CARGO_MANIFEST_DIR")));
    let mut total = 0;
    for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
        let (n, bad) = check(v, &dir);
        total += n;
        assert_eq!(bad, 0, "{v:?}");
    }
    assert!(total > 0, "no search goldens in {dir}");
}
