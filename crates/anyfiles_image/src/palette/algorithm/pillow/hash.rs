// Port of Pillow 13.0.0 src/libImaging/QuantHash.c and the pixel hash of Quant.c (MIT-CMU,
// Copyright (c) 1998 Toby J Sargeant, Copyright (c) 1998-2004 Secret Labs AB).

//! The iteration order of the hash tables of Pillow's quantizer.
//!
//! Pillow's hash table keeps each chain sorted by its compare function, so
//! its iteration order depends only on its keys and its length: by
//! `hash % length`, then by the compare function. The length depends on the
//! history of insertions, which [`resize`] reproduces.

/// The first length of a table.
pub(super) const MIN_LENGTH: u32 = 11;

/// `PIXEL_HASH(r, g, b)`. It is injective for 8-bit channels.
pub(super) const fn pixel_hash(r: u8, g: u8, b: u8) -> u32 {
    (r as u32).wrapping_mul(463)
        ^ ((g as u32) << 8).wrapping_mul(10069)
        ^ ((b as u32) << 16).wrapping_mul(64997)
}

/// `_findPrime`. Its test for divisors never matches (`!start % t` is
/// `0 % t`), so it returns the first value from `start` in the direction
/// whose low 4 bits are 1, 3, 7, 9, 11, or 13.
fn find_prime(mut start: u32, up: bool) -> u32 {
    const UNIT: [bool; 16] = [
        false, true, false, true, false, false, false, true, false, true, false, true, false, true,
        false, false,
    ];
    while start > 1 {
        if UNIT[(start & 0x0f) as usize] {
            break;
        }
        start = if up {
            start.wrapping_add(1)
        } else {
            start.wrapping_sub(1)
        };
    }
    start
}

/// `_hashtable_resize`: returns the length of a table of length `length`
/// after an insertion that made its count `count`.
pub(super) fn resize(length: u32, count: u32) -> u32 {
    let new = if count.wrapping_mul(3) < length {
        find_prime((length / 2).wrapping_sub(1), false)
    } else if length.wrapping_mul(3) < count {
        find_prime(length.wrapping_mul(2).wrapping_add(1), true)
    } else {
        length
    };
    if new < MIN_LENGTH { length } else { new }
}

/// Returns the length of a table after `count` insertions of new keys and
/// no other change, as the table of unique pixels of the maximum coverage
/// quantizer.
pub(super) fn length_after(count: usize) -> u32 {
    let mut length = MIN_LENGTH;
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    for n in 1..=count {
        length = resize(length, n);
    }
    length
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_prime_matches_pillow() {
        assert_eq!(find_prime(23, true), 23);
        assert_eq!(find_prime(24, true), 25);
        assert_eq!(find_prime(4, false), 3);
        assert_eq!(find_prime(0, true), 0);
    }

    #[test]
    fn tables_grow_and_do_not_shrink_below_the_minimum() {
        assert_eq!(resize(11, 1), 11);
        assert_eq!(resize(11, 34), 23);
        assert_eq!(length_after(0), 11);
        assert_eq!(length_after(33), 11);
        assert_eq!(length_after(34), 23);
    }
}
