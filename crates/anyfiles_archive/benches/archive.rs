//! Benchmarks of indexed and sequential archive processing.

use std::{io::Read, path::Path, sync::LazyLock};

use anyfiles_archive::{
    Archive, ArchiveWriter, CreateOptions, Format, OpenOptions, Source, TextEncoding, WriteEntry,
    adapter::{WriterEvent, WriterSession},
    scan::{ScanEvent, ScanSession},
};
use anyfiles_malloc as _;
use divan::{Bencher, black_box};

fn main() {
    divan::main();
}

#[derive(Clone, Copy, Debug)]
enum Container {
    ZipStored,
    ZipStoredCp437,
    ZipDeflate,
    Zip64,
    Tar,
    TarGz,
}

impl Container {
    const ALL: [Self; 6] = [
        Self::ZipStored,
        Self::ZipStoredCp437,
        Self::ZipDeflate,
        Self::Zip64,
        Self::Tar,
        Self::TarGz,
    ];

    fn format(self) -> Format {
        match self {
            Self::ZipStored | Self::ZipStoredCp437 | Self::ZipDeflate | Self::Zip64 => Format::Zip,
            Self::Tar => Format::Tar,
            Self::TarGz => Format::TarGz,
        }
    }

    fn zip_stored(self) -> bool {
        matches!(self, Self::ZipStored | Self::ZipStoredCp437)
    }

    fn input(self) -> &'static Input {
        static INPUTS: LazyLock<[Input; Container::ALL.len()]> =
            LazyLock::new(|| Container::ALL.map(Input::new));
        &INPUTS[self as usize]
    }
}

const ENTRY_COUNT: usize = 64;
const LARGE_ENTRY: usize = ENTRY_COUNT / 2;

struct Member {
    name: String,
    data: Vec<u8>,
}

static MEMBERS: LazyLock<Vec<Member>> = LazyLock::new(|| {
    (0..ENTRY_COUNT)
        .map(|index| {
            let rows = if index == LARGE_ENTRY { 4096 } else { 24 };
            let mut data = Vec::new();
            for row in 0..rows {
                use std::io::Write;
                writeln!(
                    data,
                    "{{\"sensor\":{index},\"sample\":{row},\"reading\":{},\"status\":\"ok\"}}",
                    (index * 3701 + row * 109) % 4093
                )
                .unwrap();
            }
            Member {
                name: format!("readings/{index:03}.jsonl"),
                data,
            }
        })
        .collect()
});

fn write_archive(members: &[Member], container: Container) -> Vec<u8> {
    let mut options = CreateOptions::new(container.format());
    options.reproducible = true;
    options.force_zip64 = matches!(container, Container::Zip64);
    if matches!(container, Container::ZipStoredCp437) {
        options.encoding = TextEncoding::Cp437;
    }
    let mut writer = ArchiveWriter::new(Vec::new(), options).unwrap();
    for member in members {
        let mut entry = WriteEntry::file(member.name.clone(), Some(member.data.len() as u64));
        if container.zip_stored() {
            entry.method = Some(0);
        }
        writer.append(entry, member.data.as_slice()).unwrap();
    }
    writer.finish().unwrap()
}

struct Input {
    source: Source,
    bytes: Vec<u8>,
    archive: Archive,
    total_bytes: usize,
}

impl Input {
    fn new(container: Container) -> Self {
        let bytes = write_archive(&MEMBERS, container);
        let source = Source::bytes(bytes.clone());
        let archive = Archive::open(source.clone(), OpenOptions::default()).unwrap();
        assert_eq!(archive.format, container.format());
        assert_eq!(archive.entries.len(), MEMBERS.len());
        assert_eq!(
            archive.find(&MEMBERS[LARGE_ENTRY].name).unwrap(),
            LARGE_ENTRY
        );
        assert_eq!(
            archive.read(LARGE_ENTRY, false).unwrap(),
            MEMBERS[LARGE_ENTRY].data
        );
        if let Some(zip) = &archive.entries[LARGE_ENTRY].zip {
            assert_eq!(zip.method, if container.zip_stored() { 0 } else { 8 });
        }
        archive.verify().unwrap();
        let total_bytes = MEMBERS.iter().map(|member| member.data.len()).sum();
        Self {
            source,
            bytes,
            archive,
            total_bytes,
        }
    }
}

#[divan::bench(name = "archive/create", args = Container::ALL)]
fn create(bencher: Bencher, container: Container) {
    let members = MEMBERS.as_slice();
    let input = container.input();
    bencher
        .counter(divan::counter::BytesCount::new(input.total_bytes))
        .bench(|| write_archive(black_box(members), container));
}

#[divan::bench(name = "archive/open_index", args = Container::ALL)]
fn open_index(bencher: Bencher, container: Container) {
    let input = container.input();
    bencher
        .bench(|| Archive::open(black_box(input.source.clone()), OpenOptions::default()).unwrap());
}

#[divan::bench(name = "archive/read_member", args = Container::ALL)]
fn read_member(bencher: Bencher, container: Container) {
    let input = container.input();
    bencher
        .counter(divan::counter::BytesCount::new(
            MEMBERS[LARGE_ENTRY].data.len(),
        ))
        .bench(|| black_box(&input.archive).read(LARGE_ENTRY, false).unwrap());
}

#[divan::bench(name = "archive/verify", args = Container::ALL)]
fn verify(bencher: Bencher, container: Container) {
    let input = container.input();
    bencher
        .counter(divan::counter::BytesCount::new(input.total_bytes))
        .bench(|| black_box(&input.archive).verify().unwrap());
}

fn scan(bytes: &[u8], positioned: bool, read_members: bool) -> (Format, usize, usize) {
    let mut session = ScanSession::new(
        positioned.then_some(bytes.len() as u64),
        OpenOptions::default(),
    )
    .unwrap();
    let mut cursor = 0;
    let mut format = None;
    let mut members = 0;
    let mut payload_bytes = 0;
    loop {
        match session.event().unwrap() {
            ScanEvent::Input(Some(offset), length) => {
                let offset = usize::try_from(offset).unwrap();
                session
                    .data(bytes[offset..offset + length].to_vec())
                    .unwrap();
            }
            ScanEvent::Input(None, length) => {
                let end = (cursor + length).min(bytes.len());
                session.data(bytes[cursor..end].to_vec()).unwrap();
                cursor = end;
            }
            ScanEvent::Opened(opened, _) => {
                format = Some(opened);
                session.advance().unwrap();
            }
            ScanEvent::Entry(_) => {
                members += 1;
                if read_members {
                    session.chunk().unwrap();
                } else {
                    session.advance().unwrap();
                }
            }
            ScanEvent::Bytes(chunk) if chunk.is_empty() => session.advance().unwrap(),
            ScanEvent::Bytes(chunk) => {
                payload_bytes += chunk.len();
                session.chunk().unwrap();
            }
            ScanEvent::End => return (format.unwrap(), members, payload_bytes),
        }
    }
}

#[divan::bench(name = "archive/scan_index", args = [Container::ZipDeflate, Container::Tar, Container::TarGz])]
fn scan_index(bencher: Bencher, container: Container) {
    let bytes = &container.input().bytes;
    assert_eq!(
        scan(bytes, true, false),
        (container.format(), ENTRY_COUNT, 0)
    );
    bencher.bench(|| scan(black_box(bytes), true, false));
}

#[divan::bench(name = "archive/scan_stream", args = [Container::ZipDeflate, Container::Tar, Container::TarGz])]
fn scan_stream(bencher: Bencher, container: Container) {
    let input = container.input();
    assert_eq!(
        scan(&input.bytes, false, true),
        (container.format(), ENTRY_COUNT, input.total_bytes)
    );
    bencher
        .counter(divan::counter::BytesCount::new(input.total_bytes))
        .bench(|| scan(black_box(&input.bytes), false, true));
}

fn extract(archive: &Archive, path: &Path) {
    let mut writer = WriterSession::extraction(path.to_owned(), "{}", "{}").unwrap();
    let mut index = 0;
    let mut stream = None;
    loop {
        match writer.event().unwrap() {
            WriterEvent::Entry | WriterEvent::Extracted(_) if index == archive.entries.len() => {
                writer.extract_entry(None).unwrap();
            }
            WriterEvent::Entry | WriterEvent::Extracted(_) => {
                let entry = &archive.entries[index];
                let metadata = serde_json::json!({
                    "index": index, "name": entry.name, "kind": entry.kind,
                    "mode": entry.mode, "mtime": entry.mtime,
                });
                writer.extract_entry(Some(&metadata.to_string())).unwrap();
                stream = Some(archive.stream(index, 0, None, false).unwrap());
                index += 1;
            }
            WriterEvent::Data => {
                let mut chunk = vec![0; 64 * 1024];
                let len = stream.as_mut().unwrap().read(&mut chunk).unwrap();
                chunk.truncate(len);
                writer.data((len > 0).then_some(chunk)).unwrap();
            }
            WriterEvent::Done => break,
            _ => unreachable!(),
        }
    }
    writer.close();
}

#[divan::bench(name = "archive/extract_indexed", args = [Container::ZipDeflate, Container::Tar, Container::TarGz])]
fn extract_indexed(bencher: Bencher, container: Container) {
    let input = container.input();
    let destination = tempfile::tempdir().unwrap();
    extract(&input.archive, destination.path());
    for member in MEMBERS.iter() {
        assert_eq!(
            std::fs::read(destination.path().join(&member.name)).unwrap(),
            member.data
        );
    }
    bencher
        .counter(divan::counter::BytesCount::new(input.total_bytes))
        .with_inputs(|| tempfile::tempdir().unwrap())
        .bench_local_refs(|destination| extract(black_box(&input.archive), destination.path()));
}
