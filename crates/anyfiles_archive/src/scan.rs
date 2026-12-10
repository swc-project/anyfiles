//! Pull-based single-pass cursors. The parser owns only the current member.
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};

use crate::reader::Location;
use crate::{
    Archive, Entry, Error, Format, Kind, OpenOptions, Result, Source, tar_index, zip_index,
};
use flate2::read::MultiGzDecoder;
use rawzip::{ReaderAt, ZipLocator};

const CHUNK: usize = 65536;

/// Input request, cursor metadata, or payload returned to the binding.
pub enum ScanEvent {
    /// Read up to this many bytes. An absolute offset requires an exact response.
    Input(Option<u64>, usize),
    /// The total entry count is known for ZIP.
    Opened(Format, Option<u64>),
    /// Metadata for one member.
    Entry(Box<Entry>),
    /// A payload chunk, empty at the end of the member.
    Bytes(Vec<u8>),
    /// The entire input has been processed.
    End,
}
enum Command {
    Data(Vec<u8>),
    Next,
    Chunk,
}
fn closed() -> Error {
    Error::new("CLOSED", "archive scan is closed")
}
struct Port {
    events: SyncSender<Result<ScanEvent>>,
    commands: Mutex<Receiver<Command>>,
}
impl Port {
    fn send(&self, e: ScanEvent) -> Result<()> {
        self.events.send(Ok(e)).map_err(|_| closed())
    }
    fn command(&self) -> Result<Command> {
        self.commands
            .lock()
            .map_err(|_| closed())?
            .recv()
            .map_err(|_| closed())
    }
    fn input(&self, offset: Option<u64>, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let length = buf.len().min(CHUNK);
        self.send(ScanEvent::Input(offset, length))
            .map_err(io::Error::other)?;
        match self.command().map_err(io::Error::other)? {
            Command::Data(data)
                if data.len() <= length && (offset.is_none() || data.len() == length) =>
            {
                buf[..data.len()].copy_from_slice(&data);
                Ok(data.len())
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid source response",
            )),
        }
    }
    fn advance(&self) -> Result<()> {
        if matches!(self.command()?, Command::Next) {
            Ok(())
        } else {
            Err(closed())
        }
    }
}
struct Sequential(Arc<Port>);
impl Read for Sequential {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.input(None, b)
    }
}
struct Remote(Arc<Port>, u64);
impl ReaderAt for Remote {
    fn read_at(&self, b: &mut [u8], offset: u64) -> io::Result<usize> {
        let n = self.1.saturating_sub(offset).min(b.len() as u64) as usize;
        self.0.input(Some(offset), &mut b[..n])
    }
}

struct Bounded<R> {
    inner: R,
    left: u64,
}
impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = b
            .len()
            .min(self.left.saturating_add(1).min(CHUNK as u64) as usize);
        let n = self.inner.read(&mut b[..n])?;
        self.left = self
            .left
            .checked_sub(n as u64)
            .ok_or_else(|| io::Error::other(Error::limit()))?;
        Ok(n)
    }
}

// Mark errors from the compressed source so the decoder's own errors can
// be distinguished from I/O failures and scan limits.
struct GzipInput<R>(R);
impl<R: Read> Read for GzipInput<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b).map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                error
            } else {
                io::Error::other(Error::from(error))
            }
        })
    }
}

struct Gzip<R>(MultiGzDecoder<GzipInput<R>>);
impl<R: Read> Read for Gzip<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b).map_err(|error| {
            if error.get_ref().is_some_and(|cause| cause.is::<Error>()) {
                error
            } else {
                io::Error::other(Error::invalid(error))
            }
        })
    }
}

// A tar scan moves forward. Sparse-map parsing may read one buffer into the
// first extent. Retain that window so the payload reader can consume it.
struct Window {
    input: Box<dyn Read + Send>,
    end: u64,
    previous: VecDeque<u8>,
}
#[derive(Clone)]
struct Forward(Arc<Mutex<Window>>);
impl Forward {
    fn new(input: impl Read + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Window {
            input: Box::new(input),
            end: 0,
            previous: VecDeque::new(),
        })))
    }
    fn finish(&self) -> Result<()> {
        let mut w = self.0.lock().map_err(|_| closed())?;
        io::copy(&mut w.input, &mut io::sink())?;
        Ok(())
    }
}
impl ReaderAt for Forward {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        let mut w = self
            .0
            .lock()
            .map_err(|_| io::Error::other("scan interrupted"))?;
        if buf.is_empty() {
            return Ok(0);
        }
        if offset < w.end {
            let start = w.end - w.previous.len() as u64;
            let i = offset
                .checked_sub(start)
                .ok_or_else(|| io::Error::other("scan member expired"))?
                as usize;
            let n = buf.len().min(w.previous.len() - i);
            for (out, value) in buf[..n].iter_mut().zip(w.previous.range(i..)) {
                *out = *value
            }
            return Ok(n);
        }
        if offset > w.end {
            let skip = offset - w.end;
            if io::copy(&mut (&mut w.input).take(skip), &mut io::sink())? != skip {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated tar member",
                ));
            }
            w.previous.clear();
            w.end = offset;
        }
        let n = buf.len().min(CHUNK);
        let n = w.input.read(&mut buf[..n])?;
        let discard = (w.previous.len() + n).saturating_sub(CHUNK);
        w.previous.drain(..discard);
        w.previous.extend(&buf[..n]);
        w.end += n as u64;
        Ok(n)
    }
}

/// A cancellable sequential archive parser. Drop it to stop reading the source.
pub struct ScanSession {
    events: Receiver<Result<ScanEvent>>,
    commands: SyncSender<Command>,
}
impl ScanSession {
    /// A known length selects positional I/O. Otherwise the binding supplies sequential input.
    pub fn new(size: Option<u64>, options: OpenOptions) -> Result<Self> {
        let (events, rx) = sync_channel(0);
        let (tx, commands) = sync_channel(1);
        std::thread::Builder::new()
            .name("archive-scan".into())
            .spawn(move || {
                let p = Arc::new(Port {
                    events: events.clone(),
                    commands: Mutex::new(commands),
                });
                let result = run(&p, size, options);
                if let Err(e) = result {
                    let _ = events.send(Err(e));
                }
            })?;
        Ok(Self {
            events: rx,
            commands: tx,
        })
    }
    /// Receive the next outstanding request or result.
    pub fn event(&mut self) -> Result<ScanEvent> {
        self.events.recv().map_err(|_| closed())?
    }
    /// Provide a source read. Empty bytes signal sequential EOF.
    pub fn data(&mut self, b: Vec<u8>) -> Result<()> {
        self.commands.send(Command::Data(b)).map_err(|_| closed())
    }
    /// Request the next member and discard the previous stream.
    pub fn advance(&mut self) -> Result<()> {
        self.commands.send(Command::Next).map_err(|_| closed())
    }
    /// Read another chunk of the current member.
    pub fn chunk(&mut self) -> Result<()> {
        self.commands.send(Command::Chunk).map_err(|_| closed())
    }
}

fn run(port: &Arc<Port>, size: Option<u64>, opts: OpenOptions) -> Result<()> {
    if size.is_some_and(|n| n > opts.limits.max_input_bytes) {
        return Err(Error::limit());
    }
    let positional = size.map(|n| Source::new(Remote(port.clone(), n), n));
    let mut sequential: Box<dyn Read + Send> = match &positional {
        Some(s) => Box::new(s.range(0..s.len)),
        None => Box::new(Bounded {
            inner: Sequential(port.clone()),
            left: opts.limits.max_input_bytes,
        }),
    };
    let mut prefix = Vec::new();
    if opts.format.is_none() {
        (&mut sequential).take(4).read_to_end(&mut prefix)?;
    }
    let format = opts.format.unwrap_or_else(|| Format::from_prefix(&prefix));
    let mut input = io::Cursor::new(prefix).chain(sequential);
    match format {
        Format::Zip => {
            let src = match positional {
                Some(s) => s,
                None => {
                    let mut file = crate::temporary_file()?;
                    io::copy(&mut input, &mut file)?;
                    Source::file(file)?
                }
            };
            let mut buffer = vec![0; 46 + 3 * usize::from(u16::MAX)];
            let zip = ZipLocator::new()
                .locate_in_reader(src.reader.clone(), &mut buffer, src.len)
                .map_err(|(_, e)| Error::invalid(e))?;
            let count = zip.entries_hint();
            if count > opts.limits.max_entries {
                return Err(Error::limit());
            }
            port.send(ScanEvent::Opened(format, Some(count)))?;
            port.advance()?;
            let mut one = Archive::empty(format, src, opts);
            one.zip = Some(zip.clone());
            let mut iter = zip.entries(&mut buffer);
            let mut index = 0;
            while let Some(r) = iter.next_entry()? {
                if index >= count {
                    return Err(Error::invalid("incorrect ZIP entry count"));
                }
                let entry =
                    zip_index::metadata(&r, one.options()).map_err(|e| e.at(index as usize))?;
                serve(port, &mut one, entry, Location::Zip(r.wayfinder()), index)?;
                index += 1;
            }
            if index != count {
                return Err(Error::invalid("incorrect ZIP entry count"));
            }
        }
        Format::Tar | Format::TarGz => {
            port.send(ScanEvent::Opened(format, None))?;
            port.advance()?;
            let stream = if format == Format::TarGz {
                Some(Forward::new(Bounded {
                    inner: Gzip(MultiGzDecoder::new(GzipInput(input))),
                    left: opts.limits.expanded_tar_bytes(),
                }))
            } else if positional.is_none() {
                Some(Forward::new(input))
            } else {
                None
            };
            let src = match &stream {
                Some(f) => Source::new(f.clone(), u64::MAX),
                None => positional.ok_or_else(closed)?,
            };
            let mut one = Archive::empty(format, src.clone(), opts.clone());
            tar_index::visit(&src, &opts, |entry, loc, index| {
                serve(port, &mut one, entry, loc, index)
            })?;
            if let Some(f) = stream {
                f.finish()?
            }
        }
    }
    port.send(ScanEvent::End)
}
fn serve(port: &Port, one: &mut Archive, entry: Entry, loc: Location, index: u64) -> Result<()> {
    if index >= one.options().limits.max_entries {
        return Err(Error::limit());
    }
    one.reset_member();
    one.push(entry, loc)?;
    zip_index::read_target(one, 0)?;
    port.send(ScanEvent::Entry(Box::new(one.entries[0].clone())))?;
    let mut reader = None;
    loop {
        match port.command()? {
            Command::Next => return Ok(()),
            Command::Chunk => {
                if one.entries[0].kind != Kind::File {
                    return Err(Error::new("WRONG_ENTRY_KIND", "cannot read this member")
                        .at(index as usize));
                }
                let r = match &mut reader {
                    Some(r) => r,
                    None => reader.insert(one.payload(0, 0, None)?),
                };
                let mut b = vec![0; CHUNK];
                let n = r.read(&mut b).map_err(|error| {
                    if error.get_ref().is_some_and(|cause| cause.is::<Error>()) {
                        Error::from(error)
                    } else {
                        Error::new("INTEGRITY", error.to_string())
                    }
                    .at(index as usize)
                })?;
                b.truncate(n);
                port.send(ScanEvent::Bytes(b))?;
            }
            _ => return Err(closed()),
        }
    }
}
