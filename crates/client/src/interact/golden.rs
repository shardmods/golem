//! Replays the JVM interaction goldens without Java: every case of
//! `crates/client/data/interact_<ver>.bin` (written by `crates/client/golden/run-interact.sh`,
//! format in `crates/client/golden/INTERACT_GOLDEN.md`) is set up on a fresh `Client`, run through
//! the same entry point the real client ran (`Minecraft.startUseItem`, or `startAttack` followed by
//! `continueAttack(true)` calls), and compared: packets byte for byte, the `InteractionResult`s,
//! block states around the target, both hands, item-use / destroy state.
//!
//! The gate is a ratchet: `crates/client/data/interact_<ver>.pass` is the set of cases that
//! passed when it was last blessed. The test fails when any of those cases fails now.
//!
//! ```sh
//! heavy cargo test --release -p golem-client interact::golden -- --nocapture
//! GOLDEN_ONLY=DoorBlock,TrapDoorBlock GOLDEN_SHOW=5 heavy cargo test --release -p golem-client interact::golden -- --nocapture
//! GOLDEN_BLESS=1 heavy cargo test --release -p golem-client interact::golden -- --nocapture
//! ```
//!
//! * `GOLDEN_ONLY=A,B` — only cases whose target block class, held item class (either hand) or
//!   held block item's block class is one of these (Java simple class names).
//! * `GOLDEN_KIND=use|attack` — only right-click or only left-click cases.
//! * `GOLDEN_SHOW=n` — print the first n failing cases in full.
//! * `GOLDEN_SIGS=n` — print the n most common failure signatures (packet names + which state
//!   fields differ) with an example case index each.
//! * `GOLDEN_CASE=i,j` — only these case indices.
//! * `GOLDEN_REPORT=path` — write the per-class pass table there.
//! * `GOLDEN_BLESS=1` — rewrite the `.pass` file with every case that passes now (refused when a
//!   previously passing case fails, unless `GOLDEN_BLESS=force`). Without `GOLDEN_ONLY` only.
//! * `GOLDEN_VER=26.1.2|26.2|26.3` — which version's goldens (default: every file present).
//! * `GOLDEN_KIND=entity|attack-entity` — only right-clicks / left-clicks on entities (format v3);
//!   `GOLDEN_ONLY` also matches the target entity's class (`E:` keys, most derived class).
//! * `GOLDEN_DIR=dir` — read `interact_<ver>.bin` / `.pass` from `dir` instead of `crates/client/data`
//!   (experiments with a partial case set).
//! * `GOLDEN_COVERAGE=path` — write the per-class coverage table (crates/client/INTERACT_COVERAGE.md)
//!   from `golden/java_methods_<ver>.txt`, the registered Rust classes and these pass counts; 26.2
//!   goes to `path`, 26.1.2 and 26.3 to `INTERACT_COVERAGE_<ver>.md` next to it.
//! * `GOLDEN_REMAP=dir` — after regenerating the `.bin` files: take the baseline from the previous
//!   `interact_<ver>.bin` / `.pass` copied to `dir`, matched by case input (indices shift when
//!   cases are added); with `GOLDEN_BLESS=1` the new `.pass` keeps every carried-over case.

use super::hand::{Hand, SLOT_OFFHAND};
use super::pick::Hit;
use crate::client::{Client, Config, Play};
use golem::data::{self, GameData};
use golem_math::{BlockPos, Direction, Vec3};
use golem_proto::item::ItemStack;
use golem_proto::{State, Version};
use golem_world::Level;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;

/// Target position of every case (`GenInteract.TX/TY/TZ`).
const T: (i32, i32, i32) = (8, 70, 8);
/// Radius of the compared region around the target (`GenInteract.R`).
const R: i32 = 3;

pub struct Case {
    pub index: usize,
    kind: u8,
    mode: u8,
    flags: u8,
    continue_ticks: u8,
    pos: [f64; 3],
    y_rot: f32,
    x_rot: f32,
    main: (i32, u8),
    off: (i32, u8),
    blocks: Vec<(i8, i8, i8, u16)>,
    /// Block entity data the server sent for some of `blocks` (format v2).
    data: Vec<(i8, i8, i8, golem::nbt::Tag)>,
    /// Format v3: bit 0 / 1 = the main / off hand stack is named "Golem" (`CUSTOM_NAME`).
    named: u8,
    /// Format v3: the clientbound frames a server sent for the case's entities.
    ent_frames: Vec<Vec<u8>>,
    /// Format v3: the entity the case right-clicks / attacks (kind 2 / 3), -1 otherwise.
    target: i32,
    hit: (i8, i8, i8),
    face: u8,
    location: [f64; 3],
    // result
    packets: Vec<Vec<u8>>,
    results: Vec<String>,
    changes: Vec<(i8, i8, i8, u16)>,
    main_after: (i32, u8),
    off_after: (i32, u8),
    out_flags: u8,
    use_remaining: i32,
    right_click_delay: i32,
    miss_time: i32,
    destroy_delay: i32,
    destroy_progress: f32,
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let s = &self.b[self.i..self.i + n];
        self.i += n;
        s
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn i8(&mut self) -> i8 {
        self.u8() as i8
    }
    fn u16(&mut self) -> u16 {
        u16::from_be_bytes(self.take(2).try_into().unwrap())
    }
    fn i32(&mut self) -> i32 {
        i32::from_be_bytes(self.take(4).try_into().unwrap())
    }
    fn f32(&mut self) -> f32 {
        f32::from_bits(self.i32() as u32)
    }
    fn f64(&mut self) -> f64 {
        f64::from_bits(u64::from_be_bytes(self.take(8).try_into().unwrap()))
    }
    fn utf(&mut self) -> String {
        let n = self.u16() as usize;
        String::from_utf8_lossy(self.take(n)).into_owned()
    }
    fn stack(&mut self) -> (i32, u8) {
        (self.i32(), self.u8())
    }
}

fn data_dir() -> std::path::PathBuf {
    // GOLDEN_DIR: experiments with goldens (and their .pass) outside the repo
    match std::env::var("GOLDEN_DIR") {
        Ok(d) => std::path::PathBuf::from(d),
        Err(_) => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"),
    }
}

fn ver_of(d: &GameData) -> Version {
    match d.version_id {
        "26.1.2" => Version::V26_1,
        "26.2" => Version::V26_2,
        _ => Version::V26_3,
    }
}

fn ver_name(v: Version) -> &'static str {
    match v {
        Version::V26_1 => "26.1.2",
        Version::V26_2 => "26.2",
        Version::V26_3 => "26.3",
    }
}

/// Reads `interact_<ver>.bin`; None when the file does not exist.
pub fn load(v: Version) -> Option<Vec<Case>> {
    load_from(v, &data_dir().join(format!("interact_{}.bin", ver_name(v))))
}

fn load_from(v: Version, path: &std::path::Path) -> Option<Vec<Case>> {
    let raw = std::fs::read(path).ok()?;
    let mut r = Rd { b: &raw, i: 0 };
    let magic = r.take(9).to_vec();
    assert!(magic == b"GOLEMINT1" || magic == b"GOLEMINT2" || magic == b"GOLEMINT3", "not an interaction golden file");
    let v2 = magic == b"GOLEMINT2" || magic == b"GOLEMINT3";
    let v3 = magic == b"GOLEMINT3";
    let ver = r.utf();
    assert_eq!(ver, ver_name(v));
    let count = r.i32() as usize;
    let mut body = Vec::new();
    flate2::read::ZlibDecoder::new(&raw[r.i..]).read_to_end(&mut body).expect("zlib");
    let mut r = Rd { b: &body, i: 0 };
    let mut cases = Vec::with_capacity(count);
    for index in 0..count {
        let kind = r.u8();
        let mode = r.u8();
        let flags = r.u8();
        let continue_ticks = r.u8();
        let pos = [r.f64(), r.f64(), r.f64()];
        let y_rot = r.f32();
        let x_rot = r.f32();
        let main = (r.i32(), r.u8());
        let off = (r.i32(), r.u8());
        let n = r.u8();
        let blocks = (0..n).map(|_| (r.i8(), r.i8(), r.i8(), r.u16())).collect();
        let data = if v2 {
            let n = r.u8();
            (0..n)
                .map(|_| {
                    let (x, y, z) = (r.i8(), r.i8(), r.i8());
                    let len = r.u16() as usize;
                    let bytes = r.take(len);
                    let tag = golem::nbt::NbtRd::nbt(&mut golem::wire::Rd::new(bytes)).expect("block entity data");
                    (x, y, z, tag)
                })
                .collect()
        } else {
            Vec::new()
        };
        let (named, ent_frames, target) = if v3 {
            let named = r.u8();
            let n = r.u8();
            let frames = (0..n)
                .map(|_| {
                    let len = r.u16() as usize;
                    r.take(len).to_vec()
                })
                .collect();
            (named, frames, r.i32())
        } else {
            (0, Vec::new(), -1)
        };
        let hit = (r.i8(), r.i8(), r.i8());
        let face = r.u8();
        let location = [r.f64(), r.f64(), r.f64()];
        let n = r.u8();
        let packets = (0..n)
            .map(|_| {
                let len = r.u16() as usize;
                r.take(len).to_vec()
            })
            .collect();
        let n = r.u8();
        let results = (0..n).map(|_| r.utf()).collect();
        let n = r.u8();
        let changes = (0..n).map(|_| (r.i8(), r.i8(), r.i8(), r.u16())).collect();
        let main_after = r.stack();
        let off_after = r.stack();
        let out_flags = r.u8();
        let use_remaining = r.i32();
        let right_click_delay = r.i32();
        let miss_time = r.i32();
        let destroy_delay = r.i32();
        let destroy_progress = r.f32();
        cases.push(Case {
            index,
            kind,
            mode,
            flags,
            continue_ticks,
            pos,
            y_rot,
            x_rot,
            main,
            off,
            blocks,
            data,
            named,
            ent_frames,
            target,
            hit,
            face,
            location,
            packets,
            results,
            changes,
            main_after,
            off_after,
            out_flags,
            use_remaining,
            right_click_delay,
            miss_time,
            destroy_delay,
            destroy_progress,
        });
    }
    assert_eq!(r.i, body.len(), "trailing bytes in golden body");
    Some(cases)
}

impl Case {
    fn shift(&self) -> bool {
        self.flags & 1 != 0
    }
    fn on_ground(&self) -> bool {
        self.flags & 2 != 0
    }
    fn miss(&self) -> bool {
        self.flags & 4 != 0
    }
    fn inside(&self) -> bool {
        self.flags & 8 != 0
    }
    /// Right-click (kind 2) or left-click (kind 3) on an entity.
    fn on_entity(&self) -> bool {
        self.kind >= 2
    }
    /// The target entity's Java class chain (most derived first), from its add-entity frame.
    fn entity_classes(&self, v: Version) -> Vec<&'static str> {
        for f in &self.ent_frames {
            if let Ok(golem_proto::Clientbound::Play(golem_proto::cb::CbPlayPacket::AddEntity(p))) = golem_proto::decode_clientbound(State::Play, v, f) {
                if p.id == self.target {
                    if let Some(info) = crate::entities::kinds::Types::get(v).info(p.kind) {
                        return info.classes.clone();
                    }
                }
            }
        }
        Vec::new()
    }
    fn hit_pos(&self) -> BlockPos {
        BlockPos::new(T.0 + self.hit.0 as i32, T.1 + self.hit.1 as i32, T.2 + self.hit.2 as i32)
    }
    /// The state the case put at (dx, dy, dz) (air when none).
    fn setup_state(&self, d: (i8, i8, i8), air: u16) -> u16 {
        self.blocks.iter().rev().find(|b| (b.0, b.1, b.2) == d).map(|b| b.3).unwrap_or(air)
    }
    /// Class keys this case counts towards: `B:` target block class, `I:` held item class,
    /// `P:` block class of a held block item.
    pub fn keys(&self, d: &GameData) -> Vec<String> {
        let mut k = Vec::new();
        if self.on_entity() {
            if let Some(c) = self.entity_classes(ver_of(d)).first() {
                k.push(format!("E:{c}"));
            }
        } else if !self.miss() {
            if let Some(b) = self.blocks.iter().rev().find(|b| (b.0, b.1, b.2) == self.hit) {
                k.push(format!("B:{}", d.class_name(d.state_block(b.3 as u32).class)));
            }
        }
        for (item, _) in [self.main, self.off] {
            if item >= 0 {
                let it = d.item(item as u32);
                k.push(format!("I:{}", d.class_name(it.class)));
                if let Some(b) = it.block {
                    k.push(format!("P:{}", d.class_name(d.block(b).class)));
                }
            }
        }
        k.sort();
        k.dedup();
        k
    }
    fn matches(&self, d: &GameData, only: &[String]) -> bool {
        only.is_empty() || self.keys(d).iter().any(|k| only.iter().any(|o| &k[2..] == o.as_str()))
    }
    fn describe(&self, d: &GameData) -> String {
        let item = |s: (i32, u8)| if s.0 < 0 { "-".to_owned() } else { format!("{}x{}", d.item(s.0 as u32).name.trim_start_matches("minecraft:"), s.1) };
        let mut s = format!(
            "case {} {} mode={} shift={} ground={} pos=({}, {}, {}) rot=({}, {}) main={} off={}",
            self.index,
            match self.kind {
                0 => "use".to_owned(),
                2 => "use-entity".to_owned(),
                3 => "attack-entity".to_owned(),
                _ => format!("attack+{}", self.continue_ticks),
            },
            self.mode,
            self.shift(),
            self.on_ground(),
            self.pos[0],
            self.pos[1],
            self.pos[2],
            self.y_rot,
            self.x_rot,
            item(self.main),
            item(self.off)
        );
        let _ = write!(
            s,
            "\n  hit {}{:?} face={:?} at ({}, {}, {}) inside={}\n  blocks:",
            if self.miss() { "MISS " } else { "" },
            self.hit,
            Direction::VALUES[self.face as usize],
            self.location[0],
            self.location[1],
            self.location[2],
            self.inside()
        );
        for b in &self.blocks {
            let _ = write!(s, " ({},{},{})={}", b.0, b.1, b.2, state_name(d, b.3));
        }
        for b in &self.data {
            let _ = write!(s, "\n  data ({},{},{}): {:?}", b.0, b.1, b.2, b.3);
        }
        if self.named != 0 {
            let _ = write!(s, "\n  named stacks: {:#04b}", self.named);
        }
        if self.on_entity() {
            let _ = write!(s, "\n  target {} {:?}", self.target, self.entity_classes(ver_of(d)));
            for f in &self.ent_frames {
                let p = golem_proto::decode_clientbound(State::Play, ver_of(d), f).map(|p| format!("{p:?}")).unwrap_or_else(|e| format!("<undecodable {e:?}>"));
                let _ = write!(s, "\n    {}", if p.len() > 400 { format!("{}...", &p[..400]) } else { p });
            }
        }
        s
    }
}

pub fn state_name(d: &GameData, s: u16) -> String {
    let b = d.state_block(s as u32);
    let props: Vec<String> = d.state_props(s as u32).map(|(k, v)| format!("{k}={v}")).collect();
    if props.is_empty() {
        b.name.trim_start_matches("minecraft:").to_owned()
    } else {
        format!("{}[{}]", b.name.trim_start_matches("minecraft:"), props.join(","))
    }
}

pub(crate) fn ceil_log2(n: usize) -> u8 {
    if n <= 1 {
        0
    } else {
        (usize::BITS - (n - 1).leading_zeros()) as u8
    }
}

fn varint(mut v: u32, out: &mut Vec<u8>) {
    loop {
        if v & !0x7f == 0 {
            out.push(v as u8);
            return;
        }
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
}

fn stack(s: (i32, u8)) -> ItemStack {
    if s.0 < 0 {
        ItemStack::default()
    } else {
        ItemStack::new(s.0, s.1 as i32)
    }
}

fn stack_key(s: &ItemStack) -> (i32, u8) {
    if s.is_empty() {
        (-1, 0)
    } else {
        (s.item, s.count as u8)
    }
}

pub(crate) fn config(v: Version) -> Config {
    use golem_proto::types::{ChatVisibility, ClientInformation, HumanoidArm, ParticleStatus};
    Config {
        version: v,
        host: "localhost".into(),
        port: 25565,
        name: "golem".into(),
        uuid: 0x676F6C656D00_0000_0000_0000_0001,
        brand: "vanilla".into(),
        information: ClientInformation {
            language: "en_us".into(),
            view_distance: 12,
            chat_visibility: ChatVisibility::Full,
            chat_colors: true,
            model_customisation: 0x7f,
            main_hand: HumanoidArm::Right,
            text_filtering_enabled: false,
            allows_listing: true,
            particle_status: ParticleStatus::All,
        },
        sensitivity: 0.5,
        invert_mouse_x: false,
        invert_mouse_y: false,
        auto_jump: false,
        sprint_window: 7,
    }
}

pub(crate) fn sim_ver(v: Version) -> golem_sim::Ver {
    match v {
        Version::V26_1 => golem_sim::Ver::V26_1,
        Version::V26_2 => golem_sim::Ver::V26_2,
        Version::V26_3 => golem_sim::Ver::V26_3,
    }
}

/// `GenInteract.reset(case)` on a fresh client.
fn setup(v: Version, case: &Case) -> Client {
    let d = data::get(v);
    let mut c = Client::new(config(v));
    c.state = State::Play;
    let air = d.default_state("minecraft:air").unwrap_or(0) as u16;
    let void_air = d.default_state("minecraft:void_air").unwrap_or(air as u32) as u16;
    let mut level = Level::new(-64, 384, ceil_log2(d.states().len()), 0, air, void_air);
    // The rig's chunks cover blocks -16..31 on both axes: chunks -1..=1, every section air.
    let mut section = Vec::new();
    for _ in 0..level.section_count() {
        section.extend_from_slice(&[0, 0, 0, 0, 0]);
        varint(air as u32, &mut section);
        section.extend_from_slice(&[0, 0]);
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            level.load_chunk(cx, cz, &section).expect("empty chunk");
        }
    }
    for b in &case.blocks {
        // IRig.setBlock: LevelChunkSection.setBlockState (keeps the section's non-air count)
        super::level::section_set_block_state(&mut level, v, T.0 + b.0 as i32, T.1 + b.1 as i32, T.2 + b.2 as i32, b.3);
    }
    let mut player = golem_sim::LocalPlayer::new(sim_ver(v));
    let mode = match case.mode {
        1 => golem_sim::GameMode::Creative,
        2 => golem_sim::GameMode::Adventure,
        3 => golem_sim::GameMode::Spectator,
        _ => golem_sim::GameMode::Survival,
    };
    player.set_game_mode_both(mode);
    player.snap_to(case.pos[0], case.pos[1], case.pos[2], case.y_rot, case.x_rot);
    player.set_key_presses(golem_sim::Input { shift: case.shift(), ..golem_sim::Input::EMPTY });
    {
        let border = golem_sim::WorldBorder::default_border();
        let w = crate::simworld::SimWorld { level: &level, table: c.tags.state_table(v), border: &border, block_shapes: None };
        player.set_on_ground(&w, case.on_ground());
    }
    c.play = Some(Play::for_tests(level, player));
    // the rig's setBlock creates a fresh block entity for every state that has one
    for b in &case.blocks {
        let pos = golem_math::BlockPos::new(T.0 + b.0 as i32, T.1 + b.1 as i32, T.2 + b.2 as i32);
        super::block_entities::on_block_changed(&mut c, pos, air, b.3);
    }
    // block entity data from the server (ClientPacketListener.handleBlockEntityData)
    for b in &case.data {
        let pos = golem_math::BlockPos::new(T.0 + b.0 as i32, T.1 + b.1 as i32, T.2 + b.2 as i32);
        super::block_entities::load_data(&mut c, pos, None, b.3.clone());
    }
    // handleLogin: the player's inventory and menus (crate::inventory)
    let env = crate::inventory::env::build(&c);
    c.inventory.cont = Some(golem_menu::Containers::new(&env));
    c.inventory.env = Some(env);
    {
        let named = |s: (i32, u8), bit: u8| {
            let mut st = stack(s);
            if case.named & bit != 0 && !st.is_empty() {
                st.set(golem_item::Kind::CustomName, golem_item::Value::Text(golem_item::text::Text::literal("Golem")), v);
            }
            st
        };
        let inv = super::hand::inventory_mut(&mut c).expect("inventory");
        inv.set_item(0, named(case.main, 1));
        inv.set_item(SLOT_OFFHAND, named(case.off, 2));
        inv.selected = 0;
    }
    // the case's entities, from what a server sent for them (ClientPacketListener)
    for f in &case.ent_frames {
        c.handle(f);
    }
    let st = &mut c.interact;
    st.attack_strength_ticker = 100;
    st.right_click_delay = 0;
    st.miss_time = 0;
    st.screen_open = false;
    st.mouse_grabbed = true;
    let pos = case.hit_pos();
    let direction = Direction::VALUES[case.face as usize];
    let location = Vec3::new(case.location[0], case.location[1], case.location[2]);
    st.hit = Some(if case.on_entity() {
        Hit::Entity { id: case.target, location }
    } else if case.miss() {
        Hit::Miss { location, direction, pos }
    } else {
        Hit::Block { pos, direction, location, inside: case.inside() }
    });
    st.golden_results = Some(Vec::new());
    c
}

fn describe_frame(v: Version, f: &[u8]) -> String {
    match golem_proto::sb::decode_serverbound(State::Play, v, f) {
        Ok(p) => format!("{p:?}"),
        Err(e) => format!("<undecodable {e:?}> {:02x?}", f),
    }
}

fn frame_name(v: Version, f: &[u8]) -> String {
    match golem_proto::sb::decode_serverbound(State::Play, v, f) {
        Ok(golem_proto::Serverbound::Play(p)) => {
            let s = format!("{p:?}");
            s.split(['(', ' ', '{']).next().unwrap_or("?").to_owned()
        }
        _ => "?".into(),
    }
}

/// A short failure class: the packet names on both sides and the names of the differing fields.
fn signature(v: Version, case: &Case, err: &str) -> String {
    let mut parts = Vec::new();
    if err.contains("packets differ") {
        let want: Vec<String> = case.packets.iter().map(|f| frame_name(v, f)).collect();
        let got = err.split("golem sent [").nth(1).and_then(|r| r.split(']').next()).unwrap_or("");
        parts.push(format!("pk vanilla [{}] golem [{got}]", want.join(" ")));
    }
    for line in err.lines() {
        let l = line.trim_start();
        if let Some(i) = l.find(':') {
            let head = &l[..i];
            if !head.starts_with('!') && !head.starts_with("packets") && !l.starts_with("vanilla") && !l.starts_with("golem") {
                let head = if head.starts_with("block") { "block" } else { head };
                if !parts.iter().any(|p| p == head) {
                    parts.push(head.to_owned());
                }
            }
        }
    }
    parts.join(" | ")
}

/// MASK: `GrowingPlantHeadBlock.getStateForPlacement` (kelp, twisting/weeping/cave vines) sets
/// `AGE` from `level.getRandom().nextInt(25)`; the client level's random is seeded from the clock,
/// so vanilla itself does not reproduce the value. Two states of such a block that differ only in
/// `age` count as equal (the replay reports how often this mask was used).
fn random_age_only(v: Version, a: u16, b: u16) -> bool {
    let t = super::world::Table::get(v);
    if !t.same_block(a, b) || !t.instance_of(a, "GrowingPlantHeadBlock") {
        return false;
    }
    let same = t.with(a, "age", t.prop(b, "age").unwrap_or("0")) == b;
    if same {
        RANDOM_AGE_MASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    same
}

static RANDOM_AGE_MASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Runs one case; Err describes the first difference.
pub fn run(v: Version, case: &Case) -> Result<(), String> {
    let d = data::get(v);
    let mut c = setup(v, case);
    if c.decode_errors > 0 {
        return Err(format!("entity frames did not decode: {:?}", c.last_decode_error));
    }
    if case.kind == 0 || case.kind == 2 {
        super::start_use_item(&mut c);
    } else {
        super::start_attack(&mut c);
        for _ in 0..case.continue_ticks {
            super::continue_attack(&mut c, true);
        }
    }
    let mut diffs = Vec::new();
    // packets
    let mut sent = Vec::new();
    while let Some(f) = c.pop_out() {
        sent.push(f);
    }
    if sent != case.packets {
        let names: Vec<String> = sent.iter().map(|f| frame_name(v, f)).collect();
        let mut s = format!("packets differ: golem sent [{}]", names.join(" "));
        for i in 0..sent.len().max(case.packets.len()) {
            let want = case.packets.get(i).map(|f| describe_frame(v, f)).unwrap_or_else(|| "-".into());
            let got = sent.get(i).map(|f| describe_frame(v, f)).unwrap_or_else(|| "-".into());
            let mark = if case.packets.get(i) == sent.get(i) { " " } else { "!" };
            let _ = write!(s, "\n   {mark} vanilla {want}\n   {mark} golem   {got}");
        }
        diffs.push(s);
    }
    let results = c.interact.golden_results.take().unwrap_or_default();
    if results != case.results {
        diffs.push(format!("results: vanilla {:?}, golem {:?}", case.results, results));
    }
    // blocks around the target
    let air = d.default_state("minecraft:air").unwrap_or(0) as u16;
    let pl = c.play.as_ref().unwrap();
    for dy in -R..=R {
        for dz in -R..=R {
            for dx in -R..=R {
                let dd = (dx as i8, dy as i8, dz as i8);
                let want = case.changes.iter().find(|ch| (ch.0, ch.1, ch.2) == dd).map(|ch| ch.3).unwrap_or_else(|| case.setup_state(dd, air));
                let got = pl.level.get(T.0 + dx, T.1 + dy, T.2 + dz);
                if want != got && !random_age_only(v, want, got) {
                    diffs.push(format!("block ({dx},{dy},{dz}): vanilla {}, golem {}", state_name(d, want), state_name(d, got)));
                }
            }
        }
    }
    let main = stack_key(crate::interact::hand::held(&c, Hand::Main));
    let off = stack_key(crate::interact::hand::held(&c, Hand::Off));
    if main != case.main_after || off != case.off_after {
        diffs.push(format!("hands: vanilla {:?} {:?}, golem {main:?} {off:?}", case.main_after, case.off_after));
    }
    let using = pl.player.is_using_item();
    let flags = (using as u8) | ((using && c.interact.using_item_hand == Hand::Off) as u8) << 1 | (c.interact.gm.is_destroying as u8) << 2 | (pl.player.is_sprinting() as u8) << 3;
    if flags != case.out_flags {
        diffs.push(format!("flags (using|offhand<<1|destroying<<2|sprinting<<3): vanilla {:#06b}, golem {flags:#06b}", case.out_flags));
    }
    let remaining = if using { c.interact.use_item_remaining } else { 0 };
    let checks = [
        ("useItemRemaining", case.use_remaining, remaining),
        ("rightClickDelay", case.right_click_delay, c.interact.right_click_delay),
        ("missTime", case.miss_time, c.interact.miss_time),
        ("destroyDelay", case.destroy_delay, c.interact.gm.destroy_delay),
    ];
    for (name, want, got) in checks {
        if want != got {
            diffs.push(format!("{name}: vanilla {want}, golem {got}"));
        }
    }
    if case.destroy_progress.to_bits() != c.interact.gm.destroy_progress.to_bits() {
        diffs.push(format!("destroyProgress: vanilla {}, golem {}", case.destroy_progress, c.interact.gm.destroy_progress));
    }
    if diffs.is_empty() {
        Ok(())
    } else {
        Err(diffs.join("\n  "))
    }
}

fn pass_path(v: Version) -> std::path::PathBuf {
    data_dir().join(format!("interact_{}.pass", ver_name(v)))
}

/// The blessed set of passing cases: a zlib-compressed bitset (bit i = case i passed).
fn load_pass(v: Version, count: usize) -> Vec<bool> {
    let mut out = vec![false; count];
    let Ok(raw) = std::fs::read(pass_path(v)) else { return out };
    let mut bits = Vec::new();
    flate2::read::ZlibDecoder::new(&raw[..]).read_to_end(&mut bits).expect("zlib");
    for (i, o) in out.iter_mut().enumerate() {
        *o = bits.get(i / 8).map(|b| b >> (i % 8) & 1 != 0).unwrap_or(false);
    }
    out
}

impl Case {
    /// What the case sets up and does (not what the real client answered): identifies a case
    /// across regenerated golden files, whose indices shift when cases are added.
    fn input_key(&self) -> String {
        format!(
            "{} {} {} {} {:?} {} {} {:?} {:?} {:?} {:?} {} {:?} {:?}",
            self.kind,
            self.mode,
            self.flags,
            self.continue_ticks,
            self.pos.map(f64::to_bits),
            self.y_rot.to_bits(),
            self.x_rot.to_bits(),
            self.main,
            self.off,
            self.blocks,
            self.hit,
            self.face,
            self.location.map(f64::to_bits),
            self.data
        ) + &if self.named != 0 || !self.ent_frames.is_empty() { format!(" {} {:?} {}", self.named, self.ent_frames, self.target) } else { String::new() }
    }
}

/// `GOLDEN_REMAP=<dir>`: the baseline for regenerated goldens, carried over from the previous
/// `interact_<ver>.bin` / `.pass` in `dir` by case input (a case passing before passes again).
fn remap_pass(v: Version, cases: &[Case], dir: &std::path::Path) -> Vec<bool> {
    let name = ver_name(v);
    let old = load_from(v, &dir.join(format!("interact_{name}.bin"))).expect("GOLDEN_REMAP: old .bin");
    let raw = std::fs::read(dir.join(format!("interact_{name}.pass"))).expect("GOLDEN_REMAP: old .pass");
    let mut bits = Vec::new();
    flate2::read::ZlibDecoder::new(&raw[..]).read_to_end(&mut bits).expect("zlib");
    let mut passed: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
    for (i, c) in old.iter().enumerate() {
        let p = bits.get(i / 8).is_some_and(|b| b >> (i % 8) & 1 != 0);
        *passed.entry(c.input_key()).or_insert(false) |= p;
    }
    let out: Vec<bool> = cases.iter().map(|c| passed.get(&c.input_key()).copied().unwrap_or(false)).collect();
    let (old_n, new_n) = (bits.iter().map(|b| b.count_ones() as usize).sum::<usize>(), out.iter().filter(|p| **p).count());
    println!("{name}: GOLDEN_REMAP {} old cases ({old_n} passing) -> {} cases, {new_n} carried over", old.len(), cases.len());
    out
}

fn save_pass(v: Version, pass: &[bool]) {
    use std::io::Write;
    let mut bits = vec![0u8; pass.len().div_ceil(8)];
    for (i, p) in pass.iter().enumerate() {
        if *p {
            bits[i / 8] |= 1 << (i % 8);
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&bits).unwrap();
    std::fs::write(pass_path(v), z.finish().unwrap()).unwrap();
}

fn env_list(name: &str) -> Vec<String> {
    std::env::var(name).map(|s| s.split(',').map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect()).unwrap_or_default()
}

/// Runs every (selected) case of one version on all cores; returns per-case outcome.
fn run_all(v: Version, cases: &[Case], selected: &[usize]) -> Vec<(usize, Result<(), String>)> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
    let chunk = selected.len().div_ceil(threads).max(1);
    let mut out: Vec<(usize, Result<(), String>)> = std::thread::scope(|s| {
        let handles: Vec<_> = selected
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|&i| {
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(v, &cases[i])));
                            (i, r.unwrap_or_else(|e| Err(format!("panicked: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()))))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    out.sort_by_key(|o| o.0);
    out
}

/// Rust methods a registered class defines, by Java method name.
fn rust_methods(v: Version, kind: &str, class: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    if kind == "B" {
        if let Some(b) = super::blocks::registered(class) {
            let m = [
                ("getStateForPlacement", b.get_state_for_placement.is_some()),
                ("canBeReplaced", b.can_be_replaced.is_some()),
                ("canSurvive", b.can_survive.is_some()),
                ("updateShape", b.update_shape.is_some()),
                ("setPlacedBy", b.set_placed_by.is_some()),
                ("useWithoutItem", b.use_without_item.is_some()),
                ("useItemOn", b.use_item_on.is_some()),
                // 26.1.2's getSignal(state, level, pos, direction) bodies are 26.2's ownSignal
                // (golem's getSignal defaults to ownSignal)
                ("getSignal", b.get_signal.is_some() || (v == Version::V26_1 && b.own_signal.is_some())),
                ("getDirectSignal", b.get_direct_signal.is_some()),
                ("ownSignal", b.own_signal.is_some()),
                ("attack", b.attack.is_some()),
                ("mayPlaceOn", b.may_place_on.is_some()),
                ("isValidBonemealTarget", b.is_valid_bonemeal_target.is_some()),
            ];
            out.extend(m.iter().filter(|x| x.1).map(|x| x.0));
        }
    } else if let Some(i) = super::items::registered(class) {
        let m = [
            ("use", i.use_.is_some()),
            ("useOn", i.use_on.is_some()),
            ("getUseDuration", i.get_use_duration.is_some()),
            ("updatePlacementContext", i.update_placement_context.is_some()),
            ("getPlacementState", i.get_placement_state.is_some()),
            ("canPlace", i.can_place.is_some()),
            ("placeBlock", i.place_block.is_some()),
            ("mustSurvive", i.must_survive.is_some()),
            ("releaseUsing", i.release_using.is_some()),
            ("finishUsingItem", i.finish_using_item.is_some()),
            ("onUseTick", i.on_use_tick.is_some()),
            ("useOnRelease", i.use_on_release.is_some()),
        ];
        out.extend(m.iter().filter(|x| x.1).map(|x| x.0));
    }
    out
}

/// The coverage table: every block / item class of the version's class chains, the interaction
/// methods its Java class declares, which of them golem ports, and the golden pass counts of the
/// cases that involve it (as target block `B:`, placed block `P:`, held item `I:`).
fn coverage(v: Version, per_key: &BTreeMap<String, (usize, usize)>, passed: usize, total: usize) -> String {
    // (kind, class, methods) ported outside the class table
    const FRAMEWORK: &[(&str, &str, &[&str])] = &[
        // BlockItem is the default of the item dispatch: interact/place.rs
        ("I", "BlockItem", &["useOn", "updatePlacementContext", "getPlacementState", "canPlace", "placeBlock", "mustSurvive"]),
        // SlabBlock.updateShape only schedules a water tick (server state)
        ("B", "SlabBlock", &["updateShape"]),
        // the 3-argument canPlace(level, state, pos) overloads: items/placing.rs standing_can_place
        ("I", "StandingAndWallBlockItem", &["canPlace"]),
        ("I", "HangingSignItem", &["canPlace"]),
    ];
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("golden/java_methods_{}.txt", ver_name(v)));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    // class chains: an abstract class's goldens are those of its concrete descendants
    let mut parent: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut concrete_classes: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 4 {
            parent.insert((f[0].to_owned(), f[1].to_owned()), f[2].to_owned());
            if f[3] == "concrete" {
                concrete_classes.push((f[0].to_owned(), f[1].to_owned()));
            }
        }
    }
    let descends = |kind: &str, class: &str, ancestor: &str| {
        let mut c = class.to_owned();
        for _ in 0..32 {
            if c == ancestor {
                return true;
            }
            match parent.get(&(kind.to_owned(), c.clone())) {
                Some(p) => c = p.clone(),
                None => return false,
            }
        }
        false
    };
    let mut rows = Vec::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 4 {
            continue;
        }
        let (kind, class, parent, concrete) = (f[0], f[1], f[2], f[3] == "concrete");
        let java: Vec<&str> = f[4..].iter().map(|m| m.split(':').next().unwrap()).collect();
        let mut rust = rust_methods(v, kind, class);
        // methods implemented outside the class table
        for (k, c, m) in FRAMEWORK {
            if *k == kind && *c == class {
                rust.extend(m.iter().copied());
            }
        }
        let missing: Vec<&str> = java.iter().copied().filter(|m| !rust.contains(m)).collect();
        let members: Vec<String> = if concrete {
            vec![class.to_owned()]
        } else {
            concrete_classes.iter().filter(|(k, c)| k == kind && descends(kind, c, class)).map(|(_, c)| c.clone()).collect()
        };
        let golden: Vec<(usize, usize)> = members
            .iter()
            .flat_map(|m| {
                if kind == "B" {
                    ["B:", "P:"].iter().filter_map(|p| per_key.get(&format!("{p}{m}")).copied()).collect::<Vec<_>>()
                } else {
                    per_key.get(&format!("I:{m}")).copied().into_iter().collect()
                }
            })
            .collect();
        let (gp, gn) = golden.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let status = if java.is_empty() {
            "inherits only"
        } else if missing.len() == java.len() {
            "not ported"
        } else if !missing.is_empty() {
            "partial"
        } else if gn > 0 && gp == gn {
            "exact"
        } else if gn > 0 {
            "ported, some goldens fail"
        } else {
            "ported, no goldens"
        };
        *counts.entry(status).or_default() += 1;
        let gtxt = if gn > 0 { format!("{gp}/{gn}") } else { "-".into() };
        rows.push(format!(
            "| {} | {class} | {parent} | {} | {} | {} | {gtxt} | {status} |",
            if kind == "B" { "block" } else { "item" },
            if concrete { "" } else { "abstract" },
            if java.is_empty() { "-".into() } else { java.join(", ") },
            if missing.is_empty() { "-".into() } else { missing.join(", ") }
        ));
    }
    let mut out = format!(
        "# Interaction coverage, {}\n\n\
         Generated by `GOLDEN_COVERAGE=crates/client/INTERACT_COVERAGE.md cargo test -p golem-client interact::golden` \
         (crates/client/src/interact/golden.rs). Do not edit by hand.\n\n\
         Every block and item class in the class chains of {}'s blocks and items. *Java methods*: the \
         client-relevant interaction methods the Java class itself declares (`golden/java_methods_{}.txt`); \
         *missing*: of those, not in golem's class table (`interact/blocks`, `interact/items`); *goldens*: \
         passing / total JVM golden cases where the class is the target block or the placed block (blocks) \
         or the held item (items); for an abstract class, summed over its concrete subclasses. Status: **exact** = every declared method ported and every golden case \
         passes; **ported, goldens fail** = every method ported, some cases still differ (often because of \
         another class in the same case, see the end of the page); **partial** / **not ported**; **inherits only** = declares none \
         of these methods (behaviour comes from its parents).\n\n\
         Golden cases passing overall: {passed}/{total}.\n\n",
        ver_name(v),
        ver_name(v),
        ver_name(v)
    );
    for (k, n) in &counts {
        out.push_str(&format!("* {k}: {n}\n"));
    }
    out.push_str("\n| kind | class | parent | | Java methods | missing | goldens | status |\n|---|---|---|---|---|---|---|---|\n");
    for r in rows {
        out.push_str(&r);
        out.push('\n');
    }
    out.push_str(
        "\n## Remaining golden failures\n\n\
         The classes marked *some goldens fail* share the few failing cases left; a case counts against \
         every class it involves (target block, placed block, held item), so one case can mark several \
         classes. `random plant age` differences are masked (vanilla draws them from an unseeded client \
         RNG). Run with `GOLDEN_SIGS=20 GOLDEN_SHOW=5` to list them; handoff/interact.md says what they are.\n",
    );
    out
}

#[test]
fn interaction_goldens() {
    let only = env_list("GOLDEN_ONLY");
    let show: usize = std::env::var("GOLDEN_SHOW").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let sigs: usize = std::env::var("GOLDEN_SIGS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let kind: Option<u8> = match std::env::var("GOLDEN_KIND").ok().as_deref() {
        Some("use") => Some(0),
        Some("attack") => Some(1),
        Some("entity") | Some("use-entity") => Some(2),
        Some("attack-entity") => Some(3),
        _ => None,
    };
    let only_cases: Vec<usize> = env_list("GOLDEN_CASE").iter().filter_map(|s| s.parse().ok()).collect();
    let filtered = !only.is_empty() || kind.is_some() || !only_cases.is_empty();
    let bless = std::env::var("GOLDEN_BLESS").ok();
    let versions: Vec<Version> = match std::env::var("GOLDEN_VER").ok().as_deref() {
        Some("26.1.2") => vec![Version::V26_1],
        Some("26.2") => vec![Version::V26_2],
        Some("26.3") => vec![Version::V26_3],
        _ => vec![Version::V26_1, Version::V26_2, Version::V26_3],
    };
    // Panics inside cases are reported as failures; keep the default hook from printing each.
    std::panic::set_hook(Box::new(|_| {}));
    let mut failed_gate = Vec::new();
    for v in versions {
        let Some(cases) = load(v) else { continue };
        let d = data::get(v);
        let selected: Vec<usize> = (0..cases.len())
            .filter(|&i| cases[i].matches(d, &only) && kind.is_none_or(|k| cases[i].kind == k) && (only_cases.is_empty() || only_cases.contains(&i)))
            .collect();
        let outcome = run_all(v, &cases, &selected);
        let baseline = match std::env::var("GOLDEN_REMAP").ok() {
            Some(dir) => remap_pass(v, &cases, std::path::Path::new(&dir)),
            None => load_pass(v, cases.len()),
        };
        let mut per_key: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut regressions = Vec::new();
        let mut newly = 0;
        let mut passed = 0;
        let mut shown = 0;
        let mut by_sig: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (i, r) in &outcome {
            let ok = r.is_ok();
            passed += ok as usize;
            for k in cases[*i].keys(d) {
                let e = per_key.entry(k).or_default();
                e.0 += ok as usize;
                e.1 += 1;
            }
            if baseline[*i] && !ok {
                regressions.push(*i);
            }
            if !baseline[*i] && ok {
                newly += 1;
            }
            if let Err(e) = r {
                if sigs > 0 {
                    by_sig.entry(signature(v, &cases[*i], e)).or_insert((0, *i)).0 += 1;
                }
                if shown < show {
                    shown += 1;
                    println!("FAIL {}\n  {}\n", cases[*i].describe(d), e);
                }
            }
        }
        let mut report = String::new();
        let _ = writeln!(report, "# interaction goldens {}: {passed}/{} cases pass{}", ver_name(v), outcome.len(), if filtered { " (filtered)" } else { "" });
        for (k, (p, n)) in &per_key {
            if only.is_empty() || only.iter().any(|o| &k[2..] == o.as_str()) {
                let _ = writeln!(report, "{k:48} {p:7} / {n:7}");
            }
        }
        if sigs > 0 {
            let mut v: Vec<_> = by_sig.into_iter().collect();
            v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
            for (sig, (n, example)) in v.into_iter().take(sigs) {
                println!("{n:7}  e.g. case {example:7}  {sig}");
            }
        }
        if let Ok(path) = std::env::var("GOLDEN_COVERAGE") {
            assert!(!filtered, "GOLDEN_COVERAGE needs the full case set");
            // 26.2 at `path`, the other versions next to it (`INTERACT_COVERAGE_26.3.md`)
            let path = match v {
                Version::V26_2 => path,
                _ => path.replace(".md", &format!("_{}.md", ver_name(v))),
            };
            std::fs::write(&path, coverage(v, &per_key, passed, outcome.len())).unwrap();
        }
        if let Ok(path) = std::env::var("GOLDEN_REPORT") {
            std::fs::write(&path, &report).unwrap();
        } else if !only.is_empty() {
            print!("{report}");
        }
        let masked = RANDOM_AGE_MASKED.swap(0, std::sync::atomic::Ordering::Relaxed);
        println!("interaction goldens {}: {passed}/{} pass, {newly} newly passing, {} regressions ({masked} block states masked: random plant age)", ver_name(v), outcome.len(), regressions.len());
        for &i in regressions.iter().take(10) {
            let e = outcome.iter().find(|o| o.0 == i).unwrap().1.as_ref().unwrap_err();
            println!("REGRESSION {}\n  {}\n", cases[i].describe(d), e);
        }
        if let Some(b) = &bless {
            assert!(!filtered, "GOLDEN_BLESS needs the full case set (unset GOLDEN_ONLY / GOLDEN_KIND / GOLDEN_CASE)");
            if regressions.is_empty() || b == "force" {
                let mut pass = vec![false; cases.len()];
                for (i, r) in &outcome {
                    pass[*i] = r.is_ok();
                }
                save_pass(v, &pass);
                println!("blessed {}: {passed} passing cases", ver_name(v));
            }
        }
        if !regressions.is_empty() {
            failed_gate.push(format!("{}: {} previously passing cases fail", ver_name(v), regressions.len()));
        }
    }
    let _ = std::panic::take_hook();
    assert!(failed_gate.is_empty(), "{}", failed_gate.join("; "));
}
