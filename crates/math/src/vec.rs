//! Ports of `net.minecraft.world.phys.Vec3`, `Vec2` and `net.minecraft.core.{Vec3i,BlockPos}`.

use crate::direction::{Axis, Direction};
use crate::mth;

/// `net.minecraft.world.phys.Vec3`
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };

    #[inline(always)]
    pub const fn new(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    /// `Vec3.equals`: `Double.compare` on each component.
    #[inline]
    pub fn java_equals(&self, o: &Vec3) -> bool {
        crate::java::double_equals(self.x, o.x)
            && crate::java::double_equals(self.y, o.y)
            && crate::java::double_equals(self.z, o.z)
    }

    /// `Vec3.atLowerCornerOf(Vec3i)`
    #[inline]
    pub fn at_lower_corner_of(p: BlockPos) -> Vec3 {
        Vec3::new(p.x as f64, p.y as f64, p.z as f64)
    }

    /// `Vec3.atLowerCornerWithOffset`
    #[inline]
    pub fn at_lower_corner_with_offset(p: BlockPos, x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(p.x as f64 + x, p.y as f64 + y, p.z as f64 + z)
    }

    /// `Vec3.atCenterOf`
    #[inline]
    pub fn at_center_of(p: BlockPos) -> Vec3 {
        Self::at_lower_corner_with_offset(p, 0.5, 0.5, 0.5)
    }

    /// `Vec3.atBottomCenterOf`
    #[inline]
    pub fn at_bottom_center_of(p: BlockPos) -> Vec3 {
        Self::at_lower_corner_with_offset(p, 0.5, 0.0, 0.5)
    }

    /// `Vec3.vectorTo`
    #[inline]
    pub fn vector_to(self, v: Vec3) -> Vec3 {
        Vec3::new(v.x - self.x, v.y - self.y, v.z - self.z)
    }

    /// `Vec3.normalize`
    #[inline]
    pub fn normalize(self) -> Vec3 {
        let dist = (self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if dist < (1.0E-5f32 as f64) {
            Vec3::ZERO
        } else {
            Vec3::new(self.x / dist, self.y / dist, self.z / dist)
        }
    }

    /// `Vec3.dot`
    #[inline]
    pub fn dot(self, v: Vec3) -> f64 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }

    /// `Vec3.cross`
    #[inline]
    pub fn cross(self, v: Vec3) -> Vec3 {
        Vec3::new(self.y * v.z - self.z * v.y, self.z * v.x - self.x * v.z, self.x * v.y - self.y * v.x)
    }

    /// `Vec3.subtract(Vec3)`: implemented by Java as `add(-x, -y, -z)`.
    #[inline(always)]
    pub fn subtract(self, v: Vec3) -> Vec3 {
        self.add(-v.x, -v.y, -v.z)
    }

    /// `Vec3.subtract(double, double, double)`
    #[inline(always)]
    pub fn subtract3(self, x: f64, y: f64, z: f64) -> Vec3 {
        self.add(-x, -y, -z)
    }

    /// `Vec3.add(double, double, double)`
    #[inline(always)]
    pub fn add(self, x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(self.x + x, self.y + y, self.z + z)
    }

    /// `Vec3.add(Vec3)`
    #[inline(always)]
    pub fn add_vec(self, v: Vec3) -> Vec3 {
        self.add(v.x, v.y, v.z)
    }

    /// `Vec3.distanceTo`
    #[inline]
    pub fn distance_to(self, v: Vec3) -> f64 {
        let xd = v.x - self.x;
        let yd = v.y - self.y;
        let zd = v.z - self.z;
        (xd * xd + yd * yd + zd * zd).sqrt()
    }

    /// `Vec3.distanceToSqr(Vec3)`
    #[inline]
    pub fn distance_to_sqr(self, v: Vec3) -> f64 {
        self.distance_to_sqr3(v.x, v.y, v.z)
    }

    /// `Vec3.distanceToSqr(double, double, double)`
    #[inline]
    pub fn distance_to_sqr3(self, x: f64, y: f64, z: f64) -> f64 {
        let xd = x - self.x;
        let yd = y - self.y;
        let zd = z - self.z;
        xd * xd + yd * yd + zd * zd
    }

    /// `Vec3.closerThan(Position, double)`
    #[inline]
    pub fn closer_than(self, pos: Vec3, distance: f64) -> bool {
        self.distance_to_sqr3(pos.x, pos.y, pos.z) < distance * distance
    }

    /// `Vec3.scale`
    #[inline(always)]
    pub fn scale(self, s: f64) -> Vec3 {
        self.multiply(s, s, s)
    }

    /// `Vec3.reverse`
    #[inline]
    pub fn reverse(self) -> Vec3 {
        self.scale(-1.0)
    }

    /// `Vec3.multiply(double, double, double)`
    #[inline(always)]
    pub fn multiply(self, xs: f64, ys: f64, zs: f64) -> Vec3 {
        Vec3::new(self.x * xs, self.y * ys, self.z * zs)
    }

    /// `Vec3.multiply(Vec3)`
    #[inline(always)]
    pub fn multiply_vec(self, s: Vec3) -> Vec3 {
        self.multiply(s.x, s.y, s.z)
    }

    /// `Vec3.horizontal`
    #[inline]
    pub fn horizontal(self) -> Vec3 {
        Vec3::new(self.x, 0.0, self.z)
    }

    /// `Vec3.length`
    #[inline]
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    /// `Vec3.lengthSqr`
    #[inline(always)]
    pub fn length_sqr(self) -> f64 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }

    /// `Vec3.horizontalDistance`
    #[inline]
    pub fn horizontal_distance(self) -> f64 {
        (self.x * self.x + self.z * self.z).sqrt()
    }

    /// `Vec3.horizontalDistanceSqr`
    #[inline(always)]
    pub fn horizontal_distance_sqr(self) -> f64 {
        self.x * self.x + self.z * self.z
    }

    /// `Vec3.lerp(Vec3, double)`
    #[inline]
    pub fn lerp(self, v: Vec3, a: f64) -> Vec3 {
        Vec3::new(mth::lerp(a, self.x, v.x), mth::lerp(a, self.y, v.y), mth::lerp(a, self.z, v.z))
    }

    /// `Vec3.xRot(float)`
    #[inline]
    pub fn x_rot(self, radians: f32) -> Vec3 {
        let cos = mth::cosf(radians);
        let sin = mth::sinf(radians);
        let xx = self.x;
        let yy = self.y * cos as f64 + self.z * sin as f64;
        let zz = self.z * cos as f64 - self.y * sin as f64;
        Vec3::new(xx, yy, zz)
    }

    /// `Vec3.yRot(float)`
    #[inline]
    pub fn y_rot(self, radians: f32) -> Vec3 {
        let cos = mth::cosf(radians);
        let sin = mth::sinf(radians);
        let xx = self.x * cos as f64 + self.z * sin as f64;
        let yy = self.y;
        let zz = self.z * cos as f64 - self.x * sin as f64;
        Vec3::new(xx, yy, zz)
    }

    /// `Vec3.zRot(float)`
    #[inline]
    pub fn z_rot(self, radians: f32) -> Vec3 {
        let cos = mth::cosf(radians);
        let sin = mth::sinf(radians);
        let xx = self.x * cos as f64 + self.y * sin as f64;
        let yy = self.y * cos as f64 - self.x * sin as f64;
        let zz = self.z;
        Vec3::new(xx, yy, zz)
    }

    /// `Vec3.directionFromRotation(float rotX, float rotY)`
    #[inline]
    pub fn direction_from_rotation(rot_x: f32, rot_y: f32) -> Vec3 {
        let y_cos = mth::cosf(-rot_y * mth::DEG_TO_RAD - mth::PI);
        let y_sin = mth::sinf(-rot_y * mth::DEG_TO_RAD - mth::PI);
        let x_cos = -mth::cosf(-rot_x * mth::DEG_TO_RAD);
        let x_sin = mth::sinf(-rot_x * mth::DEG_TO_RAD);
        // float products, widened to double by the Vec3 constructor
        Vec3::new((y_sin * x_cos) as f64, x_sin as f64, (y_cos * x_cos) as f64)
    }

    /// `Vec3.get(Direction.Axis)`
    #[inline(always)]
    pub fn get(self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
        }
    }

    /// `Vec3.with(Direction.Axis, double)`
    #[inline(always)]
    pub fn with(self, axis: Axis, value: f64) -> Vec3 {
        match axis {
            Axis::X => Vec3::new(value, self.y, self.z),
            Axis::Y => Vec3::new(self.x, value, self.z),
            Axis::Z => Vec3::new(self.x, self.y, value),
        }
    }

    /// `Vec3.relative(Direction, double)`
    #[inline]
    pub fn relative(self, direction: Direction, distance: f64) -> Vec3 {
        let (nx, ny, nz) = direction.normal();
        Vec3::new(self.x + distance * nx as f64, self.y + distance * ny as f64, self.z + distance * nz as f64)
    }

    /// `Vec3.isFinite`
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// `net.minecraft.world.phys.Vec2`
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    #[inline(always)]
    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }

    /// `Vec2.scale`
    #[inline(always)]
    pub fn scale(self, s: f32) -> Vec2 {
        Vec2::new(self.x * s, self.y * s)
    }

    /// `Vec2.dot`
    #[inline]
    pub fn dot(self, v: Vec2) -> f32 {
        self.x * v.x + self.y * v.y
    }

    /// `Vec2.add(Vec2)`
    #[inline]
    pub fn add(self, v: Vec2) -> Vec2 {
        Vec2::new(self.x + v.x, self.y + v.y)
    }

    /// `Vec2.normalized`
    #[inline]
    pub fn normalized(self) -> Vec2 {
        let dist = mth::sqrt(self.x * self.x + self.y * self.y);
        if dist < 1.0E-4f32 {
            Vec2::ZERO
        } else {
            Vec2::new(self.x / dist, self.y / dist)
        }
    }

    /// `Vec2.length`
    #[inline]
    pub fn length(self) -> f32 {
        mth::sqrt(self.x * self.x + self.y * self.y)
    }

    /// `Vec2.lengthSquared`
    #[inline(always)]
    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    /// `Vec2.negated`
    #[inline]
    pub fn negated(self) -> Vec2 {
        Vec2::new(-self.x, -self.y)
    }
}

/// `net.minecraft.core.BlockPos` / `Vec3i`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const ZERO: BlockPos = BlockPos { x: 0, y: 0, z: 0 };

    #[inline(always)]
    pub const fn new(x: i32, y: i32, z: i32) -> BlockPos {
        BlockPos { x, y, z }
    }

    /// `BlockPos.containing(double, double, double)`
    #[inline(always)]
    pub fn containing(x: f64, y: f64, z: f64) -> BlockPos {
        BlockPos::new(mth::floor(x), mth::floor(y), mth::floor(z))
    }

    /// `BlockPos.containing(Position)`
    #[inline(always)]
    pub fn containing_vec(p: Vec3) -> BlockPos {
        Self::containing(p.x, p.y, p.z)
    }

    #[inline(always)]
    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> BlockPos {
        BlockPos::new(self.x.wrapping_add(dx), self.y.wrapping_add(dy), self.z.wrapping_add(dz))
    }

    #[inline(always)]
    pub fn above(self) -> BlockPos {
        self.offset(0, 1, 0)
    }

    #[inline(always)]
    pub fn above_n(self, n: i32) -> BlockPos {
        self.offset(0, n, 0)
    }

    #[inline(always)]
    pub fn below(self) -> BlockPos {
        self.offset(0, -1, 0)
    }

    /// `BlockPos.relative(Direction)`
    #[inline(always)]
    pub fn relative(self, d: Direction) -> BlockPos {
        let (nx, ny, nz) = d.normal();
        self.offset(nx, ny, nz)
    }

    /// `BlockPos.atY(int)`
    #[inline(always)]
    pub fn at_y(self, y: i32) -> BlockPos {
        BlockPos::new(self.x, y, self.z)
    }

    /// `Vec3i.get(Axis)`
    #[inline(always)]
    pub fn get(self, axis: Axis) -> i32 {
        match axis {
            Axis::X => self.x,
            Axis::Y => self.y,
            Axis::Z => self.z,
        }
    }

    /// `Vec3i.compareTo`: Y, then Z, then X.
    #[inline]
    pub fn compare_to(self, o: BlockPos) -> i32 {
        if self.y == o.y {
            if self.z == o.z {
                self.x.wrapping_sub(o.x)
            } else {
                self.z.wrapping_sub(o.z)
            }
        } else {
            self.y.wrapping_sub(o.y)
        }
    }

    /// `Vec3i.distToCenterSqr(double, double, double)`
    #[inline]
    pub fn dist_to_center_sqr(self, x: f64, y: f64, z: f64) -> f64 {
        let dx = self.x as f64 + 0.5 - x;
        let dy = self.y as f64 + 0.5 - y;
        let dz = self.z as f64 + 0.5 - z;
        dx * dx + dy * dy + dz * dz
    }

    /// `Vec3i.distToLowCornerSqr(double, double, double)`
    #[inline]
    pub fn dist_to_low_corner_sqr(self, x: f64, y: f64, z: f64) -> f64 {
        let dx = self.x as f64 - x;
        let dy = self.y as f64 - y;
        let dz = self.z as f64 - z;
        dx * dx + dy * dy + dz * dz
    }

    /// `BlockPos.asLong()`: 26 bits X (<<38), 26 bits Z (<<12), 12 bits Y.
    #[inline]
    pub fn as_long(self) -> i64 {
        const XZ_MASK: i64 = (1i64 << 26) - 1;
        const Y_MASK: i64 = (1i64 << 12) - 1;
        ((self.x as i64 & XZ_MASK) << 38) | (self.y as i64 & Y_MASK) | ((self.z as i64 & XZ_MASK) << 12)
    }

    /// `BlockPos.of(long)`
    #[inline]
    pub fn of(node: i64) -> BlockPos {
        BlockPos::new((node >> 38) as i32, ((node << 52) >> 52) as i32, ((node << 26) >> 38) as i32)
    }
}
