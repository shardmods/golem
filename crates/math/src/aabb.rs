//! Port of `net.minecraft.world.phys.AABB`.

use crate::direction::{Axis, Direction};
use crate::java;
use crate::mth;
use crate::vec::{BlockPos, Vec3};

/// `net.minecraft.world.phys.AABB`
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(non_snake_case)]
pub struct AABB {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
}

const EPSILON: f64 = 1.0E-7;

impl AABB {
    /// `new AABB(minX, minY, minZ, maxX, maxY, maxZ)`: normalises with `Math.min`/`Math.max`.
    #[inline(always)]
    pub fn new(min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> AABB {
        AABB {
            min_x: java::min(min_x, max_x),
            min_y: java::min(min_y, max_y),
            min_z: java::min(min_z, max_z),
            max_x: java::max(min_x, max_x),
            max_y: java::max(min_y, max_y),
            max_z: java::max(min_z, max_z),
        }
    }

    /// Construct without normalisation (for data known to be ordered, e.g. extracted shapes).
    #[inline(always)]
    pub const fn raw(min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> AABB {
        AABB { min_x, min_y, min_z, max_x, max_y, max_z }
    }

    /// `new AABB(BlockPos)`
    #[inline]
    pub fn of_block(pos: BlockPos) -> AABB {
        AABB::new(
            pos.x as f64,
            pos.y as f64,
            pos.z as f64,
            pos.x.wrapping_add(1) as f64,
            pos.y.wrapping_add(1) as f64,
            pos.z.wrapping_add(1) as f64,
        )
    }

    /// `new AABB(Vec3, Vec3)`
    #[inline]
    pub fn from_corners(begin: Vec3, end: Vec3) -> AABB {
        AABB::new(begin.x, begin.y, begin.z, end.x, end.y, end.z)
    }

    #[inline]
    pub fn set_min_y(&self, min_y: f64) -> AABB {
        AABB::new(self.min_x, min_y, self.min_z, self.max_x, self.max_y, self.max_z)
    }

    #[inline]
    pub fn set_max_y(&self, max_y: f64) -> AABB {
        AABB::new(self.min_x, self.min_y, self.min_z, self.max_x, max_y, self.max_z)
    }

    /// `AABB.min(Axis)`
    #[inline(always)]
    pub fn min(&self, axis: Axis) -> f64 {
        axis.choose(self.min_x, self.min_y, self.min_z)
    }

    /// `AABB.max(Axis)`
    #[inline(always)]
    pub fn max(&self, axis: Axis) -> f64 {
        axis.choose(self.max_x, self.max_y, self.max_z)
    }

    /// `AABB.contract`
    pub fn contract(&self, xa: f64, ya: f64, za: f64) -> AABB {
        let (mut min_x, mut min_y, mut min_z) = (self.min_x, self.min_y, self.min_z);
        let (mut max_x, mut max_y, mut max_z) = (self.max_x, self.max_y, self.max_z);
        if xa < 0.0 {
            min_x -= xa;
        } else if xa > 0.0 {
            max_x -= xa;
        }
        if ya < 0.0 {
            min_y -= ya;
        } else if ya > 0.0 {
            max_y -= ya;
        }
        if za < 0.0 {
            min_z -= za;
        } else if za > 0.0 {
            max_z -= za;
        }
        AABB::new(min_x, min_y, min_z, max_x, max_y, max_z)
    }

    /// `AABB.expandTowards(Vec3)`
    #[inline]
    pub fn expand_towards_vec(&self, d: Vec3) -> AABB {
        self.expand_towards(d.x, d.y, d.z)
    }

    /// `AABB.expandTowards(double, double, double)`
    pub fn expand_towards(&self, xa: f64, ya: f64, za: f64) -> AABB {
        let (mut min_x, mut min_y, mut min_z) = (self.min_x, self.min_y, self.min_z);
        let (mut max_x, mut max_y, mut max_z) = (self.max_x, self.max_y, self.max_z);
        if xa < 0.0 {
            min_x += xa;
        } else if xa > 0.0 {
            max_x += xa;
        }
        if ya < 0.0 {
            min_y += ya;
        } else if ya > 0.0 {
            max_y += ya;
        }
        if za < 0.0 {
            min_z += za;
        } else if za > 0.0 {
            max_z += za;
        }
        AABB::new(min_x, min_y, min_z, max_x, max_y, max_z)
    }

    /// `AABB.inflate(double, double, double)`
    #[inline]
    pub fn inflate(&self, x: f64, y: f64, z: f64) -> AABB {
        AABB::new(self.min_x - x, self.min_y - y, self.min_z - z, self.max_x + x, self.max_y + y, self.max_z + z)
    }

    /// `AABB.inflate(double)`
    #[inline]
    pub fn inflate1(&self, a: f64) -> AABB {
        self.inflate(a, a, a)
    }

    /// `AABB.deflate(double, double, double)`
    #[inline]
    pub fn deflate(&self, x: f64, y: f64, z: f64) -> AABB {
        self.inflate(-x, -y, -z)
    }

    /// `AABB.deflate(double)`
    #[inline]
    pub fn deflate1(&self, a: f64) -> AABB {
        self.inflate1(-a)
    }

    /// `AABB.intersect`
    pub fn intersect(&self, o: &AABB) -> AABB {
        AABB::new(
            java::max(self.min_x, o.min_x),
            java::max(self.min_y, o.min_y),
            java::max(self.min_z, o.min_z),
            java::min(self.max_x, o.max_x),
            java::min(self.max_y, o.max_y),
            java::min(self.max_z, o.max_z),
        )
    }

    /// `AABB.minmax`
    pub fn minmax(&self, o: &AABB) -> AABB {
        AABB::new(
            java::min(self.min_x, o.min_x),
            java::min(self.min_y, o.min_y),
            java::min(self.min_z, o.min_z),
            java::max(self.max_x, o.max_x),
            java::max(self.max_y, o.max_y),
            java::max(self.max_z, o.max_z),
        )
    }

    /// `AABB.move(double, double, double)`
    #[inline(always)]
    pub fn move_by(&self, xa: f64, ya: f64, za: f64) -> AABB {
        AABB::new(self.min_x + xa, self.min_y + ya, self.min_z + za, self.max_x + xa, self.max_y + ya, self.max_z + za)
    }

    /// `AABB.move(Vec3)`
    #[inline(always)]
    pub fn move_vec(&self, v: Vec3) -> AABB {
        self.move_by(v.x, v.y, v.z)
    }

    /// `AABB.move(BlockPos)`
    #[inline(always)]
    pub fn move_pos(&self, p: BlockPos) -> AABB {
        AABB::new(
            self.min_x + p.x as f64,
            self.min_y + p.y as f64,
            self.min_z + p.z as f64,
            self.max_x + p.x as f64,
            self.max_y + p.y as f64,
            self.max_z + p.z as f64,
        )
    }

    /// `AABB.intersects(AABB)`
    #[inline(always)]
    pub fn intersects(&self, o: &AABB) -> bool {
        self.intersects6(o.min_x, o.min_y, o.min_z, o.max_x, o.max_y, o.max_z)
    }

    /// `AABB.intersects(double x6)`
    #[inline(always)]
    pub fn intersects6(&self, min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> bool {
        self.min_x < max_x
            && self.max_x > min_x
            && self.min_y < max_y
            && self.max_y > min_y
            && self.min_z < max_z
            && self.max_z > min_z
    }

    /// `AABB.intersects(Vec3 min, Vec3 max)`
    #[inline]
    pub fn intersects_segment_box(&self, a: Vec3, b: Vec3) -> bool {
        self.intersects6(
            java::min(a.x, b.x),
            java::min(a.y, b.y),
            java::min(a.z, b.z),
            java::max(a.x, b.x),
            java::max(a.y, b.y),
            java::max(a.z, b.z),
        )
    }

    /// `AABB.intersects(BlockPos)`
    #[inline]
    pub fn intersects_block(&self, pos: BlockPos) -> bool {
        self.intersects6(
            pos.x as f64,
            pos.y as f64,
            pos.z as f64,
            pos.x.wrapping_add(1) as f64,
            pos.y.wrapping_add(1) as f64,
            pos.z.wrapping_add(1) as f64,
        )
    }

    /// `AABB.contains(Vec3)`
    #[inline]
    pub fn contains(&self, v: Vec3) -> bool {
        self.contains3(v.x, v.y, v.z)
    }

    /// `AABB.contains(double, double, double)`
    #[inline]
    pub fn contains3(&self, x: f64, y: f64, z: f64) -> bool {
        x >= self.min_x && x < self.max_x && y >= self.min_y && y < self.max_y && z >= self.min_z && z < self.max_z
    }

    #[inline(always)]
    pub fn x_size(&self) -> f64 {
        self.max_x - self.min_x
    }

    #[inline(always)]
    pub fn y_size(&self) -> f64 {
        self.max_y - self.min_y
    }

    #[inline(always)]
    pub fn z_size(&self) -> f64 {
        self.max_z - self.min_z
    }

    /// `AABB.getSize`
    #[inline]
    pub fn size(&self) -> f64 {
        let xs = self.x_size();
        let ys = self.y_size();
        let zs = self.z_size();
        (xs + ys + zs) / 3.0
    }

    /// `AABB.clip(Vec3 from, Vec3 to)`
    pub fn clip(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        let mut scale = 1.0f64;
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let dz = to.z - from.z;
        let direction = get_direction(self, from, &mut scale, None, dx, dy, dz);
        direction?;
        Some(from.add(scale * dx, scale * dy, scale * dz))
    }

    /// `AABB.clip(Iterable<AABB>, Vec3 from, Vec3 to, BlockPos pos)`:
    /// returns `(location, direction)` of the nearest hit among the boxes moved by `pos`.
    pub fn clip_boxes<'a>(
        boxes: impl IntoIterator<Item = &'a AABB>,
        from: Vec3,
        to: Vec3,
        pos: BlockPos,
    ) -> Option<(Vec3, Direction)> {
        let mut scale = 1.0f64;
        let mut direction = None;
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let dz = to.z - from.z;
        for aabb in boxes {
            direction = get_direction(&aabb.move_pos(pos), from, &mut scale, direction, dx, dy, dz);
        }
        let direction = direction?;
        Some((from.add(scale * dx, scale * dy, scale * dz), direction))
    }

    /// `AABB.collidedAlongVector(Vec3, List<AABB>)`
    pub fn collided_along_vector(&self, vector: Vec3, aabbs: impl IntoIterator<Item = AABB>) -> bool {
        let from = self.center();
        let to = from.add_vec(vector);
        for part in aabbs {
            let inflated =
                part.inflate(self.x_size() * 0.5 - 1.0E-7, self.y_size() * 0.5 - 1.0E-7, self.z_size() * 0.5 - 1.0E-7);
            if inflated.contains(to) || inflated.contains(from) {
                return true;
            }
            if inflated.clip(from, to).is_some() {
                return true;
            }
        }
        false
    }

    /// `AABB.distanceToSqr(Vec3)`
    pub fn distance_to_sqr(&self, p: Vec3) -> f64 {
        let dx = java::max(java::max(self.min_x - p.x, p.x - self.max_x), 0.0);
        let dy = java::max(java::max(self.min_y - p.y, p.y - self.max_y), 0.0);
        let dz = java::max(java::max(self.min_z - p.z, p.z - self.max_z), 0.0);
        mth::length_squared3(dx, dy, dz)
    }

    /// `AABB.distanceToSqr(AABB)`
    pub fn distance_to_sqr_box(&self, b: &AABB) -> f64 {
        let dx = java::max(java::max(self.min_x - b.max_x, b.min_x - self.max_x), 0.0);
        let dy = java::max(java::max(self.min_y - b.max_y, b.min_y - self.max_y), 0.0);
        let dz = java::max(java::max(self.min_z - b.max_z, b.min_z - self.max_z), 0.0);
        mth::length_squared3(dx, dy, dz)
    }

    /// `AABB.getCenter`
    #[inline]
    pub fn center(&self) -> Vec3 {
        Vec3::new(
            mth::lerp(0.5, self.min_x, self.max_x),
            mth::lerp(0.5, self.min_y, self.max_y),
            mth::lerp(0.5, self.min_z, self.max_z),
        )
    }

    /// `AABB.getBottomCenter`
    #[inline]
    pub fn bottom_center(&self) -> Vec3 {
        Vec3::new(mth::lerp(0.5, self.min_x, self.max_x), self.min_y, mth::lerp(0.5, self.min_z, self.max_z))
    }

    /// `AABB.ofSize`
    pub fn of_size(center: Vec3, sx: f64, sy: f64, sz: f64) -> AABB {
        AABB::new(
            center.x - sx / 2.0,
            center.y - sy / 2.0,
            center.z - sz / 2.0,
            center.x + sx / 2.0,
            center.y + sy / 2.0,
            center.z + sz / 2.0,
        )
    }

    /// `AABB.hasNaN`
    pub fn has_nan(&self) -> bool {
        self.min_x.is_nan()
            || self.min_y.is_nan()
            || self.min_z.is_nan()
            || self.max_x.is_nan()
            || self.max_y.is_nan()
            || self.max_z.is_nan()
    }
}

/// `AABB.getDirection(AABB, ...)`
#[inline]
fn get_direction(
    b: &AABB,
    from: Vec3,
    scale: &mut f64,
    mut direction: Option<Direction>,
    dx: f64,
    dy: f64,
    dz: f64,
) -> Option<Direction> {
    let (min_x, min_y, min_z, max_x, max_y, max_z) = (b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z);
    if dx > EPSILON {
        direction =
            clip_point(scale, direction, dx, dy, dz, min_x, min_y, max_y, min_z, max_z, Direction::West, from.x, from.y, from.z);
    } else if dx < -EPSILON {
        direction =
            clip_point(scale, direction, dx, dy, dz, max_x, min_y, max_y, min_z, max_z, Direction::East, from.x, from.y, from.z);
    }
    if dy > EPSILON {
        direction =
            clip_point(scale, direction, dy, dz, dx, min_y, min_z, max_z, min_x, max_x, Direction::Down, from.y, from.z, from.x);
    } else if dy < -EPSILON {
        direction =
            clip_point(scale, direction, dy, dz, dx, max_y, min_z, max_z, min_x, max_x, Direction::Up, from.y, from.z, from.x);
    }
    if dz > EPSILON {
        direction =
            clip_point(scale, direction, dz, dx, dy, min_z, min_x, max_x, min_y, max_y, Direction::North, from.z, from.x, from.y);
    } else if dz < -EPSILON {
        direction =
            clip_point(scale, direction, dz, dx, dy, max_z, min_x, max_x, min_y, max_y, Direction::South, from.z, from.x, from.y);
    }
    direction
}

/// `AABB.clipPoint`
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn clip_point(
    scale: &mut f64,
    direction: Option<Direction>,
    da: f64,
    db: f64,
    dc: f64,
    point: f64,
    min_b: f64,
    max_b: f64,
    min_c: f64,
    max_c: f64,
    new_direction: Direction,
    from_a: f64,
    from_b: f64,
    from_c: f64,
) -> Option<Direction> {
    let s = (point - from_a) / da;
    let pb = from_b + s * db;
    let pc = from_c + s * dc;
    if 0.0 < s && s < *scale && min_b - EPSILON < pb && pb < max_b + EPSILON && min_c - EPSILON < pc && pc < max_c + EPSILON
    {
        *scale = s;
        Some(new_direction)
    } else {
        direction
    }
}
