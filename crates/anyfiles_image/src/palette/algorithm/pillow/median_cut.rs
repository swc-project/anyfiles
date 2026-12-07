// Port of Pillow 13.0.0 src/libImaging/Quant.c `quantize` and QuantHeap.c (MIT-CMU,
// Copyright (c) 1998 Toby J Sargeant, Copyright (c) 1998-2004 Secret Labs AB).

//! Pillow's median cut.
//!
//! Pillow hashes the pixels, shifting the channels right by one more bit
//! each time the table has more than 65536 entries. It makes three lists of
//! the entries in the order of the table, sorts each one by one channel with
//! its merge sort, and splits the box with the most pixels until it has the
//! number of colors. The palette is the rounded mean of each box. Each pixel
//! then goes to the nearest color, searched from the color of its box.

use super::hash::{MIN_LENGTH, pixel_hash, resize};
use super::kmeans::Searcher;
use crate::map::U64Map;
use crate::palette::algorithm::exact::{Distinct, rgb_key};
use crate::palette::color::Color;

/// `MAX_HASH_ENTRIES`.
const MAX_HASH_ENTRIES: usize = 65536;

/// An entry of the pixel hash: the channels shifted by the scale, and the
/// number of pixels.
struct Entry {
    channels: [u8; 3],
    count: u64,
}

/// Returns the channels of a color shifted right by `scale`.
fn scaled(color: Color, scale: u32) -> [u8; 3] {
    [color.r, color.g, color.b].map(|v| v.checked_shr(scale).unwrap_or(0))
}

/// Returns the key of shifted channels.
fn key(channels: [u8; 3]) -> u32 {
    rgb_key(Color::rgb(channels[0], channels[1], channels[2]))
}

/// `create_pixel_hash` and `hashtable_foreach(hash_to_list)`: returns the
/// scale, the entries in the order of the list that `hash_to_list` builds,
/// and the entry of each key.
fn pixel_hash_entries(distinct: &Distinct) -> (u32, Vec<Entry>, U64Map) {
    // A new pixel adds an entry only when it is the first of its r, g, b
    // value, so the distinct colors in first-seen order give the history
    // of the table.
    let mut scale = 0;
    let mut length = MIN_LENGTH;
    let mut keys = U64Map::new();
    for &color in &distinct.colors {
        if keys
            .insert(u64::from(key(scaled(color, scale))), 0)
            .is_none()
        {
            let count = u32::try_from(keys.len()).unwrap_or(u32::MAX);
            length = resize(length, count);
        }
        while keys.len() > MAX_HASH_ENTRIES {
            // `hashtable_rehash_compute` keeps the length.
            scale += 1;
            let mut next = U64Map::with_capacity(keys.len());
            for &(k, _) in keys.entries() {
                if k != U64Map::EMPTY {
                    let [_, r, g, b] = (k as u32).to_be_bytes();
                    next.insert(u64::from(key([r >> 1, g >> 1, b >> 1])), 0);
                }
            }
            keys = next;
        }
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(keys.len());
    let mut index_of = U64Map::new();
    for (&color, &count) in distinct.colors.iter().zip(&distinct.counts) {
        let channels = scaled(color, scale);
        let next = u32::try_from(entries.len()).unwrap_or(u32::MAX);
        let index = *index_of.entry_or_insert(u64::from(key(channels)), u64::from(next)) as u32;
        if index == next {
            entries.push(Entry { channels, count: 0 });
        }
        if let Some(entry) = entries.get_mut(index as usize) {
            entry.count += count;
        }
    }
    // The table iterates by bucket, then by the chain, which is sorted by
    // the full hash (`pixel_cmp`). `hash_to_list` puts each entry at the
    // front of the list, so the list is in the reverse order.
    let mut order: Vec<(u64, u32)> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let [r, g, b] = entry.channels;
            let h = pixel_hash(r, g, b);
            let sort_key = (u64::from(!(h % length)) << 32) | u64::from(!h);
            (sort_key, i as u32)
        })
        .collect();
    order.sort_unstable();
    let mut sorted: Vec<Entry> = Vec::with_capacity(entries.len());
    let mut taken: Vec<Option<Entry>> = entries.into_iter().map(Some).collect();
    for &(_, i) in &order {
        if let Some(entry) = taken.get_mut(i as usize).and_then(Option::take) {
            sorted.push(entry);
        }
    }
    let mut index_of = U64Map::with_capacity(sorted.len());
    for (i, entry) in sorted.iter().enumerate() {
        index_of.insert(u64::from(key(entry.channels)), i as u64);
    }
    (scale, sorted, index_of)
}

/// `mergesort_pixels`: sorts by `entries[entry].channels[axis]`, largest first.
/// The first half has `ceil(n / 2)` entries, and on a tie the entry of the
/// second half comes first.
#[inline(never)]
fn merge_sort(list: &[u32], entries: &[Entry], axis: usize) -> Vec<u32> {
    if list.len() <= 1 {
        return list.to_vec();
    }
    let (first, second) = list.split_at(list.len().div_ceil(2));
    let a = merge_sort(first, entries, axis);
    let b = merge_sort(second, entries, axis);
    let mut result = Vec::with_capacity(list.len());
    let (mut i, mut j) = (0, 0);
    let val = |entry: u32| -> u8 {
        entries
            .get(entry as usize)
            .and_then(|e| e.channels.get(axis))
            .copied()
            .unwrap_or(0)
    };
    while let (Some(&x), Some(&y)) = (a.get(i), b.get(j)) {
        if val(x) > val(y) {
            result.push(x);
            i += 1;
        } else {
            result.push(y);
            j += 1;
        }
    }
    result.extend_from_slice(a.get(i..).unwrap_or(&[]));
    result.extend_from_slice(b.get(j..).unwrap_or(&[]));
    result
}

/// A box of the median cut: the entries sorted by each channel, largest
/// first.
struct BoxNode {
    lists: [Vec<u32>; 3],
    children: Option<(usize, usize)>,
    volume: Option<i64>,
    pixel_count: u64,
}

/// The median cut.
struct Cut<'a> {
    entries: &'a [Entry],
    nodes: Vec<BoxNode>,
    /// `flag` of each entry: true for the right box.
    right: Vec<bool>,
}

impl Cut<'_> {
    fn value(&self, entry: u32, axis: usize) -> u8 {
        self.entries
            .get(entry as usize)
            .and_then(|e| e.channels.get(axis))
            .copied()
            .unwrap_or(0)
    }

    fn count(&self, entry: u32) -> u64 {
        self.entries.get(entry as usize).map_or(0, |e| e.count)
    }

    /// The largest and the smallest value of each channel.
    fn ranges(&self, node: usize) -> Option<[(u8, u8); 3]> {
        let lists = &self.nodes.get(node)?.lists;
        let mut result = [(0, 0); 3];
        for (axis, (list, range)) in lists.iter().zip(&mut result).enumerate() {
            *range = (
                self.value(*list.first()?, axis),
                self.value(*list.last()?, axis),
            );
        }
        Some(result)
    }

    /// `compute_box_volume`.
    fn volume(&mut self, node: usize) -> i64 {
        if let Some(volume) = self.nodes.get(node).and_then(|n| n.volume) {
            return volume;
        }
        let volume = self.ranges(node).map_or(0, |ranges| {
            ranges
                .iter()
                .map(|&(high, low)| i64::from(high) - i64::from(low) + 1)
                .product()
        });
        if let Some(n) = self.nodes.get_mut(node) {
            n.volume = Some(volume);
        }
        volume
    }

    /// `box_heap_cmp`.
    fn compare(&self, a: usize, b: usize) -> i64 {
        let count = |i: usize| self.nodes.get(i).map_or(0, |n| n.pixel_count as i64);
        count(a) - count(b)
    }

    /// `split` and `splitlists`. Returns false when the box has no entries.
    fn split(&mut self, node: usize) -> bool {
        let Some(ranges) = self.ranges(node) else {
            return false;
        };
        let f = [
            (i64::from(ranges[0].0) - i64::from(ranges[0].1)) * 77,
            (i64::from(ranges[1].0) - i64::from(ranges[1].1)) * 150,
            (i64::from(ranges[2].0) - i64::from(ranges[2].1)) * 29,
        ];
        let mut axis = 0;
        for i in 1..3 {
            if f[axis] < f[i] {
                axis = i;
            }
        }
        let Some(current) = self.nodes.get_mut(node) else {
            return false;
        };
        let lists = std::mem::take(&mut current.lists);
        let pixel_count = current.pixel_count;
        let list = &lists[axis];

        let mut counts = [0_u64; 2];
        let mut left = 0_u64;
        let mut position = 0;
        while let Some(&entry) = list.get(position) {
            let count = self.count(entry);
            left += count;
            counts[0] += count;
            set(&mut self.right, entry, false);
            position += 1;
            if left * 2 > pixel_count {
                break;
            }
        }
        if position < list.len() {
            let split_value = list
                .get(position.wrapping_sub(1))
                .map_or(0, |&e| self.value(e, axis));
            while let Some(&entry) = list.get(position) {
                if self.value(entry, axis) != split_value {
                    break;
                }
                set(&mut self.right, entry, false);
                counts[0] += self.count(entry);
                position += 1;
            }
        }
        let mut right_entries = 0;
        for &entry in list.get(position..).unwrap_or(&[]) {
            set(&mut self.right, entry, true);
            right_entries += 1;
            counts[1] += self.count(entry);
        }
        if right_entries == 0 {
            let split_value = list.last().map_or(0, |&e| self.value(e, axis));
            for &entry in list.iter().rev() {
                if self.value(entry, axis) != split_value {
                    break;
                }
                set(&mut self.right, entry, true);
                counts[0] = counts[0].wrapping_sub(self.count(entry));
                counts[1] += self.count(entry);
            }
        }

        let mut children = [
            [Vec::new(), Vec::new(), Vec::new()],
            [Vec::new(), Vec::new(), Vec::new()],
        ];
        for (i, list) in lists.iter().enumerate() {
            for &entry in list {
                let side = usize::from(self.right.get(entry as usize).copied().unwrap_or(false));
                children[side][i].push(entry);
            }
        }
        let [left_lists, right_lists] = children;
        let left = self.nodes.len();
        self.nodes.push(BoxNode {
            lists: left_lists,
            children: None,
            volume: None,
            pixel_count: counts[0],
        });
        self.nodes.push(BoxNode {
            lists: right_lists,
            children: None,
            volume: None,
            pixel_count: counts[1],
        });
        if let Some(current) = self.nodes.get_mut(node) {
            current.children = Some((left, left + 1));
        }
        true
    }
}

fn set(flags: &mut [bool], entry: u32, value: bool) {
    if let Some(flag) = flags.get_mut(entry as usize) {
        *flag = value;
    }
}

/// `ImagingQuantHeap`: a max-heap of boxes by pixel count, 1-based.
struct Heap {
    heap: Vec<usize>,
}

impl Heap {
    /// `ImagingQuantHeapAdd`.
    fn add(&mut self, cut: &Cut<'_>, value: usize) {
        self.heap.push(value);
        let mut k = self.heap.len() - 1;
        while k != 1 {
            let parent = self.heap.get(k / 2).copied().unwrap_or(0);
            if cut.compare(value, parent) <= 0 {
                break;
            }
            if let Some(slot) = self.heap.get_mut(k) {
                *slot = parent;
            }
            k >>= 1;
        }
        if let Some(slot) = self.heap.get_mut(k) {
            *slot = value;
        }
    }

    /// `ImagingQuantHeapRemove`.
    fn remove(&mut self, cut: &Cut<'_>) -> Option<usize> {
        if self.heap.len() <= 1 {
            return None;
        }
        let result = self.heap.get(1).copied()?;
        let value = self.heap.pop()?;
        let count = self.heap.len() - 1;
        let mut k = 1;
        while k * 2 <= count {
            let mut l = k * 2;
            let at = |i: usize| self.heap.get(i).copied().unwrap_or(0);
            if l < count && cut.compare(at(l), at(l + 1)) < 0 {
                l += 1;
            }
            if cut.compare(value, at(l)) > 0 {
                break;
            }
            let child = at(l);
            if let Some(slot) = self.heap.get_mut(k) {
                *slot = child;
            }
            k = l;
        }
        if let Some(slot) = self.heap.get_mut(k) {
            *slot = value;
        }
        Some(result)
    }
}

/// Runs Pillow's median cut on `distinct`, the distinct colors of
/// `n_pixels` pixels. Returns the palette (with alpha 255) and the palette
/// index of each distinct color.
pub(super) fn median_cut(
    distinct: &Distinct,
    n_pixels: u64,
    colors: u32,
) -> (Vec<Color>, Vec<u32>) {
    let (scale, entries, index_of) = pixel_hash_entries(distinct);
    let initial: Vec<u32> = (0..entries.len()).map(|i| i as u32).collect();
    let lists = [0, 1, 2].map(|axis| merge_sort(&initial, &entries, axis));
    let mut cut = Cut {
        entries: &entries,
        nodes: vec![BoxNode {
            lists,
            children: None,
            volume: None,
            pixel_count: n_pixels,
        }],
        right: vec![false; entries.len()],
    };

    // `median_cut`.
    let mut heap = Heap { heap: vec![0] };
    heap.add(&cut, 0);
    'cut: for _ in 1..colors {
        let node = loop {
            let Some(node) = heap.remove(&cut) else {
                break 'cut;
            };
            if cut.volume(node) != 1 {
                break node;
            }
        };
        if !cut.split(node) {
            continue;
        }
        if let Some((left, right)) = cut.nodes.get(node).and_then(|n| n.children) {
            heap.add(&cut, left);
            heap.add(&cut, right);
        }
    }

    // `annotate_hash_table`: number the leaves with entries, left first.
    let mut box_of_entry = vec![0_u32; entries.len()];
    let mut boxes = 0_u32;
    let mut stack = vec![0_usize];
    while let Some(node) = stack.pop() {
        let Some(n) = cut.nodes.get(node) else {
            continue;
        };
        if let Some((left, right)) = n.children {
            stack.push(right);
            stack.push(left);
        } else if !n.lists[0].is_empty() {
            for &entry in &n.lists[0] {
                if let Some(slot) = box_of_entry.get_mut(entry as usize) {
                    *slot = boxes;
                }
            }
            boxes += 1;
        }
    }

    // `compute_palette_from_median_cut`.
    let box_of_color: Vec<u32> = distinct
        .colors
        .iter()
        .map(|&color| {
            index_of
                .get(u64::from(key(scaled(color, scale))))
                .and_then(|entry| box_of_entry.get(entry as usize))
                .copied()
                .unwrap_or(0)
        })
        .collect();
    let mut sums = vec![[0_u64; 4]; boxes as usize];
    for ((&color, &count), &b) in distinct
        .colors
        .iter()
        .zip(&distinct.counts)
        .zip(&box_of_color)
    {
        if let Some(sum) = sums.get_mut(b as usize) {
            sum[0] += u64::from(color.r) * count;
            sum[1] += u64::from(color.g) * count;
            sum[2] += u64::from(color.b) * count;
            sum[3] += count;
        }
    }
    let palette: Vec<Color> = sums
        .iter()
        .map(|&[r, g, b, count]| {
            let mean = |sum: u64| (0.5 + sum as f64 / count as f64) as u8;
            Color::rgb(mean(r), mean(g), mean(b))
        })
        .collect();

    // `map_image_pixels_from_median_box`.
    let searcher = Searcher::new(&palette);
    let mapping = distinct
        .colors
        .iter()
        .zip(&box_of_color)
        .map(|(&color, &b)| searcher.search(&palette, color, b))
        .collect();
    (palette, mapping)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_sort_puts_the_second_half_first_on_ties() {
        let entries: Vec<Entry> = [5_u8, 3, 5, 3, 9]
            .into_iter()
            .map(|v| Entry {
                channels: [v, 0, 0],
                count: 1,
            })
            .collect();
        assert_eq!(merge_sort(&[0, 1, 2, 3, 4], &entries, 0), [4, 2, 0, 3, 1]);
        assert_eq!(merge_sort(&[0, 2], &entries, 0), [2, 0]);
        assert_eq!(merge_sort(&[], &entries, 0), Vec::<u32>::new());
    }
}
