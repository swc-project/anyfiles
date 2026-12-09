"""Edits Matroska files that FFmpeg made, for the test fixtures.

mkvmerge is not available, so this script makes the variants that the
FFmpeg muxer cannot write. It reads the whole file into a tree of EBML
elements, changes the tree, and writes it again with new element sizes. It
updates the SeekHead and Cues positions.

Usage: python3 ebml_edit.py <recipe> <input> <output>

Recipes:
  hdr10              Add MasteringMetadata, MaxCLL, and MaxFALL to the Colour
                     element of the first video track.
  media-recorder     Make a file like a browser MediaRecorder file: a Segment
                     and Clusters of unknown size, no SeekHead, Cues, Tags,
                     Duration, or DefaultDuration, and the app name "Chrome".
  no-default-duration
                     Remove the DefaultDuration of the video tracks.
  features           Add to a file with H.264, AAC, chapters, and
                     attachments: StereoMode, a Projection roll, a Dolby
                     Vision BlockAdditionMapping, LanguageBCP47, DateUTC,
                     statistics tags as mkvmerge writes them (and no Info
                     Duration), and tags for the segment, a chapter, and an
                     attachment. The Tags move to the end of the file.
  encodings          Strip the two leading zero bytes of each video frame
                     (ContentCompression header stripping) and compress the
                     audio frames and CodecPrivate with zlib.
"""

import itertools
import struct
import sys
import zlib

MASTERS = {
    0x1A45DFA3, 0x18538067, 0x114D9B74, 0x4DBB, 0x1549A966, 0x1654AE6B, 0xAE,
    0xE0, 0xE1, 0x55B0, 0x55D0, 0x7670, 0x6D80, 0x6240, 0x5034, 0x5035,
    0x41E4, 0x1C53BB6B, 0xBB, 0xB7, 0x1254C367, 0x7373, 0x63C0, 0x67C8,
    0x1043A770, 0x45B9, 0xB6, 0x80, 0x1941A469, 0x61A7, 0x1F43B675, 0xA0,
    0x75A1, 0xA6,
}
SEGMENT, CLUSTER, SEEK_POSITION, CUE_CLUSTER_POSITION = 0x18538067, 0x1F43B675, 0x53AC, 0xF1
UNKNOWN = object()


NEW_OFFSETS = itertools.count(-1, -1)


def new(id, data=None, children=None):
    """A new element. Its offset is a unique negative key."""
    if isinstance(data, str):
        data = data.encode()
    return Element(id, data, children, offset=next(NEW_OFFSETS))


class Element:
    def __init__(self, id, data=None, children=None, offset=None, unknown_size=False):
        self.id = id
        self.data = data
        self.children = children
        self.offset = offset
        self.unknown_size = unknown_size

    def find(self, id):
        return [c for c in self.children or [] if c.id == id]


def read_vint(data, pos, mask=True):
    first = data[pos]
    length = 1
    while length <= 8 and not first & (0x80 >> (length - 1)):
        length += 1
    value = first & (0xFF >> length) if mask else first
    for b in data[pos + 1:pos + length]:
        value = (value << 8) | b
    all_ones = (1 << (7 * length)) - 1
    return value, length, mask and value == all_ones


def parse(data, start, end, segment_start=None):
    out = []
    pos = start
    while pos < end:
        id, n, _ = read_vint(data, pos, mask=False)
        size, m, unknown = read_vint(data, pos + n)
        body = pos + n + m
        if unknown:
            # An unknown size ends at the end of the parent.
            size = end - body
        el = Element(id, offset=pos)
        if id in MASTERS:
            el.children = parse(data, body, body + size)
        else:
            el.data = bytes(data[body:body + size])
        out.append(el)
        pos = body + size
    return out


def encode_id(id):
    n = (id.bit_length() + 7) // 8
    return id.to_bytes(n, "big")


def encode_size(size, unknown=False, width=None):
    if unknown:
        return b"\x01\xff\xff\xff\xff\xff\xff\xff"
    n = width or 1
    while size >= (1 << (7 * n)) - 1:
        n += 1
    return ((1 << (7 * n)) | size).to_bytes(n, "big")


def uint(value, width=None):
    n = width or max(1, (value.bit_length() + 7) // 8)
    return value.to_bytes(n, "big")


def serialize(elements, base, offsets):
    """Serializes `elements` written at `base`. Records the new offset of
    each element in `offsets` by its old offset."""
    out = bytearray()
    for el in elements:
        offsets[el.offset] = base + len(out)
        head = encode_id(el.id)
        if el.children is not None:
            # A master: serialize the children after a header of the right
            # size. The size field width depends on the body size, so try
            # the widths until the body fits.
            for width in range(1, 9):
                start = base + len(out) + len(head) + (8 if el.unknown_size else width)
                body = serialize(el.children, start, offsets)
                if el.unknown_size or len(body) < (1 << (7 * width)) - 1:
                    break
            el.new_body = start
            out += head + encode_size(len(body), el.unknown_size, None if el.unknown_size else width) + body
        else:
            out += head + encode_size(len(el.data)) + el.data
    return bytes(out)


def fix_positions(tree, segment_body_old, segment_body_new, offsets):
    """Rewrites SeekPosition and CueClusterPosition with the new offsets, as
    8-byte values so that the sizes do not change."""
    def walk(elements):
        for el in elements:
            if el.id in (SEEK_POSITION, CUE_CLUSTER_POSITION):
                old = int.from_bytes(el.data, "big") + segment_body_old
                new = offsets.get(old)
                if new is not None:
                    el.data = uint(new - segment_body_new, 8)
            if el.children:
                walk(el.children)
    walk(tree)


def write(tree, segment, path):
    # Pass 1 makes the position fields 8 bytes wide and finds the new
    # offsets; pass 2 writes the file with the new positions.
    def widen(elements):
        for el in elements:
            if el.id in (SEEK_POSITION, CUE_CLUSTER_POSITION):
                el.data = uint(int.from_bytes(el.data, "big"), 8)
            if el.children:
                widen(el.children)
    widen(tree)
    offsets = {}
    data = serialize(tree, 0, offsets)
    fix_positions(tree, segment.old_body, segment.new_body, offsets)
    data = serialize(tree, 0, {})
    with open(path, "wb") as f:
        f.write(data)


def load(path):
    data = open(path, "rb").read()
    tree = parse(data, 0, len(data))
    segment = next(el for el in tree if el.id == SEGMENT)
    _, n, _ = read_vint(data, segment.offset, mask=False)
    _, m, _ = read_vint(data, segment.offset + n)
    segment.old_body = segment.offset + n + m
    return tree, segment


def float64(value):
    return struct.pack(">d", value)


def first_video_track(segment):
    for tracks in segment.find(0x1654AE6B):
        for entry in tracks.find(0xAE):
            if any(t.data == b"\x01" for t in entry.find(0x83)):
                return entry
    raise SystemExit("no video track")


def hdr10(segment):
    video = first_video_track(segment).find(0xE0)[0]
    colours = video.find(0x55B0)
    if not colours:
        colours = [Element(0x55B0, children=[], offset=-1)]
        video.children.append(colours[0])
    colour = colours[0]
    colour.children += [
        Element(0x55BC, uint(1000), offset=-2),  # MaxCLL
        Element(0x55BD, uint(400), offset=-3),  # MaxFALL
        Element(0x55D0, children=[
            Element(0x55D1, float64(0.68), offset=-5),
            Element(0x55D2, float64(0.32), offset=-6),
            Element(0x55D3, float64(0.265), offset=-7),
            Element(0x55D4, float64(0.69), offset=-8),
            Element(0x55D5, float64(0.15), offset=-9),
            Element(0x55D6, float64(0.06), offset=-10),
            Element(0x55D7, float64(0.3127), offset=-11),
            Element(0x55D8, float64(0.329), offset=-12),
            Element(0x55D9, float64(1000.0), offset=-13),
            Element(0x55DA, float64(0.0001), offset=-14),
        ], offset=-4),
    ]


def media_recorder(segment):
    segment.unknown_size = True
    drop = {0x114D9B74, 0x1C53BB6B, 0x1254C367, 0xEC}
    segment.children = [el for el in segment.children if el.id not in drop]
    for el in segment.children:
        if el.id == 0x1549A966:
            el.children = [c for c in el.children if c.id != 0x4489]
            for c in el.children:
                if c.id in (0x4D80, 0x5741):
                    c.data = b"Chrome"
        if el.id == 0x1654AE6B:
            for entry in el.find(0xAE):
                entry.children = [c for c in entry.children if c.id != 0x23E383]
        if el.id == CLUSTER:
            el.unknown_size = True


def no_default_duration(segment):
    for tracks in segment.find(0x1654AE6B):
        for entry in tracks.find(0xAE):
            if any(t.data == b"\x01" for t in entry.find(0x83)):
                entry.children = [c for c in entry.children if c.id != 0x23E383]


def tracks_of(segment):
    return [entry for tracks in segment.find(0x1654AE6B) for entry in tracks.find(0xAE)]


def track_number(entry):
    return int.from_bytes(entry.find(0xD7)[0].data, "big")


def track_type(entry):
    return int.from_bytes(entry.find(0x83)[0].data, "big")


def blocks(segment):
    """Yields (track number, element) for each Block and SimpleBlock."""
    for cluster in segment.find(CLUSTER):
        for child in cluster.children:
            if child.id == 0xA3:
                yield read_vint(child.data, 0)[0], child
            elif child.id == 0xA0:
                for block in child.find(0xA1):
                    yield read_vint(block.data, 0)[0], block


def block_payload(block):
    n = read_vint(block.data, 0)[1]
    return block.data[:n + 3], block.data[n + 3:]


def simple_tag(name, value, language=None, default=None, children=()):
    parts = [new(0x45A3, name), new(0x4487, value)]
    if language is not None:
        parts.append(new(0x447A, language))
    if default is not None:
        parts.append(new(0x4484, uint(default)))
    return new(0x67C8, children=parts + list(children))


def tag(targets, simple_tags):
    return new(0x7373, children=[new(0x63C0, children=targets)] + simple_tags)


def features(segment):
    info = segment.find(0x1549A966)[0]
    info.children = [c for c in info.children if c.id != 0x4489]
    for c in info.children:
        if c.id == 0x5741:
            c.data = b"mkvmerge v80.0 ('Roundabout') 64-bit"
    # 2024-05-06T07:08:09.123Z.
    date_utc = (1714979289123 - 978307200000) * 1_000_000
    info.children.append(new(0x4461, date_utc.to_bytes(8, "big", signed=True)))
    stats = {}
    for number, block in blocks(segment):
        frames, size = stats.get(number, (0, 0))
        stats[number] = (frames + 1, size + len(block_payload(block)[1]))
    tags = segment.find(0x1254C367)[0]
    durations = {}
    for t in tags.find(0x7373):
        uids = [c for c in t.find(0x63C0)[0].children if c.id == 0x63C5]
        if uids:
            for st in t.find(0x67C8):
                if st.find(0x45A3)[0].data == b"DURATION":
                    durations[int.from_bytes(uids[0].data, "big")] = st.find(0x4487)[0].data.rstrip(b"\0").decode()
    tags.children = [t for t in tags.children if t.id != 0x7373 or not any(c.id == 0x63C5 for c in t.find(0x63C0)[0].children)]
    for entry in tracks_of(segment):
        number = track_number(entry)
        uid = int.from_bytes(entry.find(0x73C5)[0].data, "big")
        if track_type(entry) == 1:
            video = entry.find(0xE0)[0]
            video.children += [
                new(0x53B8, uint(1)),
                new(0x7670, children=[new(0x7671, uint(0)), new(0x7675, float64(90.0))]),
            ]
            # dvcC of Dolby Vision profile 9 (AVC), level 1, RPU and base layer,
            # compatibility 2 (SDR).
            entry.children += [
                new(0x55EE, uint(1)),
                new(0x41E4, children=[
                    new(0x41E7, uint(0x64766343)),
                    new(0x41ED, bytes([1, 0, (9 << 1) | 0, (1 << 3) | 0b101, 2 << 4]) + bytes(19)),
                ]),
            ]
        if track_type(entry) == 2:
            for c in entry.children:
                if c.id == 0x22B59C:
                    c.data = b"por"
            entry.children.append(new(0x22B59D, "pt-BR"))
        if number not in stats or uid not in durations:
            continue
        frames, size = stats[number]
        h, m, sec = durations[uid].split(":")
        seconds = int(h) * 3600 + int(m) * 60 + float(sec)
        language = "eng" if track_type(entry) == 1 else None
        default = 1 if track_type(entry) == 1 else None
        values = [
            ("BPS", str(round(size * 8 / seconds))),
            ("DURATION", durations[uid]),
            ("NUMBER_OF_FRAMES", str(frames)),
            ("NUMBER_OF_BYTES", str(size)),
            ("_STATISTICS_WRITING_APP", "mkvmerge v80.0 ('Roundabout') 64-bit"),
            ("_STATISTICS_WRITING_DATE_UTC", "2024-05-06 07:08:10"),
            ("_STATISTICS_TAGS", "BPS DURATION NUMBER_OF_FRAMES NUMBER_OF_BYTES"),
        ]
        tags.children.append(tag(
            [new(0x68CA, uint(50)), new(0x63C5, uint(uid))],
            [simple_tag(name, value, language, default) for name, value in values],
        ))
    tags.children.append(tag(
        [new(0x68CA, uint(50)), new(0x63CA, "MOVIE")],
        [simple_tag("TITLE", "Le titre", "fre", children=[simple_tag("SORT_WITH", "Titre", "fre")])],
    ))
    tags.children.append(tag([], [simple_tag("TIMECODE", "01:00:00:00")]))
    chapter_uid = segment.find(0x1043A770)[0].find(0x45B9)[0].find(0xB6)[0].find(0x73C4)[0].data
    tags.children.append(tag([new(0x63C4, chapter_uid)], [simple_tag("ARTIST", "Chapter artist")]))
    files = segment.find(0x1941A469)[0].find(0x61A7)
    file_uid = files[-1].find(0x46AE)[0].data
    files[-1].children.append(new(0x467E, "The cover"))
    tags.children.append(tag([new(0x63C6, file_uid)], [simple_tag("COMMENT", "Front")]))
    # mkvmerge writes the Tags at the end; the SeekHead points to them.
    segment.children.remove(tags)
    segment.children.append(tags)


def encodings(segment):
    video = audio = None
    for entry in tracks_of(segment):
        if track_type(entry) == 1 and video is None:
            video = track_number(entry)
            entry.children.append(new(0x6D80, children=[new(0x6240, children=[
                new(0x5032, uint(1)),
                new(0x5034, children=[new(0x4254, uint(3)), new(0x4255, b"\0\0")]),
            ])]))
        elif track_type(entry) == 2 and audio is None:
            audio = track_number(entry)
            for c in entry.children:
                if c.id == 0x63A2:
                    c.data = zlib.compress(c.data)
            entry.children.append(new(0x6D80, children=[new(0x6240, children=[
                new(0x5032, uint(3)),
                new(0x5034, children=[new(0x4254, uint(0))]),
            ])]))
    for number, block in blocks(segment):
        head, payload = block_payload(block)
        if number == video:
            assert payload[:2] == b"\0\0"
            block.data = head + payload[2:]
        elif number == audio:
            block.data = head + zlib.compress(payload)


def main():
    recipe, src, dst = sys.argv[1:4]
    tree, segment = load(src)
    recipes = {
        "hdr10": hdr10,
        "media-recorder": media_recorder,
        "no-default-duration": no_default_duration,
        "features": features,
        "encodings": encodings,
    }
    recipes[recipe](segment)
    write(tree, segment, dst)


if __name__ == "__main__":
    main()
