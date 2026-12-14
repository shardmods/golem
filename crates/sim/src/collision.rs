//! Block / entity / border collision queries:
//! `BlockCollisions`, `CollisionGetter`, `EntityCollisionContext` and the static
//! collision helpers of `Entity`.

use std::sync::OnceLock;

use golem_math::direction::Axis;
use golem_math::shapes::{self, BooleanOp, MovedShape, VoxelShape};
use golem_math::{mth, BlockPos, Direction, Vec3, AABB};

use crate::world::{flags, BlockKind, BlockProps, ShapeOffset, StateId, World};

/// Shapes that vanilla keeps in static fields.
pub struct StaticShapes {
    /// `Shapes.block()`
    pub block: VoxelShape,
    /// `Shapes.empty()`
    pub empty: VoxelShape,
    /// `PowderSnowBlock.FALLING_COLLISION_SHAPE` = `Shapes.box(0, 0, 0, 1, 0.9F, 1)`
    pub powder_snow_falling: VoxelShape,
    /// `ScaffoldingBlock.SHAPE_UNSTABLE_BOTTOM` = `Block.column(16, 0, 2)`
    pub scaffolding_unstable_bottom: VoxelShape,
    /// `Strider.getLiquidCollisionShape()` = `Block.column(16, 0, 8)`
    pub strider_liquid: VoxelShape,
}

pub fn static_shapes() -> &'static StaticShapes {
    static S: OnceLock<StaticShapes> = OnceLock::new();
    S.get_or_init(|| StaticShapes {
        block: VoxelShape::block(),
        empty: VoxelShape::empty(),
        powder_snow_falling: VoxelShape::box_shape(0.0, 0.0, 0.0, 1.0, 0.9f32 as f64, 1.0),
        scaffolding_unstable_bottom: VoxelShape::box_shape(0.0, 0.0, 0.0, 1.0, 0.125, 1.0),
        strider_liquid: VoxelShape::box_shape(0.0, 0.0, 0.0, 1.0, 0.5, 1.0),
    })
}

/// `EntityCollisionContext` for the local player (`CollisionContext.of(player)`).
#[derive(Clone, Copy, Debug)]
pub struct CollisionCtx {
    /// `entity.isDescending()`
    pub descending: bool,
    /// `entity.getY()`
    pub entity_bottom: f64,
    /// `entity.fallDistance`
    pub fall_distance: f64,
    /// `PowderSnowBlock.canEntityWalkOnPowderSnow(entity)` (leather boots)
    pub can_walk_on_powder_snow: bool,
    /// `entity instanceof FallingBlockEntity` (powder snow is solid to it)
    pub falling_block: bool,
}

impl CollisionCtx {
    /// `EntityCollisionContext.isAbove(shape, pos, defaultValue)` given `shape.max(Axis.Y)`.
    #[inline(always)]
    fn is_above(&self, shape_max_y: f64, pos: BlockPos) -> bool {
        self.entity_bottom > pos.y as f64 + shape_max_y - (1.0E-5f32 as f64)
    }
}

/// `context.getCollisionShape(state, level, pos)`: the state's collision shape for the
/// player, before the per-position [`ShapeOffset`] and before `move(pos)`.
#[inline]
pub fn context_collision_shape<'w, W: World>(
    w: &'w W,
    ctx: &CollisionCtx,
    state: StateId,
    props: &BlockProps,
    pos: BlockPos,
) -> &'w VoxelShape {
    match props.kind {
        BlockKind::Scaffolding { distance, bottom } => {
            // ScaffoldingBlock.getCollisionShape
            if ctx.is_above(1.0, pos) && !ctx.descending {
                w.collision_shape(state)
            } else if distance != 0 && bottom && ctx.is_above(0.0, pos) {
                // SHAPE_BELOW_BLOCK = Shapes.block().move(0, -1, 0).optimize(): max(Y) == 0.0
                &static_shapes().scaffolding_unstable_bottom
            } else {
                &static_shapes().empty
            }
        }
        BlockKind::PowderSnow => {
            // PowderSnowBlock.getCollisionShape
            if ctx.fall_distance > 2.5 {
                &static_shapes().powder_snow_falling
            } else if ctx.falling_block || ctx.can_walk_on_powder_snow && ctx.is_above(1.0, pos) && !ctx.descending {
                &static_shapes().block
            } else {
                &static_shapes().empty
            }
        }
        // LiquidBlock.getCollisionShape: a source the mob can stand on (Strider, lava) collides
        // as its getLiquidCollisionShape() when the mob is above it and no lava is on top
        _ if w.collider_stands_on_lava() && props.fluid.kind == crate::world::FluidKind::Lava && props.fluid.is_source() => {
            if ctx.is_above(0.5, pos) && w.fluid_state(pos.above()).kind != crate::world::FluidKind::Lava {
                &static_shapes().strider_liquid
            } else {
                &static_shapes().empty
            }
        }
        _ if props.has(crate::world::flags::COLLISION_LEVEL) => w.level_collision_shape(state, pos),
        _ => w.collision_shape(state),
    }
}

/// `state.getCollisionShape(level, pos)` with an empty context, before the per-position offset:
/// the per-state shape, or [`World::level_collision_shape`] for level dependent states.
#[inline]
pub fn block_collision_shape<'w, W: World>(w: &'w W, state: StateId, props: &BlockProps, pos: BlockPos) -> &'w VoxelShape {
    if props.has(crate::world::flags::COLLISION_LEVEL) {
        w.level_collision_shape(state, pos)
    } else {
        w.collision_shape(state)
    }
}

/// `shape.move(pos)` for a block shape, honouring the block's offset function
/// (`state.getCollisionShape` of offset blocks returns `shape.move(state.getOffset(pos))`).
#[inline(always)]
pub fn place_shape<'w>(shape: &'w VoxelShape, props: &BlockProps, pos: BlockPos) -> MovedShape<'w> {
    match props.offset {
        ShapeOffset::None => shape.moved(pos),
        off => shape.moved_with_offset(off.evaluate(pos), pos),
    }
}

/// `new BlockCollisions<>(level, context, box, onlySuffocatingBlocks, ...)` driven to
/// completion: calls `visit(pos, placed shape)` for each result in iteration order until it
/// returns `false`.
pub fn for_each_block_collision<'w, W: World>(
    w: &'w W,
    ctx: &CollisionCtx,
    bx: &AABB,
    only_suffocating: bool,
    mut visit: impl FnMut(BlockPos, MovedShape<'w>) -> bool,
) {
    let entity_shape = VoxelShape::create_aabb(bx);
    let x0 = mth::floor(bx.min_x - 1.0E-7) - 1;
    let x1 = mth::floor(bx.max_x + 1.0E-7) + 1;
    let y0 = mth::floor(bx.min_y - 1.0E-7) - 1;
    let y1 = mth::floor(bx.max_y + 1.0E-7) + 1;
    let z0 = mth::floor(bx.min_z - 1.0E-7) - 1;
    let z1 = mth::floor(bx.max_z + 1.0E-7) + 1;
    // Cursor3D: index -> x fastest, then y, then z.
    let mut cached_chunk: Option<(i32, i32, bool)> = None;
    for z in z0..=z1 {
        let z_edge = (z == z0 || z == z1) as u8;
        for y in y0..=y1 {
            let y_edge = (y == y0 || y == y1) as u8;
            for x in x0..=x1 {
                let cursor_face_type = (x == x0 || x == x1) as u8 + y_edge + z_edge;
                if cursor_face_type == 3 {
                    continue;
                }
                // getChunk(x, z): BlockGetter chunk = collisionGetter.getChunkForCollisions(...)
                let (cx, cz) = (x >> 4, z >> 4);
                let loaded = match cached_chunk {
                    Some((ccx, ccz, l)) if ccx == cx && ccz == cz => l,
                    _ => {
                        let l = w.has_chunk_at(x, z);
                        cached_chunk = Some((cx, cz, l));
                        l
                    }
                };
                if !loaded {
                    continue;
                }
                let pos = BlockPos::new(x, y, z);
                let state = w.block_state(pos);
                let props = w.props(state);
                if (!only_suffocating
                    || props.has(flags::SUFFOCATING) && (!props.has(flags::COLLISION_LEVEL) || w.level_suffocating(state, pos)))
                    && (cursor_face_type != 1 || props.has(flags::LARGE_COLLISION_SHAPE))
                    && (cursor_face_type != 2 || props.kind == BlockKind::MovingPiston)
                {
                    let block_shape = context_collision_shape(w, ctx, state, props, pos);
                    if block_shape.is_block() && props.offset == ShapeOffset::None {
                        if bx.intersects6(
                            x as f64,
                            y as f64,
                            z as f64,
                            x as f64 + 1.0,
                            y as f64 + 1.0,
                            z as f64 + 1.0,
                        ) && !visit(pos, block_shape.moved(pos))
                        {
                            return;
                        }
                    } else if !block_shape.is_empty() {
                        let shape = place_shape(block_shape, props, pos);
                        if shapes::join_is_not_empty(shape, entity_shape.view(), BooleanOp::And) && !visit(pos, shape) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// One entry of a collider list (`List<VoxelShape>`).
#[derive(Clone, Debug)]
pub enum Collider<'w> {
    /// A block shape placed in the world.
    Moved(MovedShape<'w>),
    /// A shape built on the fly (`Shapes.create(entity.getBoundingBox())`).
    Owned(VoxelShape),
    /// A borrowed, unmoved shape (the world border).
    Fixed(&'w VoxelShape),
}

impl<'w> Collider<'w> {
    #[inline(always)]
    pub fn view(&self) -> MovedShape<'_> {
        match self {
            Collider::Moved(m) => *m,
            Collider::Owned(s) => s.view(),
            Collider::Fixed(s) => s.view(),
        }
    }
}

/// Reusable storage for collider lists (keeps the allocation across ticks).
#[derive(Default)]
pub struct ColliderBuf(Vec<Collider<'static>>);

impl ColliderBuf {
    /// Take the (empty) vector with the lifetime of the current world borrow.
    #[inline]
    pub fn take<'w>(&mut self) -> Vec<Collider<'w>> {
        let v = std::mem::take(&mut self.0);
        debug_assert!(v.is_empty());
        // SAFETY: the vector is empty, so no value of the shorter lifetime exists; only the
        // allocation is reused. `Collider<'a>` and `Collider<'b>` have identical layout.
        unsafe { std::mem::transmute::<Vec<Collider<'static>>, Vec<Collider<'w>>>(v) }
    }

    /// Return the vector for reuse.
    #[inline]
    pub fn give<'w>(&mut self, mut v: Vec<Collider<'w>>) {
        v.clear();
        // SAFETY: as above; the vector is empty.
        self.0 = unsafe { std::mem::transmute::<Vec<Collider<'w>>, Vec<Collider<'static>>>(v) };
    }
}

/// The entity the queries are made for (`@Nullable Entity source` + its context).
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub ctx: CollisionCtx,
    /// `source.getX()` / `source.getZ()` (world border proximity test)
    pub x: f64,
    pub z: f64,
}

/// `EntityGetter.getEntityCollisions(source, testArea)` into `out` (bounding boxes).
#[inline]
pub fn entity_collisions<W: World>(w: &W, test_area: &AABB, out: &mut Vec<AABB>) {
    out.clear();
    if test_area.size() < 1.0E-7 {
        return;
    }
    w.entity_colliders(test_area, out);
}

/// `Entity.collectCollidersIgnoringWorldBorder(source, level, entityColliders, boundingBox)`
pub fn collect_colliders<'w, W: World>(
    w: &'w W,
    source: &Source,
    entity_colliders: &[AABB],
    bounding_box: &AABB,
    out: &mut Vec<Collider<'w>>,
) {
    for e in entity_colliders {
        out.push(Collider::Owned(VoxelShape::create_aabb(e)));
    }
    let border = w.world_border();
    if border.is_inside_close_to_border(source.x, source.z, bounding_box) {
        out.push(Collider::Fixed(&border.shape));
    }
    for_each_block_collision(w, &source.ctx, bounding_box, false, |_, shape| {
        out.push(Collider::Moved(shape));
        true
    });
}

/// `Entity.collideWithShapes(movement, boundingBox, shapes)`
pub fn collide_with_shapes(movement: Vec3, bounding_box: &AABB, colliders: &[Collider<'_>]) -> Vec3 {
    if colliders.is_empty() {
        return movement;
    }
    let mut resolved = Vec3::ZERO;
    for axis in Direction::axis_step_order(movement) {
        let axis_movement = movement.get(axis);
        if axis_movement != 0.0 {
            let moved = bounding_box.move_vec(resolved);
            let collision = shapes::collide(axis, &moved, colliders.iter().map(|c| c.view()), axis_movement);
            resolved = resolved.with(axis, collision);
        }
    }
    resolved
}

/// `Entity.collectCandidateStepUpHeights(boundingBox, colliders, maxStepHeight, stepHeightToSkip)`
pub fn collect_candidate_step_up_heights(
    bounding_box: &AABB,
    colliders: &[Collider<'_>],
    max_step_height: f32,
    step_height_to_skip: f32,
    out: &mut Vec<f32>,
) {
    out.clear();
    for collider in colliders {
        let v = collider.view();
        for i in 0..v.coords_len(Axis::Y) {
            let coord = v.get(Axis::Y, i);
            let relative = (coord - bounding_box.min_y) as f32;
            if !(relative < 0.0) && relative != step_height_to_skip {
                if relative > max_step_height {
                    break;
                }
                // FloatArraySet.add: equality by Float.floatToIntBits
                let bits = if relative.is_nan() { f32::NAN.to_bits() } else { relative.to_bits() };
                if !out.iter().any(|c| (if c.is_nan() { f32::NAN.to_bits() } else { c.to_bits() }) == bits) {
                    out.push(relative);
                }
            }
        }
    }
    // FloatArrays.unstableSort: Float.compare order
    out.sort_unstable_by(|a, b| a.total_cmp(b));
}

/// `CollisionGetter.noBlockCollision(entity, aabb)`
pub fn no_block_collision<W: World>(w: &W, ctx: &CollisionCtx, aabb: &AABB) -> bool {
    let mut none = true;
    for_each_block_collision(w, ctx, aabb, false, |_, _| {
        // every yielded shape is non-empty
        none = false;
        false
    });
    none
}

/// `CollisionGetter.noCollision(entity, aabb)`: blocks, hard entities and the world border.
pub fn no_collision<W: World>(w: &W, source: &Source, aabb: &AABB, scratch: &mut Vec<AABB>) -> bool {
    if !no_block_collision(w, &source.ctx, aabb) {
        return false;
    }
    entity_collisions(w, aabb, scratch);
    if !scratch.is_empty() {
        return false;
    }
    // noBorderCollision
    let border = w.world_border();
    if border.is_inside_close_to_border(source.x, source.z, aabb) {
        let entity_shape = VoxelShape::create_aabb(aabb);
        if shapes::join_is_not_empty(border.shape.view(), entity_shape.view(), BooleanOp::And) {
            return false;
        }
    }
    true
}

/// `CollisionGetter.collidesWithSuffocatingBlock(source, box)`
pub fn collides_with_suffocating_block<W: World>(w: &W, ctx: &CollisionCtx, bx: &AABB) -> bool {
    let mut hit = false;
    for_each_block_collision(w, ctx, bx, true, |_, _| {
        hit = true;
        false
    });
    hit
}

/// `CollisionGetter.findSupportingBlock(source, box)`
pub fn find_supporting_block<W: World>(w: &W, ctx: &CollisionCtx, source_pos: Vec3, bx: &AABB) -> Option<BlockPos> {
    let mut main_support: Option<BlockPos> = None;
    let mut main_support_distance = f64::MAX;
    for_each_block_collision(w, ctx, bx, false, |pos, _| {
        let distance = pos.dist_to_center_sqr(source_pos.x, source_pos.y, source_pos.z);
        if distance < main_support_distance
            || distance == main_support_distance && (main_support.is_none() || main_support.unwrap().compare_to(pos) < 0)
        {
            main_support = Some(pos);
            main_support_distance = distance;
        }
        true
    });
    main_support
}
