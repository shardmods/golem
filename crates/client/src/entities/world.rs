//! The movement simulation's view of the level *with* its entities: `SimWorld` (blocks, fluids,
//! border) plus the entity queries of `EntityGetter`, answered from the entity store in
//! vanilla's iteration order.

use super::entity::{Entity, H};
use super::kinds::Kind;
use super::State;
use crate::simworld::SimWorld;
use golem_math::{BlockPos, VoxelShape, AABB};
use golem_sim::{BlockProps, StateId, World, WorldBorder};

pub struct EntityWorld<'a> {
    pub base: SimWorld<'a>,
    pub st: &'a State,
    /// The entity the queries are made for (`source` / `except`); `None` = the local player
    /// before it has a slot.
    pub source: Option<H>,
}

impl EntityWorld<'_> {
    /// `Entity.isPushable()` as seen from another entity's collision test. `onClimbable()` of a
    /// remote living entity is not evaluated (it only matters for a vehicle bumping into a mob
    /// that stands on a ladder).
    fn is_pushable(&self, e: &Entity) -> bool {
        match e.kind {
            Kind::Boat | Kind::Minecart => true,
            Kind::ArmorStand | Kind::Bat => false,
            Kind::LocalPlayer | Kind::RemotePlayer | Kind::Living | Kind::Parrot | Kind::Shulker | Kind::EnderDragon => e.is_alive() && !self.st.is_spectator(e, None),
            _ => false,
        }
    }

    /// `source.canCollideWith(entity)`
    fn can_collide_with(&self, source: Option<&Entity>, source_h: Option<H>, h: H, e: &Entity) -> bool {
        let same_vehicle = match source_h {
            Some(s) => self.st.root_vehicle(s) == self.st.root_vehicle(h),
            None => false,
        };
        if same_vehicle {
            return false;
        }
        match source.map(|s| s.kind) {
            // AbstractBoat / AbstractMinecart: canVehicleCollide(this, entity)
            Some(Kind::Boat) | Some(Kind::Minecart) => Self::can_be_collided_with(e, source) || self.is_pushable(e),
            _ => Self::can_be_collided_with(e, source),
        }
    }

    /// `entity.canBeCollidedWith(other)`
    fn can_be_collided_with(e: &Entity, other: Option<&Entity>) -> bool {
        if e.info.is("HappyGhast") {
            // !isBaby() && isAlive() && (level.isClientSide() && other instanceof Player &&
            // other.position().y >= getBoundingBox().maxY || isVehicle() && other instanceof
            // HappyGhast || isOnStillTimeout()); isOnStillTimeout on the client: staysStill()
            if e.is_baby() || !e.is_alive() {
                return false;
            }
            let player_above = other.is_some_and(|o| matches!(o.kind, Kind::LocalPlayer | Kind::RemotePlayer) && o.position.y >= e.bb.max_y);
            let ghast_rider = e.is_vehicle() && other.is_some_and(|o| o.info.is("HappyGhast"));
            let still = e.info.acc("HappyGhast", "STAYS_STILL").is_some_and(|a| e.data_bool(a));
            return player_above || ghast_rider || still;
        }
        e.can_be_collided_with()
    }
}

impl World for EntityWorld<'_> {
    #[inline]
    fn collider_stands_on_lava(&self) -> bool {
        // Strider.canStandOnFluid(fluid): fluid.is(FluidTags.LAVA)
        self.source.and_then(|h| self.st.store.get(h)).is_some_and(|e| e.info.is("Strider"))
    }
    #[inline]
    fn block_state(&self, pos: BlockPos) -> StateId {
        self.base.block_state(pos)
    }
    #[inline]
    fn props(&self, state: StateId) -> &BlockProps {
        self.base.props(state)
    }
    #[inline]
    fn collision_shape(&self, state: StateId) -> &VoxelShape {
        self.base.collision_shape(state)
    }
    #[inline]
    fn level_collision_shape(&self, state: StateId, pos: golem_math::BlockPos) -> &VoxelShape {
        self.base.level_collision_shape(state, pos)
    }
    #[inline]
    fn level_suffocating(&self, state: StateId, pos: golem_math::BlockPos) -> bool {
        self.base.level_suffocating(state, pos)
    }
    #[inline]
    fn has_chunk_at(&self, block_x: i32, block_z: i32) -> bool {
        self.base.has_chunk_at(block_x, block_z)
    }
    fn min_y(&self) -> i32 {
        self.base.min_y()
    }
    fn max_y(&self) -> i32 {
        self.base.max_y()
    }
    fn world_border(&self) -> &WorldBorder {
        self.base.world_border()
    }
    fn fast_lava(&self) -> bool {
        self.base.fast_lava()
    }

    /// `EntityGetter.getEntityCollisions(source, area)`:
    /// `getEntities(source, area.inflate(1.0E-7), NO_SPECTATORS.and(source::canCollideWith))`.
    fn entity_colliders(&self, area: &AABB, out: &mut Vec<AABB>) {
        if self.st.store.len() <= 1 {
            return;
        }
        let test = area.inflate1(1.0E-7);
        let source = self.source.and_then(|h| self.st.store.get(h));
        self.st.store.for_each_in(&test, |_, e| e.bb, |h, e| {
            if Some(h) != self.source && !self.st.is_spectator(e, None) && self.can_collide_with(source, self.source, h, e) {
                out.push(e.bb);
            }
            true
        });
    }

    /// `Level.getEntities(source, bb)` (`NO_SPECTATORS`) contains a `LivingEntity`.
    fn any_living_entity_in(&self, bb: &AABB) -> bool {
        if self.st.store.len() <= 1 {
            return false;
        }
        let mut found = false;
        self.st.store.for_each_in(bb, |_, e| e.bb, |h, e| {
            if Some(h) != self.source && e.info.living && !self.st.is_spectator(e, None) {
                found = true;
                return false;
            }
            true
        });
        found
    }
}
