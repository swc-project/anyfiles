//! Event adapter for sequential scans.
use super::processing::{fail, integer, js_error, lock, work};
use anyfiles_archive::{self as core, adapter, scan::ScanSession};
use anyfiles_napi::PanicSafe;
use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::sync::{Arc, Mutex};

#[napi(object, object_from_js = false)]
pub struct NativeScanEvent {
    pub kind: String,
    pub offset: Option<BigInt>,
    pub length: u32,
    pub metadata: Option<String>,
    pub bytes: Option<Buffer>,
}
#[napi]
pub struct NativeScan(Option<Arc<Mutex<ScanSession>>>);
fn next(s: &Mutex<ScanSession>) -> core::Result<NativeScanEvent> {
    let mut s = lock(s)?;
    let e = adapter::scan_reply(&mut s)?;
    Ok(NativeScanEvent {
        kind: e.kind.into(),
        offset: e.offset.map(BigInt::from),
        length: e.length as u32,
        metadata: e.metadata,
        bytes: e.bytes.map(Buffer::from),
    })
}
#[napi(catch_unwind)]
pub fn start_scan_sync(env: Env, size: Option<BigInt>, options: String) -> Result<NativeScan> {
    let start = || {
        ScanSession::new(
            size.map(integer).transpose()?,
            adapter::open_options(&options)?,
        )
    };
    start()
        .map(|s| NativeScan(Some(Arc::new(Mutex::new(s)))))
        .map_err(|e| js_error(&env, e))
}
impl NativeScan {
    fn session(&self) -> core::Result<&Arc<Mutex<ScanSession>>> {
        self.0
            .as_ref()
            .ok_or_else(|| fail("CLOSED", "scan is closed"))
    }
}
#[napi]
impl NativeScan {
    #[napi(catch_unwind)]
    pub fn close_sync(&mut self) {
        self.0.take();
    }
    #[napi(catch_unwind)]
    pub fn request_sync(&self, env: Env, chunk: bool) -> Result<()> {
        let run = || {
            let mut session = lock(self.session()?)?;
            if chunk {
                session.chunk()
            } else {
                session.advance()
            }
        };
        run().map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn data_sync(&self, env: Env, bytes: &[u8]) -> Result<()> {
        let run = || lock(self.session()?)?.data(bytes.to_vec());
        run().map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind)]
    pub fn event_sync(&self, env: Env) -> Result<NativeScanEvent> {
        self.session()
            .and_then(|s| next(s))
            .map_err(|e| js_error(&env, e))
    }
    #[napi(catch_unwind, ts_return_type = "Promise<NativeScanEvent>")]
    pub fn event(&self, env: Env) -> Result<AsyncTask<PanicSafe>> {
        let s = self.session().map_err(|e| js_error(&env, e))?.clone();
        Ok(work(move || next(&s)))
    }
}
