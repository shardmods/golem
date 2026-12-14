//! Port of the `net.minecraft.world.phys.shapes` machinery that collision and
//! ray picking need: `Shapes`, `VoxelShape` (`CubeVoxelShape` / `ArrayVoxelShape`),
//! `BitSetDiscreteVoxelShape`, `CubePointRange`, `OffsetDoubleList` and the
//! `IndexMerger` family.
//!
//! Vanilla collision is *not* "a list of boxes": a shape is a 3D bit grid plus a
//! coordinate list per axis, and `collideX`, `findIndex`, step-up candidate
//! heights and `joinIsNotEmpty` all depend on the exact grid (including grid
//! lines that do not bound any box) and on how coordinates are produced
//! (`i / n` for cube shapes, stored doubles otherwise, `+ offset` once moved).
//! [`VoxelShape::from_aabbs`] therefore rebuilds a shape exactly the way
//! `VoxelShape.optimize()` does (`joinUnoptimized(acc, Shapes.box(..), OR)` over
//! the boxes in `forAllBoxes` order), which reproduces the vanilla grid for every
//! shape that went through `Shapes.or`/`Shapes.join` (verified against all block
//! states by the golden harness).

use crate::aabb::AABB;
use crate::direction::{Axis, AxisCycle, Direction};
use crate::java;
use crate::mth;
use crate::vec::{BlockPos, Vec3};

/// `Shapes.EPSILON`
pub const EPSILON: f64 = 1.0E-7;

// ---------------------------------------------------------------------------
// BooleanOp
// ---------------------------------------------------------------------------

/// `net.minecraft.world.phys.shapes.BooleanOp` (the ones in use).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOp {
    Or,
    And,
    OnlyFirst,
    OnlySecond,
    NotSame,
}

impl BooleanOp {
    #[inline(always)]
    pub fn apply(self, first: bool, second: bool) -> bool {
        match self {
            BooleanOp::Or => first || second,
            BooleanOp::And => first && second,
            BooleanOp::OnlyFirst => first && !second,
            BooleanOp::OnlySecond => second && !first,
            BooleanOp::NotSame => first != second,
        }
    }
}

// ---------------------------------------------------------------------------
// BitSetDiscreteVoxelShape
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Bits {
    /// Up to 512 cells (the largest cube grid, 8x8x8) without heap allocation.
    Inline([u64; 8]),
    Heap(Box<[u64]>),
}

/// `BitSetDiscreteVoxelShape`
#[derive(Clone, Debug)]
pub struct DiscreteShape {
    x_size: i32,
    y_size: i32,
    z_size: i32,
    bits: Bits,
    x_min: i32,
    y_min: i32,
    z_min: i32,
    x_max: i32,
    y_max: i32,
    z_max: i32,
}

impl DiscreteShape {
    /// `new BitSetDiscreteVoxelShape(xSize, ySize, zSize)`
    pub fn new(x_size: i32, y_size: i32, z_size: i32) -> DiscreteShape {
        assert!(x_size >= 0 && y_size >= 0 && z_size >= 0, "Need all positive sizes");
        let n = (x_size as usize) * (y_size as usize) * (z_size as usize);
        let bits = if n <= 512 { Bits::Inline([0; 8]) } else { Bits::Heap(vec![0u64; n.div_ceil(64)].into_boxed_slice()) };
        DiscreteShape { x_size, y_size, z_size, bits, x_min: x_size, y_min: y_size, z_min: z_size, x_max: 0, y_max: 0, z_max: 0 }
    }

    /// `BitSetDiscreteVoxelShape.withFilledBounds`
    #[allow(clippy::too_many_arguments)]
    pub fn with_filled_bounds(
        x_size: i32,
        y_size: i32,
        z_size: i32,
        x_min: i32,
        y_min: i32,
        z_min: i32,
        x_max: i32,
        y_max: i32,
        z_max: i32,
    ) -> DiscreteShape {
        let mut shape = DiscreteShape::new(x_size, y_size, z_size);
        shape.x_min = x_min;
        shape.y_min = y_min;
        shape.z_min = z_min;
        shape.x_max = x_max;
        shape.y_max = y_max;
        shape.z_max = z_max;
        for x in x_min..x_max {
            for y in y_min..y_max {
                for z in z_min..z_max {
                    shape.set_bit(shape.index(x, y, z));
                }
            }
        }
        shape
    }

    #[inline(always)]
    fn words(&self) -> &[u64] {
        match &self.bits {
            Bits::Inline(a) => a,
            Bits::Heap(b) => b,
        }
    }

    #[inline(always)]
    fn words_mut(&mut self) -> &mut [u64] {
        match &mut self.bits {
            Bits::Inline(a) => a,
            Bits::Heap(b) => b,
        }
    }

    #[inline(always)]
    fn index(&self, x: i32, y: i32, z: i32) -> usize {
        ((x * self.y_size + y) * self.z_size + z) as usize
    }

    #[inline(always)]
    fn get_bit(&self, i: usize) -> bool {
        (self.words()[i >> 6] >> (i & 63)) & 1 != 0
    }

    #[inline(always)]
    fn set_bit(&mut self, i: usize) {
        self.words_mut()[i >> 6] |= 1u64 << (i & 63);
    }

    #[inline(always)]
    fn clear_bit(&mut self, i: usize) {
        self.words_mut()[i >> 6] &= !(1u64 << (i & 63));
    }

    /// `DiscreteVoxelShape.getSize(Axis)`
    #[inline(always)]
    pub fn size(&self, axis: Axis) -> i32 {
        axis.choose(self.x_size, self.y_size, self.z_size)
    }

    #[inline(always)]
    pub fn sizes(&self) -> (i32, i32, i32) {
        (self.x_size, self.y_size, self.z_size)
    }

    /// `isFull(x, y, z)`
    #[inline(always)]
    pub fn is_full(&self, x: i32, y: i32, z: i32) -> bool {
        self.get_bit(self.index(x, y, z))
    }

    /// `DiscreteVoxelShape.isFullWide(x, y, z)`
    #[inline(always)]
    pub fn is_full_wide(&self, x: i32, y: i32, z: i32) -> bool {
        if x < 0 || y < 0 || z < 0 {
            false
        } else if x < self.x_size && y < self.y_size && z < self.z_size {
            self.is_full(x, y, z)
        } else {
            false
        }
    }

    /// `DiscreteVoxelShape.isFullWide(AxisCycle, x, y, z)`
    #[inline(always)]
    pub fn is_full_wide_cycled(&self, transform: AxisCycle, x: i32, y: i32, z: i32) -> bool {
        self.is_full_wide(
            transform.cycle(x, y, z, Axis::X),
            transform.cycle(x, y, z, Axis::Y),
            transform.cycle(x, y, z, Axis::Z),
        )
    }

    /// `fill(x, y, z)` (updates bounds)
    pub fn fill(&mut self, x: i32, y: i32, z: i32) {
        let i = self.index(x, y, z);
        self.set_bit(i);
        self.x_min = self.x_min.min(x);
        self.y_min = self.y_min.min(y);
        self.z_min = self.z_min.min(z);
        self.x_max = self.x_max.max(x + 1);
        self.y_max = self.y_max.max(y + 1);
        self.z_max = self.z_max.max(z + 1);
    }

    /// `BitSetDiscreteVoxelShape.isEmpty`: `storage.isEmpty()`
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.words().iter().all(|w| *w == 0)
    }

    /// `firstFull(Axis)`
    #[inline(always)]
    pub fn first_full(&self, axis: Axis) -> i32 {
        axis.choose(self.x_min, self.y_min, self.z_min)
    }

    /// `lastFull(Axis)`
    #[inline(always)]
    pub fn last_full(&self, axis: Axis) -> i32 {
        axis.choose(self.x_max, self.y_max, self.z_max)
    }

    /// `DiscreteVoxelShape.firstFull(Axis aAxis, int b, int c)`
    pub fn first_full_at(&self, a_axis: Axis, b: i32, c: i32) -> i32 {
        let a_size = self.size(a_axis);
        if b >= 0 && c >= 0 {
            let b_axis = AxisCycle::Forward.cycle_axis(a_axis);
            let c_axis = AxisCycle::Backward.cycle_axis(a_axis);
            if b < self.size(b_axis) && c < self.size(c_axis) {
                let transform = AxisCycle::between(Axis::X, a_axis);
                for a in 0..a_size {
                    if self.is_full_cycled(transform, a, b, c) {
                        return a;
                    }
                }
                a_size
            } else {
                a_size
            }
        } else {
            a_size
        }
    }

    /// `DiscreteVoxelShape.lastFull(Axis aAxis, int b, int c)`
    pub fn last_full_at(&self, a_axis: Axis, b: i32, c: i32) -> i32 {
        if b >= 0 && c >= 0 {
            let b_axis = AxisCycle::Forward.cycle_axis(a_axis);
            let c_axis = AxisCycle::Backward.cycle_axis(a_axis);
            if b < self.size(b_axis) && c < self.size(c_axis) {
                let a_size = self.size(a_axis);
                let transform = AxisCycle::between(Axis::X, a_axis);
                let mut a = a_size - 1;
                while a >= 0 {
                    if self.is_full_cycled(transform, a, b, c) {
                        return a + 1;
                    }
                    a -= 1;
                }
                0
            } else {
                0
            }
        } else {
            0
        }
    }

    #[inline(always)]
    fn is_full_cycled(&self, transform: AxisCycle, x: i32, y: i32, z: i32) -> bool {
        self.is_full(transform.cycle(x, y, z, Axis::X), transform.cycle(x, y, z, Axis::Y), transform.cycle(x, y, z, Axis::Z))
    }

    /// `storage.nextClearBit(from)`
    fn next_clear_bit(&self, from: usize) -> usize {
        let words = self.words();
        let total = words.len() * 64;
        let mut i = from;
        while i < total {
            if !self.get_bit(i) {
                return i;
            }
            i += 1;
        }
        // java.util.BitSet: bits beyond the backing array are clear.
        i.max(from)
    }

    fn is_z_strip_full(&self, start_z: i32, end_z: i32, x: i32, y: i32) -> bool {
        if x < self.x_size && y < self.y_size {
            self.next_clear_bit(self.index(x, y, start_z)) >= self.index(x, y, end_z)
        } else {
            false
        }
    }

    fn is_xz_rectangle_full(&self, start_x: i32, end_x: i32, start_z: i32, end_z: i32, y: i32) -> bool {
        for x in start_x..end_x {
            if !self.is_z_strip_full(start_z, end_z, x, y) {
                return false;
            }
        }
        true
    }

    fn clear_z_strip(&mut self, start_z: i32, end_z: i32, x: i32, y: i32) {
        let from = self.index(x, y, start_z);
        let to = self.index(x, y, end_z);
        for i in from..to {
            self.clear_bit(i);
        }
    }

    /// `BitSetDiscreteVoxelShape.forAllBoxes(shape, consumer, mergeNeighbors = true)`
    pub fn for_all_boxes(&self, mut consumer: impl FnMut(i32, i32, i32, i32, i32, i32)) {
        let mut shape = self.clone();
        for y in 0..shape.y_size {
            for x in 0..shape.x_size {
                let mut last_start_z = -1;
                for z in 0..=shape.z_size {
                    if shape.is_full_wide(x, y, z) {
                        if last_start_z == -1 {
                            last_start_z = z;
                        }
                    } else if last_start_z != -1 {
                        let mut end_x = x;
                        let mut end_y = y;
                        shape.clear_z_strip(last_start_z, z, x, y);
                        while shape.is_z_strip_full(last_start_z, z, end_x + 1, y) {
                            shape.clear_z_strip(last_start_z, z, end_x + 1, y);
                            end_x += 1;
                        }
                        while shape.is_xz_rectangle_full(x, end_x + 1, last_start_z, z, end_y + 1) {
                            for cx in x..=end_x {
                                shape.clear_z_strip(last_start_z, z, cx, end_y + 1);
                            }
                            end_y += 1;
                        }
                        consumer(x, y, last_start_z, end_x + 1, end_y + 1, z);
                        last_start_z = -1;
                    }
                }
            }
        }
    }

    /// `BitSetDiscreteVoxelShape.join`
    fn join(
        first: &DiscreteShape,
        second: &DiscreteShape,
        x_merger: &Merger,
        y_merger: &Merger,
        z_merger: &Merger,
        op: BooleanOp,
    ) -> DiscreteShape {
        let mut shape = DiscreteShape::new(x_merger.size() - 1, y_merger.size() - 1, z_merger.size() - 1);
        let mut bounds = [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN];
        x_merger.for_merged_indexes(|x1, x2, xr| {
            let mut updated_slice = false;
            y_merger.for_merged_indexes(|y1, y2, yr| {
                let mut updated_column = false;
                z_merger.for_merged_indexes(|z1, z2, zr| {
                    if op.apply(first.is_full_wide(x1, y1, z1), second.is_full_wide(x2, y2, z2)) {
                        let i = shape.index(xr, yr, zr);
                        shape.set_bit(i);
                        bounds[2] = bounds[2].min(zr);
                        bounds[5] = bounds[5].max(zr);
                        updated_column = true;
                    }
                    true
                });
                if updated_column {
                    bounds[1] = bounds[1].min(yr);
                    bounds[4] = bounds[4].max(yr);
                    updated_slice = true;
                }
                true
            });
            if updated_slice {
                bounds[0] = bounds[0].min(xr);
                bounds[3] = bounds[3].max(xr);
            }
            true
        });
        shape.x_min = bounds[0];
        shape.y_min = bounds[1];
        shape.z_min = bounds[2];
        shape.x_max = bounds[3].wrapping_add(1);
        shape.y_max = bounds[4].wrapping_add(1);
        shape.z_max = bounds[5].wrapping_add(1);
        shape
    }
}

// ---------------------------------------------------------------------------
// Coordinate lists
// ---------------------------------------------------------------------------

/// A `DoubleList` of grid coordinates along one axis.
#[derive(Clone, Debug)]
pub enum Coords {
    /// `CubePointRange(parts)`: `get(i) = (double)i / parts`, `parts + 1` points.
    Cube(i32),
    /// Two-point `DoubleArrayList` stored inline (single box shapes, entity boxes).
    Pair([f64; 2]),
    /// Any other array-backed list.
    List(Box<[f64]>),
}

impl Coords {
    /// `DoubleList.size()`
    #[inline(always)]
    pub fn size(&self) -> i32 {
        match self {
            Coords::Cube(parts) => parts + 1,
            Coords::Pair(_) => 2,
            Coords::List(l) => l.len() as i32,
        }
    }

    /// `DoubleList.getDouble(i)`
    #[inline(always)]
    pub fn get(&self, i: i32) -> f64 {
        match self {
            Coords::Cube(parts) => i as f64 / *parts as f64,
            Coords::Pair(p) => p[i as usize],
            Coords::List(l) => l[i as usize],
        }
    }

    fn from_vec(v: Vec<f64>) -> Coords {
        if v.len() == 2 {
            Coords::Pair([v[0], v[1]])
        } else {
            Coords::List(v.into_boxed_slice())
        }
    }
}

/// A (possibly offset) view of a coordinate list: models `CubePointRange`,
/// `DoubleArrayList`, `OffsetDoubleList(list, off)` and
/// `OffsetDoubleList(OffsetDoubleList(list, pre), off)`.
#[derive(Clone, Copy)]
struct ListView<'a> {
    coords: &'a Coords,
    pre: f64,
    off: f64,
    /// 0 = raw list, 1 = one offset (`off`), 2 = two offsets (`pre` then `off`).
    layers: u8,
}

impl<'a> ListView<'a> {
    #[inline(always)]
    fn size(&self) -> i32 {
        self.coords.size()
    }

    #[inline(always)]
    fn get(&self, i: i32) -> f64 {
        match self.layers {
            0 => self.coords.get(i),
            1 => self.coords.get(i) + self.off,
            _ => (self.coords.get(i) + self.pre) + self.off,
        }
    }

    /// `list instanceof CubePointRange` → number of parts.
    #[inline(always)]
    fn cube_parts(&self) -> Option<i32> {
        match (self.layers, self.coords) {
            (0, Coords::Cube(p)) => Some(*p),
            _ => None,
        }
    }

    /// `Objects.equals(first, second)` for fastutil double lists (primitive `==`).
    fn list_equals(&self, other: &ListView<'_>) -> bool {
        let n = self.size();
        if n != other.size() {
            return false;
        }
        for i in 0..n {
            if self.get(i) != other.get(i) {
                return false;
            }
        }
        true
    }

    fn to_coords(&self) -> Coords {
        match self.cube_parts() {
            Some(p) => Coords::Cube(p),
            None => Coords::from_vec((0..self.size()).map(|i| self.get(i)).collect()),
        }
    }
}

// ---------------------------------------------------------------------------
// IndexMergers
// ---------------------------------------------------------------------------

/// Small-buffer vector (no heap allocation up to `N` elements).
#[derive(Clone)]
struct InlineVec<T: Copy + Default, const N: usize> {
    inline: [T; N],
    heap: Vec<T>,
    on_heap: bool,
}

impl<T: Copy + Default, const N: usize> InlineVec<T, N> {
    fn with_len(len: usize) -> Self {
        if len <= N {
            InlineVec { inline: [T::default(); N], heap: Vec::new(), on_heap: false }
        } else {
            InlineVec { inline: [T::default(); N], heap: vec![T::default(); len], on_heap: true }
        }
    }

    #[inline(always)]
    fn slice(&self) -> &[T] {
        if self.on_heap {
            &self.heap
        } else {
            &self.inline
        }
    }

    #[inline(always)]
    fn slice_mut(&mut self) -> &mut [T] {
        if self.on_heap {
            &mut self.heap
        } else {
            &mut self.inline
        }
    }
}

const MERGER_INLINE: usize = 24;

/// `IndexMerger` implementations.
enum Merger {
    /// `DiscreteCubeMerger`
    DiscreteCube { parts: i32, first_div: i32, second_div: i32 },
    /// `NonOverlappingMerger(lower, upper, swap)`; sizes are point counts.
    NonOverlapping { lower_size: i32, upper_size: i32, swap: bool },
    /// `IdenticalMerger`
    Identical { size: i32 },
    /// `IndirectMerger`
    Indirect {
        first_indices: InlineVec<i32, MERGER_INLINE>,
        second_indices: InlineVec<i32, MERGER_INLINE>,
        result: InlineVec<f64, MERGER_INLINE>,
        result_length: i32,
    },
}

fn gcd(mut a: i32, mut b: i32) -> i32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// `Shapes.lcm`
fn lcm(first: i32, second: i32) -> i64 {
    first as i64 * (second / gcd(first, second)) as i64
}

impl Merger {
    /// `Shapes.createIndexMerger`
    fn create(cost: i32, first: &ListView<'_>, second: &ListView<'_>, first_only_matters: bool, second_only_matters: bool) -> Merger {
        let first_size = first.size() - 1;
        let second_size = second.size() - 1;
        if first.cube_parts().is_some() && second.cube_parts().is_some() {
            let size = lcm(first_size, second_size);
            if cost as i64 * size <= 256 {
                let g = gcd(first_size, second_size);
                return Merger::DiscreteCube { parts: size as i32, first_div: first_size / g, second_div: second_size / g };
            }
        }
        if first.get(first_size) < second.get(0) - EPSILON {
            Merger::NonOverlapping { lower_size: first.size(), upper_size: second.size(), swap: false }
        } else if second.get(second_size) < first.get(0) - EPSILON {
            Merger::NonOverlapping { lower_size: second.size(), upper_size: first.size(), swap: true }
        } else if first_size == second_size && first.list_equals(second) {
            Merger::Identical { size: first.size() }
        } else {
            Self::indirect(first, second, first_only_matters, second_only_matters)
        }
    }

    /// `new IndirectMerger(first, second, firstOnlyMatters, secondOnlyMatters)`
    fn indirect(first: &ListView<'_>, second: &ListView<'_>, first_only_matters: bool, second_only_matters: bool) -> Merger {
        let mut last_value = f64::NAN;
        let first_size = first.size();
        let second_size = second.size();
        let capacity = (first_size + second_size) as usize;
        let mut first_indices = InlineVec::<i32, MERGER_INLINE>::with_len(capacity);
        let mut second_indices = InlineVec::<i32, MERGER_INLINE>::with_len(capacity);
        let mut result = InlineVec::<f64, MERGER_INLINE>::with_len(capacity);
        let can_skip_first = !first_only_matters;
        let can_skip_second = !second_only_matters;
        let mut result_index = 0usize;
        let mut first_index = 0i32;
        let mut second_index = 0i32;
        let result_length;
        {
            let fi = first_indices.slice_mut();
            let si = second_indices.slice_mut();
            let res = result.slice_mut();
            loop {
                let ran_out_of_first = first_index >= first_size;
                let ran_out_of_second = second_index >= second_size;
                if ran_out_of_first && ran_out_of_second {
                    result_length = (result_index as i32).max(1);
                    break;
                }
                let chose_first =
                    !ran_out_of_first && (ran_out_of_second || first.get(first_index) < second.get(second_index) + EPSILON);
                if chose_first {
                    first_index += 1;
                    if can_skip_first && (second_index == 0 || ran_out_of_second) {
                        continue;
                    }
                } else {
                    second_index += 1;
                    if can_skip_second && (first_index == 0 || ran_out_of_first) {
                        continue;
                    }
                }
                let current_first_index = first_index - 1;
                let current_second_index = second_index - 1;
                let next_value = if chose_first { first.get(current_first_index) } else { second.get(current_second_index) };
                if !(last_value >= next_value - EPSILON) {
                    fi[result_index] = current_first_index;
                    si[result_index] = current_second_index;
                    res[result_index] = next_value;
                    result_index += 1;
                    last_value = next_value;
                } else {
                    fi[result_index - 1] = current_first_index;
                    si[result_index - 1] = current_second_index;
                }
            }
        }
        Merger::Indirect { first_indices, second_indices, result, result_length }
    }

    /// `IndexMerger.size()`
    #[inline]
    fn size(&self) -> i32 {
        match self {
            Merger::DiscreteCube { parts, .. } => parts + 1,
            Merger::NonOverlapping { lower_size, upper_size, .. } => lower_size + upper_size,
            Merger::Identical { size } => *size,
            Merger::Indirect { result_length, .. } => *result_length,
        }
    }

    /// `IndexMerger.forMergedIndexes`
    #[inline]
    fn for_merged_indexes(&self, mut consumer: impl FnMut(i32, i32, i32) -> bool) -> bool {
        match self {
            Merger::DiscreteCube { parts, first_div, second_div } => {
                for i in 0..*parts {
                    if !consumer(i / second_div, i / first_div, i) {
                        return false;
                    }
                }
                true
            }
            Merger::NonOverlapping { lower_size, upper_size, swap } => {
                let lower_size = *lower_size;
                for i in 0..lower_size {
                    let ok = if *swap { consumer(-1, i, i) } else { consumer(i, -1, i) };
                    if !ok {
                        return false;
                    }
                }
                let upper = upper_size - 1;
                for i in 0..upper {
                    let ok = if *swap { consumer(i, lower_size - 1, lower_size + i) } else { consumer(lower_size - 1, i, lower_size + i) };
                    if !ok {
                        return false;
                    }
                }
                true
            }
            Merger::Identical { size } => {
                for i in 0..(size - 1) {
                    if !consumer(i, i, i) {
                        return false;
                    }
                }
                true
            }
            Merger::Indirect { first_indices, second_indices, result_length, .. } => {
                let length = result_length - 1;
                let fi = first_indices.slice();
                let si = second_indices.slice();
                for i in 0..length {
                    if !consumer(fi[i as usize], si[i as usize], i) {
                        return false;
                    }
                }
                true
            }
        }
    }

    /// `IndexMerger.getList()`
    fn get_list(&self, first: &ListView<'_>, second: &ListView<'_>) -> Coords {
        match self {
            Merger::DiscreteCube { parts, .. } => Coords::Cube(*parts),
            Merger::NonOverlapping { swap, .. } => {
                let (lower, upper) = if *swap { (second, first) } else { (first, second) };
                let mut v = Vec::with_capacity((lower.size() + upper.size()) as usize);
                for i in 0..lower.size() {
                    v.push(lower.get(i));
                }
                for i in 0..upper.size() {
                    v.push(upper.get(i));
                }
                Coords::from_vec(v)
            }
            Merger::Identical { .. } => first.to_coords(),
            Merger::Indirect { result, result_length, .. } => {
                if *result_length <= 1 {
                    Coords::List(vec![0.0].into_boxed_slice())
                } else {
                    Coords::from_vec(result.slice()[..*result_length as usize].to_vec())
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// VoxelShape
// ---------------------------------------------------------------------------

/// `VoxelShape` (`CubeVoxelShape` when `cube`, otherwise `ArrayVoxelShape`).
#[derive(Clone, Debug)]
pub struct VoxelShape {
    shape: DiscreteShape,
    coords: [Coords; 3],
    /// `this instanceof CubeVoxelShape` (changes `findIndex`).
    cube: bool,
    /// `this == Shapes.block()` (identity of the full-cube singleton).
    block: bool,
    /// `this == Shapes.empty()` (identity of the empty singleton).
    empty_singleton: bool,
    /// Cached `toAabbs()`.
    aabbs: Box<[AABB]>,
    /// `Shapes.create`'s one box, kept inline so creating a box shape does not allocate;
    /// `aabbs()` hands it out when set.
    single: Option<AABB>,
}

/// Result of `VoxelShape.clip` / `AABB.clip(Iterable, ...)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockHitResult {
    pub location: Vec3,
    pub direction: Direction,
    pub pos: BlockPos,
    pub inside: bool,
}

impl VoxelShape {
    /// `Shapes.empty()`
    pub fn empty() -> VoxelShape {
        VoxelShape {
            shape: DiscreteShape::new(0, 0, 0),
            coords: [
                Coords::List(vec![0.0].into_boxed_slice()),
                Coords::List(vec![0.0].into_boxed_slice()),
                Coords::List(vec![0.0].into_boxed_slice()),
            ],
            cube: false,
            block: false,
            empty_singleton: true,
            aabbs: Box::new([]),
            single: None,
        }
    }

    /// `Shapes.block()`
    pub fn block() -> VoxelShape {
        let mut shape = DiscreteShape::new(1, 1, 1);
        shape.fill(0, 0, 0);
        VoxelShape {
            shape,
            coords: [Coords::Cube(1), Coords::Cube(1), Coords::Cube(1)],
            cube: true,
            block: true,
            empty_singleton: false,
            aabbs: Box::new([AABB::raw(0.0, 0.0, 0.0, 1.0, 1.0, 1.0)]),
            single: None,
        }
    }

    /// `Shapes.box(minX, minY, minZ, maxX, maxY, maxZ)`
    pub fn box_shape(min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> VoxelShape {
        assert!(
            !(min_x > max_x) && !(min_y > max_y) && !(min_z > max_z),
            "The min values need to be smaller or equals to the max values"
        );
        let mut s = Self::create(min_x, min_y, min_z, max_x, max_y, max_z);
        s.cache_aabbs();
        s
    }

    /// `Shapes.create(AABB)`. Allocation free (the `toAabbs()` cache is left empty; use
    /// [`VoxelShape::box_shape`] when the box list is needed).
    #[inline]
    pub fn create_aabb(b: &AABB) -> VoxelShape {
        Self::create(b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z)
    }

    /// `Shapes.create(minX, minY, minZ, maxX, maxY, maxZ)`
    pub fn create(min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> VoxelShape {
        if !(max_x - min_x < EPSILON) && !(max_y - min_y < EPSILON) && !(max_z - min_z < EPSILON) {
            let x_bits = find_bits(min_x, max_x);
            let y_bits = find_bits(min_y, max_y);
            let z_bits = find_bits(min_z, max_z);
            if x_bits < 0 || y_bits < 0 || z_bits < 0 {
                let mut shape = DiscreteShape::new(1, 1, 1);
                shape.fill(0, 0, 0);
                let s = VoxelShape {
                    shape,
                    coords: [Coords::Pair([min_x, max_x]), Coords::Pair([min_y, max_y]), Coords::Pair([min_z, max_z])],
                    cube: false,
                    block: false,
                    empty_singleton: false,
                    aabbs: Box::new([]),
                    // toAabbs() (clip reads it): the one box, inline
                    single: Some(AABB::new(min_x, min_y, min_z, max_x, max_y, max_z)),
                };
                return s;
            }
            if x_bits == 0 && y_bits == 0 && z_bits == 0 {
                return Self::block();
            }
            let x_size = 1 << x_bits;
            let y_size = 1 << y_bits;
            let z_size = 1 << z_bits;
            let shape = DiscreteShape::with_filled_bounds(
                x_size,
                y_size,
                z_size,
                java::round(min_x * x_size as f64) as i32,
                java::round(min_y * y_size as f64) as i32,
                java::round(min_z * z_size as f64) as i32,
                java::round(max_x * x_size as f64) as i32,
                java::round(max_y * y_size as f64) as i32,
                java::round(max_z * z_size as f64) as i32,
            );
            let s = VoxelShape {
                shape,
                coords: [Coords::Cube(x_size), Coords::Cube(y_size), Coords::Cube(z_size)],
                cube: true,
                block: false,
                empty_singleton: false,
                aabbs: Box::new([]),
                // toAabbs() (clip reads it): forAllBoxes of the one filled box, on the grid
                // (CubePointRange.get(i) = i / parts), inline
                single: Some(AABB::new(
                    java::round(min_x * x_size as f64) as f64 / x_size as f64,
                    java::round(min_y * y_size as f64) as f64 / y_size as f64,
                    java::round(min_z * z_size as f64) as f64 / z_size as f64,
                    java::round(max_x * x_size as f64) as f64 / x_size as f64,
                    java::round(max_y * y_size as f64) as f64 / y_size as f64,
                    java::round(max_z * z_size as f64) as f64 / z_size as f64,
                )),
            };
            s
        } else {
            Self::empty()
        }
    }

    /// Rebuild a block shape from its `VoxelShape.toAabbs()` list exactly the way
    /// `VoxelShape.optimize()` builds it:
    /// `fold(empty, (acc, box) -> Shapes.joinUnoptimized(acc, Shapes.box(box), OR))`.
    ///
    /// A handful of vanilla shapes (rotated variants that were never re-optimized: one
    /// piston head and one anvil orientation) have a grid that this fold does not
    /// reproduce; those are recognised by their exact box list and built from an
    /// embedded dump of the real grid (`data/shape_overrides_*.bin`, emitted by the
    /// golden harness, which checks every block state of every supported version).
    pub fn from_aabbs(aabbs: &[AABB]) -> VoxelShape {
        if aabbs.len() > 1 {
            for (boxes, shape) in overrides().iter() {
                if boxes.len() == aabbs.len()
                    && boxes.iter().zip(aabbs).all(|(a, b)| {
                        a.min_x.to_bits() == b.min_x.to_bits()
                            && a.min_y.to_bits() == b.min_y.to_bits()
                            && a.min_z.to_bits() == b.min_z.to_bits()
                            && a.max_x.to_bits() == b.max_x.to_bits()
                            && a.max_y.to_bits() == b.max_y.to_bits()
                            && a.max_z.to_bits() == b.max_z.to_bits()
                    })
                {
                    return shape.clone();
                }
            }
        }
        Self::from_aabbs_canonical(aabbs)
    }

    /// The `optimize()`-style fold without consulting the override table.
    pub fn from_aabbs_canonical(aabbs: &[AABB]) -> VoxelShape {
        let mut result = VoxelShape::empty();
        for b in aabbs {
            let part = VoxelShape::create(b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z);
            result = join_unoptimized(&result, &part, BooleanOp::Or);
        }
        result.cache_aabbs();
        result
    }

    /// Build a shape from an explicit grid (for shapes whose vanilla grid is not the
    /// canonical one produced by [`VoxelShape::from_aabbs`]). `bits[(x*ys+y)*zs+z]`.
    pub fn from_grid(cube: bool, coords: [Coords; 3], full: impl Fn(i32, i32, i32) -> bool) -> VoxelShape {
        let (xs, ys, zs) = (coords[0].size() - 1, coords[1].size() - 1, coords[2].size() - 1);
        let mut shape = DiscreteShape::new(xs, ys, zs);
        for x in 0..xs {
            for y in 0..ys {
                for z in 0..zs {
                    if full(x, y, z) {
                        shape.fill(x, y, z);
                    }
                }
            }
        }
        let mut s = VoxelShape { shape, coords, cube, block: false, empty_singleton: false, aabbs: Box::new([]), single: None };
        s.cache_aabbs();
        s
    }

    fn cache_aabbs(&mut self) {
        let mut v = Vec::new();
        self.for_all_boxes(|x1, y1, z1, x2, y2, z2| v.push(AABB::new(x1, y1, z1, x2, y2, z2)));
        self.aabbs = v.into_boxed_slice();
    }

    /// `VoxelShape.optimize()`
    pub fn optimize(&self) -> VoxelShape {
        let mut result = VoxelShape::empty();
        self.for_all_boxes(|x1, y1, z1, x2, y2, z2| {
            let b = VoxelShape::box_shape(x1, y1, z1, x2, y2, z2);
            result = join_unoptimized(&result, &b, BooleanOp::Or);
        });
        result.cache_aabbs();
        result
    }

    /// `VoxelShape.forAllBoxes`
    pub fn for_all_boxes(&self, mut consumer: impl FnMut(f64, f64, f64, f64, f64, f64)) {
        let [xc, yc, zc] = &self.coords;
        self.shape.for_all_boxes(|xi1, yi1, zi1, xi2, yi2, zi2| {
            consumer(xc.get(xi1), yc.get(yi1), zc.get(zi1), xc.get(xi2), yc.get(yi2), zc.get(zi2))
        });
    }

    /// `VoxelShape.toAabbs()` (cached for shapes built through `from_aabbs`/`box_shape`/joins).
    #[inline(always)]
    pub fn aabbs(&self) -> &[AABB] {
        match &self.single {
            Some(b) => std::slice::from_ref(b),
            None => &self.aabbs,
        }
    }

    /// `this == Shapes.block()`
    #[inline(always)]
    pub fn is_block(&self) -> bool {
        self.block
    }

    /// `this instanceof CubeVoxelShape`
    #[inline(always)]
    pub fn is_cube_shape(&self) -> bool {
        self.cube
    }

    /// `VoxelShape.isEmpty()`
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.empty_singleton || self.shape.is_empty()
    }

    #[inline(always)]
    pub fn discrete(&self) -> &DiscreteShape {
        &self.shape
    }

    /// `VoxelShape.getCoords(axis)`
    #[inline(always)]
    pub fn coords(&self, axis: Axis) -> &Coords {
        &self.coords[axis.ordinal()]
    }

    /// The shape as-is (not moved).
    #[inline(always)]
    pub fn view(&self) -> MovedShape<'_> {
        MovedShape { shape: self, pre: [0.0; 3], off: [0.0; 3], layers: 0 }
    }

    /// `VoxelShape.move(pos)` as done by `BlockCollisions` (`shape.move(Vec3i)`).
    #[inline(always)]
    pub fn moved(&self, pos: BlockPos) -> MovedShape<'_> {
        MovedShape { shape: self, pre: [0.0; 3], off: [pos.x as f64, pos.y as f64, pos.z as f64], layers: 1 }
    }

    /// `VoxelShape.move(dx, dy, dz)`
    #[inline(always)]
    pub fn moved_by(&self, dx: f64, dy: f64, dz: f64) -> MovedShape<'_> {
        MovedShape { shape: self, pre: [0.0; 3], off: [dx, dy, dz], layers: 1 }
    }

    /// `shape.move(stateOffset).move(pos)`: a block shape with a per-position model
    /// offset (bamboo, pointed dripstone, ...) placed in the world.
    #[inline(always)]
    pub fn moved_with_offset(&self, state_offset: Vec3, pos: BlockPos) -> MovedShape<'_> {
        MovedShape {
            shape: self,
            pre: [state_offset.x, state_offset.y, state_offset.z],
            off: [pos.x as f64, pos.y as f64, pos.z as f64],
            layers: 2,
        }
    }

    /// `VoxelShape.min(axis)`
    #[inline]
    pub fn min(&self, axis: Axis) -> f64 {
        self.view().min(axis)
    }

    /// `VoxelShape.max(axis)`
    #[inline]
    pub fn max(&self, axis: Axis) -> f64 {
        self.view().max(axis)
    }

    /// `VoxelShape.bounds()` (None where Java throws for an empty shape).
    pub fn bounds(&self) -> Option<AABB> {
        if self.is_empty() {
            None
        } else {
            Some(AABB::new(
                self.min(Axis::X),
                self.min(Axis::Y),
                self.min(Axis::Z),
                self.max(Axis::X),
                self.max(Axis::Y),
                self.max(Axis::Z),
            ))
        }
    }

    /// `VoxelShape.clip(from, to, pos)` on a block's (unmoved) shape.
    pub fn clip(&self, from: Vec3, to: Vec3, pos: BlockPos) -> Option<BlockHitResult> {
        self.view().clip(from, to, pos)
    }
}

fn overrides() -> &'static [(Vec<AABB>, VoxelShape)] {
    static OVERRIDES: std::sync::OnceLock<Vec<(Vec<AABB>, VoxelShape)>> = std::sync::OnceLock::new();
    OVERRIDES.get_or_init(|| {
        let mut out: Vec<(Vec<AABB>, VoxelShape)> = Vec::new();
        for bytes in [
            &include_bytes!("../data/shape_overrides_26.1.2.bin")[..],
            &include_bytes!("../data/shape_overrides_26.2.bin")[..],
            &include_bytes!("../data/shape_overrides_26.3.bin")[..],
        ] {
            let mut p = 0usize;
            let i32_ = |p: &mut usize| {
                let v = i32::from_le_bytes(bytes[*p..*p + 4].try_into().unwrap());
                *p += 4;
                v
            };
            let f64_ = |p: &mut usize| {
                let v = f64::from_bits(u64::from_le_bytes(bytes[*p..*p + 8].try_into().unwrap()));
                *p += 8;
                v
            };
            let n = i32_(&mut p);
            for _ in 0..n {
                let nb = i32_(&mut p);
                let boxes: Vec<AABB> = (0..nb)
                    .map(|_| {
                        let v: [f64; 6] = std::array::from_fn(|_| f64_(&mut p));
                        AABB::raw(v[0], v[1], v[2], v[3], v[4], v[5])
                    })
                    .collect();
                p += 1; // is Shapes.block()
                let cube = bytes[p] != 0;
                p += 1;
                let sizes = [i32_(&mut p), i32_(&mut p), i32_(&mut p)];
                let coords: [Coords; 3] = std::array::from_fn(|_| {
                    let n = i32_(&mut p);
                    let v: Vec<f64> = (0..n).map(|_| f64_(&mut p)).collect();
                    Coords::from_vec(v)
                });
                let nbits = (sizes[0] * sizes[1] * sizes[2]) as usize;
                let bits = &bytes[p..p + nbits];
                p += nbits;
                let shape = VoxelShape::from_grid(cube, coords, |x, y, z| bits[((x * sizes[1] + y) * sizes[2] + z) as usize] != 0);
                if !out.iter().any(|(b, _)| *b == boxes) {
                    out.push((boxes, shape));
                }
            }
        }
        out
    })
}

/// `Shapes.findBits`
fn find_bits(min: f64, max: f64) -> i32 {
    if !(min < -EPSILON) && !(max > 1.0000001) {
        for bits in 0..=3 {
            let intervals = 1i32 << bits;
            let sh_min = min * intervals as f64;
            let sh_max = max * intervals as f64;
            let found_min = (sh_min - java::round(sh_min) as f64).abs() < EPSILON * intervals as f64;
            let found_max = (sh_max - java::round(sh_max) as f64).abs() < EPSILON * intervals as f64;
            if found_min && found_max {
                return bits;
            }
        }
        -1
    } else {
        -1
    }
}

/// A `VoxelShape` as seen after zero, one or two `VoxelShape.move` calls
/// (`ArrayVoxelShape` over `OffsetDoubleList`s). Cheap to copy; no allocation.
#[derive(Clone, Copy, Debug)]
pub struct MovedShape<'a> {
    pub shape: &'a VoxelShape,
    pre: [f64; 3],
    off: [f64; 3],
    layers: u8,
}

/// Kept as an alias for readability at call sites.
pub type ShapeView<'a> = MovedShape<'a>;

impl<'a> MovedShape<'a> {
    #[inline(always)]
    fn list(&self, axis: Axis) -> ListView<'a> {
        let a = axis.ordinal();
        ListView { coords: &self.shape.coords[a], pre: self.pre[a], off: self.off[a], layers: self.layers }
    }

    /// `VoxelShape.get(axis, i)`
    #[inline(always)]
    pub fn get(&self, axis: Axis, i: i32) -> f64 {
        let a = axis.ordinal();
        let c = self.shape.coords[a].get(i);
        match self.layers {
            0 => c,
            1 => c + self.off[a],
            _ => (c + self.pre[a]) + self.off[a],
        }
    }

    /// Number of grid points along `axis` (`getCoords(axis).size()`).
    #[inline(always)]
    pub fn coords_len(&self, axis: Axis) -> i32 {
        self.shape.coords[axis.ordinal()].size()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.shape.is_empty()
    }

    /// `this == Shapes.block()` (never true once moved).
    #[inline(always)]
    pub fn is_block(&self) -> bool {
        self.layers == 0 && self.shape.block
    }

    /// `VoxelShape.min(axis)`
    #[inline]
    pub fn min(&self, axis: Axis) -> f64 {
        let i = self.shape.shape.first_full(axis);
        if i >= self.shape.shape.size(axis) {
            f64::INFINITY
        } else {
            self.get(axis, i)
        }
    }

    /// `VoxelShape.max(axis)`
    #[inline]
    pub fn max(&self, axis: Axis) -> f64 {
        let i = self.shape.shape.last_full(axis);
        if i <= 0 {
            f64::NEG_INFINITY
        } else {
            self.get(axis, i)
        }
    }

    /// `VoxelShape.min(aAxis, b, c)`
    pub fn min_at(&self, a_axis: Axis, b: f64, c: f64) -> f64 {
        let b_axis = AxisCycle::Forward.cycle_axis(a_axis);
        let c_axis = AxisCycle::Backward.cycle_axis(a_axis);
        let bi = self.find_index(b_axis, b);
        let ci = self.find_index(c_axis, c);
        let i = self.shape.shape.first_full_at(a_axis, bi, ci);
        if i >= self.shape.shape.size(a_axis) {
            f64::INFINITY
        } else {
            self.get(a_axis, i)
        }
    }

    /// `VoxelShape.max(aAxis, b, c)`
    pub fn max_at(&self, a_axis: Axis, b: f64, c: f64) -> f64 {
        let b_axis = AxisCycle::Forward.cycle_axis(a_axis);
        let c_axis = AxisCycle::Backward.cycle_axis(a_axis);
        let bi = self.find_index(b_axis, b);
        let ci = self.find_index(c_axis, c);
        let i = self.shape.shape.last_full_at(a_axis, bi, ci);
        if i <= 0 {
            f64::NEG_INFINITY
        } else {
            self.get(a_axis, i)
        }
    }

    /// `VoxelShape.findIndex` / `CubeVoxelShape.findIndex`
    #[inline]
    pub fn find_index(&self, axis: Axis, coord: f64) -> i32 {
        if self.layers == 0 && self.shape.cube {
            let size = self.shape.shape.size(axis);
            mth::floor(mth::clamp(coord * size as f64, -1.0, size as f64))
        } else {
            let n = self.shape.shape.size(axis) + 1;
            mth::binary_search(0, n, |index| coord < self.get(axis, index)) - 1
        }
    }

    /// `VoxelShape.collide(axis, moving, distance)`
    #[inline]
    pub fn collide(&self, axis: Axis, moving: &AABB, distance: f64) -> f64 {
        self.collide_x(AxisCycle::between(axis, Axis::X), moving, distance)
    }

    /// `VoxelShape.collideX(transform, moving, distance)`
    pub fn collide_x(&self, transform: AxisCycle, moving: &AABB, mut distance: f64) -> f64 {
        if self.is_empty() {
            return distance;
        }
        if distance.abs() < EPSILON {
            return 0.0;
        }
        let inverse = transform.inverse();
        let a_axis = inverse.cycle_axis(Axis::X);
        let b_axis = inverse.cycle_axis(Axis::Y);
        let c_axis = inverse.cycle_axis(Axis::Z);
        let max_a = moving.max(a_axis);
        let min_a = moving.min(a_axis);
        let d = &self.shape.shape;
        let a_min = self.find_index(a_axis, min_a + EPSILON);
        let a_max = self.find_index(a_axis, max_a - EPSILON);
        let b_min = self.find_index(b_axis, moving.min(b_axis) + EPSILON).max(0);
        let b_max = d.size(b_axis).min(self.find_index(b_axis, moving.max(b_axis) - EPSILON) + 1);
        let c_min = self.find_index(c_axis, moving.min(c_axis) + EPSILON).max(0);
        let c_max = d.size(c_axis).min(self.find_index(c_axis, moving.max(c_axis) - EPSILON) + 1);
        let a_size = d.size(a_axis);
        if distance > 0.0 {
            let mut a = a_max + 1;
            while a < a_size {
                for b in b_min..b_max {
                    for c in c_min..c_max {
                        if d.is_full_wide_cycled(inverse, a, b, c) {
                            let new_distance = self.get(a_axis, a) - max_a;
                            if new_distance >= -EPSILON {
                                distance = java::min(distance, new_distance);
                            }
                            return distance;
                        }
                    }
                }
                a += 1;
            }
        } else if distance < 0.0 {
            let mut a = a_min - 1;
            while a >= 0 {
                for b in b_min..b_max {
                    for c in c_min..c_max {
                        if d.is_full_wide_cycled(inverse, a, b, c) {
                            let new_distance = self.get(a_axis, a + 1) - min_a;
                            if new_distance <= EPSILON {
                                distance = java::max(distance, new_distance);
                            }
                            return distance;
                        }
                    }
                }
                a -= 1;
            }
        }
        distance
    }

    /// `VoxelShape.toAabbs()` of the moved shape, without allocating.
    #[inline]
    pub fn for_each_aabb(&self, mut f: impl FnMut(AABB)) {
        for b in self.shape.aabbs().iter() {
            f(self.move_aabb(b));
        }
    }

    #[inline(always)]
    fn move_coord(&self, a: usize, c: f64) -> f64 {
        match self.layers {
            0 => c,
            1 => c + self.off[a],
            _ => (c + self.pre[a]) + self.off[a],
        }
    }

    #[inline(always)]
    fn move_aabb(&self, b: &AABB) -> AABB {
        AABB::new(
            self.move_coord(0, b.min_x),
            self.move_coord(1, b.min_y),
            self.move_coord(2, b.min_z),
            self.move_coord(0, b.max_x),
            self.move_coord(1, b.max_y),
            self.move_coord(2, b.max_z),
        )
    }

    /// `VoxelShape.clip(from, to, pos)`
    pub fn clip(&self, from: Vec3, to: Vec3, pos: BlockPos) -> Option<BlockHitResult> {
        if self.is_empty() {
            return None;
        }
        let diff = to.subtract(from);
        if diff.length_sqr() < EPSILON {
            return None;
        }
        let test_point = from.add_vec(diff.scale(0.001));
        if self.shape.shape.is_full_wide(
            self.find_index(Axis::X, test_point.x - pos.x as f64),
            self.find_index(Axis::Y, test_point.y - pos.y as f64),
            self.find_index(Axis::Z, test_point.z - pos.z as f64),
        ) {
            Some(BlockHitResult {
                location: test_point,
                direction: Direction::get_approximate_nearest(diff.x, diff.y, diff.z).opposite(),
                pos,
                inside: true,
            })
        } else {
            // AABB.clip(this.toAabbs(), from, to, pos)
            let moved: MovedShape<'a> = *self;
            let mut boxes_inline = [AABB::raw(0.0, 0.0, 0.0, 0.0, 0.0, 0.0); 16];
            let n = self.shape.aabbs().len();
            if n <= 16 {
                for (i, b) in self.shape.aabbs().iter().enumerate() {
                    boxes_inline[i] = moved.move_aabb(b);
                }
                AABB::clip_boxes(boxes_inline[..n].iter(), from, to, pos)
            } else {
                let v: Vec<AABB> = self.shape.aabbs().iter().map(|b| moved.move_aabb(b)).collect();
                AABB::clip_boxes(v.iter(), from, to, pos)
            }
            .map(|(location, direction)| BlockHitResult { location, direction, pos, inside: false })
        }
    }
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

/// `Shapes.joinUnoptimized(first, second, op)`
pub fn join_unoptimized(first: &VoxelShape, second: &VoxelShape, op: BooleanOp) -> VoxelShape {
    assert!(!op.apply(false, false));
    if std::ptr::eq(first, second) {
        return if op.apply(true, true) { first.clone() } else { VoxelShape::empty() };
    }
    let first_only_matters = op.apply(true, false);
    let second_only_matters = op.apply(false, true);
    if first.is_empty() {
        return if second_only_matters { second.clone() } else { VoxelShape::empty() };
    }
    if second.is_empty() {
        return if first_only_matters { first.clone() } else { VoxelShape::empty() };
    }
    let (fv, sv) = (first.view(), second.view());
    let (fx, sx) = (fv.list(Axis::X), sv.list(Axis::X));
    let (fy, sy) = (fv.list(Axis::Y), sv.list(Axis::Y));
    let (fz, sz) = (fv.list(Axis::Z), sv.list(Axis::Z));
    let x_merger = Merger::create(1, &fx, &sx, first_only_matters, second_only_matters);
    let y_merger = Merger::create(x_merger.size() - 1, &fy, &sy, first_only_matters, second_only_matters);
    let z_merger =
        Merger::create((x_merger.size() - 1).wrapping_mul(y_merger.size() - 1), &fz, &sz, first_only_matters, second_only_matters);
    let voxel_shape = DiscreteShape::join(&first.shape, &second.shape, &x_merger, &y_merger, &z_merger, op);
    let all_cube = matches!(x_merger, Merger::DiscreteCube { .. })
        && matches!(y_merger, Merger::DiscreteCube { .. })
        && matches!(z_merger, Merger::DiscreteCube { .. });
    let coords = [x_merger.get_list(&fx, &sx), y_merger.get_list(&fy, &sy), z_merger.get_list(&fz, &sz)];
    let mut out =
        VoxelShape { shape: voxel_shape, coords, cube: all_cube, block: false, empty_singleton: false, aabbs: Box::new([]), single: None };
    out.cache_aabbs();
    out
}

/// `Shapes.join(first, second, op)`
pub fn join(first: &VoxelShape, second: &VoxelShape, op: BooleanOp) -> VoxelShape {
    join_unoptimized(first, second, op).optimize()
}

/// `Shapes.or(first, second)`
pub fn or(first: &VoxelShape, second: &VoxelShape) -> VoxelShape {
    join(first, second, BooleanOp::Or)
}

/// `Shapes.joinIsNotEmpty(first, second, op)`. `same` models `first == second`.
pub fn join_is_not_empty(first: MovedShape<'_>, second: MovedShape<'_>, op: BooleanOp) -> bool {
    assert!(!op.apply(false, false));
    let first_empty = first.is_empty();
    let second_empty = second.is_empty();
    if !first_empty && !second_empty {
        if std::ptr::eq(first.shape, second.shape) && first.layers == 0 && second.layers == 0 {
            return op.apply(true, true);
        }
        let first_only_matters = op.apply(true, false);
        let second_only_matters = op.apply(false, true);
        for axis in Axis::VALUES {
            if first.max(axis) < second.min(axis) - EPSILON {
                return first_only_matters || second_only_matters;
            }
            if second.max(axis) < first.min(axis) - EPSILON {
                return first_only_matters || second_only_matters;
            }
        }
        let x_merger =
            Merger::create(1, &first.list(Axis::X), &second.list(Axis::X), first_only_matters, second_only_matters);
        let y_merger = Merger::create(
            x_merger.size() - 1,
            &first.list(Axis::Y),
            &second.list(Axis::Y),
            first_only_matters,
            second_only_matters,
        );
        let z_merger = Merger::create(
            (x_merger.size() - 1).wrapping_mul(y_merger.size() - 1),
            &first.list(Axis::Z),
            &second.list(Axis::Z),
            first_only_matters,
            second_only_matters,
        );
        let (fd, sd) = (&first.shape.shape, &second.shape.shape);
        !x_merger.for_merged_indexes(|x1, x2, _| {
            y_merger.for_merged_indexes(|y1, y2, _| {
                z_merger.for_merged_indexes(|z1, z2, _| !op.apply(fd.is_full_wide(x1, y1, z1), sd.is_full_wide(x2, y2, z2)))
            })
        })
    } else {
        op.apply(!first_empty, !second_empty)
    }
}

/// `Shapes.collide(axis, moving, shapes, distance)`
#[inline]
pub fn collide<'a>(axis: Axis, moving: &AABB, shapes: impl IntoIterator<Item = MovedShape<'a>>, mut distance: f64) -> f64 {
    for shape in shapes {
        if distance.abs() < EPSILON {
            return 0.0;
        }
        distance = shape.collide(axis, moving, distance);
    }
    distance
}

/// `WorldBorder.StaticBorderExtent` collision shape:
/// `Shapes.join(Shapes.INFINITY, Shapes.box(floor(minX), -inf, floor(minZ), ceil(maxX), +inf, ceil(maxZ)), ONLY_FIRST)`.
pub fn world_border_shape(min_x: f64, min_z: f64, max_x: f64, max_z: f64) -> VoxelShape {
    let infinity = VoxelShape::box_shape(
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::INFINITY,
        f64::INFINITY,
    );
    let inner =
        VoxelShape::box_shape(min_x.floor(), f64::NEG_INFINITY, min_z.floor(), max_x.ceil(), f64::INFINITY, max_z.ceil());
    join(&infinity, &inner, BooleanOp::OnlyFirst)
}

/// Structural dump used by tests: `(cube, sizes, coords per axis, bits in x,y,z order)`.
pub fn debug_structure(s: &VoxelShape) -> (bool, [i32; 3], [Vec<f64>; 3], Vec<bool>) {
    let (xs, ys, zs) = s.shape.sizes();
    let coords = [Axis::X, Axis::Y, Axis::Z].map(|a| (0..s.coords(a).size()).map(|i| s.coords(a).get(i)).collect::<Vec<_>>());
    let mut bits = Vec::new();
    for x in 0..xs {
        for y in 0..ys {
            for z in 0..zs {
                bits.push(s.shape.is_full(x, y, z));
            }
        }
    }
    (s.cube, [xs, ys, zs], coords, bits)
}
