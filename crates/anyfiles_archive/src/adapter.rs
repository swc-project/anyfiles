//! Shared option decoding and metadata for the two language bindings.
//! Payloads travel through readers and writers separately from their metadata.

use crate::{
    Archive, Comment, CreateOptions, Error, Format, Limits, OpenOptions, Result, TextEncoding,
};
use serde::Deserialize;

/// Decode one option or metadata record at the language boundary.
pub fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|err| Error::new("ERR_INVALID_ARG_VALUE", err.to_string()))
}
/// Encode a metadata record.
pub fn encode<T: serde::Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(Error::invalid)
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Options {
    format: Option<Format>,
    limits: Limits,
    tar_encoding: Option<String>,
    zip_encoding: Option<String>,
    zip_comment_encoding: Option<String>,
    dos_timezone: Option<String>,
    zip_timestamp: Option<String>,
    zip_separators: Option<String>,
}
fn variant(value: Option<&str>, default: &str, other: &str) -> Result<bool> {
    match value.unwrap_or(default) {
        v if v == default => Ok(false),
        v if v == other => Ok(true),
        v => Err(Error::new(
            "ERR_INVALID_ARG_VALUE",
            format!("invalid option {v:?}"),
        )),
    }
}
/// Decode the common indexed and sequential reader options.
pub fn open_options(text: &str) -> Result<OpenOptions> {
    let args: Options = decode(text)?;
    Ok(OpenOptions {
        format: args.format,
        limits: args.limits,
        tar_encoding: TextEncoding::for_label(args.tar_encoding.as_deref().unwrap_or("utf-8"))?,
        zip_encoding: TextEncoding::for_label(args.zip_encoding.as_deref().unwrap_or("cp437"))?,
        zip_comment_encoding: args
            .zip_comment_encoding
            .as_deref()
            .map(TextEncoding::for_label)
            .transpose()?,
        local_time: variant(args.dos_timezone.as_deref(), "utc", "local")?,
        dos_timestamp: variant(args.zip_timestamp.as_deref(), "auto", "dos")?,
        windows_separators: variant(args.zip_separators.as_deref(), "strict", "windows")?,
    })
}
/// Encode a single indexed member without serializing the rest of the archive.
pub fn entry_info(archive: &Archive, index: usize) -> Result<String> {
    let entry = archive
        .entries
        .get(index)
        .ok_or_else(|| Error::new("ENTRY_NOT_FOUND", "invalid member index"))?;
    encode(entry)
}

/// Return matching indices in archive order, including duplicate names.
pub fn matching_indices(archive: &Archive, name: &str) -> Vec<usize> {
    archive
        .entries
        .iter()
        .enumerate()
        .filter_map(|(i, entry)| (entry.name == name).then_some(i))
        .collect()
}

/// Return the archive-level metadata, without copying the member list.
pub fn archive_info(archive: &Archive) -> Result<String> {
    encode(&(
        &archive.format,
        archive.entries.len(),
        &archive.comment,
        &archive.raw_comment,
    ))
}

pub(crate) fn string_size<S: serde::Serializer>(
    n: &u64,
    s: S,
) -> std::result::Result<S::Ok, S::Error> {
    s.collect_str(n)
}
pub(crate) fn read_size<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<u64, D::Error> {
    String::deserialize(d)?
        .parse()
        .map_err(serde::de::Error::custom)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriterOptions {
    format: Format,
    level: Option<u32>,
    comment: Option<Comment>,
    encoding: Option<String>,
    zip64: Option<String>,
    zip_data_descriptors: Option<String>,
    reproducible: Option<bool>,
    limits: Option<Limits>,
}
/// Decode a set of writer options.
pub fn create_options(text: &str) -> Result<CreateOptions> {
    let args: WriterOptions = decode(text)?;
    Ok(CreateOptions {
        format: args.format,
        level: args.level.unwrap_or(6),
        limits: args.limits.unwrap_or_default(),
        comment: args.comment,
        encoding: TextEncoding::for_label(args.encoding.as_deref().unwrap_or("utf-8"))?,
        force_zip64: variant(args.zip64.as_deref(), "auto", "always")?,
        no_descriptors: variant(args.zip_data_descriptors.as_deref(), "auto", "never")?,
        reproducible: args.reproducible.unwrap_or(false),
    })
}
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};

use crate::{ArchiveWriter, Entry, WriteEntry};

/// The next operation required to advance a sequential writer.
pub enum WriterEvent {
    /// Ask the producer for the next member.
    Entry,
    /// Report the previous extraction outcome and ask for the next member.
    Extracted(&'static str),
    /// Ask for the current member's next chunk.
    Data,
    /// Deliver encoded output to the consumer.
    Output(Vec<u8>),
    /// Deliver final metadata before pulling another entry.
    Completed(Box<Entry>),
    /// Apply validated filesystem metadata using the WASI host, then acknowledge it.
    #[cfg(target_os = "wasi")]
    Host(String),
    /// End of output.
    Done,
}

enum Command {
    Entry(Box<WriteEntry>),
    Extract(Box<crate::extract::Member>),
    Data(Vec<u8>),
    End,
}
type Events = SyncSender<Result<WriterEvent>>;
fn closed() -> Error {
    Error::new("CLOSED", "archive writer is closed")
}
struct Sink(Events);
impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = buf.len().min(64 * 1024);
        self.0
            .send(Ok(WriterEvent::Output(buf[..n].to_owned())))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct Input<'a> {
    commands: &'a Receiver<Command>,
    events: &'a Events,
    pending: io::Cursor<Vec<u8>>,
    done: bool,
}
impl Read for Input<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while !self.done && !buf.is_empty() {
            let n = self.pending.read(buf)?;
            if n != 0 {
                return Ok(n);
            }
            self.events
                .send(Ok(WriterEvent::Data))
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            match self.commands.recv() {
                Ok(Command::Data(b)) => self.pending = io::Cursor::new(b),
                Ok(Command::End) => self.done = true,
                _ => return Err(io::Error::from(io::ErrorKind::BrokenPipe)),
            }
        }
        Ok(0)
    }
}

/// Feed a native writer from a language iterator without collecting its inputs or output.
/// Dropping the session drops both channels, canceling an outstanding read or write.
pub struct WriterSession {
    commands: SyncSender<Command>,
    events: Receiver<Result<WriterEvent>>,
    awaiting: Option<bool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl WriterSession {
    /// Start a writer with bounded hand-off queues.
    pub fn new(options: CreateOptions) -> Result<Self> {
        Self::spawn("archive-writer", move |rx, events| {
            let mut writer = ArchiveWriter::new(Sink(events.clone()), options)?;
            loop {
                events.send(Ok(WriterEvent::Entry)).map_err(|_| closed())?;
                let spec = match rx.recv() {
                    Ok(Command::Entry(spec)) => spec,
                    Ok(Command::End) => break,
                    _ => return Err(closed()),
                };
                let input = Input {
                    commands: rx,
                    events,
                    pending: io::Cursor::new(Vec::new()),
                    done: false,
                };
                let value = writer.append(*spec, input)?;
                events
                    .send(Ok(WriterEvent::Completed(Box::new(value))))
                    .map_err(|_| closed())?;
            }
            writer.finish()?;
            Ok(())
        })
    }
    /// Extract and publish each completed member on a single worker.
    pub fn extraction(path: std::path::PathBuf, options: &str, limits: &str) -> Result<Self> {
        let options = decode(options)?;
        let limits = decode(limits)?;
        Self::spawn("archive-extract", move |rx, events| {
            #[cfg(target_os = "wasi")]
            let host = {
                let events = events.clone();
                let commands = rx;
                Box::new(move |action: crate::extract::HostAction<'_>| {
                    events
                        .send(Ok(WriterEvent::Host(encode(&action)?)))
                        .map_err(|_| closed())?;
                    match commands.recv() {
                        Ok(Command::End) => Ok(()),
                        _ => Err(closed()),
                    }
                })
            };
            let mut extraction = crate::extract::Extraction::new(
                &path,
                &options,
                limits,
                #[cfg(target_os = "wasi")]
                host,
            )?;
            let mut next = WriterEvent::Entry;
            loop {
                events.send(Ok(next)).map_err(|_| closed())?;
                let member = match rx.recv() {
                    Ok(Command::Extract(m)) => m,
                    Ok(Command::End) => break,
                    _ => return Err(closed()),
                };
                let data = Input {
                    commands: rx,
                    events,
                    pending: io::Cursor::new(Vec::new()),
                    done: false,
                };
                next = WriterEvent::Extracted(member.publish(&mut extraction, data)?);
            }
            extraction.finish()
        })
    }
    fn spawn(
        name: &str,
        run: impl FnOnce(&Receiver<Command>, &Events) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(0);
        let (events, output) = mpsc::sync_channel(0);
        let worker = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let result = run(&rx, &events).map(|()| WriterEvent::Done);
                let _ = events.send(result);
            })?;
        Ok(Self {
            commands: tx,
            events: output,
            awaiting: None,
            worker: Some(worker),
        })
    }
    /// Disconnect pending input and wait until staged files have been removed.
    pub fn close(&mut self) {
        let (unused_tx, unused_rx) = mpsc::sync_channel(0);
        drop(std::mem::replace(&mut self.commands, unused_tx));
        drop(unused_rx);
        let (unused_tx, unused_rx) = mpsc::sync_channel(0);
        drop(std::mem::replace(&mut self.events, unused_rx));
        drop(unused_tx);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
    /// Supply the selected member metadata or finish extraction.
    pub fn extract_entry(&mut self, metadata: Option<&str>) -> Result<()> {
        let member = metadata.map(decode).transpose()?;
        self.send(member.map_or(Command::End, Command::Extract), true)
    }
    /// Receive output, completion metadata, or a request for input.
    pub fn event(&mut self) -> Result<WriterEvent> {
        if self.awaiting.is_some() {
            return Err(Error::new("ERR_INVALID_ARG_VALUE", "writer needs input"));
        }
        let value = self.events.recv().map_err(|_| closed())??;
        self.awaiting = match value {
            WriterEvent::Entry | WriterEvent::Extracted(_) => Some(true),
            WriterEvent::Data => Some(false),
            #[cfg(target_os = "wasi")]
            WriterEvent::Host(_) => Some(false),
            _ => None,
        };
        Ok(value)
    }
    fn send(&mut self, c: Command, entry: bool) -> Result<()> {
        if self.awaiting != Some(entry) {
            return Err(Error::new(
                "ERR_INVALID_ARG_VALUE",
                "unexpected writer input",
            ));
        }
        self.awaiting = None;
        self.commands.send(c).map_err(|_| closed())
    }
    /// Supply the requested entry, or finish the archive.
    pub fn entry(&mut self, entry: Option<WriteEntry>) -> Result<()> {
        self.send(
            entry.map_or(Command::End, |e| Command::Entry(Box::new(e))),
            true,
        )
    }
    /// Supply the requested bytes, or finish the current member.
    pub fn data(&mut self, data: Option<Vec<u8>>) -> Result<()> {
        self.send(data.map_or(Command::End, Command::Data), false)
    }
}

/// Return an exact stored ZIP length if all payload sizes are known.
pub fn planned_length(options: &str, entries: &str) -> Result<Option<u64>> {
    crate::zip_writer::planned_length(&create_options(options)?, decode(entries)?)
}

/// Cursor event fields, including an optional byte payload kept outside JSON.
pub struct ScanReply {
    /// Input, opened, entry, bytes, or end.
    pub kind: &'static str,
    /// Positional source offset, or None for sequential input.
    pub offset: Option<u64>,
    /// Maximum bytes to request from the source.
    pub length: usize,
    /// Archive or entry metadata.
    pub metadata: Option<String>,
    /// Current member output.
    pub bytes: Option<Vec<u8>>,
}
/// Convert a scan event for either binding.
pub fn scan_reply(session: &mut crate::scan::ScanSession) -> Result<ScanReply> {
    use crate::scan::ScanEvent;
    let event = session.event()?;
    let mut reply = ScanReply {
        kind: "end",
        offset: None,
        length: 0,
        metadata: None,
        bytes: None,
    };
    match event {
        ScanEvent::Input(offset, length) => {
            reply.kind = "input";
            reply.offset = offset;
            reply.length = length;
        }
        ScanEvent::Opened(format, count) => {
            reply.kind = "opened";
            reply.metadata = Some(encode(&(format, count))?);
        }
        ScanEvent::Entry(entry) => {
            reply.kind = "entry";
            reply.metadata = Some(encode(&entry)?);
        }
        ScanEvent::Bytes(bytes) => {
            reply.kind = "bytes";
            reply.bytes = Some(bytes);
        }
        ScanEvent::End => {}
    }
    Ok(reply)
}
