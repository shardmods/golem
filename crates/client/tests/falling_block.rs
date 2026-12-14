//! `FallingBlockEntity.tick()` on the client against the real game: `data/falling_block_<ver>.txt`
//! (egolden/GenFallingBlock) ticks five falling sand entities through the real
//! `ClientLevel.tickEntities()`; golem-sim's falling-block body must reproduce every tick's
//! position, delta movement and onGround bit for bit.

use golem_math::shapes::VoxelShape;
use golem_math::{Vec3, Ver};
use golem_sim::player::Dimensions;
use golem_sim::world::flags;
use golem_sim::{BlockKind, BlockProps, LocalPlayer, TestWorld};

fn run(ver: Ver, file: &str) {
    let text = std::fs::read_to_string(format!("{}/data/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut lines = text.lines();
    let bounce = lines.next().unwrap().strip_prefix("bounce ").unwrap();
    let bounce = if bounce == "-" { 0.0 } else { f32::from_bits(u32::from_str_radix(bounce, 16).unwrap()) };

    let mut w = TestWorld::new();
    let stone = w.add_solid();
    let solid = BlockProps {
        flags: flags::SUFFOCATING | flags::BLOCKS_MOTION | flags::COLLISION_SHAPE_FULL_BLOCK,
        sturdy_faces: 0x3f,
        ..BlockProps::AIR
    };
    let slime = w.add_state(BlockProps { kind: BlockKind::Slime, friction: 0.8, bounce_restitution: bounce, ..solid }, VoxelShape::block());
    let web = w.add_state(BlockProps { kind: BlockKind::Cobweb, flags: 0, ..BlockProps::AIR }, VoxelShape::empty());
    let snow = w.add_state(BlockProps { kind: BlockKind::PowderSnow, flags: 0, ..BlockProps::AIR }, VoxelShape::empty());
    w.fill(-6, 63, -2, 15, 63, 2, stone);
    w.set(3, 63, 0, slime);
    w.set(6, 66, 0, web);
    w.fill(11, 64, -2, 11, 70, 2, stone);
    w.set(13, 64, 0, snow);
    w.set(-4, 64, 1, snow);

    let names = ["floor", "slime", "web", "wall", "snow", "snowwall"];
    let start = [(0.5, 70.0, 0.5), (3.5, 70.0, 0.5), (6.5, 70.0, 0.5), (9.5, 66.0, 0.5), (13.5, 70.0, 0.5), (-1.5, 64.0, 1.5)];
    let mut bodies: Vec<LocalPlayer> = start
        .iter()
        .enumerate()
        .map(|(i, &(x, y, z))| {
            // EntityTypes.FALLING_BLOCK: sized(0.98F, 0.98F)
            let mut b = LocalPlayer::new_remote_body(ver, Dimensions::scalable(0.98, 0.98, 0.98 * 0.85), golem_sim::RemoteTraits::FALLING_BLOCK);
            b.snap_to(x, y, z, 0.0, 0.0);
            if names[i] == "wall" {
                b.set_delta_movement(Vec3::new(0.3, 0.2, 0.0));
            }
            if names[i] == "snowwall" {
                b.set_delta_movement(Vec3::new(-0.5, 0.0, 0.0));
            }
            b
        })
        .collect();

    let mut checked = 0;
    let mut tick = -1;
    for line in lines {
        let f: Vec<&str> = line.split(' ').collect();
        let t: i32 = f[0].parse().unwrap();
        if t != tick {
            tick = t;
            for b in &mut bodies {
                // ClientLevel.tickNonPassenger: setOldPosAndRot(); tick()
                b.set_old_pos_and_rot();
                assert!(b.falling_block_tick(&w, stone));
            }
        }
        let i = names.iter().position(|n| *n == f[1]).unwrap();
        let d = |k: usize| f64::from_bits(u64::from_str_radix(f[k], 16).unwrap());
        let want = (Vec3::new(d(2), d(3), d(4)), Vec3::new(d(5), d(6), d(7)), f[8] == "true");
        let b = &bodies[i];
        let got = (b.position(), b.get_delta_movement(), b.on_ground());
        let bits = |v: Vec3| (v.x.to_bits(), v.y.to_bits(), v.z.to_bits());
        assert!(
            bits(got.0) == bits(want.0) && bits(got.1) == bits(want.1) && got.2 == want.2,
            "{file} tick {t} {}: golem {:?} vanilla {:?}",
            f[1],
            got,
            want
        );
        checked += 1;
    }
    assert_eq!(checked, 240);
}

#[test]
fn falling_block_26_1_2() {
    run(Ver::V26_1, "falling_block_26.1.2.txt");
}

#[test]
fn falling_block_26_2() {
    run(Ver::V26_2, "falling_block_26.2.txt");
}

#[test]
fn falling_block_26_3() {
    run(Ver::V26_3, "falling_block_26.3.txt");
}
