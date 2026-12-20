//! Browser implementations of the Google Drive store's ports: `fetch` for [`HttpClient`],
//! `setTimeout` for [`Sleep`], and IndexedDB for [`StateStore`].

use js_sys::{Promise, Uint8Array};
use nanny_blob_gdrive::{
    HttpClient, HttpError, HttpRequest, HttpResponse, Sleep, StateStore, SyncState,
};
use nanny_store_indexeddb::IndexedDbStore;
use std::cell::Cell;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Headers, Request, RequestCache, RequestCredentials, RequestInit, RequestMode, Response,
};

/// The only host the Drive store may call; the page's `connect-src` allows exactly this.
const DRIVE_HOST: &str = "https://www.googleapis.com/";

/// Settings keys in IndexedDB. Neither holds the token: it lives in memory only.
pub const SYNC_KEY: &str = "gdrive-sync";
pub const ON_KEY: &str = "gdrive-on";

fn js_error(e: JsValue) -> HttpError {
    HttpError(
        e.dyn_ref::<js_sys::Error>()
            .map(|e| String::from(e.message()))
            .or_else(|| e.as_string())
            .unwrap_or_else(|| "request failed".into()),
    )
}

/// `fetch`, without cookies or cache. An expired token is answered with a 401 without calling
/// Google, so the store asks the owner to reconnect.
pub struct FetchClient {
    /// When the token stops being good, in ms since the epoch.
    pub expires_at: Rc<Cell<f64>>,
}

impl HttpClient for FetchClient {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, HttpError> {
        if !req.url.starts_with(DRIVE_HOST) {
            return Err(HttpError(format!("refused to call {}", req.url)));
        }
        if js_sys::Date::now() >= self.expires_at.get() {
            return Ok(HttpResponse {
                status: 401,
                body: Vec::new(),
            });
        }
        fetch(req).await
    }
}

/// `fetch` without cookies or cache, for any port adapter that already checked the URL.
pub async fn fetch(req: HttpRequest) -> Result<HttpResponse, HttpError> {
    let init = RequestInit::new();
    init.set_method(req.method.as_str());
    init.set_mode(RequestMode::Cors);
    init.set_credentials(RequestCredentials::Omit);
    init.set_cache(RequestCache::NoStore);
    let headers = Headers::new().map_err(js_error)?;
    for (k, v) in &req.headers {
        headers.set(k, v).map_err(js_error)?;
    }
    init.set_headers(&headers);
    if !req.body.is_empty() {
        init.set_body(&Uint8Array::from(req.body.as_slice()));
    }
    let request = Request::new_with_str_and_init(&req.url, &init).map_err(js_error)?;
    let resp: Response = JsFuture::from(crate::platform::window().fetch_with_request(&request))
        .await
        .map_err(js_error)?
        .unchecked_into();
    let status = resp.status();
    let buf = JsFuture::from(resp.array_buffer().map_err(js_error)?)
        .await
        .map_err(js_error)?;
    Ok(HttpResponse {
        status,
        body: Uint8Array::new(&buf).to_vec(),
    })
}

#[derive(Clone, Copy, Default)]
pub struct TimeoutSleep;

impl Sleep for TimeoutSleep {
    async fn sleep(&self, ms: u32) {
        let p = Promise::new(&mut |resolve, _| {
            let _ = crate::platform::window()
                .set_timeout_with_callback_and_timeout_and_arguments_0(
                    &resolve,
                    ms.min(i32::MAX as u32) as i32,
                );
        });
        let _ = JsFuture::from(p).await;
    }
}

/// The sync state (folder and file ids, hashes, the pending set) in IndexedDB. Once `live` is
/// false (after Disconnect) saves are ignored, so a write still in flight cannot bring the old
/// state back.
pub struct IdbState {
    pub db: IndexedDbStore,
    pub live: Rc<Cell<bool>>,
}

impl StateStore for IdbState {
    async fn load(&self) -> Option<SyncState> {
        self.db.get_value(SYNC_KEY).await.ok().flatten()
    }

    async fn save(&self, state: &SyncState) {
        if !self.live.get() {
            return;
        }
        if let Err(e) = self.db.put_value(SYNC_KEY, state).await {
            web_sys::console::warn_1(&format!("Google Drive sync state not saved: {e}").into());
        }
    }
}
