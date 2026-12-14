//! The creative inventory's tabs (`CreativeModeTabs`) as the real game builds them for a
//! vanilla server's registries and features, without and with operator permissions: dumped by
//! `golden/run.sh` (`Harness.dumpCreative`) into `data/<ver>/creative.txt`.

use golem::version::Version;
use golem::wire::Rd;
use golem_item::ItemStack;
use std::sync::OnceLock;

/// `CreativeModeTab.Type`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabType {
    Category,
    Inventory,
    Hotbar,
    Search,
}

/// One `CreativeModeTab`.
#[derive(Clone, Debug)]
pub struct Tab {
    /// Registry path (`building_blocks`, `search`, `inventory`, ...).
    pub name: String,
    pub ty: TabType,
    /// `row() == TOP`
    pub top: bool,
    pub column: i32,
    pub aligned_right: bool,
    pub can_scroll: bool,
    pub show_title: bool,
    /// `shouldDisplay()`
    pub display: bool,
    /// `getDisplayItems()` in order.
    pub items: Vec<ItemStack>,
    /// Each item's index in [`Tabs::stacks`].
    pub item_index: Vec<usize>,
}

/// The tabs in registry order (`allTabs()`), and the default tab's name.
#[derive(Clone, Debug)]
pub struct Tabs {
    pub default: String,
    /// `[without permissions, with permissions]`
    pub sets: [Vec<Tab>; 2],
    /// Every distinct stack of every tab.
    pub stacks: Vec<ItemStack>,
    /// `SessionSearchTrees.getTooltipLines` of each stack with the creative tooltip flag (the
    /// creative name search): formatting stripped, trimmed, empty lines dropped, in the client's
    /// language (en_us).
    pub creative_lines: Vec<Vec<String>>,
    /// The same with the normal flag, where it differs (the recipe-book search).
    pub normal_lines: std::collections::HashMap<usize, Vec<String>>,
    /// The normal-flag lines of each item's default stack, by item id.
    pub default_lines: std::collections::HashMap<i32, Vec<String>>,
    /// `getHoverName().getString()` of each stack in the real game (tests of `lang::hover_name`).
    pub hover_names: Vec<String>,
}

impl Tabs {
    /// Tooltip lines of a stack with the normal flag (`TooltipFlag.Default.NORMAL`): a creative
    /// stack with the same components, else the item's default stack when it has no patch.
    /// `None` when the dump has nothing for it.
    pub fn normal_tooltip(&self, s: &ItemStack) -> Option<&[String]> {
        if s.patch.as_ref().is_none_or(|p| p.is_empty()) {
            if let Some(l) = self.default_lines.get(&s.item) {
                return Some(l);
            }
        }
        let i = self.stacks.iter().position(|x| ItemStack::is_same_item_same_components(x, s))?;
        Some(self.normal_lines.get(&i).unwrap_or(&self.creative_lines[i]))
    }
}

static TABS: [OnceLock<Tabs>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect()
}

/// The vanilla creative tabs of a version.
pub fn tabs(v: Version) -> &'static Tabs {
    TABS[v.idx()].get_or_init(|| {
        let src = match v {
            Version::V26_1 => include_str!("../data/26.1.2/creative.txt"),
            Version::V26_2 => include_str!("../data/26.2/creative.txt"),
            Version::V26_3 => include_str!("../data/26.3/creative.txt"),
        };
        let mut stacks: Vec<ItemStack> = Vec::new();
        let mut t = Tabs { default: String::new(), sets: [Vec::new(), Vec::new()], stacks: Vec::new(), creative_lines: Vec::new(), normal_lines: Default::default(), default_lines: Default::default(), hover_names: Vec::new() };
        for line in src.lines() {
            // tooltip lines: "<tag> <index>\t<line>\t<line>..."
            if let Some(rest) = line.strip_prefix("H ") {
                let (idx, name) = rest.split_once('\t').unwrap_or((rest, ""));
                let idx: usize = idx.parse().unwrap_or(usize::MAX);
                if idx < stacks.len() {
                    t.hover_names.resize(stacks.len(), String::new());
                    t.hover_names[idx] = name.to_owned();
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("L ").or(line.strip_prefix("N ")).or(line.strip_prefix("D ")) {
                let mut parts = rest.split('\t');
                let idx: i64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(-1);
                let lines: Vec<String> = parts.map(str::to_owned).collect();
                match &line[..1] {
                    "L" => {
                        t.creative_lines.resize(stacks.len(), Vec::new());
                        if (idx as usize) < stacks.len() {
                            t.creative_lines[idx as usize] = lines;
                        }
                    }
                    "N" => {
                        t.normal_lines.insert(idx as usize, lines);
                    }
                    _ => {
                        t.default_lines.insert(idx as i32, lines);
                    }
                }
                continue;
            }
            let mut f = line.split_ascii_whitespace();
            match f.next() {
                Some("default") => t.default = f.next().unwrap_or("").to_owned(),
                Some("S") => stacks.push(ItemStack::decode(&mut Rd::new(&unhex(f.next().unwrap_or(""))), v).unwrap_or(ItemStack::EMPTY)),
                Some("T") => {
                    let perm: usize = f.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                    let name = f.next().unwrap_or("").to_owned();
                    let ty = match f.next() {
                        Some("INVENTORY") => TabType::Inventory,
                        Some("HOTBAR") => TabType::Hotbar,
                        Some("SEARCH") => TabType::Search,
                        _ => TabType::Category,
                    };
                    let top = f.next() == Some("TOP");
                    let mut n = || f.next().and_then(|x| x.parse::<i32>().ok()).unwrap_or(0);
                    let (column, aligned_right, can_scroll, show_title, display) = (n(), n() != 0, n() != 0, n() != 0, n() != 0);
                    let item_index: Vec<usize> = f.filter_map(|x| x.parse::<usize>().ok()).collect();
                    let items = item_index.iter().map(|&i| stacks[i].clone()).collect();
                    t.sets[perm.min(1)].push(Tab { name, ty, top, column, aligned_right, can_scroll, show_title, display, items, item_index });
                }
                _ => {}
            }
        }
        t.creative_lines.resize(stacks.len(), Vec::new());
        t.hover_names.resize(stacks.len(), String::new());
        t.stacks = stacks;
        t
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creative_tabs_load() {
        let mut all_bad = 0;
        for v in [Version::V26_1, Version::V26_2, Version::V26_3] {
            let t = tabs(v);
            assert_eq!(t.default, "building_blocks");
            for set in &t.sets {
                assert!(set.iter().any(|x| x.ty == TabType::Search && x.items.len() > 1000), "{v:?}");
                assert!(set.iter().all(|x| x.items.iter().all(|s| !s.is_empty())));
            }
            // lang::hover_name against the real getHoverName() of every creative stack
            let bad: Vec<String> = (0..t.stacks.len())
                .filter(|&i| crate::lang::hover_name(&t.stacks[i], v) != t.hover_names[i])
                .map(|i| format!("{:?} vs {:?}", crate::lang::hover_name(&t.stacks[i], v), t.hover_names[i]))
                .collect();
            if !bad.is_empty() {
                eprintln!("{v:?}: {} hover names differ: {:?}", bad.len(), bad);
            }
            all_bad += bad.len();
            // the operator tab only shows with permissions
            let op = |p: usize| t.sets[p].iter().find(|x| x.name == "op_blocks").map(|x| x.display);
            assert_eq!((op(0), op(1)), (Some(false), Some(true)));
        }
        assert_eq!(all_bad, 0, "hover names differ from the real game");
    }
}
