//! A [`BlobStore`] on the encrypted-file API (`nanny_api_server`), for one space.
//!
//! It sits under `EncryptingBlobs`, so every key it gets is an opaque 32-hex id and every body an
//! `NPE1` envelope; it refuses anything else, so a wiring mistake can never send plaintext.
//!
//! Like the Drive store, writes never touch the network: [`put`](BlobStore::put) and
//! [`remove`](BlobStore::remove) queue the change, and [`ApiStore::flush`] sends the queue one id
//! at a time. An id leaves the queue only after the API confirms it (and only if no newer change
//! for it arrived meanwhile). The queue lives in memory; after a reload, "Sync now" writes
//! everything again. HTTP, the access token and timers are ports.

use nanny_archive_files::{BlobError, BlobStore};
use nanny_http::{HttpClient, HttpError, HttpRequest, HttpResponse, Method, Sleep};
use serde::Deserialize;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

/// Waits before the 2nd, 3rd and 4th attempt of a request that failed with 429, 5xx or a
/// network error.
pub const BACKOFF_MS: [u32; 3] = [1_000, 2_000, 4_000];

/// Port: a current access token (the browser refreshes it as needed), or why there is none.
#[allow(async_fn_in_trait)]
pub trait TokenSource {
    async fn access_token(&self) -> Result<String, SyncError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncError {
    /// No token, or the API said 401: sign in again.
    SignIn,
    /// Signed in, but this account may not do that (403).
    NotAllowed,
    /// The API refused the request (another 4xx), or answered something unreadable.
    Refused(u16, String),
    /// Still failing (429, 5xx or no network) after every retry.
    Unavailable(String),
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyncError::SignIn => f.write_str("Sign in to the cloud copy again."),
            SyncError::NotAllowed => f.write_str("This account may not do that."),
            SyncError::Refused(s, m) => write!(f, "The cloud refused the request ({s}): {m}"),
            SyncError::Unavailable(m) => write!(f, "The cloud is not reachable right now: {m}"),
        }
    }
}

impl std::error::Error for SyncError {}

#[derive(Clone, Debug)]
enum Change {
    Put(Rc<Vec<u8>>),
    Remove,
}

#[derive(Debug, Default)]
struct Queue {
    next: u64,
    /// Per id: the latest change and its sequence number.
    changes: BTreeMap<String, (u64, Change)>,
}

/// One space of the API, as a queueing [`BlobStore`]. Clones share the queue.
#[derive(Clone)]
pub struct ApiStore<H, T, Z> {
    base: String,
    space: &'static str,
    http: H,
    token: T,
    sleep: Z,
    queue: Rc<RefCell<Queue>>,
    active: Rc<Cell<bool>>,
    /// A flush is running; another call leaves the queue to it (it runs until the queue is empty).
    flushing: Rc<Cell<bool>>,
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize)]
struct Listing {
    ids: Vec<String>,
    #[serde(default)]
    next: Option<String>,
}

impl<H: HttpClient, T: TokenSource, Z: Sleep> ApiStore<H, T, Z> {
    /// `base` is the API's origin (no trailing slash); `space` is `owner` or `nanny`.
    pub fn new(base: impl Into<String>, space: &'static str, http: H, token: T, sleep: Z) -> Self {
        ApiStore {
            base: base.into().trim_end_matches('/').to_string(),
            space,
            http,
            token,
            sleep,
            queue: Rc::default(),
            active: Rc::new(Cell::new(true)),
            flushing: Rc::default(),
        }
    }

    /// Turn queueing on or off (off while signed out or before keys exist).
    pub fn set_active(&self, active: bool) {
        self.active.set(active);
    }

    /// Changes not yet confirmed by the API.
    pub fn pending(&self) -> usize {
        self.queue.borrow().changes.len()
    }

    fn url(&self, id: Option<&str>) -> String {
        match id {
            Some(id) => format!("{}/v1/{}/{id}", self.base, self.space),
            None => format!("{}/v1/{}", self.base, self.space),
        }
    }

    /// Send one request with the bearer token, retrying 429, 5xx and network errors.
    async fn send(
        &self,
        method: Method,
        url: String,
        body: Vec<u8>,
    ) -> Result<HttpResponse, SyncError> {
        let token = self.token.access_token().await?;
        let mut headers = vec![("Authorization".to_string(), format!("Bearer {token}"))];
        if method == Method::Put {
            headers.push((
                "Content-Type".to_string(),
                "application/octet-stream".to_string(),
            ));
        }
        let req = HttpRequest {
            method,
            url,
            headers,
            body,
        };
        let mut attempt = 0;
        loop {
            let why = match self.http.send(req.clone()).await {
                Ok(r) if (200..300).contains(&r.status) || r.status == 404 => return Ok(r),
                Ok(r) if r.status == 401 => return Err(SyncError::SignIn),
                Ok(r) if r.status == 403 => return Err(SyncError::NotAllowed),
                Ok(r) if r.status == 429 || r.status >= 500 => format!("status {}", r.status),
                Ok(r) => {
                    let msg = String::from_utf8_lossy(&r.body).into_owned();
                    return Err(SyncError::Refused(r.status, msg));
                }
                Err(HttpError(e)) => e,
            };
            match BACKOFF_MS.get(attempt) {
                Some(ms) => {
                    self.sleep.sleep(*ms).await;
                    attempt += 1;
                }
                None => return Err(SyncError::Unavailable(why)),
            }
        }
    }

    /// Send every queued change, in id order, including changes queued while it runs. Stops at
    /// the first failure, leaving it and the rest queued. Returns how many changes the API
    /// confirmed. While one flush runs, another call returns `Ok(0)` at once, so the same change
    /// is never sent twice at the same time.
    pub async fn flush(&self) -> Result<usize, SyncError> {
        if self.flushing.replace(true) {
            return Ok(0);
        }
        let r = self.flush_all().await;
        self.flushing.set(false);
        r
    }

    /// Whether a flush is running.
    pub fn is_flushing(&self) -> bool {
        self.flushing.get()
    }

    async fn flush_all(&self) -> Result<usize, SyncError> {
        let mut done = 0;
        loop {
            let next = {
                let q = self.queue.borrow();
                q.changes
                    .iter()
                    .next()
                    .map(|(id, (seq, ch))| (id.clone(), *seq, ch.clone()))
            };
            let Some((id, seq, change)) = next else {
                return Ok(done);
            };
            let url = self.url(Some(&id));
            let res = match &change {
                Change::Put(bytes) => self.send(Method::Put, url, bytes.to_vec()).await?,
                Change::Remove => self.send(Method::Delete, url, Vec::new()).await?,
            };
            if matches!(change, Change::Put(_)) && res.status == 404 {
                return Err(SyncError::Refused(404, "no such route".into()));
            }
            let mut q = self.queue.borrow_mut();
            if q.changes.get(&id).is_some_and(|(s, _)| *s == seq) {
                q.changes.remove(&id);
            }
            done += 1;
        }
    }

    /// The envelope stored under `id`, if any.
    pub async fn get(&self, id: &str) -> Result<Option<Vec<u8>>, SyncError> {
        if !valid_id(id) {
            return Ok(None);
        }
        let res = self
            .send(Method::Get, self.url(Some(id)), Vec::new())
            .await?;
        Ok((res.status != 404).then_some(res.body))
    }

    /// Every id in the space, following the API's pages.
    pub async fn list(&self) -> Result<Vec<String>, SyncError> {
        let mut all = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let url = match &after {
                Some(a) => format!("{}?after={a}", self.url(None)),
                None => self.url(None),
            };
            let res = self.send(Method::Get, url, Vec::new()).await?;
            let page: Listing = serde_json::from_slice(&res.body)
                .map_err(|e| SyncError::Refused(res.status, format!("bad listing: {e}")))?;
            all.extend(page.ids);
            match page.next {
                Some(n) if after.as_deref() != Some(n.as_str()) => after = Some(n),
                _ => return Ok(all),
            }
        }
    }

    fn enqueue(&self, id: &str, change: Change) {
        let mut q = self.queue.borrow_mut();
        q.next += 1;
        let seq = q.next;
        q.changes.insert(id.to_string(), (seq, change));
    }
}

impl<H: HttpClient, T: TokenSource, Z: Sleep> BlobStore for ApiStore<H, T, Z> {
    async fn put(
        &self,
        key: &str,
        _name: &str,
        _mime: &str,
        bytes: &[u8],
    ) -> Result<(), BlobError> {
        if !valid_id(key) || !bytes.starts_with(b"NPE1") {
            return Err(BlobError(
                "the cloud store takes only sealed files under opaque ids".into(),
            ));
        }
        self.enqueue(key, Change::Put(Rc::new(bytes.to_vec())));
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        if !valid_id(key) {
            return Err(BlobError("not an object id".into()));
        }
        self.enqueue(key, Change::Remove);
        Ok(())
    }

    fn is_active(&self) -> bool {
        self.active.get()
    }
}

#[cfg(test)]
mod tests;
