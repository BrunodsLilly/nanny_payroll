//! A [`BlobStore`] on Google Drive v3, using only what the `drive.file` scope allows: the app
//! sees only the files it created.
//!
//! Layout in the owner's Drive: a root folder `Nanny payroll`, subfolders created on demand from
//! the `/`-separated blob names (`2026`, `2026/Pay statements`), and one file per key. Every
//! folder and file carries an app property ([`APP_PROPERTY`]) saying what it is (`root`,
//! `folder:<path>`, `file:<key>`), and is found by that property, never by name, so lost state or
//! a rename in Drive never makes a duplicate.
//!
//! A name that starts with `/` goes to a top-level folder of its own (`/Shared/2026/a.pdf`),
//! beside the root and not inside it, so the owner can share that folder and nothing else.
//! [`GDriveStore::access`] tells who besides the owner can open such a folder; the store itself
//! never shares anything.
//!
//! Writes never touch the network: [`put`](BlobStore::put) and [`remove`](BlobStore::remove)
//! queue the change and mark the key pending in [`SyncState`], which the driving adapter persists
//! through [`StateStore`]. [`GDriveStore::flush`] writes the queue one key at a time. A key leaves
//! the pending set only after Drive confirms it. HTTP, persistence and timers are ports
//! ([`HttpClient`], [`StateStore`], [`Sleep`]), so this crate is plain Rust: it is tested natively
//! with a fake Drive and runs in the browser behind a `fetch` client.

mod drive;
pub mod memory;

use drive::{Found, Meta};
use nanny_app::{BlobError, BlobStore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Name of the root folder the app creates in the owner's Drive.
pub const ROOT_NAME: &str = "Nanny payroll";
/// The app property on every folder and file the app creates.
pub const APP_PROPERTY: &str = "nanny_payroll";
/// Waits before the 2nd, 3rd and 4th attempt of a request that failed with 403 (rate limit),
/// 429, 5xx or a network error.
pub const BACKOFF_MS: [u32; 3] = [1_000, 2_000, 4_000];

pub use nanny_http::{HttpClient, HttpError, HttpRequest, HttpResponse, Method, Sleep};

/// Port: keep the [`SyncState`] across page loads (IndexedDB in the browser). A failed save is
/// the adapter's to report; the store carries on with its in-memory copy.
#[allow(async_fn_in_trait)]
pub trait StateStore {
    async fn load(&self) -> Option<SyncState>;
    async fn save(&self, state: &SyncState);
}

/// What the store knows about Drive, persisted through [`StateStore`]. Holds ids and hashes
/// only: never the token, never file contents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncState {
    /// Id of the `Nanny payroll` folder.
    pub root: Option<String>,
    /// Subfolder ids by path, like `2026` and `2026/Pay statements`.
    pub folders: BTreeMap<String, String>,
    /// The Drive file behind each key, as last confirmed.
    pub files: BTreeMap<String, FileState>,
    /// Keys not yet confirmed by Drive.
    pub pending: BTreeSet<String>,
    /// The pending keys whose change is a removal (needs no content, so it survives a reload).
    pub removing: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub id: String,
    /// The blob name (the full `/`-separated path) last written.
    pub name: String,
    /// Id of the folder the file was written into.
    pub parent: String,
    /// SHA-256, lower-case hex, of the bytes Drive last confirmed; `None` after
    /// [`GDriveStore::force_all`] or when the folder holding it was lost.
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// A token is set.
    pub connected: bool,
    /// Drive answered 401: the owner must reconnect, then [`GDriveStore::set_token`].
    pub needs_reconnect: bool,
    /// Keys not yet saved to Drive.
    pub pending: usize,
    /// The last failure of the latest flush, if any.
    pub last_error: Option<String>,
}

/// Who besides the owner can open a folder, as Drive says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// The folder's id, for a link to it.
    pub folder: String,
    /// Email addresses of the people it is shared with.
    pub people: Vec<String>,
    /// It is also open to a link, a group or a whole domain.
    pub open_to_others: bool,
}

#[derive(Clone, Debug)]
struct Entry {
    key: String,
    seq: u64,
    op: Op,
}

#[derive(Clone, Debug)]
enum Op {
    Put {
        name: String,
        mime: String,
        bytes: Vec<u8>,
        sha256: String,
    },
    Remove,
}

/// Why a Drive call did not succeed.
enum Fail {
    /// 401: stop the flush and ask the owner to reconnect.
    Reconnect,
    /// The token was taken away mid-flush: stop, keep everything pending.
    NoToken,
    /// This key failed; record it and go on.
    Error(String),
}

/// A [`BlobStore`] on Google Drive. See the crate docs.
pub struct GDriveStore<H, S, Z> {
    http: H,
    states: S,
    sleep: Z,
    state: RefCell<SyncState>,
    queue: RefCell<Vec<Entry>>,
    seq: Cell<u64>,
    token: RefCell<Option<String>>,
    needs_reconnect: Cell<bool>,
    last_error: RefCell<Option<String>>,
    running: Cell<bool>,
}

/// Clears the running flag even if a flush future is dropped half way.
struct Running<'a>(&'a Cell<bool>);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl<H: HttpClient, S: StateStore, Z: Sleep> GDriveStore<H, S, Z> {
    /// Loads the saved state. Pending removals are queued again; pending puts have no content
    /// after a reload (see [`pending_without_content`](Self::pending_without_content)).
    pub async fn open(http: H, states: S, sleep: Z) -> Self {
        let state = states.load().await.unwrap_or_default();
        let store = GDriveStore {
            http,
            states,
            sleep,
            state: RefCell::new(SyncState::default()),
            queue: RefCell::new(Vec::new()),
            seq: Cell::new(0),
            token: RefCell::new(None),
            needs_reconnect: Cell::new(false),
            last_error: RefCell::new(None),
            running: Cell::new(false),
        };
        for key in &state.removing {
            store.enqueue(key, Op::Remove);
        }
        *store.state.borrow_mut() = state;
        store
    }

    /// Set the OAuth access token (`None` on disconnect). A new token clears "needs reconnect";
    /// call [`flush`](Self::flush) afterwards to write what is pending.
    pub fn set_token(&self, token: Option<String>) {
        if token.is_some() {
            self.needs_reconnect.set(false);
        }
        *self.token.borrow_mut() = token;
    }

    pub fn status(&self) -> Status {
        Status {
            connected: self.token.borrow().is_some(),
            needs_reconnect: self.needs_reconnect.get(),
            pending: self.state.borrow().pending.len(),
            last_error: self.last_error.borrow().clone(),
        }
    }

    /// A copy of the current sync state.
    pub fn state(&self) -> SyncState {
        self.state.borrow().clone()
    }

    /// Pending keys with nothing queued to write (after a reload, [`force_all`](Self::force_all)
    /// or a lost folder). The driving adapter re-renders them, for example with the app's
    /// `sync_archive()`, which puts them again.
    pub fn pending_without_content(&self) -> Vec<String> {
        let queue = self.queue.borrow();
        self.state
            .borrow()
            .pending
            .iter()
            .filter(|k| !queue.iter().any(|e| &e.key == *k))
            .cloned()
            .collect()
    }

    /// Stop tracking pending keys that have nothing queued, for example after `sync_archive()`
    /// re-rendered everything the app still has: whatever is left, the app no longer produces.
    pub async fn forget_pending_without_content(&self) {
        let stale = self.pending_without_content();
        if stale.is_empty() {
            return;
        }
        {
            let mut st = self.state.borrow_mut();
            for key in &stale {
                st.pending.remove(key);
            }
        }
        self.persist().await;
    }

    /// "Sync to Drive now": forget every confirmed hash and mark every known key pending, so the
    /// next puts of those keys are written even if unchanged.
    pub async fn force_all(&self) {
        {
            let mut st = self.state.borrow_mut();
            let st = &mut *st;
            for (key, file) in st.files.iter_mut() {
                file.sha256 = None;
                st.pending.insert(key.clone());
            }
        }
        self.persist().await;
    }

    /// Write the queue to Drive, one key at a time, in order. Does nothing without a token or
    /// while a reconnect is needed. A call made while a flush is running returns at once: the
    /// running flush picks up everything queued before it finishes, so writes never race.
    pub async fn flush(&self) {
        if self.running.get() {
            return;
        }
        if self.token.borrow().is_none() || self.needs_reconnect.get() {
            return;
        }
        if self.queue.borrow().is_empty() {
            return;
        }
        self.running.set(true);
        let _running = Running(&self.running);
        *self.last_error.borrow_mut() = None;
        // Folder paths ("" is the root) checked during this flush.
        let mut verified = BTreeSet::new();
        // Each queued version is tried once per flush; a newer put of the same key is new work.
        let mut attempted: HashSet<(String, u64)> = HashSet::new();
        loop {
            let next = self
                .queue
                .borrow()
                .iter()
                .find(|e| !attempted.contains(&(e.key.clone(), e.seq)))
                .cloned();
            let Some(entry) = next else { break };
            attempted.insert((entry.key.clone(), entry.seq));
            let result = match &entry.op {
                Op::Put {
                    name,
                    mime,
                    bytes,
                    sha256,
                } => {
                    self.write(&entry, name, mime, bytes, sha256, &mut verified)
                        .await
                }
                Op::Remove => self.delete(&entry).await,
            };
            match result {
                Ok(()) => {}
                Err(Fail::Reconnect) => {
                    self.needs_reconnect.set(true);
                    *self.last_error.borrow_mut() =
                        Some("Google Drive needs to be reconnected".to_string());
                    break;
                }
                Err(Fail::NoToken) => break,
                Err(Fail::Error(e)) => {
                    *self.last_error.borrow_mut() = Some(format!("{}: {e}", entry.key));
                }
            }
        }
    }

    /// Who can open the folder at `path` (`""` is the root), or `None` while it does not exist or
    /// Drive cannot say.
    pub async fn access(&self, path: &str) -> Option<Access> {
        if self.needs_reconnect.get() {
            return None;
        }
        let folder = {
            let st = self.state.borrow();
            match path {
                "" => st.root.clone(),
                p => st.folders.get(p).cloned(),
            }
        }?;
        let url = format!(
            "{}?fields={}",
            drive::file_url(&folder),
            drive::enc("trashed,permissions(type,role,emailAddress)")
        );
        let resp = self.call(Method::Get, &url, None, Vec::new()).await.ok()?;
        if resp.status == 404 {
            return None;
        }
        let found = drive::parse::<drive::Shared>(&resp).ok()?;
        // Drive leaves the list out when it won't say; that is not "nobody".
        let permissions = found.permissions.filter(|_| !found.trashed)?;
        let mut access = Access {
            folder,
            ..Access::default()
        };
        for p in permissions.into_iter().filter(|p| p.role != "owner") {
            match (p.kind.as_str(), p.email) {
                ("user", Some(email)) => access.people.push(email),
                _ => access.open_to_others = true,
            }
        }
        Some(access)
    }

    fn enqueue(&self, key: &str, op: Op) {
        let seq = self.seq.get() + 1;
        self.seq.set(seq);
        let mut queue = self.queue.borrow_mut();
        match queue.iter_mut().find(|e| e.key == key) {
            Some(e) => {
                e.seq = seq;
                e.op = op;
            }
            None => queue.push(Entry {
                key: key.to_string(),
                seq,
                op,
            }),
        }
    }

    async fn persist(&self) {
        let snapshot = self.state.borrow().clone();
        self.states.save(&snapshot).await;
    }

    /// Mark `entry` done: drop it from the queue and the pending set, unless a newer change of
    /// the same key arrived meanwhile.
    fn settle(&self, entry: &Entry, st: &mut SyncState) {
        let mut queue = self.queue.borrow_mut();
        if let Some(i) = queue
            .iter()
            .position(|e| e.key == entry.key && e.seq == entry.seq)
        {
            queue.remove(i);
            st.pending.remove(&entry.key);
            st.removing.remove(&entry.key);
        }
    }

    async fn write(
        &self,
        entry: &Entry,
        name: &str,
        mime: &str,
        bytes: &[u8],
        sha256: &str,
        verified: &mut BTreeSet<String>,
    ) -> Result<(), Fail> {
        let (dir, file_name) = match name.rsplit_once('/') {
            Some((d, f)) => (d, f),
            None => ("", name),
        };
        let parent = self.folder(dir, verified).await?;
        let tag = format!("file:{}", entry.key);
        let known = self.state.borrow().files.get(&entry.key).cloned();
        let mut id = None;
        if let Some(f) = known
            && self
                .update(
                    &f.id,
                    std::slice::from_ref(&f.parent),
                    &parent,
                    file_name,
                    mime,
                    &tag,
                    bytes,
                    sha256,
                )
                .await?
        {
            id = Some(f.id);
        }
        if id.is_none()
            && let Some(f) = self.search(&tag, None).await?.into_iter().next()
            && self
                .update(
                    &f.id, &f.parents, &parent, file_name, mime, &tag, bytes, sha256,
                )
                .await?
        {
            id = Some(f.id);
        }
        let id = match id {
            Some(id) => id,
            None => {
                self.create(&parent, file_name, mime, &tag, bytes, sha256)
                    .await?
            }
        };
        {
            let mut st = self.state.borrow_mut();
            st.files.insert(
                entry.key.clone(),
                FileState {
                    id,
                    name: name.to_string(),
                    parent,
                    sha256: Some(sha256.to_string()),
                },
            );
            self.settle(entry, &mut st);
        }
        self.persist().await;
        Ok(())
    }

    async fn delete(&self, entry: &Entry) -> Result<(), Fail> {
        let known = self
            .state
            .borrow()
            .files
            .get(&entry.key)
            .map(|f| f.id.clone());
        let id = match known {
            Some(id) => Some(id),
            None => self
                .search(&format!("file:{}", entry.key), None)
                .await?
                .into_iter()
                .next()
                .map(|f| f.id),
        };
        if let Some(id) = id {
            // 404 counts as done.
            self.call(Method::Delete, &drive::file_url(&id), None, Vec::new())
                .await?;
        }
        {
            let mut st = self.state.borrow_mut();
            st.files.remove(&entry.key);
            self.settle(entry, &mut st);
        }
        self.persist().await;
        Ok(())
    }

    /// The id of the folder at `path` ("" is the root; a leading `/` starts beside it), checking
    /// or creating each level.
    async fn folder(&self, path: &str, verified: &mut BTreeSet<String>) -> Result<String, Fail> {
        let beside = path.starts_with('/');
        let mut levels = if beside { vec![] } else { vec![String::new()] };
        let mut so_far = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if beside || !so_far.is_empty() {
                so_far.push('/');
            }
            so_far.push_str(part);
            levels.push(so_far.clone());
        }
        let mut parent: Option<String> = None;
        for level in levels {
            parent = Some(self.one_folder(&level, parent.as_deref(), verified).await?);
        }
        Ok(parent.expect("a path has at least one level"))
    }

    async fn one_folder(
        &self,
        path: &str,
        parent: Option<&str>,
        verified: &mut BTreeSet<String>,
    ) -> Result<String, Fail> {
        let cached = {
            let st = self.state.borrow();
            if path.is_empty() {
                st.root.clone()
            } else {
                st.folders.get(path).cloned()
            }
        };
        if let Some(id) = cached {
            if verified.contains(path) {
                return Ok(id);
            }
            let resp = self
                .call(
                    Method::Get,
                    &format!("{}?fields=id%2Ctrashed", drive::file_url(&id)),
                    None,
                    Vec::new(),
                )
                .await?;
            if resp.status != 404 && !drive::parse::<Meta>(&resp)?.trashed {
                verified.insert(path.to_string());
                return Ok(id);
            }
            self.lose_folder(path, verified);
            self.persist().await;
        }
        let tag = if path.is_empty() {
            "root".to_string()
        } else {
            format!("folder:{path}")
        };
        let id = match self.search(&tag, parent).await?.into_iter().next() {
            Some(found) => found.id,
            None => {
                let name = path.rsplit('/').next().filter(|n| !n.is_empty());
                let mut meta = json!({
                    "name": name.unwrap_or(ROOT_NAME),
                    "mimeType": drive::FOLDER_MIME,
                    "appProperties": { APP_PROPERTY: tag },
                });
                if let Some(p) = parent {
                    meta["parents"] = json!([p]);
                }
                let resp = self
                    .call(
                        Method::Post,
                        &format!("{}?fields=id", drive::API),
                        Some("application/json; charset=UTF-8"),
                        meta.to_string().into_bytes(),
                    )
                    .await?;
                drive::parse::<Found>(&drive::ok(resp)?)?.id
            }
        };
        {
            let mut st = self.state.borrow_mut();
            if path.is_empty() {
                st.root = Some(id.clone());
            } else {
                st.folders.insert(path.to_string(), id.clone());
            }
        }
        self.persist().await;
        verified.insert(path.to_string());
        Ok(id)
    }

    /// The folder at `path` is trashed or deleted, and with it every folder and file under it:
    /// forget their ids and mark those keys pending, so they are found again or recreated.
    fn lose_folder(&self, path: &str, verified: &mut BTreeSet<String>) {
        let mut st = self.state.borrow_mut();
        let st = &mut *st;
        // Everything is under the root but the folders beside it.
        let under = |p: &str| match path {
            "" => !p.starts_with('/'),
            _ => p == path || p.starts_with(&format!("{path}/")),
        };
        let mut gone: BTreeSet<String> = BTreeSet::new();
        if path.is_empty() {
            gone.extend(st.root.take());
        }
        st.folders.retain(|p, id| {
            if under(p) {
                gone.insert(id.clone());
                false
            } else {
                true
            }
        });
        verified.retain(|p| !under(p));
        let lost: Vec<String> = st
            .files
            .iter()
            .filter(|(_, f)| (path.is_empty() && under(&f.name)) || gone.contains(&f.parent))
            .map(|(k, _)| k.clone())
            .collect();
        for key in lost {
            st.files.remove(&key);
            st.pending.insert(key);
        }
    }

    /// Live files carrying `APP_PROPERTY = tag`, optionally only those inside `parent`.
    async fn search(&self, tag: &str, parent: Option<&str>) -> Result<Vec<Found>, Fail> {
        let resp = self
            .call(
                Method::Get,
                &drive::search_url(tag, parent),
                None,
                Vec::new(),
            )
            .await?;
        Ok(drive::parse::<drive::List>(&drive::ok(resp)?)?.files)
    }

    async fn create(
        &self,
        parent: &str,
        name: &str,
        mime: &str,
        tag: &str,
        bytes: &[u8],
        sha256: &str,
    ) -> Result<String, Fail> {
        let meta = json!({
            "name": name,
            "mimeType": mime,
            "parents": [parent],
            "appProperties": { APP_PROPERTY: tag },
        });
        let (content_type, body) = drive::multipart(&meta, mime, bytes, sha256);
        let resp = self
            .call(
                Method::Post,
                &format!("{}?uploadType=multipart&fields=id", drive::UPLOAD),
                Some(&content_type),
                body,
            )
            .await?;
        Ok(drive::parse::<Found>(&drive::ok(resp)?)?.id)
    }

    /// Replace the file's content and metadata, moving it into `parent`. `false` when the file
    /// is gone (404).
    #[allow(clippy::too_many_arguments)]
    async fn update(
        &self,
        id: &str,
        parents: &[String],
        parent: &str,
        name: &str,
        mime: &str,
        tag: &str,
        bytes: &[u8],
        sha256: &str,
    ) -> Result<bool, Fail> {
        // `trashed: false` brings back a file the owner trashed by itself.
        let meta = json!({
            "name": name,
            "mimeType": mime,
            "trashed": false,
            "appProperties": { APP_PROPERTY: tag },
        });
        let mut url = format!(
            "{}/{}?uploadType=multipart&fields=id",
            drive::UPLOAD,
            drive::enc(id)
        );
        if !parents.iter().any(|p| p == parent) {
            url.push_str(&format!("&addParents={}", drive::enc(parent)));
        }
        let remove: Vec<&str> = parents
            .iter()
            .map(String::as_str)
            .filter(|p| *p != parent)
            .collect();
        if !remove.is_empty() {
            url.push_str(&format!("&removeParents={}", drive::enc(&remove.join(","))));
        }
        let (content_type, body) = drive::multipart(&meta, mime, bytes, sha256);
        let resp = self
            .call(Method::Patch, &url, Some(&content_type), body)
            .await?;
        Ok(resp.status != 404)
    }

    /// Send with the token, retrying 403 (rate limit), 429, 5xx and network errors with
    /// [`BACKOFF_MS`]. Returns 2xx and 404 responses; every other outcome is a [`Fail`].
    async fn call(
        &self,
        method: Method,
        url: &str,
        content_type: Option<&str>,
        body: Vec<u8>,
    ) -> Result<HttpResponse, Fail> {
        let mut attempt = 0;
        loop {
            let token = self.token.borrow().clone().ok_or(Fail::NoToken)?;
            let mut headers = vec![("Authorization".to_string(), format!("Bearer {token}"))];
            if let Some(ct) = content_type {
                headers.push(("Content-Type".to_string(), ct.to_string()));
            }
            let req = HttpRequest {
                method,
                url: url.to_string(),
                headers,
                body: body.clone(),
            };
            let error = match self.http.send(req).await {
                Ok(r) if (200..300).contains(&r.status) || r.status == 404 => return Ok(r),
                Ok(r) if r.status == 401 => return Err(Fail::Reconnect),
                Ok(r) if drive::retryable(&r) => drive::describe(&r),
                Ok(r) => return Err(Fail::Error(drive::describe(&r))),
                Err(e) => format!("network error: {e}"),
            };
            match BACKOFF_MS.get(attempt) {
                Some(ms) => self.sleep.sleep(*ms).await,
                None => return Err(Fail::Error(error)),
            }
            attempt += 1;
        }
    }
}

impl<H: HttpClient, S: StateStore, Z: Sleep> BlobStore for GDriveStore<H, S, Z> {
    /// Queue the file (no network). Bytes and name equal to what Drive last confirmed, for a key
    /// that is not pending, change nothing.
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        let sha256 = drive::sha256_hex(bytes);
        {
            let st = self.state.borrow();
            let same = st
                .files
                .get(key)
                .is_some_and(|f| f.name == name && f.sha256.as_deref() == Some(sha256.as_str()));
            if same && !st.pending.contains(key) {
                return Ok(());
            }
        }
        self.enqueue(
            key,
            Op::Put {
                name: name.to_string(),
                mime: mime.to_string(),
                bytes: bytes.to_vec(),
                sha256,
            },
        );
        {
            let mut st = self.state.borrow_mut();
            st.pending.insert(key.to_string());
            st.removing.remove(key);
        }
        self.persist().await;
        Ok(())
    }

    /// Queue the removal (no network). A key that was never written is fine.
    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        self.enqueue(key, Op::Remove);
        {
            let mut st = self.state.borrow_mut();
            st.pending.insert(key.to_string());
            st.removing.insert(key.to_string());
        }
        self.persist().await;
        Ok(())
    }
}

impl From<drive::Bad> for Fail {
    fn from(e: drive::Bad) -> Self {
        Fail::Error(e.0)
    }
}
