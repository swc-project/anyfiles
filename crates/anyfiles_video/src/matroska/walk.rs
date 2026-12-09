//! A forward walk over the level-1 elements of a Segment from an offset:
//! it enters each Cluster and gives its blocks, with only the element
//! headers and the block headers read, and gives the other level-1
//! elements to the caller. Clusters and Segments of unknown size end at the
//! next level-1 element or at the end of the input.

use std::io;

use super::blocks::{BlockHeader, max_lace_header, parse_block_header};
use super::ebml::{self, Header, children, id, read_header, uint};
use crate::input::Input;

/// The largest BlockGroup that the walk reads at once. The walk reads only
/// the element headers of a larger one.
const MAX_GROUP: u64 = 1 << 20;

/// A block of a Cluster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub(super) header: BlockHeader,
    /// The `Timestamp` of the Cluster, or `None` before it.
    pub(super) cluster_timestamp: Option<u64>,
    /// The offset of the SimpleBlock or BlockGroup element.
    pub(super) offset: u64,
    /// The size of the SimpleBlock or BlockGroup element with its header.
    pub(super) total: u64,
    /// The offset of the block data after the block header.
    pub(super) data_offset: u64,
    /// The size of the block data after the block header.
    pub(super) data_size: u64,
    /// `BlockDuration` of a BlockGroup.
    pub(super) duration: Option<u64>,
    /// A SimpleBlock with the key frame flag, or a BlockGroup without a
    /// ReferenceBlock.
    pub(super) keyframe: bool,
    /// The `BlockAddID` and `BlockAdditional` of each BlockMore.
    pub(super) additions: Vec<(u64, Vec<u8>)>,
    /// The block data after the block header, when the walk read it: the
    /// data of a small BlockGroup.
    pub(super) payload: Option<Vec<u8>>,
    /// The block is in a BlockGroup whose later children the walk read
    /// through their headers: a forward-only input may no longer have its
    /// data.
    pub(super) behind: bool,
    /// The first bytes of the data of a laced block that is `behind`, read
    /// before the later children: enough for the lacing header.
    pub(super) lace_head: Option<Vec<u8>>,
}

/// What the walk gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Item {
    /// A block.
    Block(Block),
    /// A level-1 element that is not a Cluster. The walk continues after
    /// it.
    Element { offset: u64, header: Header },
}

#[derive(Clone, Copy, Debug)]
struct Cluster {
    /// The end of the Cluster data, or `None` for an unknown size.
    end: Option<u64>,
    timestamp: Option<u64>,
}

/// The walk.
#[derive(Clone, Debug)]
pub(super) struct Walk {
    pos: u64,
    segment_end: Option<u64>,
    cluster: Option<Cluster>,
    done: bool,
    /// An element ends after the end of the input.
    pub(super) truncated: bool,
}

impl Walk {
    /// Starts a walk at `pos`, a level-1 element of a Segment whose data
    /// ends at `segment_end` (`None` for an unknown size).
    pub(super) fn new(pos: u64, segment_end: Option<u64>) -> Self {
        Self {
            pos,
            segment_end,
            cluster: None,
            done: false,
            truncated: false,
        }
    }

    /// The position of the next element.
    pub(super) fn position(&self) -> u64 {
        self.pos
    }

    /// Ends the walk. When `end` is known and not reached, the input is
    /// cut.
    fn finish(&mut self, end: Option<u64>) -> Option<Item> {
        if end.is_some_and(|end| self.pos < end) {
            self.truncated = true;
        }
        self.done = true;
        None
    }

    /// Returns `true` when an element that ends at `end` goes past the end
    /// of the input.
    fn past_end(&mut self, input: &Input<'_>, end: u64) -> bool {
        if input.size().is_some_and(|size| end > size) {
            self.truncated = true;
            true
        } else {
            false
        }
    }

    /// Returns the next block or level-1 element, or `None` at the end of
    /// the Segment or of the input.
    pub(super) fn next(&mut self, input: &mut Input<'_>) -> io::Result<Option<Item>> {
        while !self.done {
            if let Some(cluster) = self.cluster {
                if let Some(item) = self.cluster_child(input, cluster)? {
                    return Ok(Some(item));
                }
                continue;
            }
            if self.segment_end.is_some_and(|end| self.pos >= end)
                || input.size().is_some_and(|size| self.pos >= size)
            {
                return Ok(self.finish(None));
            }
            let Some(header) = read_header(input, self.pos)? else {
                let end = self.segment_end;
                return Ok(self.finish(end));
            };
            if header.id == id::EBML || header.id == id::SEGMENT {
                return Ok(self.finish(None));
            }
            let offset = self.pos;
            let body = offset + u64::from(header.len);
            if header.id == id::CLUSTER {
                let end = header
                    .size
                    .map(|size| body.saturating_add(size))
                    .map(|end| self.segment_end.map_or(end, |s| end.min(s)));
                self.cluster = Some(Cluster {
                    end,
                    timestamp: None,
                });
                self.pos = body;
                continue;
            }
            match header.size {
                Some(size) => {
                    self.pos = body.saturating_add(size);
                    input.tick(size)?;
                }
                // Only Clusters and Segments may have an unknown size.
                None => self.done = true,
            }
            return Ok(Some(Item::Element { offset, header }));
        }
        Ok(None)
    }

    /// Reads the child of a Cluster at the position. Returns `None` when it
    /// is not a block (or the Cluster ended).
    fn cluster_child(
        &mut self,
        input: &mut Input<'_>,
        cluster: Cluster,
    ) -> io::Result<Option<Item>> {
        if cluster.end.is_some_and(|end| self.pos >= end)
            || input.size().is_some_and(|size| self.pos >= size)
        {
            if cluster.end.is_some_and(|end| self.pos < end) {
                self.truncated = true;
            }
            self.cluster = None;
            return Ok(None);
        }
        let Some(header) = read_header(input, self.pos)? else {
            self.finish(cluster.end.or(self.segment_end));
            return Ok(None);
        };
        if ebml::is_top_level(header.id) {
            // A child of the Segment ends a Cluster of unknown size. In a
            // Cluster of known size it is an error: end the walk.
            if cluster.end.is_none() {
                self.cluster = None;
            } else {
                self.done = true;
            }
            return Ok(None);
        }
        let offset = self.pos;
        let body = offset + u64::from(header.len);
        let Some(size) = header.size else {
            self.done = true;
            return Ok(None);
        };
        let end = body.saturating_add(size);
        if cluster.end.is_some_and(|cluster_end| end > cluster_end) {
            self.done = true;
            return Ok(None);
        }
        if self.past_end(input, end) {
            self.done = true;
            return Ok(None);
        }
        self.pos = end;
        input.tick(end - offset)?;
        match header.id {
            id::CLUSTER_TIMESTAMP => {
                let data = input.peek(body, size.min(9) as usize)?;
                if let Some(value) = uint(data)
                    && let Some(cluster) = &mut self.cluster
                {
                    cluster.timestamp = Some(value);
                }
                Ok(None)
            }
            id::SIMPLE_BLOCK => {
                let Some(block_header) = read_block_header(input, body, size)? else {
                    return Ok(None);
                };
                let len = u64::from(block_header.len);
                Ok(Some(Item::Block(Block {
                    header: block_header,
                    cluster_timestamp: cluster.timestamp,
                    offset,
                    total: end - offset,
                    data_offset: body + len,
                    data_size: size - len,
                    duration: None,
                    keyframe: block_header.flags & 0x80 != 0,
                    additions: Vec::new(),
                    payload: None,
                    behind: false,
                    lace_head: None,
                })))
            }
            id::BLOCK_GROUP => {
                let block = read_group(input, body, end)?;
                Ok(block.map(|mut block| {
                    block.cluster_timestamp = cluster.timestamp;
                    block.offset = offset;
                    block.total = end - offset;
                    Item::Block(block)
                }))
            }
            _ => Ok(None),
        }
    }
}

/// Reads the header of the block whose data is `size` bytes at `body`.
fn read_block_header(
    input: &mut Input<'_>,
    body: u64,
    size: u64,
) -> io::Result<Option<BlockHeader>> {
    let data = input.peek(body, size.min(11) as usize)?;
    Ok(parse_block_header(data))
}

/// Reads the children of a BlockGroup whose data is at `body..end`. A
/// small group is read at once, with the block data; a large one only
/// through its element headers.
fn read_group(input: &mut Input<'_>, body: u64, end: u64) -> io::Result<Option<Block>> {
    let mut group = Group::default();
    if end - body <= MAX_GROUP {
        let data = input.read(body, end - body)?;
        let mut at = 0usize;
        while let Some(header) = data.get(at..).and_then(ebml::parse_header) {
            let child = at + usize::from(header.len);
            let Some(size) = header
                .size
                .and_then(|size| usize::try_from(size).ok())
                .filter(|&size| child.saturating_add(size) <= data.len())
            else {
                break;
            };
            let value = &data[child..child + size];
            if header.id == id::BLOCK {
                if let Some(block_header) = parse_block_header(value) {
                    let len = usize::from(block_header.len);
                    let payload = value.get(len..).unwrap_or_default();
                    let data_offset = body + (child + len) as u64;
                    group.block = Some(block_of(block_header, data_offset, payload.len() as u64));
                    group.payload = Some(payload.to_vec());
                }
            } else {
                group.child(header.id, value);
            }
            at = child + size;
        }
    } else {
        let mut pos = body;
        while pos < end {
            let Some(header) = read_header(input, pos)? else {
                break;
            };
            let child = pos + u64::from(header.len);
            let Some(size) = header
                .size
                .filter(|&size| child.saturating_add(size) <= end)
            else {
                break;
            };
            if header.id == id::BLOCK {
                if let Some(block_header) = read_block_header(input, child, size)? {
                    let len = u64::from(block_header.len);
                    let mut block = block_of(block_header, child + len, size - len);
                    block.behind = true;
                    // A forward-only input passes the data before the
                    // later children.
                    if block_header.lacing() != 0 {
                        let head = usize::try_from(max_lace_header(size - len)).unwrap_or(0);
                        block.lace_head = Some(input.peek(child + len, head)?.to_vec());
                    }
                    group.block = Some(block);
                }
            } else if matches!(
                header.id,
                id::BLOCK_DURATION | id::REFERENCE_BLOCK | id::BLOCK_ADDITIONS
            ) && size <= MAX_GROUP
            {
                let value = input.read(child, size)?;
                group.child(header.id, &value);
            }
            pos = child + size;
        }
    }
    let Group {
        block,
        duration,
        reference,
        additions,
        payload,
    } = group;
    Ok(block.map(|mut block| {
        block.duration = duration;
        block.keyframe = !reference;
        block.additions = additions;
        block.payload = payload;
        block
    }))
}

/// A block with no group values.
fn block_of(header: BlockHeader, data_offset: u64, data_size: u64) -> Block {
    Block {
        header,
        cluster_timestamp: None,
        offset: 0,
        total: 0,
        data_offset,
        data_size,
        duration: None,
        keyframe: true,
        additions: Vec::new(),
        payload: None,
        behind: false,
        lace_head: None,
    }
}

/// The children of a BlockGroup other than the Block.
#[derive(Default)]
struct Group {
    block: Option<Block>,
    duration: Option<u64>,
    reference: bool,
    additions: Vec<(u64, Vec<u8>)>,
    payload: Option<Vec<u8>>,
}

impl Group {
    /// Reads a child of the BlockGroup other than the Block.
    fn child(&mut self, element: u32, value: &[u8]) {
        match element {
            id::BLOCK_DURATION => self.duration = uint(value),
            id::REFERENCE_BLOCK => self.reference = true,
            id::BLOCK_ADDITIONS => {
                for (element, more) in children(value) {
                    if element != id::BLOCK_MORE || self.additions.len() >= 64 {
                        continue;
                    }
                    let mut add_id = 1;
                    let mut additional = Vec::new();
                    for (element, value) in children(more) {
                        match element {
                            id::BLOCK_ADD_ID => add_id = uint(value).unwrap_or(1),
                            id::BLOCK_ADDITIONAL => additional = value.to_vec(),
                            _ => {}
                        }
                    }
                    self.additions.push((add_id, additional));
                }
            }
            _ => {}
        }
    }
}

/// Searches `data`, which starts at the input offset `base`, for Cluster
/// IDs followed by a Cluster `Timestamp`. Returns the offset and the
/// timestamp of each candidate, in file order.
pub(super) fn find_clusters(data: &[u8], base: u64) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    let pattern = id::CLUSTER.to_be_bytes();
    let mut start = 0;
    while let Some(at) = data
        .get(start..)
        .and_then(|rest| rest.windows(4).position(|w| w == pattern))
    {
        let offset = start + at;
        start = offset + 1;
        let Some(header) = data.get(offset..).and_then(ebml::parse_header) else {
            continue;
        };
        let body = offset + usize::from(header.len);
        // The Timestamp is the first child, or follows a CRC-32 element.
        let mut child = body;
        for _ in 0..2 {
            let Some(child_header) = data.get(child..).and_then(ebml::parse_header) else {
                break;
            };
            let value_at = child + usize::from(child_header.len);
            let size = child_header.size.unwrap_or(u64::MAX);
            if child_header.id == id::CLUSTER_TIMESTAMP && size <= 8 {
                if let Some(value) = data.get(value_at..value_at + size as usize).and_then(uint) {
                    found.push((base + offset as u64, value));
                }
                break;
            }
            if child_header.id != id::CRC32 || size > 4 {
                break;
            }
            child = value_at + size as usize;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{ForwardSource, VideoSource};

    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        out.push(0x80 | body.len() as u8);
        out.extend_from_slice(body);
        out
    }

    fn unknown(id: u32) -> Vec<u8> {
        let mut out = id.to_be_bytes().to_vec();
        out.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        out
    }

    fn sample() -> Vec<u8> {
        let group = [
            element(id::BLOCK, &[0x82, 0x00, 0x05, 0x00, 1, 2]),
            element(id::BLOCK_DURATION, &[40]),
            element(id::REFERENCE_BLOCK, &[0xD8]),
            element(
                id::BLOCK_ADDITIONS,
                &element(
                    id::BLOCK_MORE,
                    &[
                        element(id::BLOCK_ADD_ID, &[4]),
                        element(id::BLOCK_ADDITIONAL, b"t35"),
                    ]
                    .concat(),
                ),
            ),
        ]
        .concat();
        [
            unknown(id::CLUSTER),
            element(id::CLUSTER_TIMESTAMP, &[0x03, 0xE8]),
            element(id::SIMPLE_BLOCK, &[0x81, 0xFF, 0xF9, 0x80, 9, 9, 9]),
            element(id::BLOCK_GROUP, &group),
            element(id::TAGS, &[]),
            element(
                id::CLUSTER,
                &element(id::SIMPLE_BLOCK, &[0x81, 0x00, 0x01, 0x00]),
            ),
        ]
        .concat()
    }

    fn collect(source: &mut dyn VideoSource) -> (Vec<Item>, bool) {
        let mut input = Input::new(source, None);
        let mut walk = Walk::new(0, None);
        let mut items = Vec::new();
        while let Some(item) = walk.next(&mut input).unwrap() {
            items.push(item);
        }
        (items, walk.truncated)
    }

    #[test]
    fn walks_clusters() {
        let data = sample();
        let mut slice = data.as_slice();
        let (items, truncated) = collect(&mut slice);
        assert!(!truncated);
        assert_eq!(items.len(), 4);
        let Item::Block(first) = &items[0] else {
            panic!("{items:?}");
        };
        assert_eq!(first.header.track, 1);
        assert_eq!(first.header.relative, -7);
        assert_eq!(first.cluster_timestamp, Some(1000));
        assert!(first.keyframe);
        assert_eq!(first.data_size, 3);
        assert_eq!(&data[first.data_offset as usize..][..3], &[9, 9, 9]);
        let Item::Block(second) = &items[1] else {
            panic!("{items:?}");
        };
        assert_eq!(second.header.track, 2);
        assert_eq!(second.duration, Some(40));
        assert!(!second.keyframe);
        assert_eq!(second.additions, [(4, b"t35".to_vec())]);
        assert_eq!(&data[second.data_offset as usize..][..2], &[1, 2]);
        assert!(matches!(&items[2], Item::Element { header, .. } if header.id == id::TAGS));
        let Item::Block(third) = &items[3] else {
            panic!("{items:?}");
        };
        assert_eq!(third.cluster_timestamp, None);

        let mut forward = ForwardSource::new(data.as_slice()).with_block_size(16);
        assert_eq!(collect(&mut forward).0, items);
    }

    #[test]
    fn detects_cut_files() {
        let data = sample();
        for len in 0..data.len() {
            let mut slice = &data[..len];
            let (items, _) = collect(&mut slice);
            assert!(items.len() <= 4);
        }
        let mut cut = &data[..20];
        assert!(collect(&mut cut).1);
    }

    #[test]
    fn finds_clusters() {
        let mut data = vec![0x1F, 0x43, 0xB6];
        data.extend(element(id::CLUSTER, &element(id::CLUSTER_TIMESTAMP, &[5])));
        data.extend(element(
            id::CLUSTER,
            &[
                element(id::CRC32, &[0; 4]),
                element(id::CLUSTER_TIMESTAMP, &[9]),
            ]
            .concat(),
        ));
        data.extend(element(id::CLUSTER, &element(id::SIMPLE_BLOCK, &[])));
        assert_eq!(find_clusters(&data, 100), [(103, 5), (111, 9)]);
    }
}
