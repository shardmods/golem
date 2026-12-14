//! VoxelShape port vs the real game (`GenShapes.java`): grid structure of every distinct
//! block shape rebuilt from its AABB list, plus randomized collide / joinIsNotEmpty / clip.

use golem_math::direction::Axis;
use golem_math::shapes::{self, BooleanOp, Coords, VoxelShape};
use golem_math::{BlockPos, Vec3, AABB};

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
    fn f64(&mut self) -> f64 {
        let v = f64::from_bits(u64::from_le_bytes(self.b[self.p..self.p + 8].try_into().unwrap()));
        self.p += 8;
        v
    }
    fn aabb(&mut self) -> AABB {
        let v: [f64; 6] = std::array::from_fn(|_| self.f64());
        AABB::raw(v[0], v[1], v[2], v[3], v[4], v[5])
    }
    fn pos(&mut self) -> BlockPos {
        BlockPos::new(self.i32(), self.i32(), self.i32())
    }
    fn vec3(&mut self) -> Vec3 {
        Vec3::new(self.f64(), self.f64(), self.f64())
    }
}

struct Structure {
    is_block: bool,
    cube: bool,
    sizes: [i32; 3],
    coords: [Vec<f64>; 3],
    bits: Vec<bool>,
}

fn read_structure(r: &mut Rd) -> Structure {
    let is_block = r.bool();
    let cube = r.bool();
    let sizes = [r.i32(), r.i32(), r.i32()];
    let coords: [Vec<f64>; 3] = std::array::from_fn(|_| {
        let n = r.i32();
        (0..n).map(|_| r.f64()).collect()
    });
    let bits = (0..(sizes[0] * sizes[1] * sizes[2])).map(|_| r.bool()).collect();
    Structure { is_block, cube, sizes, coords, bits }
}

fn same(s: &VoxelShape, want: &Structure) -> bool {
    let (cube, sizes, coords, bits) = shapes::debug_structure(s);
    cube == want.cube
        && s.is_block() == want.is_block
        && sizes == want.sizes
        && bits == want.bits
        && coords.iter().zip(&want.coords).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()))
}

fn run(ver: &str) {
    let path = format!("{}/../sim/golden/data/{ver}/shapes.bin", env!("CARGO_MANIFEST_DIR"));
    let mut r = Rd { b: std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}")), p: 0 };
    let n = r.i32();
    let mut built = Vec::new();
    let mut bad = 0;
    for i in 0..n {
        let nb = r.i32();
        let boxes: Vec<AABB> = (0..nb).map(|_| r.aabb()).collect();
        let want = read_structure(&mut r);
        let s = VoxelShape::from_aabbs(&boxes);
        if !same(&s, &want) {
            bad += 1;
            if bad < 5 {
                eprintln!("{ver}: shape {i} structure mismatch: boxes {boxes:?}\n got {:?}\n want cube={} sizes={:?} coords={:?}", shapes::debug_structure(&s), want.cube, want.sizes, want.coords);
            }
        }
        // toAabbs() round trip
        assert_eq!(s.aabbs().len(), boxes.len(), "{ver}: shape {i} aabb count");
        for (a, b) in s.aabbs().iter().zip(&boxes) {
            assert_eq!(a, b, "{ver}: shape {i} aabb");
        }
        built.push(s);
    }
    assert_eq!(bad, 0, "{ver}: {bad} shapes rebuilt with a different grid");

    let n_collide = r.i32();
    let mut fails = 0;
    for i in 0..n_collide {
        let idx = r.i32() as usize;
        let pos = r.pos();
        let moved = r.bool();
        let b = r.aabb();
        let axis = Axis::from_ordinal(r.i32() as usize);
        let dist = r.f64();
        let want = r.f64();
        let s = &built[idx];
        let view = if moved { s.moved(pos) } else { s.view() };
        let got = view.collide(axis, &b, dist);
        if got.to_bits() != want.to_bits() {
            fails += 1;
            if fails < 10 {
                eprintln!("{ver}: collide case {i} shape {idx} pos {pos:?} moved {moved} box {b:?} axis {axis:?} dist {dist:e}: want {want:e} got {got:e}");
            }
        }
    }
    assert_eq!(fails, 0, "{ver}: collide mismatches");

    let n_join = r.i32();
    for i in 0..n_join {
        let idx = r.i32() as usize;
        let pos = r.pos();
        let moved = r.bool();
        let b = r.aabb();
        let want = r.bool();
        let s = &built[idx];
        let view = if moved { s.moved(pos) } else { s.view() };
        let entity = VoxelShape::create_aabb(&b);
        let got = shapes::join_is_not_empty(view, entity.view(), BooleanOp::And);
        if got != want {
            fails += 1;
            if fails < 10 {
                eprintln!("{ver}: join case {i} shape {idx} pos {pos:?} moved {moved} box {b:?}: want {want} got {got}");
            }
        }
    }
    assert_eq!(fails, 0, "{ver}: joinIsNotEmpty mismatches");

    let n_clip = r.i32();
    for i in 0..n_clip {
        let idx = r.i32() as usize;
        let pos = r.pos();
        let from = r.vec3();
        let to = r.vec3();
        let hit = r.bool();
        let want = if hit { Some((r.vec3(), r.i32(), r.bool())) } else { None };
        let got = built[idx].clip(from, to, pos).map(|h| (h.location, h.direction.ordinal() as i32, h.inside));
        let eq = match (&want, &got) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.0.x.to_bits() == b.0.x.to_bits() && a.0.y.to_bits() == b.0.y.to_bits() && a.0.z.to_bits() == b.0.z.to_bits() && a.1 == b.1 && a.2 == b.2
            }
            _ => false,
        };
        if !eq {
            fails += 1;
            if fails < 10 {
                eprintln!("{ver}: clip case {i} shape {idx} pos {pos:?} {from:?} -> {to:?}: want {want:?} got {got:?}");
            }
        }
    }
    assert_eq!(fails, 0, "{ver}: clip mismatches");

    let n_border = r.i32();
    for _ in 0..n_border {
        let (min_x, min_z, max_x, max_z) = (r.f64(), r.f64(), r.f64(), r.f64());
        let want = read_structure(&mut r);
        let s = shapes::world_border_shape(min_x, min_z, max_x, max_z);
        assert!(same(&s, &want), "{ver}: world border shape structure for {min_x} {min_z} {max_x} {max_z}: {:?} vs {:?} {:?}", shapes::debug_structure(&s), want.sizes, want.coords);
        for _ in 0..200 {
            let b = r.aabb();
            let axis = Axis::from_ordinal(r.i32() as usize);
            let dist = r.f64();
            let want = r.f64();
            let got = s.view().collide(axis, &b, dist);
            assert_eq!(got.to_bits(), want.to_bits(), "{ver}: border collide {b:?} {axis:?} {dist}");
        }
    }
    assert_eq!(r.p, r.b.len(), "{ver}: trailing bytes");
    eprintln!("{ver}: {n} shapes, {n_collide} collide, {n_join} join, {n_clip} clip cases OK");
    let _ = Coords::Cube(1);
}

#[test]
fn golden_shapes_26_1_2() {
    run("26.1.2");
}

#[test]
fn golden_shapes_26_2() {
    run("26.2");
}

#[test]
fn golden_shapes_26_3() {
    run("26.3");
}
