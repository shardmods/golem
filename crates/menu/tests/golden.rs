//! Replays the traces recorded from the real game (`golden/run.sh`) and requires the Rust port
//! to be in exactly the same state after every single step: all menu slots, the carried item,
//! the whole player inventory, the data slots, the dropped stacks, thrown exceptions, return
//! values and the wire order of the changed-slot map.
//!
//! Stacks are compared in the canonical hashed form the client sends to the server (item, count,
//! per-component CRC32C, removed components), so map-ordered components compare equal.
//!
//! Env: `GOLDEN_DIR` (another trace set, e.g. a long local run), `GOLDEN_MENU` (one menu),
//! `GOLDEN_VERBOSE=n` (print the first n failures in detail).

use flate2::read::GzDecoder;
use golem::version::Version;
use golem::wire::Rd;
use golem_item::{HashedStack, ItemStack};
use golem_menu::client::{handle_container_input, ClickError};
use golem_menu::screen::{CreativeScreen, CreativeTab};
use golem_menu::{ClickType, Containers, Effect, Env, Menu, MenuKind, MerchantOffer, MountInfo, Player};
use std::collections::BTreeMap;
use std::io::Read;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

fn decode(hex: &str, v: Version) -> ItemStack {
    let b = unhex(hex);
    ItemStack::decode(&mut Rd::new(&b), v).unwrap_or_else(|e| panic!("bad stack {hex}: {e}"))
}

fn canon(s: &ItemStack, env: &Env) -> String {
    let s = &golem_menu::bundle::strip(s);
    if s.is_empty() {
        return "E".into();
    }
    let v = env.version;
    match HashedStack::create(s, &env.regs) {
        Ok(HashedStack::Actual(h)) => {
            let mut added: Vec<(i32, i32)> = h.added.iter().map(|(k, x)| (k.id(v).unwrap_or(-1), *x)).collect();
            added.sort();
            let mut removed: Vec<i32> = h.removed.iter().map(|k| k.id(v).unwrap_or(-1)).collect();
            removed.sort();
            let mut out = format!("{}:{}:", h.item, h.count);
            for (k, x) in added {
                out.push_str(&format!("{k}={x},"));
            }
            out.push(':');
            for r in removed {
                out.push_str(&format!("{r},"));
            }
            out
        }
        Ok(HashedStack::Empty) => "E".into(),
        Err(_) => "X".into(),
    }
}

fn dir_name(v: Version) -> &'static str {
    match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    }
}

#[derive(Default, Clone)]
struct Tally {
    scenarios: usize,
    scenarios_ok: usize,
    steps: usize,
    steps_ok: usize,
    clicks: usize,
    order_vectors: usize,
}

struct Run<'a> {
    env: &'a Env,
    p: Player,
    menu: Menu,
    pool: Vec<ItemStack>,
    /// expected canonical state, maintained from the trace's deltas
    exp: Vec<String>,
    exp_hex: Vec<String>,
    // result of the op waiting for its R line
    pending_ex: bool,
    pending_ret: Option<bool>,
    pending_ch: Option<Vec<i32>>,
    /// `creative_items`: the creative screen (its `ItemPickerMenu`) over the player's containers;
    /// `menu` and `p` are then unused.
    cr: Option<(CreativeScreen, Containers)>,
}

impl<'a> Run<'a> {
    /// The menu the trace dumps, its player and the carried stack (`ItemPickerMenu.getCarried()`
    /// is the inventory menu's).
    fn view(&self) -> (&Menu, &Player, &ItemStack) {
        match &self.cr {
            Some((cs, c)) => (&cs.picker, &c.player, &c.inventory_menu.carried),
            None => (&self.menu, &self.p, &self.menu.carried),
        }
    }
    fn player_mut(&mut self) -> &mut Player {
        match &mut self.cr {
            Some((_, c)) => &mut c.player,
            None => &mut self.p,
        }
    }
    fn stack(&self, r: &str) -> ItemStack {
        if r == "-" {
            ItemStack::EMPTY
        } else {
            self.pool[r.parse::<usize>().unwrap()].clone()
        }
    }
    /// `menu.slots.size()` of the dumped menu (the creative inventory tab: 46 `SlotWrapper`s over
    /// the inventory menu and the destroy-item slot).
    fn n_slots(&self) -> usize {
        match &self.cr {
            Some((cs, _)) => cs.slot_count(),
            None => self.menu.slots.len(),
        }
    }
    fn slot_item(&self, i: usize) -> &ItemStack {
        match &self.cr {
            Some((cs, c)) if cs.tab == CreativeTab::Inventory => {
                if i == golem_menu::screen::DESTROY_SLOT {
                    &cs.picker.conts[0].items[0]
                } else {
                    c.inventory_menu.item(&c.player, i)
                }
            }
            _ => {
                let (menu, p, _) = self.view();
                menu.item(p, i)
            }
        }
    }
    fn entry(&self, i: usize) -> &ItemStack {
        let (_, p, carried) = self.view();
        let n = self.n_slots();
        if i < n {
            self.slot_item(i)
        } else if i == n {
            carried
        } else {
            p.inventory.get((i - n - 1) as i32)
        }
    }
    fn entry_name(&self, i: usize) -> String {
        let n = self.n_slots();
        if i < n {
            format!("s{i}")
        } else if i == n {
            "c".into()
        } else {
            format!("i{}", i - n - 1)
        }
    }
    fn total(&self) -> usize {
        self.n_slots() + 1 + 43
    }

    /// Compares against an `R` line; `Err` describes the first difference.
    fn check(&mut self, line: &str) -> Result<(), String> {
        let v = self.env.version;
        let mut f = line.split(' ');
        f.next();
        let digest = u64::from_str_radix(f.next().unwrap(), 16).unwrap();
        let (mut exp_ex, mut exp_ret, mut exp_ch, mut exp_events, mut exp_d, mut exp_q) = (false, None, None, Vec::new(), String::new(), String::new());
        let n = self.n_slots();
        for tok in f {
            if tok == "ex" {
                exp_ex = true;
            } else if let Some(x) = tok.strip_prefix("ret=") {
                exp_ret = Some(x == "1");
            } else if let Some(x) = tok.strip_prefix("ch=") {
                exp_ch = Some(x.split(',').filter(|s| !s.is_empty()).map(|s| s.parse::<i32>().unwrap()).collect::<Vec<_>>());
            } else if let Some(x) = tok.strip_prefix("dr=") {
                let (hex, t) = x.split_once(':').unwrap();
                exp_events.push(format!("dr {} {t}", canon(&decode(hex, v), self.env)));
            } else if let Some(x) = tok.strip_prefix("cd=") {
                exp_events.push(format!("cd {}", canon(&decode(x, v), self.env)));
            } else if let Some(x) = tok.strip_prefix("ca=") {
                let (slot, hex) = x.split_once(':').unwrap();
                exp_events.push(format!("ca {slot} {}", canon(&decode(hex, v), self.env)));
            } else if let Some(x) = tok.strip_prefix("d=") {
                exp_d = x.to_owned();
            } else if let Some(x) = tok.strip_prefix("q=") {
                exp_q = x.to_owned();
            } else if let Some((k, hex)) = tok.split_once('=') {
                let idx = if k == "c" {
                    n
                } else if let Some(i) = k.strip_prefix('s') {
                    i.parse::<usize>().unwrap()
                } else {
                    n + 1 + k[1..].parse::<usize>().unwrap()
                };
                self.exp[idx] = canon(&decode(hex, v), self.env);
                self.exp_hex[idx] = hex.to_owned();
            }
        }
        // what the port did
        let got_events: Vec<String> = std::mem::take(&mut self.player_mut().effects)
            .into_iter()
            .filter_map(|e| match e {
                Effect::Drop { stack, thrown } => Some(format!("dr {} {}", canon(&stack, self.env), thrown as i32)),
                Effect::CreativeDrop { stack, .. } => Some(format!("cd {}", canon(&stack, self.env))),
                Effect::CreativeSet { slot, stack } => Some(format!("ca {slot} {}", canon(&stack, self.env))),
                _ => None,
            })
            .collect();
        let got_ex = std::mem::take(&mut self.pending_ex);
        let got_ret = self.pending_ret.take();
        let got_ch = self.pending_ch.take();
        let mut problems = Vec::new();
        if got_ex != exp_ex {
            problems.push(format!("exception: game {exp_ex}, port {got_ex}"));
        }
        for i in 0..self.total() {
            let c = canon(self.entry(i), self.env);
            if c != self.exp[i] {
                problems.push(format!("{}: game {} [{}], port {} [{:?}]", self.entry_name(i), self.exp[i], self.exp_hex[i], c, self.entry(i)));
            }
        }
        let got_d: Vec<String> = self.view().0.data.iter().map(|x| x.to_string()).collect();
        if got_d.join(",") != exp_d {
            problems.push(format!("data: game {exp_d}, port {}", got_d.join(",")));
        }
        let got_q = format!("{},{}", self.view().1.experience_level, self.view().1.inventory.selected);
        if got_q != exp_q {
            problems.push(format!("xp,selected: game {exp_q}, port {got_q}"));
        }
        if got_events != exp_events {
            problems.push(format!("events: game {exp_events:?}, port {got_events:?}"));
        }
        if exp_ret.is_some() && got_ret != exp_ret {
            problems.push(format!("return value: game {exp_ret:?}, port {got_ret:?}"));
        }
        if let (Some(e), Some(g)) = (&exp_ch, &got_ch) {
            if !exp_ex && e != g {
                problems.push(format!("changed-slot order: game {e:?}, port {g:?}"));
            }
        }
        // the digest covers everything the deltas could have missed
        let mut d: u64 = 0xcbf29ce484222325;
        for i in 0..self.total() {
            for b in canon(self.entry(i), self.env).bytes() {
                d = (d ^ b as u64).wrapping_mul(0x100000001b3);
            }
            d = (d ^ b'\n' as u64).wrapping_mul(0x100000001b3);
        }
        for x in &self.view().0.data {
            d = (d ^ (*x as u32 as u64)).wrapping_mul(0x100000001b3);
        }
        if d != digest && problems.is_empty() {
            problems.push(format!("digest: game {digest:x}, port {d:x}"));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("\n      "))
        }
    }
}

fn run_file(v: Version, kind_name: &str, text: &str, tally: &mut Tally, verbose: &mut usize) {
    let env = Env::vanilla(v);
    let mut run: Option<Run> = None;
    let mut failed = false;
    let mut last_op = String::new();
    let mut history: Vec<String> = Vec::new();
    for line in text.lines() {
        let (op, rest) = line.split_once(' ').unwrap_or((line, ""));
        if op == "M" {
            if run.is_some() && !failed {
                tally.scenarios_ok += 1;
            }
            let f: Vec<&str> = rest.split(' ').collect();
            let kind = if f[0] == "inventory" {
                MenuKind::Inventory
            } else if f[0] == "item_picker" || f[0].starts_with("creative_") {
                MenuKind::ItemPicker
            } else if f[0].starts_with("mount_") {
                if f[0].ends_with("nautilus") {
                    MenuKind::Nautilus
                } else {
                    MenuKind::Horse
                }
            } else {
                MenuKind::from_name(f[0]).unwrap_or_else(|| panic!("unknown menu {}", f[0]))
            };
            // mount=<entity type id>,<columns>,<canUseSlot(SADDLE)>,<canUseSlot(BODY)>,<slot 0 active>,<slot 1 active>
            let mount: Option<(i32, MountInfo)> = f.iter().find_map(|x| x.strip_prefix("mount=")).map(|m| {
                let n: Vec<i32> = m.split(',').map(|x| x.parse().unwrap()).collect();
                (n[1], MountInfo { entity_type: n[0], can_use_saddle: n[2] == 1, can_use_body: n[3] == 1, saddle_active: n[4] == 1, body_active: n[5] == 1 })
            });
            let mut p = Player::default();
            let creative = f[4] == "creative=1";
            p.creative = creative;
            p.instabuild = creative;
            p.experience_level = f[5].strip_prefix("xp=").unwrap().parse().unwrap();
            p.can_drop_override = Some(true);
            // the harness player is asked about creative drops whatever screen is open
            let menu = match mount {
                Some((columns, info)) => Menu::new_mount(kind, f[1].parse().unwrap(), columns, info),
                None => Menu::new(kind, f[1].parse().unwrap(), &p, env),
            };
            // the creative screen: CreativeModeInventoryScreen over the player's containers
            // (opening attaches the CreativeInventoryListener)
            let (p, cr) = if f[0].starts_with("creative_") {
                let mut c = Containers::new(env);
                c.player = p;
                let mut cs = CreativeScreen::open(&mut c, env);
                if f[0] == "creative_inventory" {
                    cs.tab = CreativeTab::Inventory;
                }
                (Player::default(), Some((cs, c)))
            } else {
                (p, None)
            };
            let n = cr.as_ref().map(|(cs, _)| cs.slot_count()).unwrap_or(menu.slots.len());
            assert_eq!(n, f[2].parse::<usize>().unwrap(), "{kind_name}: slot count");
            assert_eq!(menu.data.len(), f[3].parse::<usize>().unwrap(), "{kind_name}: data slot count");
            let total = n + 1 + 43;
            run = Some(Run { env, p, menu, pool: Vec::new(), exp: vec!["?".into(); total], exp_hex: vec![String::new(); total], pending_ex: false, pending_ret: None, pending_ch: None, cr });
            failed = false;
            tally.scenarios += 1;
            history.clear();
            continue;
        }
        if op == "F" {
            let (keys, order) = rest.split_once(' ').unwrap();
            let parse = |s: &str| s.split(',').filter(|x| !x.is_empty()).map(|x| x.parse::<i32>().unwrap()).collect::<Vec<_>>();
            assert_eq!(golem_menu::client::fastutil_order(&parse(keys)), parse(order), "Int2ObjectOpenHashMap iteration order for {keys}");
            tally.order_vectors += 1;
            continue;
        }
        let Some(r) = run.as_mut() else { continue };
        if failed {
            if op == "R" {
                tally.steps += 1;
            }
            continue;
        }
        let f: Vec<&str> = rest.split(' ').collect();
        if r.cr.is_some() && op == "C" {
            tally.clicks += 1;
        }
        if r.cr.is_some() && creative_op(r, op, &f, env) {
            if op != "R" && op != "P" {
                last_op = line.chars().take(60).collect();
                history.push(last_op.clone());
            }
            continue;
        }
        match op {
            "P" => {
                let idx: usize = f[0].parse().unwrap();
                assert_eq!(idx, r.pool.len());
                r.pool.push(decode(f[1], v));
            }
            "W" => {
                let s = r.stack(f[1]);
                r.p.inventory.set_item(f[0].parse().unwrap(), s);
            }
            "I" => {
                let state: i32 = f[0].parse().unwrap();
                let n = r.menu.slots.len();
                let items: Vec<ItemStack> = f[1..1 + n].iter().map(|x| r.stack(x)).collect();
                let carried = r.stack(f[1 + n]);
                r.pending_ex = r.menu.initialize_contents(&mut r.p, env, state, items, carried).is_err();
            }
            "C" => {
                tally.clicks += 1;
                let (slot, button, ty) = (f[0].parse().unwrap(), f[1].parse().unwrap(), ClickType::from_id(f[2].parse().unwrap()).unwrap());
                match handle_container_input(&mut r.menu, &mut r.p, env, slot, button, ty) {
                    Ok(pkt) => r.pending_ch = Some(pkt.changed_slots.iter().map(|(k, _)| *k as i32).collect()),
                    Err(ClickError::Menu(_)) => r.pending_ex = true,
                    Err(ClickError::OutOfRange) => {}
                    Err(ClickError::Hash(_)) => {}
                }
            }
            "S" => {
                let s = r.stack(f[2]);
                r.pending_ex = r.menu.set_item(&mut r.p, env, f[0].parse().unwrap(), f[1].parse().unwrap(), s).is_err();
            }
            "K" => r.menu.carried = r.stack(f[0]),
            "X" => {
                let val: i32 = f[1].parse().unwrap();
                let p = r.player_mut();
                match f[0] {
                    "instabuild" => p.instabuild = val != 0,
                    "creative" => p.creative = val != 0,
                    "xp" => p.experience_level = val,
                    "candrop" => p.can_drop_override = Some(val != 0),
                    "sel" => p.inventory.set_selected_slot(val),
                    other => panic!("unknown X {other}"),
                }
            }
            "G" => r.pending_ex = r.menu.set_selected_bundle_item_index(&mut r.p, env, f[0].parse().unwrap(), f[1].parse().unwrap()).is_err(),
            "D" => r.pending_ex = r.menu.set_data(f[0].parse().unwrap(), f[1].parse().unwrap()).is_err(),
            "B" => match r.menu.click_menu_button(&mut r.p, env, f[0].parse().unwrap()) {
                Ok(b) => r.pending_ret = Some(b),
                Err(_) => r.pending_ex = true,
            },
            "N" => {
                let (_, name) = rest.split_once(' ').unwrap_or((rest, ""));
                r.pending_ret = Some(r.menu.anvil_set_item_name(&r.p, env, name));
            }
            "Z" => r.pending_ex = r.menu.crafter_set_slot_state(f[0].parse().unwrap(), f[1] == "1").is_err(),
            "O" => {
                let b = unhex(f[0]);
                let offers = MerchantOffer::decode_list(&mut Rd::new(&b), v).expect("offers decode");
                let m = r.menu.merchant.clone();
                r.menu.merchant_set_offers(offers, m.villager_xp, m.level, m.show_progress, m.can_restock);
            }
            "T" => {
                let idx: i32 = f[0].parse().unwrap();
                r.menu.merchant_set_selection_hint(&mut r.p, env, idx);
                r.menu.merchant_try_move_items(&mut r.p, env, idx);
            }
            "R" => {
                tally.steps += 1;
                match r.check(line) {
                    Ok(()) => tally.steps_ok += 1,
                    Err(e) => {
                        failed = true;
                        if *verbose > 0 {
                            *verbose -= 1;
                            let tail: Vec<&String> = history.iter().rev().take(6).rev().collect();
                            eprintln!("  MISMATCH {} {kind_name} after `{last_op}` (step {}):\n      {e}\n      recent ops: {tail:?}", dir_name(v), tally.steps);
                        }
                    }
                }
            }
            other => panic!("unknown trace op {other}"),
        }
        if op != "R" && op != "P" {
            last_op = line.chars().take(60).collect();
            history.push(last_op.clone());
        }
    }
    if run.is_some() && !failed {
        tally.scenarios_ok += 1;
    }
}

/// The ops of a `creative_items` trace that act on the creative screen instead of a menu;
/// false for the ones the generic code handles (`P`, `X`, `R`, `F`).
fn creative_op(r: &mut Run, op: &str, f: &[&str], env: &Env) -> bool {
    let stack = |r: &Run, x: &str| r.stack(x);
    match op {
        "W" => {
            let s = stack(r, f[1]);
            r.cr.as_mut().unwrap().1.player.inventory.set_item(f[0].parse().unwrap(), s);
        }
        "I" => {
            let state: i32 = f[0].parse().unwrap();
            let n = r.n_slots();
            let items: Vec<ItemStack> = f[1..1 + n].iter().map(|x| stack(r, x)).collect();
            let carried = stack(r, f[1 + n]);
            let (cs, c) = r.cr.as_mut().unwrap();
            if cs.tab == CreativeTab::Inventory {
                // initializeContents over the SlotWrappers: each target slot's set; the picker's own
                // carried field is never read
                for (i, s) in items.into_iter().enumerate() {
                    slot_set(cs, c, env, i, state, s);
                }
            } else {
                r.pending_ex = cs.picker.initialize_contents(&mut c.player, env, state, items, carried).is_err();
            }
        }
        "C" => {
            let (slot, button, ty): (i32, i32, ClickType) = (f[0].parse().unwrap(), f[1].parse().unwrap(), ClickType::from_id(f[2].parse().unwrap()).unwrap());
            let (cs, c) = r.cr.as_mut().unwrap();
            let target = cs.target(if slot >= 0 && (slot as usize) < cs.slot_count() { Some(slot as usize) } else { None }, slot);
            match cs.slot_clicked(c, env, target, button, ty) {
                Ok(fx) => c.player.effects.extend(fx),
                Err(ClickError::Menu(_)) => r.pending_ex = true,
                Err(_) => {}
            }
        }
        "S" => {
            let s = stack(r, f[2]);
            let (cs, c) = r.cr.as_mut().unwrap();
            let slot: i32 = f[0].parse().unwrap();
            if cs.tab == CreativeTab::Inventory {
                if slot < 0 || slot as usize >= cs.slot_count() {
                    r.pending_ex = true;
                } else {
                    slot_set(cs, c, env, slot as usize, f[1].parse().unwrap(), s);
                }
            } else {
                r.pending_ex = cs.picker.set_item(&mut c.player, env, slot, f[1].parse().unwrap(), s).is_err();
            }
        }
        // ItemPickerMenu.setCarried -> inventoryMenu.setCarried
        "K" => {
            let s = stack(r, f[0]);
            r.cr.as_mut().unwrap().1.inventory_menu.carried = s;
        }
        "G" => {
            let (cs, c) = r.cr.as_mut().unwrap();
            let slot: i32 = f[0].parse().unwrap();
            r.pending_ex = if cs.tab == CreativeTab::Inventory && slot != golem_menu::screen::DESTROY_SLOT as i32 {
                c.inventory_menu.set_selected_bundle_item_index(&mut c.player, env, slot, f[1].parse().unwrap()).is_err()
            } else {
                let i = if cs.tab == CreativeTab::Inventory { 0 } else { slot };
                cs.picker.set_selected_bundle_item_index(&mut c.player, env, i, f[1].parse().unwrap()).is_err()
            };
        }
        _ => return false,
    }
    true
}

/// `slot.set(stack)` of a creative inventory-tab slot: a `SlotWrapper` sets its target in the
/// inventory menu; the destroy-item slot is `CONTAINER` slot 0.
fn slot_set(cs: &mut CreativeScreen, c: &mut Containers, env: &Env, i: usize, state: i32, s: ItemStack) {
    if i == golem_menu::screen::DESTROY_SLOT {
        cs.picker.conts[0].items[0] = s;
    } else {
        let _ = c.inventory_menu.set_item(&mut c.player, env, i as i32, state, s);
    }
}

fn run_version(v: Version) -> BTreeMap<String, Tally> {
    let base = std::env::var("GOLDEN_DIR").unwrap_or_else(|_| format!("{}/golden/data", env!("CARGO_MANIFEST_DIR")));
    let dir = format!("{base}/{}", dir_name(v));
    let only = std::env::var("GOLDEN_MENU").ok();
    let mut verbose: usize = std::env::var("GOLDEN_VERBOSE").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    let mut out = BTreeMap::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{dir}: {e}")).map(|e| e.unwrap().path()).collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let Some(kind) = name.strip_suffix(".txt.gz") else { continue };
        if only.as_deref().is_some_and(|o| o != kind) {
            continue;
        }
        let mut text = String::new();
        GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_string(&mut text).unwrap();
        let mut t = Tally::default();
        run_file(v, kind, &text, &mut t, &mut verbose);
        out.insert(kind.to_owned(), t);
    }
    out
}

fn report(v: Version) -> bool {
    let res = run_version(v);
    let mut all = true;
    let (mut steps, mut ok, mut clicks) = (0, 0, 0);
    eprintln!("== {} ==", dir_name(v));
    for (k, t) in &res {
        let good = t.steps == t.steps_ok && t.scenarios == t.scenarios_ok;
        all &= good;
        steps += t.steps;
        ok += t.steps_ok;
        clicks += t.clicks;
        eprintln!("  {:<18} scenarios {:>3}/{:<3} steps {:>6}/{:<6} {}", k, t.scenarios_ok, t.scenarios, t.steps_ok, t.steps, if good { "ok" } else { "FAIL" });
    }
    eprintln!("  total: {ok}/{steps} steps exact ({clicks} clicks), {} menus", res.len());
    assert!(!res.is_empty(), "no golden traces found");
    all
}

#[test]
fn golden_26_1_2() {
    assert!(report(Version::V26_1), "port differs from the real 26.1.2 client");
}

#[test]
fn golden_26_2() {
    assert!(report(Version::V26_2), "port differs from the real 26.2 client");
}

#[test]
fn golden_26_3() {
    assert!(report(Version::V26_3), "port differs from the real 26.3 client");
}
