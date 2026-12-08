//! Request bounded positional reads from the owner of a JavaScript source.
//! Each operation has its own channels, so member streams can run concurrently.
use std::cell::RefCell;
use std::io;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use super::processing::{
    NativeMember, NativeReader, chunk, fail, integer, js_error, lock, member, read_source, work,
};
use anyfiles_archive::{self as core, Source};
use anyfiles_napi::PanicSafe;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::sync::{Arc, Mutex};

struct Port {
    requests: SyncSender<core::Result<RangeEvent>>,
    replies: Receiver<Vec<u8>>,
}
thread_local! {static PORT:RefCell<Option<Port>>=const {RefCell::new(None)};}

struct Positioned(u64);

impl core::ReaderAt for Positioned {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        let len = (self.0.saturating_sub(offset))
            .min(buf.len() as u64)
            .min(65536) as usize;
        if len == 0 {
            return Ok(0);
        }
        PORT.with_borrow(|p| {
            let p = p
                .as_ref()
                .ok_or_else(|| io::Error::other("range source needs an active operation"))?;
            p.requests
                .send(Ok(RangeEvent {
                    offset: Some(offset.into()),
                    length: Some(len as u32),
                    ..RangeEvent::default()
                }))
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            let data = p
                .replies
                .recv()
                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
            if data.len() != len {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short positional read",
                ));
            }
            buf[..len].copy_from_slice(&data);
            Ok(len)
        })
    }
}

#[derive(Default)]
#[napi(object, object_from_js = false)]
pub struct RangeEvent {
    pub offset: Option<BigInt>,
    pub length: Option<u32>,
    pub reader: Option<NativeReader>,
    pub member: Option<NativeMember>,
    pub bytes: Option<Buffer>,
}

#[napi]
pub struct RangeOperation {
    replies: Option<SyncSender<Vec<u8>>>,
    events: Option<Arc<Mutex<Receiver<core::Result<RangeEvent>>>>>,
}
fn spawn(f: impl FnOnce() -> core::Result<RangeEvent> + Send + 'static) -> Result<RangeOperation> {
    let (requests, events) = sync_channel(0);
    let (replies, input) = sync_channel(0);
    std::thread::Builder::new()
        .name("archive-range".into())
        .spawn(move || {
            PORT.set(Some(Port {
                requests: requests.clone(),
                replies: input,
            }));
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                .unwrap_or_else(|_| Err(fail("INVALID_ARCHIVE", "archive operation interrupted")));
            PORT.set(None);
            let _ = requests.send(done);
        })
        .map_err(|e| Error::from_reason(e.to_string()))?;
    Ok(RangeOperation {
        replies: Some(replies),
        events: Some(Arc::new(Mutex::new(events))),
    })
}

fn receive(r: &Mutex<Receiver<core::Result<RangeEvent>>>) -> core::Result<RangeEvent> {
    lock(r)?
        .recv()
        .map_err(|_| fail("CLOSED", "range operation closed"))?
}
#[napi]
impl RangeOperation {
    #[napi(catch_unwind)]
    pub fn respond_sync(&self, data: &[u8]) -> Result<()> {
        self.replies
            .as_ref()
            .ok_or_else(|| Error::from_reason("range operation closed"))?
            .send(data.to_vec())
            .map_err(|_| Error::from_reason("range operation closed"))
    }
    #[napi(catch_unwind)]
    pub fn next_sync(&self, env: Env) -> Result<RangeEvent> {
        receive(
            self.events
                .as_ref()
                .ok_or_else(|| Error::from_reason("range operation closed"))?,
        )
        .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<RangeEvent>")]
    pub fn next(&self) -> Result<AsyncTask<PanicSafe>> {
        let r = self
            .events
            .clone()
            .ok_or_else(|| Error::from_reason("range operation closed"))?;
        Ok(work(move || receive(&r)))
    }
    #[napi(catch_unwind)]
    pub fn close_sync(&mut self) {
        self.replies.take();
        self.events.take();
    }
}
#[napi(catch_unwind)]
pub fn open_positioned_sync(env: Env, size: BigInt, options: String) -> Result<RangeOperation> {
    let size = integer(size).map_err(|e| js_error(&env, e))?;
    spawn(move || {
        Ok(RangeEvent {
            reader: Some(read_source(Source::new(Positioned(size), size), options)?),
            ..RangeEvent::default()
        })
    })
}
#[napi(catch_unwind)]
pub fn positioned_read_sync(r: &NativeReader, index: u32, follow: bool) -> Result<RangeOperation> {
    let r = r.get()?.clone();
    spawn(move || {
        Ok(RangeEvent {
            bytes: Some(r.read(index as usize, follow)?.into()),
            ..RangeEvent::default()
        })
    })
}
#[napi(catch_unwind)]
pub fn positioned_verify_sync(r: &NativeReader) -> Result<RangeOperation> {
    let r = r.get()?.clone();
    spawn(move || {
        r.verify()?;
        Ok(RangeEvent::default())
    })
}
#[napi(catch_unwind)]
pub fn positioned_member_sync(
    r: &NativeReader,
    index: u32,
    start: BigInt,
    end: Option<BigInt>,
    follow: bool,
) -> Result<RangeOperation> {
    let r = r.get()?.clone();
    spawn(move || {
        Ok(RangeEvent {
            member: Some(member(&r, index, start, end, follow)?),
            ..RangeEvent::default()
        })
    })
}
#[napi(catch_unwind)]
pub fn positioned_chunk_sync(m: &NativeMember) -> Result<RangeOperation> {
    let m =
        m.0.clone()
            .ok_or_else(|| Error::from_reason("member stream closed"))?;
    spawn(move || {
        Ok(RangeEvent {
            bytes: Some(chunk(&m)?),
            ..RangeEvent::default()
        })
    })
}
