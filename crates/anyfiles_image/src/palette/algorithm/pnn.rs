//! Pairwise nearest-neighbor color quantization using Ward's merge cost.
//! Each cluster owns the pairs with higher histogram keys. Ward's method
//! merges the least expensive pair first. The cost to a merged cluster is at
//! least the smaller of the costs to its two children. This lets us defer a
//! new search until the heap selects a pair whose endpoints have changed.

use super::exact::{KeyMap, rgba_key};
use super::{BuildInput, PnnBins, PnnOptions};
use crate::palette::color::{Color, PaletteColor};

fn histogram_key(color: Color, bins: PnnBins, alpha: bool) -> usize {
    let [r, g, b, a] = color.to_rgba().map(usize::from);
    if alpha {
        (a >> 4) << 12 | (b >> 4) << 8 | (g >> 4) << 4 | (r >> 4)
    } else {
        match bins {
            // The gifenc RGB565 option groups the top five bits of each
            // channel. Compact keys preserve its palette order.
            PnnBins::Rgb565 => (r >> 3) << 10 | (g >> 3) << 5 | (b >> 3),
            PnnBins::Rgb444 => (r >> 4) << 8 | (g >> 4) << 4 | (b >> 4),
        }
    }
}

#[derive(Clone, Default)]
struct Bin {
    sum: [u64; 4],
    count: u64,
}

#[derive(Clone, Copy)]
struct Cluster {
    center: [f64; 4],
    weight: f64,
    population: u64,
}

fn histogram(input: &BuildInput<'_>, options: &PnnOptions) -> Vec<Cluster> {
    let size = match (input.alpha, options.bins) {
        (true, _) => 65536,
        (false, PnnBins::Rgb565) => 32768,
        (false, PnnBins::Rgb444) => 4096,
    };
    let mut bins = vec![Bin::default(); size];
    for &color in input.images.iter().flat_map(|image| &image.pixels) {
        let bin = &mut bins[histogram_key(color, options.bins, input.alpha)];
        bin.count += 1;
        for (sum, channel) in bin.sum.iter_mut().zip(color.to_rgba()) {
            *sum += u64::from(channel);
        }
    }
    let occupied = bins.iter().filter(|bin| bin.count != 0).count();
    let sqrt = options.sqrt && f64::from(input.colors).powi(2) / occupied as f64 >= 0.022;
    bins.into_iter()
        .filter(|bin| bin.count != 0)
        .map(|bin| {
            let count = bin.count as f64;
            Cluster {
                center: bin.sum.map(|sum| sum as f64 * count.recip()),
                weight: if sqrt { count.sqrt() } else { count },
                population: bin.count,
            }
        })
        .collect()
}

impl Cluster {
    // Alpha contributes to the output centroid. Only RGB contributes to the
    // Ward cost. Weight each squared channel before summing to preserve ties.
    fn cost(self, other: Self, factor: f64) -> f64 {
        let [r, g, b, _] = std::array::from_fn(|i| self.center[i] - other.center[i]);
        factor * (r * r) + factor * (g * g) + factor * (b * b)
    }

    fn absorb(&mut self, other: Self) {
        let weight = self.weight + other.weight;
        let scale = weight.recip();
        for (channel, value) in self.center.iter_mut().zip(other.center) {
            *channel = (*channel * self.weight + value * other.weight) * scale;
        }
        self.weight = weight;
        self.population += other.population;
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    partner: usize,
    cost: f64,
    // Populations increase at each merge. Zero marks a removed cluster.
    populations: [u64; 2],
}

// The leaves cover consecutive runs of histogram keys. A bounding box lets
// the search skip a whole run when all its RGB centers are too far away.
const LEAF_SIZE: usize = 16;

#[derive(Clone, Copy)]
struct Bounds {
    low: [f64; 3],
    high: [f64; 3],
}

impl Bounds {
    const EMPTY: Self = Self {
        low: [f64::INFINITY; 3],
        high: [f64::NEG_INFINITY; 3],
    };

    fn union(self, other: Self) -> Self {
        Self {
            low: std::array::from_fn(|i| self.low[i].min(other.low[i])),
            high: std::array::from_fn(|i| self.high[i].max(other.high[i])),
        }
    }

    fn leaf(clusters: &[Cluster]) -> Self {
        let mut bounds = Self::EMPTY;
        for cluster in clusters.iter().filter(|c| c.population != 0) {
            let point = [cluster.center[0], cluster.center[1], cluster.center[2]];
            bounds = bounds.union(Self {
                low: point,
                high: point,
            });
        }
        bounds
    }

    fn distance_squared(self, point: [f64; 4]) -> f64 {
        let [dr, dg, db] = std::array::from_fn(|i| {
            (self.low[i] - point[i])
                .max(point[i] - self.high[i])
                .max(0.0)
        });
        dr * dr + dg * dg + db * db
    }
}

struct SearchTree {
    bounds: Vec<Bounds>,
    leaves: usize,
}

impl SearchTree {
    fn new(clusters: &[Cluster]) -> Self {
        let leaves = clusters.len().div_ceil(LEAF_SIZE).next_power_of_two();
        let mut bounds = vec![Bounds::EMPTY; 2 * leaves];
        for (index, chunk) in clusters.chunks(LEAF_SIZE).enumerate() {
            bounds[leaves + index] = Bounds::leaf(chunk);
        }
        for node in (1..leaves).rev() {
            bounds[node] = bounds[node * 2].union(bounds[node * 2 + 1]);
        }
        Self { bounds, leaves }
    }

    fn refresh(&mut self, clusters: &[Cluster], index: usize) {
        let leaf = index / LEAF_SIZE;
        let start = leaf * LEAF_SIZE;
        let mut node = self.leaves + leaf;
        self.bounds[node] = Bounds::leaf(&clusters[start..(start + LEAF_SIZE).min(clusters.len())]);
        while node > 1 {
            node /= 2;
            self.bounds[node] = self.bounds[node * 2].union(self.bounds[node * 2 + 1]);
        }
    }

    fn nearest(&self, clusters: &[Cluster], index: usize) -> Candidate {
        let source = clusters[index];
        let mut best = Candidate {
            partner: index,
            cost: f64::INFINITY,
            populations: [source.population; 2],
        };
        // Every weight is at least one, so w / (w + 1) bounds the Ward
        // factor from below. Allow for rounding in the distance bound.
        let min_factor = source.weight / (source.weight + 1.0) * (1.0 - 8.0 * f64::EPSILON);
        let mut radius_squared = f64::INFINITY;
        // In-order traversal preserves the first partner at an equal cost.
        // Start at the source leaf. After each subtree, ascend to the first
        // ancestor that has an unvisited right sibling.
        let mut node = self.leaves + index / LEAF_SIZE;
        loop {
            if self.bounds[node].distance_squared(source.center) < radius_squared {
                if node < self.leaves {
                    node *= 2;
                    continue;
                }
                let start = (node - self.leaves) * LEAF_SIZE;
                let end = (start + LEAF_SIZE).min(clusters.len());
                let first = (index + 1).max(start);
                for (partner, &other) in clusters[..end].iter().enumerate().skip(first) {
                    if other.population != 0 {
                        // gifenc skips this pair when its weight factor alone reaches
                        // the current best cost, even for coincident RGB centers.
                        let factor = source.weight * other.weight / (source.weight + other.weight);
                        if factor >= best.cost {
                            continue;
                        }
                        let cost = source.cost(other, factor);
                        if cost < best.cost {
                            best = Candidate {
                                partner,
                                cost,
                                populations: [source.population, other.population],
                            };
                            radius_squared = cost / min_factor;
                        }
                    }
                }
            }
            while node & 1 == 1 {
                node /= 2;
            }
            if node == 0 {
                break;
            }
            node += 1;
        }
        best
    }
}

// Equal costs keep their insertion position on the way up. On the way down
// the left child wins a tie. This ordering is visible in symmetric palettes.
fn reduce(clusters: &mut [Cluster], target: usize) {
    let mut tree = SearchTree::new(clusters);
    let mut candidates = Vec::with_capacity(clusters.len());
    let mut heap = Vec::with_capacity(clusters.len());
    for index in 0..clusters.len() {
        candidates.push(tree.nearest(clusters, index));
        heap.push(index);
        let mut pos = heap.len() - 1;
        while pos > 0 {
            let parent = (pos - 1) / 2;
            if candidates[heap[parent]].cost <= candidates[index].cost {
                break;
            }
            heap.swap(pos, parent);
            pos = parent;
        }
    }

    let mut remaining = clusters.len();
    while remaining > target {
        let index = heap[0];
        let candidate = candidates[index];
        let other = clusters[candidate.partner];
        if clusters[index].population == 0 {
            heap.swap_remove(0);
        } else if candidate.populations != [clusters[index].population, other.population] {
            candidates[index] = tree.nearest(clusters, index);
        } else {
            clusters[index].absorb(other);
            clusters[candidate.partner].population = 0;
            tree.refresh(clusters, index);
            if index / LEAF_SIZE != candidate.partner / LEAF_SIZE {
                tree.refresh(clusters, candidate.partner);
            }
            remaining -= 1;
            continue;
        }

        let mut pos = 0;
        while 2 * pos + 1 < heap.len() {
            let mut child = 2 * pos + 1;
            if child + 1 < heap.len()
                && candidates[heap[child + 1]].cost < candidates[heap[child]].cost
            {
                child += 1;
            }
            if candidates[heap[pos]].cost <= candidates[heap[child]].cost {
                break;
            }
            heap.swap(pos, child);
            pos = child;
        }
    }
}

fn round_clamp(value: f64) -> u8 {
    value.round() as u8
}

pub(crate) fn build(
    input: &BuildInput<'_>,
    options: &PnnOptions,
) -> Result<Vec<PaletteColor>, crate::error::ImageError> {
    let mut clusters = histogram(input, options);
    if clusters.len() > input.colors as usize {
        reduce(&mut clusters, input.colors as usize);
    }
    let mut palette: Vec<PaletteColor> = Vec::new();
    let mut positions = KeyMap::<u32, u32>::default();
    for cluster in clusters.into_iter().filter(|c| c.population != 0) {
        let mut color = Color::from_rgba(cluster.center.map(round_clamp));
        if input.alpha {
            if let Some(threshold) = options.one_bit_alpha {
                color.a = if color.a <= threshold { 0 } else { 255 };
            }
            if color.a <= options.clear_alpha_threshold {
                let gray = options.clear_alpha_color;
                color = Color::new(gray, gray, gray, 0);
            }
        } else {
            color.a = 255;
        }
        let position = positions.entry(rgba_key(color)).or_insert_with(|| {
            palette.push(PaletteColor::new(color, 0));
            (palette.len() - 1) as u32
        });
        palette[*position as usize].population += cluster.population;
    }
    Ok(palette)
}

#[cfg(test)]
mod tests;
