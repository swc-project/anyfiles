//! A small non-generic open-addressing map from `u64` keys to `u64` values.
//!
//! Sharing one concrete map across `anyfiles_image` avoids monomorphizing
//! `std::collections::HashMap` (`hashbrown` + SipHash) for every key/value pair.

/// An open-addressing map from `u64` keys (other than `u64::MAX`) to `u64`
/// values.
#[derive(Default)]
pub(crate) struct U64Map {
    entries: Vec<(u64, u64)>,
    len: usize,
    shift: u32,
}

impl U64Map {
    /// Sentinel key marking an unoccupied slot.
    pub(crate) const EMPTY: u64 = u64::MAX;

    pub(crate) const fn new() -> Self {
        Self {
            entries: Vec::new(),
            len: 0,
            shift: 64,
        }
    }

    #[inline(never)]
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        if capacity == 0 {
            return Self::new();
        }
        let size = capacity.saturating_mul(2).max(16).next_power_of_two();
        Self {
            entries: vec![(Self::EMPTY, 0); size],
            len: 0,
            shift: 64 - size.trailing_zeros(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn clear(&mut self) {
        self.entries.fill((Self::EMPTY, 0));
        self.len = 0;
    }

    #[inline]
    fn slot(key: u64, shift: u32) -> usize {
        (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> shift) as usize
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let new_len = if self.entries.is_empty() {
            16
        } else {
            self.entries.len() * 2
        };
        let new_shift = 64 - new_len.trailing_zeros();
        let mask = new_len - 1;
        let mut next = vec![(Self::EMPTY, 0); new_len];
        for &(k, v) in &self.entries {
            if k != Self::EMPTY {
                let mut i = Self::slot(k, new_shift);
                while next[i].0 != Self::EMPTY {
                    i = (i + 1) & mask;
                }
                next[i] = (k, v);
            }
        }
        self.entries = next;
        self.shift = new_shift;
    }

    #[inline(never)]
    fn find_slot(&self, key: u64) -> Option<usize> {
        if self.entries.is_empty() {
            return None;
        }
        let mask = self.entries.len() - 1;
        let mut i = Self::slot(key, self.shift);
        loop {
            let k = self.entries[i].0;
            if k == key {
                return Some(i);
            }
            if k == Self::EMPTY {
                return None;
            }
            i = (i + 1) & mask;
        }
    }

    pub(crate) fn get(&self, key: u64) -> Option<u64> {
        self.find_slot(key).map(|i| self.entries[i].1)
    }

    pub(crate) fn get_mut(&mut self, key: u64) -> Option<&mut u64> {
        let i = self.find_slot(key)?;
        Some(&mut self.entries[i].1)
    }

    /// Inserts `(key, value)` and returns the previous value if `key` was
    /// already present.
    #[inline(never)]
    pub(crate) fn insert(&mut self, key: u64, value: u64) -> Option<u64> {
        debug_assert_ne!(key, Self::EMPTY);
        if self.len * 2 >= self.entries.len() {
            self.grow();
        }
        let mask = self.entries.len() - 1;
        let mut i = Self::slot(key, self.shift);
        loop {
            let k = self.entries[i].0;
            if k == key {
                let old = self.entries[i].1;
                self.entries[i].1 = value;
                return Some(old);
            }
            if k == Self::EMPTY {
                self.entries[i] = (key, value);
                self.len += 1;
                return None;
            }
            i = (i + 1) & mask;
        }
    }

    /// Returns a mutable reference to the value of `key`, inserting `default`
    /// when `key` is absent.
    #[inline(never)]
    pub(crate) fn entry_or_insert(&mut self, key: u64, default: u64) -> &mut u64 {
        debug_assert_ne!(key, Self::EMPTY);
        if self.len * 2 >= self.entries.len() {
            self.grow();
        }
        let mask = self.entries.len() - 1;
        let mut i = Self::slot(key, self.shift);
        loop {
            let k = self.entries[i].0;
            if k == key {
                return &mut self.entries[i].1;
            }
            if k == Self::EMPTY {
                self.entries[i] = (key, default);
                self.len += 1;
                return &mut self.entries[i].1;
            }
            i = (i + 1) & mask;
        }
    }

    /// Iterates over all occupied `(key, value)` pairs.
    pub(crate) fn entries(&self) -> &[(u64, u64)] {
        &self.entries
    }
}
