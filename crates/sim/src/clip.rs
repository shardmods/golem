//! Ports of `BlockGetter.traverseBlocks`, `BlockGetter.forEachBlockIntersectedBetween`
//! and the `BlockPos` iteration helpers they use.

use golem_math::direction::Axis;
use golem_math::{mth, BlockPos, Direction, Vec3, AABB};

/// `BlockGetter.traverseBlocks(from, to, context, consumer, missFactory)`:
/// visits block positions along the segment until `visit` returns `Some`.
pub fn traverse_blocks<T>(from: Vec3, to: Vec3, mut visit: impl FnMut(BlockPos) -> Option<T>) -> Option<T> {
    if from.java_equals(&to) {
        return None;
    }
    let to_x = mth::lerp(-1.0E-7, to.x, from.x);
    let to_y = mth::lerp(-1.0E-7, to.y, from.y);
    let to_z = mth::lerp(-1.0E-7, to.z, from.z);
    let from_x = mth::lerp(-1.0E-7, from.x, to.x);
    let from_y = mth::lerp(-1.0E-7, from.y, to.y);
    let from_z = mth::lerp(-1.0E-7, from.z, to.z);
    let mut current_x = mth::floor(from_x);
    let mut current_y = mth::floor(from_y);
    let mut current_z = mth::floor(from_z);
    if let Some(first) = visit(BlockPos::new(current_x, current_y, current_z)) {
        return Some(first);
    }
    let dx = to_x - from_x;
    let dy = to_y - from_y;
    let dz = to_z - from_z;
    let sign_x = mth::sign(dx);
    let sign_y = mth::sign(dy);
    let sign_z = mth::sign(dz);
    let t_delta_x = if sign_x == 0 { f64::MAX } else { sign_x as f64 / dx };
    let t_delta_y = if sign_y == 0 { f64::MAX } else { sign_y as f64 / dy };
    let t_delta_z = if sign_z == 0 { f64::MAX } else { sign_z as f64 / dz };
    let mut t_x = t_delta_x * if sign_x > 0 { 1.0 - mth::frac(from_x) } else { mth::frac(from_x) };
    let mut t_y = t_delta_y * if sign_y > 0 { 1.0 - mth::frac(from_y) } else { mth::frac(from_y) };
    let mut t_z = t_delta_z * if sign_z > 0 { 1.0 - mth::frac(from_z) } else { mth::frac(from_z) };
    while t_x <= 1.0 || t_y <= 1.0 || t_z <= 1.0 {
        if t_x < t_y {
            if t_x < t_z {
                current_x += sign_x;
                t_x += t_delta_x;
            } else {
                current_z += sign_z;
                t_z += t_delta_z;
            }
        } else if t_y < t_z {
            current_y += sign_y;
            t_y += t_delta_y;
        } else {
            current_z += sign_z;
            t_z += t_delta_z;
        }
        if let Some(result) = visit(BlockPos::new(current_x, current_y, current_z)) {
            return Some(result);
        }
    }
    None
}

/// `BlockPos.betweenCornersInDirection(x1, y1, z1, x2, y2, z2, direction)`;
/// stops (returning false) when `f` returns false.
#[allow(clippy::too_many_arguments)]
fn between_corners_in_direction(
    first_x: i32,
    first_y: i32,
    first_z: i32,
    second_x: i32,
    second_y: i32,
    second_z: i32,
    direction: Vec3,
    mut f: impl FnMut(BlockPos) -> bool,
) -> bool {
    let (min_x, min_y, min_z) = (first_x.min(second_x), first_y.min(second_y), first_z.min(second_z));
    let (max_x, max_y, max_z) = (first_x.max(second_x), first_y.max(second_y), first_z.max(second_z));
    let (diff_x, diff_y, diff_z) = (max_x - min_x, max_y - min_y, max_z - min_z);
    let start_x = if direction.x >= 0.0 { min_x } else { max_x };
    let start_y = if direction.y >= 0.0 { min_y } else { max_y };
    let start_z = if direction.z >= 0.0 { min_z } else { max_z };
    let axes = Direction::axis_step_order(direction);
    let dir_of = |axis: Axis| if direction.get(axis) >= 0.0 { axis.positive() } else { axis.negative() };
    let (d1, d2, d3) = (dir_of(axes[0]).normal(), dir_of(axes[1]).normal(), dir_of(axes[2]).normal());
    let first_max = axes[0].choose(diff_x, diff_y, diff_z);
    let second_max = axes[1].choose(diff_x, diff_y, diff_z);
    let third_max = axes[2].choose(diff_x, diff_y, diff_z);
    for i1 in 0..=first_max {
        for i2 in 0..=second_max {
            for i3 in 0..=third_max {
                let pos = BlockPos::new(
                    start_x + d1.0 * i1 + d2.0 * i2 + d3.0 * i3,
                    start_y + d1.1 * i1 + d2.1 * i2 + d3.1 * i3,
                    start_z + d1.2 * i1 + d2.2 * i2 + d3.2 * i3,
                );
                if !f(pos) {
                    return false;
                }
            }
        }
    }
    true
}

/// `BlockPos.betweenCornersInDirection(aabb, direction)`
fn between_corners_in_direction_aabb(aabb: &AABB, direction: Vec3, f: impl FnMut(BlockPos) -> bool) -> bool {
    between_corners_in_direction(
        mth::floor(aabb.min_x),
        mth::floor(aabb.min_y),
        mth::floor(aabb.min_z),
        mth::floor(aabb.max_x),
        mth::floor(aabb.max_y),
        mth::floor(aabb.max_z),
        direction,
        f,
    )
}

/// `BlockGetter.getFurthestCorner(direction)`
fn get_furthest_corner(direction: Vec3) -> (i32, i32, i32) {
    let x_dot = direction.x.abs();
    let y_dot = direction.y.abs();
    let z_dot = direction.z.abs();
    let x_sign = if direction.x >= 0.0 { 1 } else { -1 };
    let y_sign = if direction.y >= 0.0 { 1 } else { -1 };
    let z_sign = if direction.z >= 0.0 { 1 } else { -1 };
    if x_dot <= y_dot && x_dot <= z_dot {
        (-x_sign, -z_sign, y_sign)
    } else if y_dot <= z_dot {
        (z_sign, -y_sign, -x_sign)
    } else {
        (-y_sign, x_sign, -z_sign)
    }
}

/// Scratch set for visited block positions (`LongOpenHashSet`); small linear set.
#[derive(Default)]
pub struct VisitedSet {
    v: Vec<i64>,
}

impl VisitedSet {
    #[inline]
    pub fn clear(&mut self) {
        self.v.clear();
    }

    /// `LongSet.add`: true if newly inserted.
    #[inline]
    pub fn add(&mut self, pos: BlockPos) -> bool {
        let key = pos.as_long();
        if self.v.contains(&key) {
            false
        } else {
            self.v.push(key);
            true
        }
    }
}

/// `BlockGetter.forEachBlockIntersectedBetween(from, to, aabbAtTarget, visitor)`.
/// `visitor(pos, iteration)` returns false to stop. `visited` is scratch storage.
pub fn for_each_block_intersected_between(
    from: Vec3,
    to: Vec3,
    aabb_at_target: &AABB,
    visited: &mut VisitedSet,
    mut visitor: impl FnMut(BlockPos, i32) -> bool,
) -> bool {
    let travel = to.subtract(from);
    // Mth.square(1.0E-5F) is the float overload
    if travel.length_sqr() < (1.0E-5f32 * 1.0E-5f32) as f64 {
        // BlockPos.betweenClosed(aabb): x fastest, then y, then z
        let (x0, y0, z0) = (mth::floor(aabb_at_target.min_x), mth::floor(aabb_at_target.min_y), mth::floor(aabb_at_target.min_z));
        let (x1, y1, z1) = (mth::floor(aabb_at_target.max_x), mth::floor(aabb_at_target.max_y), mth::floor(aabb_at_target.max_z));
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if !visitor(BlockPos::new(x, y, z), 0) {
                        return false;
                    }
                }
            }
        }
        return true;
    }
    visited.clear();
    let start_box = aabb_at_target.move_vec(travel.scale(-1.0));
    if !between_corners_in_direction_aabb(&start_box, travel, |pos| {
        if !visitor(pos, 0) {
            return false;
        }
        visited.add(pos);
        true
    }) {
        return false;
    }
    let iterations = add_collisions_along_travel(visited, travel, aabb_at_target, &mut visitor);
    if iterations < 0 {
        return false;
    }
    between_corners_in_direction_aabb(aabb_at_target, travel, |pos| !(visited.add(pos) && !visitor(pos, iterations + 1)))
}

/// `BlockGetter.addCollisionsAlongTravel`
fn add_collisions_along_travel(
    visited: &mut VisitedSet,
    delta_move: Vec3,
    aabb_at_target: &AABB,
    visitor: &mut impl FnMut(BlockPos, i32) -> bool,
) -> i32 {
    let box_size_x = aabb_at_target.x_size();
    let box_size_y = aabb_at_target.y_size();
    let box_size_z = aabb_at_target.z_size();
    let corner_dir = get_furthest_corner(delta_move);
    let to_center = aabb_at_target.center();
    let to_corner = Vec3::new(
        to_center.x + box_size_x * 0.5 * corner_dir.0 as f64,
        to_center.y + box_size_y * 0.5 * corner_dir.1 as f64,
        to_center.z + box_size_z * 0.5 * corner_dir.2 as f64,
    );
    let from_corner = to_corner.subtract(delta_move);
    let mut cx = mth::floor(from_corner.x);
    let mut cy = mth::floor(from_corner.y);
    let mut cz = mth::floor(from_corner.z);
    let sign_x = mth::sign(delta_move.x);
    let sign_y = mth::sign(delta_move.y);
    let sign_z = mth::sign(delta_move.z);
    let t_delta_x = if sign_x == 0 { f64::MAX } else { sign_x as f64 / delta_move.x };
    let t_delta_y = if sign_y == 0 { f64::MAX } else { sign_y as f64 / delta_move.y };
    let t_delta_z = if sign_z == 0 { f64::MAX } else { sign_z as f64 / delta_move.z };
    let mut t_x = t_delta_x * if sign_x > 0 { 1.0 - mth::frac(from_corner.x) } else { mth::frac(from_corner.x) };
    let mut t_y = t_delta_y * if sign_y > 0 { 1.0 - mth::frac(from_corner.y) } else { mth::frac(from_corner.y) };
    let mut t_z = t_delta_z * if sign_z > 0 { 1.0 - mth::frac(from_corner.z) } else { mth::frac(from_corner.z) };
    let mut iterations = 0;
    while t_x <= 1.0 || t_y <= 1.0 || t_z <= 1.0 {
        if t_x < t_y {
            if t_x < t_z {
                cx += sign_x;
                t_x += t_delta_x;
            } else {
                cz += sign_z;
                t_z += t_delta_z;
            }
        } else if t_y < t_z {
            cy += sign_y;
            t_y += t_delta_y;
        } else {
            cz += sign_z;
            t_z += t_delta_z;
        }
        let cell = AABB::new(cx as f64, cy as f64, cz as f64, (cx + 1) as f64, (cy + 1) as f64, (cz + 1) as f64);
        if let Some(hit_point) = cell.clip(from_corner, to_corner) {
            iterations += 1;
            // Mth.clamp(hit, corner + 1.0E-5F, corner + 1.0 - 1.0E-5F): the lower bound is an
            // int + float addition carried out in float precision.
            let eps = 1.0E-5f32 as f64;
            let corner_hit_x = mth::clamp(hit_point.x, (cx as f32 + 1.0E-5f32) as f64, cx as f64 + 1.0 - eps);
            let corner_hit_y = mth::clamp(hit_point.y, (cy as f32 + 1.0E-5f32) as f64, cy as f64 + 1.0 - eps);
            let corner_hit_z = mth::clamp(hit_point.z, (cz as f32 + 1.0E-5f32) as f64, cz as f64 + 1.0 - eps);
            let opposite_x = mth::floor(corner_hit_x - box_size_x * corner_dir.0 as f64);
            let opposite_y = mth::floor(corner_hit_y - box_size_y * corner_dir.1 as f64);
            let opposite_z = mth::floor(corner_hit_z - box_size_z * corner_dir.2 as f64);
            let current_iteration = iterations;
            if !between_corners_in_direction(cx, cy, cz, opposite_x, opposite_y, opposite_z, delta_move, |pos| {
                !(visited.add(pos) && !visitor(pos, current_iteration))
            }) {
                return -1;
            }
        }
    }
    iterations
}
