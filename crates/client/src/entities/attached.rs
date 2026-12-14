//! `BlockAttachedEntity` (item frames, glow item frames, paintings, leash knots): the entity
//! hangs on a block (`pos`); `setPos(x, y, z)` only moves that block (`BlockPos.containing`) and
//! `recalculateBoundingBox()` puts the entity at the centre of its box. Every position update
//! (spawn, move and teleport packets, `snapTo`) goes through it, so the pick box never takes the
//! entity type's default size.

use golem::version::Version;
use golem_math::{Axis, BlockPos, Direction, Vec3, AABB};
use golem_proto::cb::entity_data::EntityData;
use golem_proto::codec::Holder;

use super::entity::H;
use super::{Ctx, State};

impl State {
    /// `BlockAttachedEntity.setPos(x, y, z)`: `pos = BlockPos.containing(x, y, z);
    /// recalculateBoundingBox()`.
    pub(super) fn block_attached_set_pos(&mut self, cx: &Ctx, h: H, p: Vec3) {
        // Cushion.setPos(x, y, z): setPosRaw(x, y, z) first, then BlockAttachedEntity.setPos
        if self.store.e(h).info.is("Cushion") {
            let always = Self::always_ticking(self.store.e(h));
            self.store.set_pos_raw(h, p.x, p.y, p.z, always);
        }
        self.store.e_mut(h).attached_pos = BlockPos::containing(p.x, p.y, p.z);
        self.recalculate_bounding_box(cx, h);
    }

    /// `recalculateBoundingBox()` of the block-attached classes.
    pub(super) fn recalculate_bounding_box(&mut self, cx: &Ctx, h: H) {
        let e = self.store.e(h);
        let pos = e.attached_pos;
        if e.info.is("Cushion") {
            // Cushion (26.3) has no hanging offset: setBoundingBox(makeBoundingBox()) with the
            // type's dimensions at its position (BlockAttachedEntity.refreshDimensions is empty)
            let bb = e.dimensions.make_bounding_box(e.position.x, e.position.y, e.position.z);
            self.store.e_mut(h).bb = bb;
            return;
        }
        let (centre, bb) = if e.info.is("LeashFenceKnotEntity") {
            // setPosRaw(pos + (0.5, 0.375, 0.5)); box of the type's width and height above it
            let c = Vec3::new(pos.x as f64 + 0.5, pos.y as f64 + 0.375, pos.z as f64 + 0.5);
            let half_width = e.info.dimensions.width as f64 / 2.0;
            let height = e.info.dimensions.height as f64;
            (c, AABB::new(c.x - half_width, c.y, c.z - half_width, c.x + half_width, c.y + height, c.z + half_width))
        } else if e.info.is("HangingEntity") {
            // HangingEntity.recalculateBoundingBox: calculateBoundingBox(pos, getDirection())
            let dir = hanging_direction(e);
            let bb = if e.info.is("ItemFrame") {
                item_frame_box(pos, dir, self.item_frame_has_map(h, cx.v))
            } else if e.info.is("Painting") {
                let (w, hgt) = self.painting_size(cx, h);
                painting_box(pos, dir, w, hgt)
            } else {
                return;
            };
            (bb.center(), bb)
        } else {
            return;
        };
        // setPosRaw(centre); setBoundingBox(aabb)
        let always = Self::always_ticking(self.store.e(h));
        self.store.set_pos_raw(h, centre.x, centre.y, centre.z, always);
        let e = self.store.e_mut(h);
        e.bb = bb;
        if e.info.is("ItemFrame") {
            // ItemFrame.recalculateBoundingBox: syncPacketPositionCodec(getX(), getY(), getZ())
            e.codec_base = centre;
        }
    }

    /// `HangingEntity.setDirection(direction)` (`ItemFrame`: any axis, `xRot` for up / down;
    /// `Painting`: horizontal) and the box.
    pub(super) fn hanging_set_direction(&mut self, cx: &Ctx, h: H, d: Direction) {
        let e = self.store.e_mut(h);
        let Some(acc) = e.info.acc("HangingEntity", "DATA_DIRECTION") else { return };
        // setDirectionRaw
        e.set_data(acc, EntityData::Direction(to_proto(d)));
        if e.info.is("ItemFrame") {
            if d.axis().is_horizontal() {
                e.set_x_rot(0.0);
                e.set_y_rot((d.get_2d_data_value() * 90) as f32);
            } else {
                e.set_x_rot((-90 * d.axis_direction().step()) as f32);
                e.set_y_rot(0.0);
            }
            e.x_rot_o = e.x_rot;
            e.y_rot_o = e.y_rot;
        } else {
            // HangingEntity.setDirection: Validate.isTrue(direction.getAxis().isHorizontal())
            if !d.axis().is_horizontal() {
                return;
            }
            e.set_y_rot((d.get_2d_data_value() * 90) as f32);
            e.y_rot_o = e.y_rot;
        }
        self.recalculate_bounding_box(cx, h);
    }

    /// `ItemFrame.hasFramedMap()`: the framed item has a `map_id` component.
    fn item_frame_has_map(&self, h: H, v: Version) -> bool {
        let e = self.store.e(h);
        let item = e.info.acc("ItemFrame", "DATA_ITEM").and_then(|i| e.data(i)).and_then(|d| match d {
            EntityData::ItemStack(s) => Some(s.clone()),
            _ => None,
        });
        item.is_some_and(|s| !s.is_empty() && s.has(golem_item::Kind::MapId, v))
    }

    /// `getVariant().value()` width and height: a registry reference resolves through the
    /// connection's `painting_variant` element list to the client's built-in variants; the
    /// default before any data is `VariantUtils.getAny` (the first element).
    fn painting_size(&self, cx: &Ctx, h: H) -> (i32, i32) {
        let e = self.store.e(h);
        let builtin = &crate::interact::world::Table::get(cx.v).paintings;
        let by_index = |i: usize| -> Option<(i32, i32)> {
            let name = match cx.registries.elements("painting_variant") {
                Some(names) => names.get(i)?.as_str(),
                None => builtin.get(i)?.0,
            };
            builtin.iter().find(|p| p.0 == name).map(|p| (p.1, p.2))
        };
        let data = e.info.acc("Painting", "DATA_PAINTING_VARIANT_ID").and_then(|a| e.data(a));
        match data {
            Some(EntityData::PaintingVariant(Holder::Direct(d))) => (d.width, d.height),
            Some(EntityData::PaintingVariant(Holder::Ref(i))) => by_index(*i as usize).unwrap_or((1, 1)),
            _ => by_index(0).unwrap_or((1, 1)),
        }
    }
}

/// `getDirection()`: the synced `DATA_DIRECTION` (default `SOUTH`).
fn hanging_direction(e: &super::entity::Entity) -> Direction {
    match e.info.acc("HangingEntity", "DATA_DIRECTION").and_then(|a| e.data(a)) {
        Some(EntityData::Direction(d)) => Direction::VALUES[*d as usize],
        _ => Direction::South,
    }
}

fn to_proto(d: Direction) -> golem_proto::types::Direction {
    match d {
        Direction::Down => golem_proto::types::Direction::Down,
        Direction::Up => golem_proto::types::Direction::Up,
        Direction::North => golem_proto::types::Direction::North,
        Direction::South => golem_proto::types::Direction::South,
        Direction::West => golem_proto::types::Direction::West,
        Direction::East => golem_proto::types::Direction::East,
    }
}

/// `Vec3.atCenterOf(pos).relative(direction, -0.46875)`
fn attached_to_wall(pos: BlockPos, dir: Direction) -> Vec3 {
    let c = Vec3::new(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
    Vec3::new(c.x + -0.46875 * dir.step_x() as f64, c.y + -0.46875 * dir.step_y() as f64, c.z + -0.46875 * dir.step_z() as f64)
}

/// `ItemFrame.createBoundingBox(pos, direction, hasFramedMap)`
fn item_frame_box(pos: BlockPos, dir: Direction, map: bool) -> AABB {
    let position = attached_to_wall(pos, dir);
    let size = if map { 1.0f32 } else { 0.75f32 } as f64;
    let axis = dir.axis();
    AABB::of_size(
        position,
        if axis == Axis::X { 0.0625 } else { size },
        if axis == Axis::Y { 0.0625 } else { size },
        if axis == Axis::Z { 0.0625 } else { size },
    )
}

/// `Painting.calculateBoundingBox(pos, direction)`
fn painting_box(pos: BlockPos, dir: Direction, width: i32, height: i32) -> AABB {
    // offsetForPaintingSize(size) = size % 2 == 0 ? 0.5 : 0.0
    let offset = |size: i32| if size % 2 == 0 { 0.5 } else { 0.0 };
    let wall = attached_to_wall(pos, dir);
    let left = dir.counter_clockwise();
    let (ho, vo) = (offset(width), offset(height));
    let position = Vec3::new(wall.x + ho * left.step_x() as f64, wall.y + ho * left.step_y() as f64 + vo, wall.z + ho * left.step_z() as f64);
    let axis = dir.axis();
    let x_size = if axis == Axis::X { 0.0625 } else { width as f64 };
    let z_size = if axis == Axis::Z { 0.0625 } else { width as f64 };
    AABB::of_size(position, x_size, height as f64, z_size)
}
