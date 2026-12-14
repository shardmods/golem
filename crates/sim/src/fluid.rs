//! Ports of `FlowingFluid.getFlow` / `getHeight` and `EntityFluidInteraction`.

use golem_math::{mth, BlockPos, Direction, Vec3, AABB};

use golem_math::Ver;

use crate::world::{flags, FluidKind, FluidState, World};

/// `Direction.Plane.HORIZONTAL` iteration order.
const HORIZONTAL: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];

/// `FlowingFluid.hasSameAbove` + `getHeight(fluidState, level, pos)`
#[inline]
pub fn fluid_height<W: World>(w: &W, fluid: FluidState, pos: BlockPos) -> f32 {
    if fluid.is_empty() {
        return 0.0;
    }
    if w.fluid_state(pos.above()).kind == fluid.kind {
        1.0
    } else {
        fluid.own_height()
    }
}

/// `FluidState.getHeightForCamera(level, pos)` (26.3+)
#[inline]
pub fn fluid_height_for_camera<W: World>(w: &W, fluid: FluidState, pos: BlockPos) -> f32 {
    if fluid.is_source() && w.props(w.block_state(pos.above())).is_face_sturdy(Direction::Down) {
        return 1.0;
    }
    fluid_height(w, fluid, pos)
}

/// `FlowingFluid.affectsFlow(neighbourFluid)`
#[inline(always)]
fn affects_flow(this: FluidKind, neighbour: FluidState) -> bool {
    neighbour.is_empty() || neighbour.kind == this
}

/// `FlowingFluid.isSolidFace(level, pos, direction)`
#[inline]
fn is_solid_face<W: World>(w: &W, this: FluidKind, pos: BlockPos, direction: Direction) -> bool {
    let props = w.props(w.block_state(pos));
    if props.fluid.kind == this {
        false
    } else if direction == Direction::Up {
        true
    } else if props.has(flags::ICE) {
        false
    } else {
        props.is_face_sturdy(direction)
    }
}

/// `FlowingFluid.getFlow(level, pos, fluidState)`
pub fn get_flow<W: World>(w: &W, ver: Ver, pos: BlockPos, fluid: FluidState) -> Vec3 {
    if fluid.is_empty() {
        return Vec3::ZERO;
    }
    let this = fluid.kind;
    let mut flow_x = 0.0f64;
    let mut flow_z = 0.0f64;
    for direction in HORIZONTAL {
        let block_pos = pos.relative(direction);
        let neighbour_fluid = w.fluid_state(block_pos);
        if affects_flow(this, neighbour_fluid) {
            let mut neighbor_height = neighbour_fluid.own_height();
            let mut distance = 0.0f32;
            if neighbor_height == 0.0 {
                // 26.3: `!state.is(BlockTags.BLOCKS_FLUID_FLOW)`; before: `!state.blocksMotion()`
                let blocking = if ver >= Ver::V26_3 { flags::BLOCKS_FLUID_FLOW } else { flags::BLOCKS_MOTION };
                if !w.props(w.block_state(block_pos)).has(blocking) {
                    let below_neighbor_state = w.fluid_state(block_pos.below());
                    if affects_flow(this, below_neighbor_state) {
                        neighbor_height = below_neighbor_state.own_height();
                        if neighbor_height > 0.0 {
                            distance = fluid.own_height() - (neighbor_height - 0.8888889f32);
                        }
                    }
                }
            } else if neighbor_height > 0.0 {
                distance = fluid.own_height() - neighbor_height;
            }
            if distance != 0.0 {
                // flowX += direction.getStepX() * distance;  (int * float, then widened)
                flow_x += (direction.step_x() as f32 * distance) as f64;
                flow_z += (direction.step_z() as f32 * distance) as f64;
            }
        }
    }
    let mut flow = Vec3::new(flow_x, 0.0, flow_z);
    if fluid.falling {
        for direction in HORIZONTAL {
            let block_pos = pos.relative(direction);
            if is_solid_face(w, this, block_pos, direction) || is_solid_face(w, this, block_pos.above(), direction) {
                flow = flow.normalize().add(0.0, -6.0, 0.0);
                break;
            }
        }
    }
    flow.normalize()
}

/// `EntityFluidInteraction.Tracker`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tracker {
    pub height: f64,
    pub eyes_inside: bool,
    pub accumulated_current: Vec3,
    pub current_count: i32,
}

impl Tracker {
    fn reset(&mut self) {
        self.height = 0.0;
        self.eyes_inside = false;
        self.accumulated_current = Vec3::ZERO;
        self.current_count = 0;
    }

    /// `Tracker.applyCurrentTo(entity, scale)`; returns the impulse to add to the delta movement,
    /// if any. `is_player`: `entity instanceof Player` (others get the normalized current).
    pub fn current_impulse(&self, old_movement: Vec3, scale: f64, is_player: bool) -> Option<Vec3> {
        if self.current_count != 0 && !(self.accumulated_current.length_sqr() < (1.0E-5f32 as f64)) {
            let mut impulse =
                if is_player { self.accumulated_current.scale(1.0 / self.current_count as f64) } else { self.accumulated_current.normalize() };
            impulse = impulse.scale(scale);
            if old_movement.x.abs() < 0.003 && old_movement.z.abs() < 0.003 && impulse.length() < 0.0045000000000000005 {
                impulse = impulse.normalize().scale(0.0045000000000000005);
            }
            Some(impulse)
        } else {
            None
        }
    }
}

/// `EntityFluidInteraction` with the trackers `Entity` registers (water, lava).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidInteraction {
    pub water: Tracker,
    pub lava: Tracker,
}

impl FluidInteraction {
    /// `EntityFluidInteraction.update(entity, ignoreCurrent)`
    #[allow(clippy::too_many_arguments)]
    pub fn update<W: World>(
        &mut self,
        w: &W,
        ver: Ver,
        fluid_interaction_box: Option<&AABB>,
        entity_bb_min_y: f64,
        eye_block_x: i32,
        eye_y: f64,
        eye_block_z: i32,
        ignore_current: bool,
    ) {
        self.water.reset();
        self.lava.reset();
        // a null box (a boat passenger whose box is below the boat's top) only resets the trackers
        let Some(bx) = fluid_interaction_box else { return };
        let x0 = mth::floor(bx.min_x);
        let y0 = mth::floor(bx.min_y);
        let z0 = mth::floor(bx.min_z);
        let x1 = mth::ceil(bx.max_x) - 1;
        let y1 = mth::ceil(bx.max_y) - 1;
        let z1 = mth::ceil(bx.max_z) - 1;
        if !w.has_fluid_and_loaded(x0 - 1, y0, z0 - 1, x1 + 1, y1, z1 + 1) {
            return;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let pos = BlockPos::new(x, y, z);
                    let fluid_state = w.fluid_state(pos);
                    if fluid_state.is_empty() {
                        continue;
                    }
                    let fluid_bottom = y as f64;
                    let fluid_top = fluid_bottom + fluid_height(w, fluid_state, pos) as f64;
                    if fluid_top < bx.min_y {
                        continue;
                    }
                    let tracker = match fluid_state.kind {
                        FluidKind::Water => &mut self.water,
                        FluidKind::Lava => &mut self.lava,
                        FluidKind::Empty => continue,
                    };
                    if ver >= Ver::V26_3 {
                        // 26.3: the eye test uses FluidState.getHeightForCamera
                        if x == eye_block_x && z == eye_block_z && eye_y >= fluid_bottom {
                            let fluid_top_for_camera = fluid_bottom + fluid_height_for_camera(w, fluid_state, pos) as f64;
                            if eye_y <= fluid_top_for_camera {
                                tracker.eyes_inside = true;
                            }
                        }
                    } else if x == eye_block_x && z == eye_block_z && eye_y >= fluid_bottom && eye_y <= fluid_top {
                        tracker.eyes_inside = true;
                    }
                    tracker.height = golem_math::java::max(fluid_top - entity_bb_min_y, tracker.height);
                    if !ignore_current {
                        let mut flow = get_flow(w, ver, pos, fluid_state);
                        if tracker.height < 0.4 {
                            flow = flow.scale(tracker.height);
                        }
                        tracker.accumulated_current = tracker.accumulated_current.add_vec(flow);
                        tracker.current_count += 1;
                    }
                }
            }
        }
    }
}
