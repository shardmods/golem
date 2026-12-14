//! Ports of `net.minecraft.core.Direction`, `Direction.Axis`, `Direction.AxisDirection`
//! and `net.minecraft.core.AxisCycle`.

use crate::mth;
use crate::vec::Vec3;

/// `Direction.Axis` (ordinal order X, Y, Z).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Axis {
    X = 0,
    Y = 1,
    Z = 2,
}

impl Axis {
    pub const VALUES: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    #[inline(always)]
    pub fn ordinal(self) -> usize {
        self as usize
    }

    #[inline(always)]
    pub fn from_ordinal(i: usize) -> Axis {
        Self::VALUES[i]
    }

    /// `Axis.choose`
    #[inline(always)]
    pub fn choose<T>(self, x: T, y: T, z: T) -> T {
        match self {
            Axis::X => x,
            Axis::Y => y,
            Axis::Z => z,
        }
    }

    #[inline(always)]
    pub fn is_horizontal(self) -> bool {
        !matches!(self, Axis::Y)
    }

    /// `Axis.getPositive`
    #[inline(always)]
    pub fn positive(self) -> Direction {
        match self {
            Axis::X => Direction::East,
            Axis::Y => Direction::Up,
            Axis::Z => Direction::South,
        }
    }

    /// `Axis.getNegative`
    #[inline(always)]
    pub fn negative(self) -> Direction {
        match self {
            Axis::X => Direction::West,
            Axis::Y => Direction::Down,
            Axis::Z => Direction::North,
        }
    }
}

/// `Direction.AxisDirection`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AxisDirection {
    Positive,
    Negative,
}

impl AxisDirection {
    #[inline(always)]
    pub fn step(self) -> i32 {
        match self {
            AxisDirection::Positive => 1,
            AxisDirection::Negative => -1,
        }
    }
}

/// `net.minecraft.core.Direction` (ordinal = 3D data value).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Direction {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

/// `Direction.axisStepOrder` results.
pub const YXZ_AXIS_ORDER: [Axis; 3] = [Axis::Y, Axis::X, Axis::Z];
pub const YZX_AXIS_ORDER: [Axis; 3] = [Axis::Y, Axis::Z, Axis::X];

impl Direction {
    pub const VALUES: [Direction; 6] =
        [Direction::Down, Direction::Up, Direction::North, Direction::South, Direction::West, Direction::East];

    /// Horizontal directions by 2D data value: SOUTH, WEST, NORTH, EAST.
    pub const BY_2D_DATA: [Direction; 4] = [Direction::South, Direction::West, Direction::North, Direction::East];

    #[inline(always)]
    pub fn ordinal(self) -> usize {
        self as usize
    }

    #[inline(always)]
    pub fn get_3d_data_value(self) -> i32 {
        self as i32
    }

    /// `Direction.get2DDataValue` (-1 for vertical).
    #[inline(always)]
    pub fn get_2d_data_value(self) -> i32 {
        match self {
            Direction::Down | Direction::Up => -1,
            Direction::North => 2,
            Direction::South => 0,
            Direction::West => 1,
            Direction::East => 3,
        }
    }

    /// `Direction.from3DDataValue`
    #[inline(always)]
    pub fn from_3d_data_value(data: i32) -> Direction {
        Self::VALUES[(data % 6).unsigned_abs() as usize]
    }

    /// `Direction.from2DDataValue`
    #[inline(always)]
    pub fn from_2d_data_value(data: i32) -> Direction {
        Self::BY_2D_DATA[(data % 4).unsigned_abs() as usize]
    }

    /// `Direction.fromYRot(double)`
    #[inline]
    pub fn from_y_rot(y_rot: f64) -> Direction {
        Self::from_2d_data_value(mth::floor(y_rot / 90.0 + 0.5) & 3)
    }

    /// `Direction.toYRot`
    #[inline]
    pub fn to_y_rot(self) -> f32 {
        ((self.get_2d_data_value() & 3) * 90) as f32
    }

    /// `Direction.getUnitVec3i`
    #[inline(always)]
    pub fn normal(self) -> (i32, i32, i32) {
        match self {
            Direction::Down => (0, -1, 0),
            Direction::Up => (0, 1, 0),
            Direction::North => (0, 0, -1),
            Direction::South => (0, 0, 1),
            Direction::West => (-1, 0, 0),
            Direction::East => (1, 0, 0),
        }
    }

    #[inline(always)]
    pub fn step_x(self) -> i32 {
        self.normal().0
    }

    #[inline(always)]
    pub fn step_y(self) -> i32 {
        self.normal().1
    }

    #[inline(always)]
    pub fn step_z(self) -> i32 {
        self.normal().2
    }

    /// `Direction.getAxis`
    #[inline(always)]
    pub fn axis(self) -> Axis {
        match self {
            Direction::Down | Direction::Up => Axis::Y,
            Direction::North | Direction::South => Axis::Z,
            Direction::West | Direction::East => Axis::X,
        }
    }

    /// `Direction.getAxisDirection`
    #[inline(always)]
    pub fn axis_direction(self) -> AxisDirection {
        match self {
            Direction::Up | Direction::South | Direction::East => AxisDirection::Positive,
            _ => AxisDirection::Negative,
        }
    }

    /// `Direction.getOpposite`
    #[inline(always)]
    pub fn opposite(self) -> Direction {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::North => Direction::South,
            Direction::South => Direction::North,
            Direction::West => Direction::East,
            Direction::East => Direction::West,
        }
    }

    /// `Direction.getClockWise()` (around Y; vertical directions are returned unchanged
    /// where Java would throw).
    #[inline]
    pub fn clockwise(self) -> Direction {
        match self {
            Direction::North => Direction::East,
            Direction::South => Direction::West,
            Direction::West => Direction::North,
            Direction::East => Direction::South,
            d => d,
        }
    }

    /// `Direction.getCounterClockWise()`
    #[inline]
    pub fn counter_clockwise(self) -> Direction {
        match self {
            Direction::North => Direction::West,
            Direction::South => Direction::East,
            Direction::West => Direction::South,
            Direction::East => Direction::North,
            d => d,
        }
    }

    /// `Direction.fromAxisAndDirection`
    #[inline]
    pub fn from_axis_and_direction(axis: Axis, dir: AxisDirection) -> Direction {
        match dir {
            AxisDirection::Positive => axis.positive(),
            AxisDirection::Negative => axis.negative(),
        }
    }

    /// `Direction.getApproximateNearest(double, double, double)` (casts to float first).
    #[inline]
    pub fn get_approximate_nearest(dx: f64, dy: f64, dz: f64) -> Direction {
        Self::get_approximate_nearestf(dx as f32, dy as f32, dz as f32)
    }

    /// `Direction.getApproximateNearest(float, float, float)`
    pub fn get_approximate_nearestf(dx: f32, dy: f32, dz: f32) -> Direction {
        let mut result = Direction::North;
        let mut highest_dot = f32::from_bits(1); // Float.MIN_VALUE
        for direction in Self::VALUES {
            let (nx, ny, nz) = direction.normal();
            let dot = dx * nx as f32 + dy * ny as f32 + dz * nz as f32;
            if dot > highest_dot {
                highest_dot = dot;
                result = direction;
            }
        }
        result
    }

    /// `Direction.getNearest(int, int, int, Direction orElse)`
    pub fn get_nearest(x: i32, y: i32, z: i32, or_else: Option<Direction>) -> Option<Direction> {
        let ax = x.wrapping_abs();
        let ay = y.wrapping_abs();
        let az = z.wrapping_abs();
        if ax > az && ax > ay {
            Some(if x < 0 { Direction::West } else { Direction::East })
        } else if az > ax && az > ay {
            Some(if z < 0 { Direction::North } else { Direction::South })
        } else if ay > ax && ay > az {
            Some(if y < 0 { Direction::Down } else { Direction::Up })
        } else {
            or_else
        }
    }

    /// `Direction.axisStepOrder(Vec3)`
    #[inline(always)]
    pub fn axis_step_order(movement: Vec3) -> [Axis; 3] {
        if movement.x.abs() < movement.z.abs() {
            YZX_AXIS_ORDER
        } else {
            YXZ_AXIS_ORDER
        }
    }

    /// `Direction.isFacingAngle(float)`
    #[inline]
    pub fn is_facing_angle(self, y_angle: f32) -> bool {
        let radians = y_angle * mth::DEG_TO_RAD;
        let dx = -mth::sinf(radians);
        let dz = mth::cosf(radians);
        let (nx, _, nz) = self.normal();
        nx as f32 * dx + nz as f32 * dz > 0.0
    }
}

/// `net.minecraft.core.AxisCycle`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AxisCycle {
    None = 0,
    Forward = 1,
    Backward = 2,
}

impl AxisCycle {
    pub const VALUES: [AxisCycle; 3] = [AxisCycle::None, AxisCycle::Forward, AxisCycle::Backward];

    /// `AxisCycle.cycle(x, y, z, axis)`
    #[inline(always)]
    pub fn cycle<T>(self, x: T, y: T, z: T, axis: Axis) -> T {
        match self {
            AxisCycle::None => axis.choose(x, y, z),
            AxisCycle::Forward => axis.choose(z, x, y),
            AxisCycle::Backward => axis.choose(y, z, x),
        }
    }

    /// `AxisCycle.cycle(Axis)`
    #[inline(always)]
    pub fn cycle_axis(self, axis: Axis) -> Axis {
        match self {
            AxisCycle::None => axis,
            AxisCycle::Forward => Axis::VALUES[(axis.ordinal() + 1) % 3],
            AxisCycle::Backward => Axis::VALUES[(axis.ordinal() + 2) % 3],
        }
    }

    /// `AxisCycle.inverse`
    #[inline(always)]
    pub fn inverse(self) -> AxisCycle {
        match self {
            AxisCycle::None => AxisCycle::None,
            AxisCycle::Forward => AxisCycle::Backward,
            AxisCycle::Backward => AxisCycle::Forward,
        }
    }

    /// `AxisCycle.between(from, to)`
    #[inline(always)]
    pub fn between(from: Axis, to: Axis) -> AxisCycle {
        Self::VALUES[(to.ordinal() + 3 - from.ordinal()) % 3]
    }
}
