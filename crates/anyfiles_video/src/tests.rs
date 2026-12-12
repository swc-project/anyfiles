use super::*;
use anyfiles::source::CountingSource;
fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut b = (8 + data.len() as u32).to_be_bytes().to_vec();
    b.extend(kind);
    b.extend(data);
    b
}
fn file(movie: &[u8]) -> Vec<u8> {
    [
        atom(b"ftyp", b"isom\0\0\0\0isom"),
        atom(b"mdat", &vec![0; 1024 * 1024]),
        atom(b"moov", movie),
    ]
    .concat()
}
fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_be_bytes()).collect()
}
#[test]
fn tail_movie_with_rotated_video() {
    let clock = words(&[0, 0, 0, 1000, 2000, 0x15c70000]);
    let mut tk = words(&[0, 0, 0, 7, 0, 0, 0, 0, 0, 0]);
    tk.extend(words(&[
        0,
        65536,
        0,
        (-65536i32) as u32,
        0,
        0,
        0,
        0,
        1 << 30,
        640 << 16,
        480 << 16,
    ]));
    let mut entry = vec![0; 24];
    entry.extend([2, 128, 1, 224]);
    let stsd = atom(b"stsd", &[words(&[0, 1]), atom(b"avc1", &entry)].concat());
    let stts = atom(b"stts", &words(&[0, 2, 10, 40, 20, 80]));
    let minf = atom(b"minf", &atom(b"stbl", &[stsd, stts].concat()));
    let media = atom(
        b"mdia",
        &[
            atom(b"mdhd", &clock),
            atom(b"hdlr", b"\0\0\0\0\0\0\0\0vide"),
            minf,
        ]
        .concat(),
    );
    let data = file(
        &[
            atom(b"mvhd", &clock),
            atom(b"trak", &[atom(b"tkhd", &tk), media].concat()),
        ]
        .concat(),
    );
    let mut source = CountingSource::new(data.as_slice());
    let info = read_info(&mut source).unwrap();
    assert!(source.bytes_read() < 2048);
    assert_eq!(info.fast_start, Some(false));
    assert_eq!(info.duration, Some(2.));
    let t = &info.tracks[0];
    assert_eq!(t.id, 7);
    assert_eq!(t.language.as_deref(), Some("eng"));
    assert_eq!(t.codec.as_deref(), Some("avc1"));
    assert_eq!(t.rotation, Some(90));
    assert_eq!((t.width, t.height), (Some(640), Some(480)));
    assert_eq!(
        (t.display_width, t.display_height),
        (Some(480.), Some(640.))
    );
    assert_eq!(t.frame_rate, Some([15, 1]));
    assert_eq!(t.variable_frame_rate, Some(true));
}
#[test]
fn extended_size_and_unknown_duration() {
    let mut data = atom(b"ftyp", b"qt  \0\0\0\0qt  ");
    let header = atom(
        b"mvhd",
        &words(&[1 << 24, 0, 0, 0, 0, 90000, u32::MAX, u32::MAX]),
    );
    data.extend(1u32.to_be_bytes());
    data.extend(b"moov");
    data.extend((16 + header.len() as u64).to_be_bytes());
    data.extend(header);
    data.extend(b"\0\0\0\0mdat");
    let info = read_info(&mut data.as_slice()).unwrap();
    assert_eq!(info.duration, None);
    assert_eq!(info.fast_start, Some(true));
    assert_eq!(info.format, "mov");
    data.truncate(data.len() - 9);
    assert!(read_info(&mut data.as_slice()).is_err());
}
#[test]
fn child_must_fit_parent() {
    let data = file(b"\0\0\0\x20mvhd");
    assert_eq!(
        read_info(&mut data.as_slice()).unwrap_err().kind(),
        ErrorKind::InvalidData
    );
}
