//! Google Drive, the optional cloud copy: the browser side of `nanny_blob_gdrive`.
//!
//! Off unless a client id is built in (`NANNY_GDRIVE_CLIENT_ID` at compile time) and the owner
//! connects. Without a client id no code here runs and the page makes no network calls.
//!
//! Sign-in is Google's OAuth 2.0 flow for client-side web apps, by hand, with a full-page
//! redirect: no Google script and no popup. The access token lives in memory only (never in
//! IndexedDB, localStorage, sessionStorage or the service-worker cache), because every
//! `*.github.io` project site shares one origin. A reload means reconnecting.
//!
//! The payroll's archive is [`FilesArchive`](nanny_archive_files::FilesArchive) over
//! [`DriveBlobs`]: writes are dropped while Drive is off; when on they are queued in the store
//! (and its pending set in IndexedDB) and a flush is started in the background, so payroll never
//! waits on the network.

pub(crate) mod browser;
pub mod view;

use browser::{FetchClient, IdbState, ON_KEY, SYNC_KEY, TimeoutSleep};
use maud::{Html, html};
use nanny_app::{BlobError, BlobStore};
use nanny_archive_files::SHARED_FOLDER;
use nanny_blob_gdrive::GDriveStore;
use nanny_store_indexeddb::IndexedDbStore;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use view::{DriveView, Sharing};
use wasm_bindgen_futures::spawn_local;
use web_sys::UrlSearchParams;

use crate::platform::{by_id, set_html, window};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// sessionStorage key for the OAuth `state` between leaving for Google and coming back.
const STATE_KEY: &str = "nanny-gdrive-oauth-state";
/// Treat the token as expired this long before Google says, so a write never races the end.
const EXPIRY_MARGIN_MS: f64 = 60_000.0;

type Store = GDriveStore<FetchClient, IdbState, TimeoutSleep>;

/// The OAuth client id built into this copy of the site, if any.
pub fn client_id() -> Option<&'static str> {
    option_env!("NANNY_GDRIVE_CLIENT_ID")
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

thread_local! {
    static DRIVE: RefCell<Option<Rc<Drive>>> = const { RefCell::new(None) };
}

/// The Drive connection, when a client id is built in.
pub fn drive() -> Option<Rc<Drive>> {
    DRIVE.with(|d| d.borrow().clone())
}

pub struct Drive {
    client_id: &'static str,
    db: IndexedDbStore,
    store: RefCell<Rc<Store>>,
    /// Whether the current store's state may still be saved (see [`IdbState`]).
    live: RefCell<Rc<Cell<bool>>>,
    expires_at: Rc<Cell<f64>>,
    on: Cell<bool>,
    /// While set, writes queue without starting a flush (connect and "Sync now" flush once at
    /// the end).
    batching: Cell<bool>,
    sharing: RefCell<Sharing>,
}

impl Drive {
    /// Load the saved state and the "Drive is on" flag, and make this the page's connection.
    pub async fn open(client_id: &'static str, db: IndexedDbStore) -> Rc<Drive> {
        let expires_at = Rc::new(Cell::new(0.0));
        let live = Rc::new(Cell::new(true));
        let store = open_store(&db, &expires_at, &live).await;
        let on = db.get_value::<bool>(ON_KEY).await.ok().flatten() == Some(true);
        let drive = Rc::new(Drive {
            client_id,
            db,
            store: RefCell::new(Rc::new(store)),
            live: RefCell::new(live),
            expires_at,
            on: Cell::new(on),
            batching: Cell::new(false),
            sharing: RefCell::default(),
        });
        DRIVE.with(|d| *d.borrow_mut() = Some(drive.clone()));
        drive
    }

    fn store(&self) -> Rc<Store> {
        self.store.borrow().clone()
    }

    pub fn view(&self) -> DriveView {
        let s = self.store().status();
        DriveView {
            on: self.on.get(),
            signed_in: s.connected && !s.needs_reconnect,
            pending: s.pending,
            last_error: s.last_error,
            sharing: self.sharing.borrow().clone(),
        }
    }

    /// Write what is queued, then ask Drive who can open the shared folder and the owner's own.
    async fn flush(&self) {
        let store = self.store();
        store.flush().await;
        self.refresh();
        let sharing = Sharing {
            hers: store.access(SHARED_FOLDER).await,
            own: store.access("").await,
        };
        *self.sharing.borrow_mut() = sharing;
        self.refresh();
    }

    /// Start a flush in the background, then redraw the section.
    fn schedule_flush(self: &Rc<Self>) {
        if self.batching.get() {
            return;
        }
        let me = self.clone();
        spawn_local(async move {
            me.flush().await;
        });
    }

    /// Redraw the Drive section if the settings page is showing.
    pub fn refresh(&self) {
        if by_id("drive").is_some() {
            set_html("drive", &view::section(&self.view()).into_string());
        }
    }

    /// Leave for Google's sign-in page. It comes back to this page with the answer in the URL
    /// fragment, which [`take_oauth_answer`] reads.
    pub fn connect(&self) {
        let mut bytes = [0u8; 16];
        let Some(crypto) = window().crypto().ok() else {
            return crate::flash_error("This browser cannot make a secure sign-in request.");
        };
        if crypto.get_random_values_with_u8_array(&mut bytes).is_err() {
            return crate::flash_error("This browser cannot make a secure sign-in request.");
        }
        let state: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let Some(session) = window().session_storage().ok().flatten() else {
            return crate::flash_error("This browser blocks the storage the sign-in needs.");
        };
        if session.set_item(STATE_KEY, &state).is_err() {
            return crate::flash_error("This browser blocks the storage the sign-in needs.");
        }
        let loc = window().location();
        let redirect = format!(
            "{}{}",
            loc.origin().unwrap_or_default(),
            loc.pathname().unwrap_or_default()
        );
        let enc = |s: &str| String::from(js_sys::encode_uri_component(s));
        let url = format!(
            "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=token&scope={}&include_granted_scopes=true&state={}",
            enc(self.client_id),
            enc(&redirect),
            enc(SCOPE),
            enc(&state)
        );
        let _ = loc.assign(&url);
    }

    /// Use the answer Google sent back.
    pub async fn finish_sign_in(self: &Rc<Self>, answer: OAuthAnswer) {
        match answer {
            OAuthAnswer::Error(e) => {
                crate::flash_error(&format!("Google Drive was not connected ({e})."));
            }
            OAuthAnswer::Token { token, expires_in } => {
                self.on.set(true);
                if let Err(e) = self.db.put_value(ON_KEY, &true).await {
                    web_sys::console::warn_1(&format!("Google Drive flag not saved: {e}").into());
                }
                self.expires_at
                    .set(js_sys::Date::now() + expires_in * 1000.0 - EXPIRY_MARGIN_MS);
                self.store().set_token(Some(token));
                let empty = crate::app().history().await.is_ok_and(|r| r.is_empty());
                crate::flash(crate::views::notice(if empty {
                    "Google Drive connected. This browser has no pay weeks yet, so a backup already in your Drive stays as it is."
                } else {
                    "Google Drive connected. Your files are being saved to the folder “Nanny payroll”."
                }));
                self.sync(false).await;
            }
        }
    }

    /// Write everything the app has (only what changed, unless `force`), forget pending keys the
    /// app no longer produces, then flush once.
    pub async fn sync(self: &Rc<Self>, force: bool) {
        if !self.on.get() {
            return;
        }
        let store = self.store();
        self.batching.set(true);
        if force {
            store.force_all().await;
        }
        let synced = crate::app().sync_archive().await;
        if synced.is_ok() {
            store.forget_pending_without_content().await;
        }
        self.batching.set(false);
        self.refresh();
        self.flush().await;
        if let Err(e) = synced {
            crate::flash_error(&format!("Could not read the payroll to sync it: {e}"));
        }
    }

    /// Forget the token, turn Drive off and clear the sync state. Files in Drive stay.
    pub async fn disconnect(&self) {
        let old = self.store();
        old.set_token(None);
        self.live.borrow().set(false);
        self.expires_at.set(0.0);
        self.on.set(false);
        *self.sharing.borrow_mut() = Sharing::default();
        let a = self.db.delete_value(ON_KEY).await;
        let b = self.db.delete_value(SYNC_KEY).await;
        let live = Rc::new(Cell::new(true));
        let fresh = open_store(&self.db, &self.expires_at, &live).await;
        *self.live.borrow_mut() = live;
        *self.store.borrow_mut() = Rc::new(fresh);
        self.refresh();
        match a.and(b) {
            Ok(()) => crate::flash(crate::views::notice(
                "Google Drive disconnected. The files already in your Drive stay there.",
            )),
            Err(e) => crate::flash_error(&format!("Google Drive disconnected, but: {e}")),
        }
    }
}

async fn open_store(
    db: &IndexedDbStore,
    expires_at: &Rc<Cell<f64>>,
    live: &Rc<Cell<bool>>,
) -> Store {
    GDriveStore::open(
        FetchClient {
            expires_at: expires_at.clone(),
        },
        IdbState {
            db: db.clone(),
            live: live.clone(),
        },
        TimeoutSleep,
    )
    .await
}

/// The payroll archive's blob store in the browser: nothing while Drive is off (or no client id
/// is built in); otherwise the Drive store, with a background flush after each change.
#[derive(Clone, Default)]
pub struct DriveBlobs(pub Option<Rc<Drive>>);

impl DriveBlobs {
    fn active(&self) -> Option<&Rc<Drive>> {
        self.0.as_ref().filter(|d| d.on.get())
    }
}

impl BlobStore for DriveBlobs {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        let Some(d) = self.active() else {
            return Ok(());
        };
        d.store().put(key, name, mime, bytes).await?;
        d.schedule_flush();
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        let Some(d) = self.active() else {
            return Ok(());
        };
        d.store().remove(key).await?;
        d.schedule_flush();
        Ok(())
    }

    /// Off: the archive renders nothing; connecting runs [`Drive::sync`], which writes it all.
    fn is_active(&self) -> bool {
        self.active().is_some()
    }
}

/// What Google put in the URL fragment after sign-in.
pub enum OAuthAnswer {
    Token { token: String, expires_in: f64 },
    Error(String),
}

/// If the URL fragment is an OAuth answer, take it out of the URL at once (so the token never
/// stays in the address bar or history) and check its `state` against the one we sent. Call
/// before anything else reads the URL. `None` for an ordinary page load.
pub fn take_oauth_answer() -> Option<OAuthAnswer> {
    let loc = window().location();
    let hash = loc.hash().unwrap_or_default();
    let fragment = hash.strip_prefix('#')?;
    if fragment.starts_with('/') {
        return None;
    }
    let params = UrlSearchParams::new_with_str(fragment).ok()?;
    if !params.has("access_token") && !params.has("error") {
        return None;
    }
    let clean = format!(
        "{}{}#/settings",
        loc.pathname().unwrap_or_default(),
        loc.search().unwrap_or_default()
    );
    let _ = window()
        .history()
        .and_then(|h| h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&clean)));
    let expected = window().session_storage().ok().flatten().and_then(|s| {
        let v = s.get_item(STATE_KEY).ok().flatten();
        let _ = s.remove_item(STATE_KEY);
        v
    });
    let state = params.get("state");
    if expected.is_none() || state != expected {
        return Some(OAuthAnswer::Error(
            "the sign-in answer did not match this page; try again".into(),
        ));
    }
    if let Some(e) = params.get("error") {
        return Some(OAuthAnswer::Error(e));
    }
    let Some(token) = params.get("access_token").filter(|t| !t.is_empty()) else {
        return Some(OAuthAnswer::Error("Google sent no access token".into()));
    };
    let expires_in = params
        .get("expires_in")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| *s > 0.0)
        .unwrap_or(3600.0);
    Some(OAuthAnswer::Token { token, expires_in })
}

/// The settings page's Drive section, or nothing without a client id.
pub fn settings_section() -> Html {
    match drive() {
        Some(d) => html! { div #drive { (view::section(&d.view())) } },
        None => html! {},
    }
}
