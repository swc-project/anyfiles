//! Native archive readers, member streams and sequential writers.
use std::fs::File;
use std::io::Read;
use std::sync::{Arc, Mutex};

use anyfiles_archive::{self as core, Archive, MemberReader, Source, adapter};
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

pub(super) fn js_error(env: &Env, e: core::Error) -> Error {
    let make = || -> Result<Error> {
        let code =
            e.io.as_ref()
                .and_then(anyfiles::source::errno_name)
                .unwrap_or(e.code);
        let mut value = env.create_error(Error::from_reason(e.message))?;
        value.set_named_property("code", code)?;
        if let Some(index) = e.index {
            value.set_named_property("index", index as f64)?
        }
        Ok(Error::from_unknown_without_coercion(value.to_unknown()))
    };
    make().unwrap_or_else(|e| e)
}
pub(super) fn fail(code: &'static str, message: &str) -> core::Error {
    core::Error {
        code,
        message: message.into(),
        io: None,
        index: None,
    }
}
pub(super) fn lock<T>(state: &Mutex<T>) -> core::Result<std::sync::MutexGuard<'_, T>> {
    state
        .lock()
        .map_err(|_| fail("CLOSED", "archive operation was interrupted"))
}
struct Work<T, F>(Option<F>, std::marker::PhantomData<T>);
impl<T, F> Task for Work<T, F>
where
    T: TypeName + ToNapiValue + Send + 'static,
    F: FnOnce() -> core::Result<T> + Send + 'static,
{
    type Output = core::Result<T>;
    type JsValue = T;
    fn compute(&mut self) -> Result<Self::Output> {
        let task = self
            .0
            .take()
            .ok_or_else(|| Error::from_reason("task already ran"))?;
        Ok(task())
    }
    fn resolve(&mut self, env: Env, res: Self::Output) -> Result<T> {
        res.map_err(|e| js_error(&env, e))
    }
}
pub(super) fn work<T: TypeName + ToNapiValue + Send + 'static>(
    f: impl FnOnce() -> core::Result<T> + Send + 'static,
) -> AsyncTask<PanicSafe> {
    async_task(Work(Some(f), std::marker::PhantomData))
}
fn open(data: Option<Vec<u8>>, path: Option<String>, opts: String) -> core::Result<NativeReader> {
    let source = match (data, path) {
        (Some(b), None) => Source::bytes(b),
        (None, Some(p)) => Source::file(File::open(p)?)?,
        _ => return Err(fail("ERR_INVALID_ARG_VALUE", "expected one archive source")),
    };
    read_source(source, opts)
}
pub(super) fn read_source(source: Source, opts: String) -> core::Result<NativeReader> {
    Ok(NativeReader(Some(Arc::new(Archive::open(
        source,
        adapter::open_options(&opts)?,
    )?))))
}
#[napi(catch_unwind)]
pub fn open_reader_sync(
    env: Env,
    data: Option<&[u8]>,
    path: Option<String>,
    options: String,
) -> Result<NativeReader> {
    open(data.map(<[u8]>::to_vec), path, options).map_err(|e| js_error(&env, e))
}
#[napi(catch_unwind, ts_return_type = "Promise<NativeReader>")]
pub fn open_reader(
    data: Option<&[u8]>,
    path: Option<String>,
    options: String,
) -> AsyncTask<PanicSafe> {
    let data = data.map(<[u8]>::to_vec);
    work(move || open(data, path, options))
}
#[napi]
pub struct NativeReader(Option<Arc<Archive>>);
impl NativeReader {
    pub(super) fn get(&self) -> Result<&Arc<Archive>> {
        self.0
            .as_ref()
            .ok_or_else(|| Error::from_reason("archive reader is closed"))
    }
}
#[napi]
impl NativeReader {
    #[napi(catch_unwind)]
    pub fn close_sync(&mut self) {
        self.0.take();
    }
    #[napi(catch_unwind)]
    pub fn find_sync(&self, env: Env, name: String) -> Result<u32> {
        self.get()?
            .find(&name)
            .map(|i| i as u32)
            .map_err(|e| js_error(&env, e))
    }

    #[napi(catch_unwind)]
    pub fn entry_sync(&self, env: Env, index: u32) -> Result<String> {
        adapter::entry_info(self.get()?, index as usize).map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn matching_sync(&self, name: String) -> Result<Vec<u32>> {
        Ok(adapter::matching_indices(self.get()?, &name)
            .into_iter()
            .map(|i| i as u32)
            .collect())
    }
    #[napi(catch_unwind)]
    pub fn info_sync(&self, env: Env) -> Result<String> {
        adapter::archive_info(self.get()?).map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn entries_sync(&self, env: Env) -> Result<String> {
        adapter::encode(&self.get()?.entries).map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<string>")]
    pub fn entries(&self) -> Result<AsyncTask<PanicSafe>> {
        let r = self.get()?.clone();
        Ok(work(move || adapter::encode(&r.entries)))
    }
    #[napi(catch_unwind)]
    pub fn read_sync(&self, env: Env, index: u32, follow: bool) -> Result<Buffer> {
        self.get()?
            .read(index as usize, follow)
            .map(Buffer::from)
            .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
    pub fn read(&self, index: u32, follow: bool) -> Result<AsyncTask<PanicSafe>> {
        let r = self.get()?.clone();
        Ok(work(move || {
            r.read(index as usize, follow).map(Buffer::from)
        }))
    }
    #[napi(catch_unwind)]
    pub fn verify_sync(&self, env: Env) -> Result<()> {
        self.get()?.verify().map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<void>")]
    pub fn verify(&self) -> Result<AsyncTask<PanicSafe>> {
        let r = self.get()?.clone();
        Ok(work(move || r.verify()))
    }
    #[napi(catch_unwind)]
    pub fn member_sync(
        &self,
        env: Env,
        index: u32,
        start: BigInt,
        end: Option<BigInt>,
        follow: bool,
    ) -> Result<NativeMember> {
        member(self.get()?, index, start, end, follow).map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<NativeMember>")]
    pub fn member(
        &self,
        index: u32,
        start: BigInt,
        end: Option<BigInt>,
        follow: bool,
    ) -> Result<AsyncTask<PanicSafe>> {
        let r = self.get()?.clone();
        Ok(work(move || member(&r, index, start, end, follow)))
    }
}
pub(super) fn integer(n: BigInt) -> core::Result<u64> {
    let (sign, n, ok) = n.get_u64();
    if sign || !ok {
        Err(fail("ERR_OUT_OF_RANGE", "invalid byte offset"))
    } else {
        Ok(n)
    }
}
pub(super) fn member(
    r: &Archive,
    index: u32,
    start: BigInt,
    end: Option<BigInt>,
    follow: bool,
) -> core::Result<NativeMember> {
    Ok(NativeMember(Some(Arc::new(Mutex::new(r.stream(
        index as usize,
        integer(start)?,
        end.map(integer).transpose()?,
        follow,
    )?)))))
}
#[napi]
pub struct NativeMember(pub(super) Option<Arc<Mutex<MemberReader>>>);
pub(super) fn chunk(r: &Mutex<MemberReader>) -> core::Result<Buffer> {
    let mut bytes = vec![0; 64 * 1024];
    let n = lock(r)?
        .read(&mut bytes)
        .map_err(|e| fail("INTEGRITY", &e.to_string()))?;
    bytes.truncate(n);
    Ok(bytes.into())
}
#[napi]
impl NativeMember {
    #[napi(catch_unwind)]
    pub fn close_sync(&mut self) {
        self.0.take();
    }
    #[napi(catch_unwind)]
    pub fn chunk_sync(&self, env: Env) -> Result<Buffer> {
        chunk(
            self.0
                .as_ref()
                .ok_or_else(|| Error::from_reason("member stream is closed"))?,
        )
        .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
    pub fn chunk(&self) -> Result<AsyncTask<PanicSafe>> {
        let r = self
            .0
            .clone()
            .ok_or_else(|| Error::from_reason("member stream is closed"))?;
        Ok(work(move || chunk(&r)))
    }
}

use core::adapter::{WriterEvent, WriterSession};
#[napi(object)]
pub struct NativeEvent {
    pub kind: String,
    pub bytes: Option<Buffer>,
    pub metadata: Option<String>,
}
fn event(writer: &Mutex<WriterSession>) -> core::Result<NativeEvent> {
    let mut bytes = None;
    let mut metadata = None;
    let kind = match lock(writer)?.event()? {
        WriterEvent::Extracted(status) => status,
        WriterEvent::Entry => "entry",
        WriterEvent::Data => "data",
        WriterEvent::Output(data) => {
            bytes = Some(data.into());
            "output"
        }
        WriterEvent::Completed(e) => {
            metadata = Some(adapter::encode(&e)?);
            "completed"
        }
        #[cfg(target_os = "wasi")]
        WriterEvent::Host(action) => {
            metadata = Some(action);
            "host"
        }
        WriterEvent::Done => "done",
    };
    Ok(NativeEvent {
        kind: kind.into(),
        bytes,
        metadata,
    })
}
#[napi]
pub struct NativeWriter(Option<Arc<Mutex<WriterSession>>>);
impl NativeWriter {
    fn session(&self) -> core::Result<&Arc<Mutex<WriterSession>>> {
        self.0
            .as_ref()
            .ok_or_else(|| fail("CLOSED", "archive writer is closed"))
    }
}
#[napi(catch_unwind)]
pub fn start_writer_sync(env: Env, options: String) -> Result<NativeWriter> {
    adapter::create_options(&options)
        .and_then(WriterSession::new)
        .map(|w| NativeWriter(Some(Arc::new(Mutex::new(w)))))
        .map_err(|e| js_error(&env, e))
}
#[napi(catch_unwind)]
pub fn start_extraction_sync(
    env: Env,
    path: String,
    options: String,
    limits: String,
) -> Result<NativeWriter> {
    WriterSession::extraction(path.into(), &options, &limits)
        .map(|s| NativeWriter(Some(Arc::new(Mutex::new(s)))))
        .map_err(|e| js_error(&env, e))
}
#[napi]
impl NativeWriter {
    #[napi(catch_unwind)]
    pub fn close_sync(&mut self) {
        self.0.take();
    }
    #[napi(catch_unwind)]
    pub fn extract_entry_sync(&self, env: Env, metadata: Option<String>) -> Result<()> {
        self.session()
            .and_then(|s| lock(s)?.extract_entry(metadata.as_deref()))
            .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn end_extraction_sync(&mut self) {
        if let Some(session) = self.0.take()
            && let Ok(mut s) = session.lock()
        {
            s.close()
        }
    }
    #[napi(catch_unwind)]
    pub fn entry_sync(&self, env: Env, meta: Option<String>) -> Result<()> {
        let run =
            || lock(self.session()?)?.entry(meta.as_deref().map(adapter::decode).transpose()?);
        run().map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn data_sync(&self, env: Env, data: Option<&[u8]>) -> Result<()> {
        self.session()
            .and_then(|w| lock(w))
            .and_then(|mut w| w.data(data.map(<[u8]>::to_vec)))
            .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn event_sync(&self, env: Env) -> Result<NativeEvent> {
        self.session()
            .and_then(|w| event(w))
            .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<NativeEvent>")]
    pub fn event(&self, env: Env) -> Result<AsyncTask<PanicSafe>> {
        let w = self.session().map_err(|e| js_error(&env, e))?.clone();
        Ok(work(move || event(&w)))
    }
}

#[napi(catch_unwind)]
pub fn planned_length_sync(env: Env, options: String, entries: String) -> Result<Option<BigInt>> {
    adapter::planned_length(&options, &entries)
        .map(|n| n.map(BigInt::from))
        .map_err(|e| js_error(&env, e))
}

/// Pass a host-created private directory to WASI before processing archives.
#[napi(catch_unwind)]
pub fn configure_scratch_sync(_env: Env, _path: String) -> Result<()> {
    #[cfg(target_os = "wasi")]
    core::set_scratch_directory(_path.as_ref()).map_err(|e| js_error(&_env, e))?;
    Ok(())
}
