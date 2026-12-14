//! The per-tick path must not allocate once warmed up, and should be fast.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use golem_math::shapes::VoxelShape;
use golem_math::{Ver, AABB};
use golem_sim::world::flags;
use golem_sim::{BlockProps, FluidKind, FluidState, Input, LocalPlayer, StateId, TestWorld};

struct Counting;
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
/// When set, the next allocations print a backtrace (debugging aid: `GOLEM_ALLOC_TRACE=1`).
static TRACE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        if TRACE.load(Ordering::Relaxed) > 0 && TRACE.swap(0, Ordering::Relaxed) > 0 {
            eprintln!("allocation of {} bytes at:\n{}", layout.size(), std::backtrace::Backtrace::force_capture());
            TRACE.store(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

/// An arena with stairs, slabs, fences, water and a ladder, bounded by walls.
fn arena() -> TestWorld {
    let mut w = TestWorld::new();
    let stone = w.add_solid();
    let slab = w.add_state(
        BlockProps { flags: flags::BLOCKS_MOTION, sturdy_faces: 1, ..BlockProps::AIR },
        VoxelShape::from_aabbs(&[AABB::raw(0.0, 0.0, 0.0, 1.0, 0.5, 1.0)]),
    );
    let stairs = w.add_state(
        BlockProps { flags: flags::BLOCKS_MOTION, sturdy_faces: 1, ..BlockProps::AIR },
        VoxelShape::from_aabbs(&[AABB::raw(0.0, 0.0, 0.0, 1.0, 0.5, 1.0), AABB::raw(0.0, 0.5, 0.5, 1.0, 1.0, 1.0)]),
    );
    let fence = w.add_state(
        BlockProps { flags: flags::BLOCKS_MOTION | flags::FENCES | flags::LARGE_COLLISION_SHAPE, ..BlockProps::AIR },
        VoxelShape::from_aabbs(&[AABB::raw(0.375, 0.0, 0.375, 0.625, 1.5, 0.625)]),
    );
    let water = w.add_state(
        BlockProps {
            fluid: FluidState { kind: FluidKind::Water, amount: 8, falling: false },
            kind: golem_sim::BlockKind::WaterBlock,
            flags: 0,
            ..BlockProps::AIR
        },
        VoxelShape::empty(),
    );
    w.fill(-12, 63, -12, 12, 63, 12, stone);
    w.fill(-13, 63, -13, 13, 68, -13, stone);
    w.fill(-13, 63, 13, 13, 68, 13, stone);
    w.fill(-13, 63, -13, -13, 68, 13, stone);
    w.fill(13, 63, -13, 13, 68, 13, stone);
    w.fill(-13, 69, -13, 13, 69, 13, stone);
    for i in 0..5 {
        w.set(3, 64 + i, 2 + i, stairs);
        w.fill(3, 64, 3 + i, 3, 63 + i, 3 + i, stone);
    }
    w.fill(-6, 64, 3, -3, 64, 3, slab);
    w.fill(-8, 64, -6, 8, 64, -6, fence);
    w.fill(4, 61, 4, 10, 62, 10, stone);
    w.fill(5, 62, 5, 9, 63, 9, water);
    let _ = StateId(0);
    w
}

fn keys_for(t: usize) -> Input {
    let phase = (t / 37) % 6;
    Input {
        forward: phase != 4,
        backward: phase == 4,
        left: phase == 1,
        right: phase == 3,
        jump: t % 23 < 6,
        shift: phase == 5,
        sprint: phase == 2 || phase == 3,
    }
}

#[test]
fn tick_does_not_allocate_and_is_fast() {
    let world = arena();
    let mut p = LocalPlayer::new(Ver::V26_2);
    p.snap_to(0.5, 64.0, 0.5, 30.0, 0.0);
    let drive = |p: &mut LocalPlayer, t: usize| {
        p.keys = keys_for(t);
        if t % 11 == 0 {
            p.turn(((t * 7919) % 400) as f64 - 200.0, 0.0);
        }
        p.client_tick(&world);
        p.out.clear();
    };
    for t in 0..2000 {
        drive(&mut p, t);
    }
    let trace = std::env::var_os("GOLEM_ALLOC_TRACE").is_some();
    let before = ALLOCS.load(Ordering::Relaxed);
    if trace {
        TRACE.store(1, Ordering::Relaxed);
    }
    let n = 200_000;
    let start = std::time::Instant::now();
    for t in 2000..2000 + n {
        drive(&mut p, t);
    }
    let elapsed = start.elapsed();
    TRACE.store(0, Ordering::Relaxed);
    let allocs = ALLOCS.load(Ordering::Relaxed) - before;
    let per_tick = elapsed.as_nanos() as f64 / n as f64;
    eprintln!(
        "{n} ticks in {elapsed:?}: {per_tick:.0} ns/tick ({:.0} players at 20 tps per core), {allocs} allocations, final pos {:?}",
        1e9 / per_tick / 20.0,
        p.position()
    );
    assert_eq!(allocs, 0, "per-tick path allocated");
    let pos = p.position();
    assert!(pos.x.abs() < 13.0 && pos.z.abs() < 13.0 && pos.y > 60.0, "player escaped the arena: {pos:?}");
}
