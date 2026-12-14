//! Bit-exact ports of the vanilla Minecraft (26.x) math primitives that
//! movement, collision and ray picking depend on.
//!
//! Every function mirrors a Java method (named in a comment) and performs the
//! same floating point operations in the same order and at the same width.
//! Do not "simplify" anything in here.

pub mod aabb;
pub mod direction;
pub mod fdlibm;
pub mod hotspot_x86;
pub mod java;
pub mod mth;
pub mod shapes;
pub mod vec;

pub use aabb::AABB;
pub use direction::{Axis, AxisCycle, AxisDirection, Direction};
pub use shapes::{BlockHitResult, MovedShape, ShapeView, VoxelShape};
pub use vec::{BlockPos, Vec2, Vec3};

/// Game version the behaviour is selected for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ver {
    /// 26.1.x
    V26_1,
    /// 26.2
    V26_2,
    /// 26.3
    V26_3,
}
