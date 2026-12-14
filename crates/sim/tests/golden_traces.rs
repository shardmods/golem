//! Replays the traces recorded from the real `LocalPlayer` (`crates/sim/golden`, GenSim) and
//! requires golem-sim to reproduce every tick bit for bit: position, velocity, rotation,
//! flags, pose, fall distance and the outbound packets in order.

use golem_math::shapes::VoxelShape;
use golem_math::{BlockPos, Direction, Vec3, Ver, AABB};
use golem_sim::attributes::{Attribute, Modifier, ModifierId, Operation};
use golem_sim::world::flags;
use golem_sim::{
    BlockKind, BlockProps, Effect, FluidKind, FluidState, GameMode, Input, LocalPlayer, Out, PlayerCommand, Pose, Relative,
    ShapeOffset, StateId, TeleportChange, TestWorld,
};

struct Rd {
    b: Vec<u8>,
    p: usize,
}

impl Rd {
    fn u8(&mut self) -> u8 {
        let v = self.b[self.p];
        self.p += 1;
        v
    }
    fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    fn i32(&mut self) -> i32 {
        let v = i32::from_le_bytes(self.b[self.p..self.p + 4].try_into().unwrap());
        self.p += 4;
        v
    }
    fn f32(&mut self) -> f32 {
        f32::from_bits(self.i32() as u32)
    }
    fn f64(&mut self) -> f64 {
        let v = f64::from_bits(u64::from_le_bytes(self.b[self.p..self.p + 8].try_into().unwrap()));
        self.p += 8;
        v
    }
    fn str(&mut self) -> String {
        let n = self.i32() as usize;
        let s = String::from_utf8(self.b[self.p..self.p + n].to_vec()).unwrap();
        self.p += n;
        s
    }
    fn vec3(&mut self) -> Vec3 {
        Vec3::new(self.f64(), self.f64(), self.f64())
    }
}

fn read_state(r: &mut Rd) -> (BlockProps, VoxelShape) {
    let friction = r.f32();
    let speed_factor = r.f32();
    let jump_factor = r.f32();
    let bounce_restitution = r.f32();
    let fl = r.i32() as u32;
    let (kind, ka, kb) = (r.u8(), r.u8(), r.u8());
    let kind = match kind {
        0 => BlockKind::Normal,
        1 => BlockKind::Cobweb,
        2 => BlockKind::SweetBerryBush,
        3 => BlockKind::PowderSnow,
        4 => BlockKind::Honey,
        5 => BlockKind::Slime,
        6 => BlockKind::BubbleColumn { drag_down: ka != 0 },
        7 => BlockKind::Scaffolding { distance: ka, bottom: kb != 0 },
        8 => BlockKind::Ladder { facing: Direction::VALUES[ka as usize] },
        9 => BlockKind::Trapdoor { open: ka != 0, facing: Direction::VALUES[kb as usize] },
        10 => BlockKind::WaterBlock,
        11 => BlockKind::EndPortalOrGateway,
        12 => BlockKind::MovingPiston,
        13 => BlockKind::Bed,
        k => panic!("kind {k}"),
    };
    let fluid_kind = match r.u8() {
        0 => FluidKind::Empty,
        1 => FluidKind::Water,
        2 => FluidKind::Lava,
        k => panic!("fluid {k}"),
    };
    let amount = r.u8();
    let falling = r.bool();
    let sturdy_faces = r.u8();
    let offset_type = r.u8();
    let max_h = r.f32();
    let max_v = r.f32();
    let offset = match offset_type {
        0 => ShapeOffset::None,
        1 => ShapeOffset::Xz { max_horizontal: max_h },
        _ => ShapeOffset::Xyz { max_horizontal: max_h, max_vertical: max_v },
    };
    let n = r.i32();
    let boxes: Vec<AABB> = (0..n)
        .map(|_| {
            let v: [f64; 6] = std::array::from_fn(|_| r.f64());
            AABB::raw(v[0], v[1], v[2], v[3], v[4], v[5])
        })
        .collect();
    let props = BlockProps {
        friction,
        speed_factor,
        jump_factor,
        bounce_restitution,
        flags: fl,
        kind,
        fluid: FluidState { kind: fluid_kind, amount, falling },
        sturdy_faces,
        offset,
    };
    let _ = flags::AIR;
    (props, VoxelShape::from_aabbs(&boxes))
}

fn read_packet(r: &mut Rd) -> Out {
    match r.u8() {
        1 => {
            let (x, y, z) = (r.f64(), r.f64(), r.f64());
            let f = r.u8();
            Out::MovePos { x, y, z, on_ground: f & 1 != 0, horizontal_collision: f & 2 != 0 }
        }
        2 => {
            let (x, y, z) = (r.f64(), r.f64(), r.f64());
            let (y_rot, x_rot) = (r.f32(), r.f32());
            let f = r.u8();
            Out::MovePosRot { x, y, z, y_rot, x_rot, on_ground: f & 1 != 0, horizontal_collision: f & 2 != 0 }
        }
        3 => {
            let (y_rot, x_rot) = (r.f32(), r.f32());
            let f = r.u8();
            Out::MoveRot { y_rot, x_rot, on_ground: f & 1 != 0, horizontal_collision: f & 2 != 0 }
        }
        4 => {
            let f = r.u8();
            Out::MoveStatusOnly { on_ground: f & 1 != 0, horizontal_collision: f & 2 != 0 }
        }
        5 => Out::PlayerInput(Input::from_flags(r.u8())),
        6 => {
            let action = match r.u8() {
                0 => PlayerCommand::StopSleeping,
                1 => PlayerCommand::StartSprinting,
                2 => PlayerCommand::StopSprinting,
                3 => PlayerCommand::StartRidingJump,
                4 => PlayerCommand::StopRidingJump,
                5 => PlayerCommand::OpenInventory,
                6 => PlayerCommand::StartFallFlying,
                a => panic!("action {a}"),
            };
            Out::PlayerCommand { action, data: r.i32() }
        }
        7 => Out::AcceptTeleportation { id: r.i32() },
        8 => Out::PlayerAbilities { flying: r.bool() },
        9 => {
            let id = r.i32();
            let (x, y, z) = (r.f64(), r.f64(), r.f64());
            let (y_rot, x_rot) = (r.f32(), r.f32());
            Out::AcceptTeleportationAt { id, x, y, z, y_rot, x_rot }
        }
        t => panic!("packet type {t}"),
    }
}

/// Bitwise equality of packets (floats compared by bits).
fn same_out(a: &Out, b: &Out) -> bool {
    format!("{:?}", bits(a)) == format!("{:?}", bits(b))
}

fn bits(o: &Out) -> (u8, [u64; 5], u32) {
    match *o {
        Out::MovePos { x, y, z, on_ground, horizontal_collision } => {
            (1, [x.to_bits(), y.to_bits(), z.to_bits(), 0, 0], on_ground as u32 | (horizontal_collision as u32) << 1)
        }
        Out::MovePosRot { x, y, z, y_rot, x_rot, on_ground, horizontal_collision } => (
            2,
            [x.to_bits(), y.to_bits(), z.to_bits(), y_rot.to_bits() as u64, x_rot.to_bits() as u64],
            on_ground as u32 | (horizontal_collision as u32) << 1,
        ),
        Out::MoveRot { y_rot, x_rot, on_ground, horizontal_collision } => {
            (3, [0, 0, 0, y_rot.to_bits() as u64, x_rot.to_bits() as u64], on_ground as u32 | (horizontal_collision as u32) << 1)
        }
        Out::MoveStatusOnly { on_ground, horizontal_collision } => (4, [0; 5], on_ground as u32 | (horizontal_collision as u32) << 1),
        Out::PlayerInput(i) => (5, [0; 5], i.to_flags() as u32),
        Out::PlayerCommand { action, data } => (6, [action as u64, data as u64, 0, 0, 0], 0),
        Out::AcceptTeleportation { id } => (7, [id as u64, 0, 0, 0, 0], 0),
        Out::PlayerAbilities { flying } => (8, [0; 5], flying as u32),
        Out::AcceptTeleportationAt { id, x, y, z, y_rot, x_rot } => {
            (9, [x.to_bits(), y.to_bits(), z.to_bits(), y_rot.to_bits() as u64, x_rot.to_bits() as u64], id as u32)
        }
        _ => (99, [0; 5], 0),
    }
}

/// What the recorded traces exercised (counted from the real client's data).
#[derive(Default, Debug)]
struct Coverage {
    on_ground: usize,
    airborne: usize,
    horizontal_collision: usize,
    minor_collision: usize,
    creative_flying: usize,
    in_water: usize,
    in_lava: usize,
    crouching: usize,
    sprinting: usize,
    swimming: usize,
    fall_flying: usize,
    pose_swimming_or_crawling: usize,
    pose_crouching: usize,
    pose_fall_flying: usize,
    pkt_pos: usize,
    pkt_pos_rot: usize,
    pkt_rot: usize,
    pkt_status: usize,
    pkt_input: usize,
    pkt_command: usize,
    pkt_abilities: usize,
    pkt_teleport_accept: usize,
}

impl Coverage {
    fn record(&mut self, flags: u8, shared: u8, pose: u8, packets: &[Out], ev_packets: &[Out]) {
        if flags & 1 != 0 {
            self.on_ground += 1;
        } else {
            self.airborne += 1;
        }
        self.horizontal_collision += (flags >> 1 & 1) as usize;
        self.minor_collision += (flags >> 3 & 1) as usize;
        self.creative_flying += (flags >> 4 & 1) as usize;
        self.in_water += (flags >> 5 & 1) as usize;
        self.in_lava += (flags >> 6 & 1) as usize;
        self.crouching += (flags >> 7 & 1) as usize;
        self.sprinting += (shared >> 3 & 1) as usize;
        self.swimming += (shared >> 4 & 1) as usize;
        self.fall_flying += (shared >> 7 & 1) as usize;
        self.pose_swimming_or_crawling += (pose == 3) as usize;
        self.pose_crouching += (pose == 5) as usize;
        self.pose_fall_flying += (pose == 1) as usize;
        for p in packets.iter().chain(ev_packets) {
            match p {
                Out::MovePos { .. } => self.pkt_pos += 1,
                Out::MovePosRot { .. } => self.pkt_pos_rot += 1,
                Out::MoveRot { .. } => self.pkt_rot += 1,
                Out::MoveStatusOnly { .. } => self.pkt_status += 1,
                Out::PlayerInput(_) => self.pkt_input += 1,
                Out::PlayerCommand { .. } => self.pkt_command += 1,
                Out::PlayerAbilities { .. } => self.pkt_abilities += 1,
                Out::AcceptTeleportation { .. } | Out::AcceptTeleportationAt { .. } => self.pkt_teleport_accept += 1,
                _ => {}
            }
        }
    }
}

fn game_mode(id: u8) -> GameMode {
    match id {
        0 => GameMode::Survival,
        1 => GameMode::Creative,
        2 => GameMode::Adventure,
        _ => GameMode::Spectator,
    }
}

const EFFECTS: [Effect; 6] =
    [Effect::JumpBoost, Effect::SlowFalling, Effect::Levitation, Effect::DolphinsGrace, Effect::Blindness, Effect::Weaving];

/// Runs one scenario; returns `Err(description)` at the first divergence.
fn run_scenario(r: &mut Rd, ver: Ver, cov: &mut Coverage) -> (String, Result<usize, String>) {
    let name = r.str();
    let min_y = r.i32();
    let max_y = r.i32();
    let mut world = TestWorld::new();
    world.min_y = min_y;
    world.max_y = max_y;
    let border: [f64; 4] = std::array::from_fn(|_| r.f64());
    world.border = golem_sim::WorldBorder::new(border[0], border[1], border[2], border[3]);
    let n_colliders = r.i32();
    for _ in 0..n_colliders {
        let v: [f64; 6] = std::array::from_fn(|_| r.f64());
        world.colliders.push(AABB::raw(v[0], v[1], v[2], v[3], v[4], v[5]));
    }
    let n_states = r.i32();
    for _ in 0..n_states {
        let (props, shape) = read_state(r);
        world.add_state(props, shape);
    }
    let n_fills = r.i32();
    for _ in 0..n_fills {
        let v: [i32; 7] = std::array::from_fn(|_| r.i32());
        world.fill(v[0], v[1], v[2], v[3], v[4], v[5], StateId(v[6] as u16));
    }
    // GenSim loads chunks covering [-80, 80] blocks
    let mut loaded = std::collections::HashSet::new();
    for cx in (-80 >> 4)..=(80 >> 4) {
        for cz in (-80 >> 4)..=(80 >> 4) {
            loaded.insert((cx, cz));
        }
    }
    world.loaded_chunks = Some(loaded);

    let (x, y, z) = (r.f64(), r.f64(), r.f64());
    let (y_rot, x_rot) = (r.f32(), r.f32());
    let mode = game_mode(r.u8());
    let auto_jump = r.bool();
    let sprint_window = r.i32();
    let mut p = LocalPlayer::new(ver);
    p.options.auto_jump = auto_jump;
    p.options.sprint_window = sprint_window;
    p.set_game_mode_both(mode);
    p.snap_to(x, y, z, y_rot, x_rot);

    let n_ticks = r.i32() as usize;
    let mut result: Result<usize, String> = Ok(n_ticks);
    for t in 0..n_ticks {
        let n_events = r.i32();
        for _ in 0..n_events {
            match r.u8() {
                1 => {
                    let (xo, yo) = (r.f64(), r.f64());
                    p.turn(xo, yo);
                }
                2 => {
                    let id = r.i32();
                    let position = r.vec3();
                    let delta_movement = r.vec3();
                    let (y_rot, x_rot) = (r.f32(), r.f32());
                    let rel = r.i32() as u32;
                    p.handle_move_player(id, TeleportChange { position, delta_movement, y_rot, x_rot }, Relative(rel));
                }
                3 => {
                    let v = r.vec3();
                    p.handle_set_entity_motion(v);
                }
                4 => {
                    let f = r.u8();
                    let (fly, walk) = (r.f32(), r.f32());
                    p.handle_player_abilities(f & 1 != 0, f & 2 != 0, f & 4 != 0, f & 8 != 0, fly, walk);
                }
                5 => {
                    let m = game_mode(r.u8());
                    p.set_game_mode_both(m);
                }
                6 => {
                    let path = r.str();
                    let base = r.f64();
                    let n = r.i32();
                    let mods: Vec<Modifier> = (0..n)
                        .map(|_| {
                            let id = r.str();
                            let amount = r.f64();
                            let op = Operation::from_id(r.u8() as i32).unwrap();
                            Modifier { id: ModifierId::parse(&id), amount, operation: op }
                        })
                        .collect();
                    let attr = Attribute::from_path(&path).unwrap_or_else(|| panic!("attribute {path}"));
                    p.handle_update_attribute(attr, base, &mods);
                }
                7 => {
                    let e = EFFECTS[r.u8() as usize];
                    let amp = r.i32();
                    p.handle_update_mob_effect(e, amp);
                }
                8 => {
                    let e = EFFECTS[r.u8() as usize];
                    p.handle_remove_mob_effect(e);
                }
                9 => {
                    let (x, y, z, s) = (r.i32(), r.i32(), r.i32(), r.i32());
                    world.set(x, y, z, StateId(s as u16));
                }
                10 => {
                    let f = r.u8();
                    p.can_glide_equipment = f & 1 != 0;
                    p.leather_boots = f & 2 != 0;
                }
                11 => {
                    let v = r.vec3();
                    p.handle_explosion_knockback(v);
                }
                12 => {
                    p.options.auto_jump = r.bool();
                }
                13 => {
                    let started = r.bool();
                    let can_sprint = r.bool();
                    let speed_multiplier = r.f32();
                    if started {
                        p.start_using_item(golem_sim::UseEffects { can_sprint, speed_multiplier });
                    }
                }
                14 => p.stop_using_item(),
                15 => {
                    p.food_level = r.i32();
                }
                e => panic!("event {e}"),
            }
        }
        // late state registrations (setBlock events) are part of the table read up front
        let n_ev_packets = r.i32();
        let want_ev: Vec<Out> = (0..n_ev_packets).map(|_| read_packet(r)).collect();
        let got_ev: Vec<Out> = p.out.drain(..).collect();
        let keys = Input::from_flags(r.u8());
        p.keys = keys;
        p.client_tick(&world);
        let want_pos = r.vec3();
        let want_delta = r.vec3();
        let (want_y_rot, want_x_rot) = (r.f32(), r.f32());
        let want_flags = r.u8();
        let want_shared = r.u8();
        let want_pose = r.u8();
        let want_fall = r.f64();
        let n_packets = r.i32();
        let want_packets: Vec<Out> = (0..n_packets).map(|_| read_packet(r)).collect();
        let got_packets: Vec<Out> = p.out.drain(..).collect();
        cov.record(want_flags, want_shared, want_pose, &want_packets, &want_ev);
        if result.is_err() {
            continue; // keep parsing to stay aligned
        }
        let s = p.snapshot();
        let got_flags = s.on_ground as u8
            | (s.horizontal_collision as u8) << 1
            | (s.vertical_collision as u8) << 2
            | (s.minor_horizontal_collision as u8) << 3
            | (s.flying as u8) << 4
            | (s.in_water as u8) << 5
            | (s.in_lava as u8) << 6
            | (s.crouching as u8) << 7;
        let mut diffs = Vec::new();
        let b = |v: f64| v.to_bits();
        if b(s.x) != b(want_pos.x) || b(s.y) != b(want_pos.y) || b(s.z) != b(want_pos.z) {
            diffs.push(format!("pos want ({:?}, {:?}, {:?}) got ({:?}, {:?}, {:?})", want_pos.x, want_pos.y, want_pos.z, s.x, s.y, s.z));
        }
        if b(s.dx) != b(want_delta.x) || b(s.dy) != b(want_delta.y) || b(s.dz) != b(want_delta.z) {
            diffs.push(format!(
                "delta want ({:?}, {:?}, {:?}) got ({:?}, {:?}, {:?})",
                want_delta.x, want_delta.y, want_delta.z, s.dx, s.dy, s.dz
            ));
        }
        if s.y_rot.to_bits() != want_y_rot.to_bits() || s.x_rot.to_bits() != want_x_rot.to_bits() {
            diffs.push(format!("rot want ({want_y_rot:?}, {want_x_rot:?}) got ({:?}, {:?})", s.y_rot, s.x_rot));
        }
        if got_flags != want_flags {
            diffs.push(format!(
                "flags [ground,hcoll,vcoll,minor,flying,water,lava,crouch] want {want_flags:08b} got {got_flags:08b}"
            ));
        }
        if s.shared_flags != want_shared {
            diffs.push(format!("shared flags want {want_shared:08b} got {:08b}", s.shared_flags));
        }
        if s.pose as u8 != want_pose {
            diffs.push(format!("pose want {want_pose} got {:?}", s.pose));
        }
        if b(s.fall_distance) != b(want_fall) {
            diffs.push(format!("fallDistance want {want_fall:?} got {:?}", s.fall_distance));
        }
        if want_ev.len() != got_ev.len() || want_ev.iter().zip(&got_ev).any(|(a, b)| !same_out(a, b)) {
            diffs.push(format!("event packets want {want_ev:?} got {got_ev:?}"));
        }
        if want_packets.len() != got_packets.len() || want_packets.iter().zip(&got_packets).any(|(a, b)| !same_out(a, b)) {
            diffs.push(format!("packets want {want_packets:?}\n      got {got_packets:?}"));
        }
        if !diffs.is_empty() {
            // context for debugging: blocks around the player's feet in the Rust world
            use golem_sim::World as _;
            let bp = p.block_position();
            let mut ctx = String::new();
            for dy in [1, 0, -1] {
                let pos = bp.offset(0, dy, 0);
                let st = world.block_state(pos);
                let pr = world.props(st);
                ctx.push_str(&format!(
                    "\n      block {pos:?}: state {} kind {:?} speed {} jump {} friction {} flags {:#x} fluid {:?}",
                    st.0, pr.kind, pr.speed_factor, pr.jump_factor, pr.friction, pr.flags, pr.fluid
                ));
            }
            result = Err(format!(
                "tick {t} (keys {:07b}):\n    {}\n    rust state: pos {:?} mode {:?} abilities {:?}{ctx}",
                keys.to_flags(),
                diffs.join("\n    "),
                p.position(),
                p.game_mode(),
                p.abilities()
            ));
        }
    }
    let _ = (Pose::Standing, BlockPos::ZERO);
    (name, result)
}

/// Fuzz scenarios (by name) that diverge for a known reason not fixed yet: `(version dir, name,
/// reason)`. They are still replayed; the test fails if one of them starts to pass (so the list
/// stays honest) and reports each as KNOWN FAILING.
const KNOWN_FAILING: &[(&str, &str, &str)] = &[];

fn read_traces(path: &str) -> Vec<u8> {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    if path.ends_with(".gz") {
        use std::io::Read as _;
        let mut b = Vec::new();
        flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut b).unwrap_or_else(|e| panic!("{path}: {e}"));
        b
    } else {
        raw
    }
}

fn run(ver_dir: &str, ver: Ver) {
    run_file(ver_dir, ver, "traces.bin");
}

fn run_file(ver_dir: &str, ver: Ver, file: &str) {
    // GOLEM_TRACES_DIR points the test at traces generated elsewhere (large local fuzz runs).
    let base = std::env::var("GOLEM_TRACES_DIR").unwrap_or_else(|_| format!("{}/golden/data", env!("CARGO_MANIFEST_DIR")));
    let path = format!("{base}/{ver_dir}/{file}");
    let mut r = Rd { b: read_traces(&path), p: 0 };
    let n = r.i32();
    let mut failed = Vec::new();
    let mut known = Vec::new();
    let mut fixed = Vec::new();
    let mut ticks = 0;
    let only = std::env::var("GOLEM_SCENARIO").ok();
    let mut cov = Coverage::default();
    for _ in 0..n {
        let (name, res) = run_scenario(&mut r, ver, &mut cov);
        if let Some(o) = &only {
            if !name.contains(o.as_str()) {
                continue;
            }
        }
        let known_reason = KNOWN_FAILING.iter().find(|k| k.0 == ver_dir && k.1 == name).map(|k| k.2);
        match (res, known_reason) {
            (Ok(t), None) => {
                ticks += t;
                if n <= 100 {
                    eprintln!("{ver_dir} {name}: OK ({t} ticks)");
                }
            }
            (Ok(_), Some(_)) => {
                eprintln!("{ver_dir} {name}: passes but is listed in KNOWN_FAILING; remove it from the list");
                fixed.push(name);
            }
            (Err(e), Some(why)) => {
                eprintln!("{ver_dir} {name}: KNOWN FAILING ({why}) at {e}");
                known.push(name);
            }
            (Err(e), None) => {
                eprintln!("{ver_dir} {name}: MISMATCH at {e}");
                failed.push(format!("{name} at {e}"));
            }
        }
    }
    assert_eq!(r.p, r.b.len(), "trailing bytes");
    if !failed.is_empty() {
        let shown: Vec<&String> = failed.iter().take(3).collect();
        panic!(
            "{ver_dir}/{file}: {} of {n} scenarios diverge; first {}:\n{}",
            failed.len(),
            shown.len(),
            shown.iter().map(|s| format!("  {s}")).collect::<Vec<_>>().join("\n")
        );
    }
    assert!(fixed.is_empty(), "{ver_dir}/{file}: KNOWN_FAILING scenarios now pass: {fixed:?}");
    eprintln!("{ver_dir}/{file}: {n} scenarios ({} known failing), {ticks} ticks reproduced bit-for-bit", known.len());
    eprintln!("{ver_dir} coverage (ticks): {cov:?}");
}

#[test]
fn golden_traces_26_1_2() {
    run("26.1.2", Ver::V26_1);
}

#[test]
fn golden_traces_26_2() {
    run("26.2", Ver::V26_2);
}

#[test]
fn golden_traces_26_3() {
    run("26.3", Ver::V26_3);
}

/// The seeded fuzz campaign (`crates/sim/golden/run.sh <ver> GenFuzz`): random inputs, server
/// events and arenas, recorded from the real `LocalPlayer`.
#[test]
fn fuzz_traces_26_1_2() {
    run_file("26.1.2", Ver::V26_1, "fuzz.bin.gz");
}

#[test]
fn fuzz_traces_26_2() {
    run_file("26.2", Ver::V26_2, "fuzz.bin.gz");
}

#[test]
fn fuzz_traces_26_3() {
    run_file("26.3", Ver::V26_3, "fuzz.bin.gz");
}
