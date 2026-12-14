//! fastutil `LongOpenHashSet` (open addressing, linear probing, `HashCommon.mix`), ported for its
//! iteration order: `LightEngine.blockNodesToCheck` is iterated in `runLightUpdates`, and the
//! order of `checkNode` calls is the order the propagation queues are filled in.

/// `HashCommon.mix(long)`
#[inline]
fn mix(x: i64) -> i64 {
    let h = x.wrapping_mul(0x9E3779B97F4A7C15u64 as i64);
    let h = h ^ ((h as u64) >> 32) as i64;
    h ^ ((h as u64) >> 16) as i64
}

/// `HashCommon.nextPowerOfTwo(long)`
fn next_power_of_two(x: i64) -> i64 {
    if x <= 1 {
        return 1;
    }
    1i64 << (64 - ((x - 1) as u64).leading_zeros())
}

/// `HashCommon.arraySize(expected, f)`
fn array_size(expected: i32, f: f32) -> i32 {
    let s = next_power_of_two((expected as f64 / f as f64).ceil() as i64).max(2);
    assert!(s <= 1 << 30, "too large ({expected} expected elements with load factor {f})");
    s as i32
}

/// `HashCommon.maxFill(n, f)`
fn max_fill(n: i32, f: f32) -> i32 {
    ((n as f64 * f as f64).ceil() as i32).min(n - 1)
}

pub struct LongOpenHashSet {
    /// `key[n]` is the null key's slot.
    key: Vec<i64>,
    mask: i32,
    contains_null: bool,
    n: i32,
    max_fill: i32,
    size: i32,
    f: f32,
}

impl LongOpenHashSet {
    /// `new LongOpenHashSet(expected, f)`
    pub fn new(expected: i32, f: f32) -> LongOpenHashSet {
        let n = array_size(expected, f);
        LongOpenHashSet { key: vec![0; n as usize + 1], mask: n - 1, contains_null: false, n, max_fill: max_fill(n, f), size: 0, f }
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn add(&mut self, k: i64) -> bool {
        if k == 0 {
            if self.contains_null {
                return false;
            }
            self.contains_null = true;
        } else {
            let mut pos = (mix(k) as i32 & self.mask) as usize;
            let mut curr = self.key[pos];
            if curr != 0 {
                if curr == k {
                    return false;
                }
                loop {
                    pos = ((pos as i32 + 1) & self.mask) as usize;
                    curr = self.key[pos];
                    if curr == 0 {
                        break;
                    }
                    if curr == k {
                        return false;
                    }
                }
            }
            self.key[pos] = k;
        }
        let s = self.size;
        self.size += 1;
        if s >= self.max_fill {
            self.rehash(array_size(self.size + 1, self.f));
        }
        true
    }

    fn rehash(&mut self, new_n: i32) {
        let mask = new_n - 1;
        let mut new_key = vec![0i64; new_n as usize + 1];
        let mut i = self.n as usize;
        let real_size = self.size - self.contains_null as i32;
        for _ in 0..real_size {
            loop {
                i -= 1;
                if self.key[i] != 0 {
                    break;
                }
            }
            let mut pos = (mix(self.key[i]) as i32 & mask) as usize;
            if new_key[pos] != 0 {
                loop {
                    pos = ((pos as i32 + 1) & mask) as usize;
                    if new_key[pos] == 0 {
                        break;
                    }
                }
            }
            new_key[pos] = self.key[i];
        }
        new_key[new_n as usize] = self.key[self.n as usize];
        self.n = new_n;
        self.mask = mask;
        self.max_fill = max_fill(new_n, self.f);
        self.key = new_key;
    }

    /// `clear()`
    pub fn clear(&mut self) {
        if self.size == 0 {
            return;
        }
        self.size = 0;
        self.contains_null = false;
        self.key.iter_mut().for_each(|k| *k = 0);
    }

    /// `trim(n)`
    pub fn trim(&mut self, n: i32) {
        let l = next_power_of_two((n as f64 / self.f as f64).ceil() as i64) as i32;
        if l >= self.n || self.size > max_fill(l, self.f) {
            return;
        }
        self.rehash(l);
    }

    /// The iteration order of `iterator()`: the null key first, then the table from the end.
    pub fn to_vec(&self) -> Vec<i64> {
        let mut out = Vec::with_capacity(self.size as usize);
        if self.contains_null {
            out.push(0);
        }
        for pos in (0..self.n as usize).rev() {
            if self.key[pos] != 0 {
                out.push(self.key[pos]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_from_the_end() {
        let mut s = LongOpenHashSet::new(512, 0.5);
        for k in [5i64, 0, 77, 1 << 40, -3] {
            assert!(s.add(k));
        }
        assert!(!s.add(77));
        let v = s.to_vec();
        assert_eq!(v[0], 0);
        assert_eq!(v.len(), 5);
        // grows past 512 and trims back
        for k in 1..2000i64 {
            s.add(k * 7919);
        }
        assert!(s.n > 1024);
        s.clear();
        s.trim(512);
        assert_eq!(s.n, 1024);
    }
}
