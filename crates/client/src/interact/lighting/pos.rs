//! `BlockPos` / `SectionPos` long packing (the node keys of the light engine).

/// `BlockPos.asLong(x, y, z)`: x 26 bits at 38, z 26 bits at 12, y 12 bits at 0.
#[inline]
pub fn block_as_long(x: i32, y: i32, z: i32) -> i64 {
    ((x as i64 & 0x3FFFFFF) << 38) | (y as i64 & 0xFFF) | ((z as i64 & 0x3FFFFFF) << 12)
}
#[inline]
pub fn block_x(n: i64) -> i32 {
    (n >> 38) as i32
}
#[inline]
pub fn block_y(n: i64) -> i32 {
    ((n << 52) >> 52) as i32
}
#[inline]
pub fn block_z(n: i64) -> i32 {
    ((n << 26) >> 38) as i32
}
/// `BlockPos.offset(blockNode, direction)` by direction ordinal.
#[inline]
pub fn block_offset(n: i64, dir: usize) -> i64 {
    let (dx, dy, dz) = STEP[dir];
    block_as_long(block_x(n) + dx, block_y(n) + dy, block_z(n) + dz)
}

/// `Direction.values()` steps: DOWN UP NORTH SOUTH WEST EAST.
pub const STEP: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
pub const DOWN: usize = 0;
pub const UP: usize = 1;
pub const NORTH: usize = 2;
pub const SOUTH: usize = 3;
pub const WEST: usize = 4;
pub const EAST: usize = 5;

/// `SectionPos.asLong(x, y, z)`: x 22 bits at 42, z 22 bits at 20, y 20 bits at 0.
#[inline]
pub fn section_as_long(x: i32, y: i32, z: i32) -> i64 {
    ((x as i64 & 0x3FFFFF) << 42) | (y as i64 & 0xFFFFF) | ((z as i64 & 0x3FFFFF) << 20)
}
#[inline]
pub fn section_x(n: i64) -> i32 {
    (n >> 42) as i32
}
#[inline]
pub fn section_y(n: i64) -> i32 {
    ((n << 44) >> 44) as i32
}
#[inline]
pub fn section_z(n: i64) -> i32 {
    ((n << 22) >> 42) as i32
}
#[inline]
pub fn section_offset(n: i64, dx: i32, dy: i32, dz: i32) -> i64 {
    section_as_long(section_x(n) + dx, section_y(n) + dy, section_z(n) + dz)
}
/// `SectionPos.getZeroNode(sectionNode)`
#[inline]
pub fn section_zero_node(n: i64) -> i64 {
    n & -1048576
}
/// `SectionPos.blockToSection(blockNode)`
#[inline]
pub fn block_to_section(n: i64) -> i64 {
    section_as_long(block_x(n) >> 4, block_y(n) >> 4, block_z(n) >> 4)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        for &(x, y, z) in &[(0, 0, 0), (-1, -64, -1), (29_999_999, 319, -29_999_999), (5, -2048, 7)] {
            let n = block_as_long(x, y, z);
            assert_eq!((block_x(n), block_y(n), block_z(n)), (x, y, z));
            let s = section_as_long(x >> 4, y >> 4, z >> 4);
            assert_eq!((section_x(s), section_y(s), section_z(s)), (x >> 4, y >> 4, z >> 4));
            assert_eq!(block_to_section(n), s);
        }
    }
}
