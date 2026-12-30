//! The encrypted cloud copy on the owner's AWS (the browser side of `nanny_blob_api`).
//!
//! Off unless the API and Cognito are built in (`NANNY_API_URL`, `NANNY_COGNITO_DOMAIN`,
//! `NANNY_COGNITO_CLIENT_ID` at compile time); without them no code here runs.
//!
//! Sign-in is Cognito's managed login, authorization code with PKCE, by full-page redirect. The
//! access token lives in memory; the owner's refresh token in `sessionStorage` (it survives a
//! reload in this tab, not a new tab), and the employee's in `localStorage`, so her phone stays
//! signed in (until Cognito's limit, 30 days) and she doesn't sign in at every visit. The PKCE verifier, `state` and the page to come back to also wait in
//! `sessionStorage` across the redirect.
//!
//! Keys: the owner key and her key are random, kept in IndexedDB. The owner's browser holds both
//! and writes two spaces: `owner` (the whole archive, through [`FilesArchive`]) and `nanny` (her
//! view, through [`NannyArchive`]), each sealed by [`EncryptingBlobs`] before it is queued. Her
//! browser holds only her key, from the link the owner shows as a QR code.
//!
//! [`FilesArchive`]: nanny_archive_files::FilesArchive
//! [`NannyArchive`]: nanny_archive_files::NannyArchive

pub mod logic;
pub mod view;

use crate::drive::browser::{TimeoutSleep, fetch};
use crate::platform::{by_id, set_html, window};
use logic::{CodeAnswer, Config, Role, TokenAnswer};
use maud::Html;
use nanny_app::{BlobError, BlobStore};
use nanny_archive_files::{
    EncryptingBlobs, JSON, NannyIndex, NannyYears, index_key, layout, nanny_statement_key,
    open_file, w2_key,
};
use nanny_blob_api::{ApiStore, SyncError, TokenSource};
use nanny_crypto::{Key, Random, RecoveryCode, b64url, object_id};
use nanny_domain::Date;
use nanny_http::{HttpClient, HttpError, HttpRequest, HttpResponse, Method};
use nanny_store_indexeddb::IndexedDbStore;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use view::{CloudView, MineView, TaxFormYear};
use wasm_bindgen_futures::spawn_local;

/// IndexedDB settings keys. Keys are stored as base64url text.
const OWNER_KEY: &str = "cloud-owner-key";
const NANNY_KEY: &str = "cloud-nanny-key";
/// sessionStorage keys.
const VERIFIER: &str = "nanny-cloud-pkce";
const STATE: &str = "nanny-cloud-state";
const RETURN: &str = "nanny-cloud-return";
const REFRESH: &str = "nanny-cloud-refresh";
/// localStorage: she answered the Face ID offer on this phone.
const PASSKEY_ANSWERED: &str = "nanny-passkey-answered";
/// The owner space's object holding her key, sealed under the owner key.
const KEYS: &str = "keys";
/// Treat the access token as expired this long before Cognito says.
const EXPIRY_MARGIN_MS: f64 = 60_000.0;

pub fn config() -> Option<Config> {
    Config::of(
        option_env!("NANNY_API_URL"),
        option_env!("NANNY_COGNITO_DOMAIN"),
        option_env!("NANNY_COGNITO_CLIENT_ID"),
    )
}

thread_local! {
    static CLOUD: RefCell<Option<Rc<Cloud>>> = const { RefCell::new(None) };
}

pub fn cloud() -> Option<Rc<Cloud>> {
    CLOUD.with(|c| c.borrow().clone())
}

/// `crypto.getRandomValues`.
#[derive(Clone, Copy, Default)]
pub struct BrowserRandom;

impl Random for BrowserRandom {
    fn fill(&self, buf: &mut [u8]) {
        window()
            .crypto()
            .and_then(|c| c.get_random_values_with_u8_array(buf).map(|_| ()))
            .expect("the browser has crypto.getRandomValues");
    }
}

fn random_text(n: usize) -> String {
    let mut b = vec![0u8; n];
    BrowserRandom.fill(&mut b);
    b64url(&b)
}

/// `fetch`, only to the API and Cognito built into this site.
#[derive(Clone, Copy)]
pub struct CloudFetch(Config);

impl HttpClient for CloudFetch {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, HttpError> {
        if !self.0.allows(&req.url) {
            return Err(HttpError(format!("refused to call {}", req.url)));
        }
        fetch(req).await
    }
}

#[derive(Default)]
struct TokenState {
    access: Option<String>,
    expires_at: f64,
    groups: Vec<String>,
}

/// The access token, refreshed from the session's refresh token when it runs out.
#[derive(Clone)]
pub struct Tokens {
    cfg: Config,
    state: Rc<RefCell<TokenState>>,
}

fn session() -> Option<web_sys::Storage> {
    window().session_storage().ok().flatten()
}

/// Only for the employee's phone: see the module's notes on the refresh token.
fn local() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

impl Tokens {
    fn set(&self, answer: &TokenAnswer) {
        let mut s = self.state.borrow_mut();
        s.access = Some(answer.access_token.clone());
        s.expires_at =
            js_sys::Date::now() + f64::from(answer.expires_in) * 1000.0 - EXPIRY_MARGIN_MS;
        s.groups = logic::groups(&answer.access_token);
        let hers = Role::of(&s.groups) == Role::Reader;
        let store = if hers { local() } else { session() };
        if let (Some(r), Some(st)) = (&answer.refresh_token, store) {
            let _ = st.set_item(REFRESH, r);
        }
    }

    fn clear(&self) {
        *self.state.borrow_mut() = TokenState::default();
        for st in [session(), local()].into_iter().flatten() {
            let _ = st.remove_item(REFRESH);
        }
    }

    fn role(&self) -> Option<Role> {
        let s = self.state.borrow();
        s.access.as_ref().map(|_| Role::of(&s.groups))
    }

    async fn post_form(&self, body: String) -> Result<TokenAnswer, SyncError> {
        let res = CloudFetch(self.cfg)
            .send(HttpRequest {
                method: Method::Post,
                url: self.cfg.token_url(),
                headers: vec![(
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                )],
                body: body.into_bytes(),
            })
            .await
            .map_err(|e| SyncError::Unavailable(e.0))?;
        if res.status == 400 || res.status == 401 {
            return Err(SyncError::SignIn);
        }
        if res.status != 200 {
            return Err(SyncError::Refused(res.status, "sign-in failed".into()));
        }
        serde_json::from_slice(&res.body)
            .map_err(|e| SyncError::Refused(res.status, format!("bad sign-in answer: {e}")))
    }

    /// After a reload: a new access token from the kept refresh token, if there is one. Only a
    /// refusal forgets it; being offline does not sign anyone out.
    async fn resume(&self) -> bool {
        let kept = [session(), local()]
            .into_iter()
            .flatten()
            .find_map(|s| s.get_item(REFRESH).ok().flatten());
        let Some(refresh) = kept else {
            return false;
        };
        match self.post_form(self.cfg.refresh_form(&refresh)).await {
            Ok(a) => {
                self.set(&a);
                true
            }
            Err(e) => {
                if matches!(e, SyncError::SignIn) {
                    self.clear();
                }
                false
            }
        }
    }
}

impl TokenSource for Tokens {
    async fn access_token(&self) -> Result<String, SyncError> {
        {
            let s = self.state.borrow();
            if let Some(t) = &s.access
                && js_sys::Date::now() < s.expires_at
            {
                return Ok(t.clone());
            }
        }
        if self.resume().await {
            return self.state.borrow().access.clone().ok_or(SyncError::SignIn);
        }
        Err(SyncError::SignIn)
    }
}

type Api = ApiStore<CloudFetch, Tokens, TimeoutSleep>;
type Sealed = EncryptingBlobs<Api, BrowserRandom>;

/// The two sealed spaces, when this browser has the keys. Her browser has only `nanny`.
#[derive(Clone)]
struct Spaces {
    owner: Option<Sealed>,
    nanny: Option<Sealed>,
}

/// What the `keys` object holds.
#[derive(Serialize, Deserialize)]
struct KeysFile {
    nanny: String,
}

pub struct Cloud {
    cfg: Config,
    db: IndexedDbStore,
    tokens: Tokens,
    owner_api: Api,
    nanny_api: Api,
    spaces: RefCell<Spaces>,
    /// Keys made by "Set up", waiting for the owner to confirm the recovery code.
    proposed: RefCell<Option<(Key, Key)>>,
    batching: Cell<bool>,
    last_error: RefCell<Option<String>>,
    /// Signed in on this page load, so Cognito's own session is fresh enough to add a passkey.
    just_signed_in: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Owner,
    Nanny,
}

impl Cloud {
    /// Load the keys, make this the page's cloud, and resume a sign-in from this tab.
    pub async fn open(cfg: Config, db: IndexedDbStore) -> Rc<Cloud> {
        let tokens = Tokens {
            cfg,
            state: Rc::default(),
        };
        let api = |space| {
            ApiStore::new(
                cfg.api,
                space,
                CloudFetch(cfg),
                tokens.clone(),
                TimeoutSleep,
            )
        };
        let cloud = Rc::new(Cloud {
            cfg,
            owner_api: api("owner"),
            nanny_api: api("nanny"),
            tokens: tokens.clone(),
            spaces: RefCell::new(Spaces {
                owner: None,
                nanny: None,
            }),
            proposed: RefCell::new(None),
            batching: Cell::new(false),
            last_error: RefCell::new(None),
            just_signed_in: Cell::new(false),
            db,
        });
        let owner = cloud.load_key(OWNER_KEY).await;
        let nanny = cloud.load_key(NANNY_KEY).await;
        cloud.install(owner, nanny);
        CLOUD.with(|c| *c.borrow_mut() = Some(cloud.clone()));
        tokens.resume().await;
        cloud
    }

    async fn load_key(&self, name: &str) -> Option<Key> {
        let text: Option<String> = self.db.get_value(name).await.ok().flatten();
        text.and_then(|t| Key::from_link_text(&t))
    }

    async fn save_key(&self, name: &str, key: &Key) -> Result<(), String> {
        self.db
            .put_value(name, &key.to_link_text())
            .await
            .map_err(|e| e.to_string())
    }

    fn install(&self, owner: Option<Key>, nanny: Option<Key>) {
        let seal = |api: &Api, k: Key| EncryptingBlobs::new(Api::clone(api), k, BrowserRandom);
        *self.spaces.borrow_mut() = Spaces {
            owner: owner.map(|k| seal(&self.owner_api, k)),
            nanny: nanny.map(|k| seal(&self.nanny_api, k)),
        };
    }

    fn owner_space(&self) -> Option<Sealed> {
        self.spaces.borrow().owner.clone()
    }

    fn nanny_space(&self) -> Option<Sealed> {
        self.spaces.borrow().nanny.clone()
    }

    fn writing(&self) -> bool {
        self.tokens.role() == Some(Role::Writer) && self.owner_space().is_some()
    }

    pub fn view(&self) -> CloudView {
        CloudView {
            role: self.tokens.role(),
            has_keys: self.owner_space().is_some(),
            pending: self.owner_api.pending() + self.nanny_api.pending(),
            last_error: self.last_error.borrow().clone(),
        }
    }

    pub fn refresh(&self) {
        if by_id("cloud").is_some() {
            set_html("cloud", &view::section(&self.view()).into_string());
        }
    }

    fn note(&self, r: Result<usize, SyncError>) {
        *self.last_error.borrow_mut() = r.err().map(|e| e.to_string());
    }

    async fn flush(&self) {
        let a = self.owner_api.flush().await;
        let b = self.nanny_api.flush().await;
        self.note(a.and(b));
        self.refresh();
    }

    fn schedule_flush(self: &Rc<Self>) {
        if self.batching.get() {
            return;
        }
        let me = self.clone();
        spawn_local(async move { me.flush().await });
    }

    // ---------- Sign-in ----------

    /// Leave for Cognito's sign-in page; come back to the current route.
    pub fn sign_in(&self) {
        let Some(st) = session() else {
            return crate::flash_error("This browser blocks the storage the sign-in needs.");
        };
        let verifier = random_text(32);
        let state = random_text(16);
        let ok = st.set_item(VERIFIER, &verifier).is_ok()
            && st.set_item(STATE, &state).is_ok()
            && st.set_item(RETURN, &crate::platform::hash()).is_ok();
        if !ok {
            return crate::flash_error("This browser blocks the storage the sign-in needs.");
        }
        let _ = window()
            .location()
            .assign(&self.cfg.authorize_url(&page_url(), &state, &verifier));
    }

    /// Trade the code Cognito sent back for tokens; then sync if this is the owner.
    pub async fn finish_sign_in(self: &Rc<Self>, answer: CodeAnswer) {
        let verifier = session().and_then(|s| {
            let v = s.get_item(VERIFIER).ok().flatten();
            let _ = s.remove_item(VERIFIER);
            v
        });
        let code = match (answer, verifier) {
            (CodeAnswer::Error(e), _) => {
                return crate::flash_error(&format!("Not signed in ({e})."));
            }
            (_, None) => {
                return crate::flash_error("Not signed in: the sign-in expired. Try again.");
            }
            (CodeAnswer::Code(c), Some(v)) => (c, v),
        };
        match self
            .tokens
            .post_form(self.cfg.code_form(&code.0, &page_url(), &code.1))
            .await
        {
            Ok(a) => {
                self.tokens.set(&a);
                self.just_signed_in.set(true);
            }
            Err(e) => return crate::flash_error(&format!("Not signed in: {e}")),
        }
        crate::route().await;
        if self.writing() {
            self.sync(false).await;
        }
    }

    pub async fn sign_out(&self) {
        self.tokens.clear();
        let _ = window()
            .location()
            .assign(&self.cfg.logout_url(&page_url()));
    }

    // ---------- Owner: keys ----------

    /// Make both keys and show the recovery code; nothing is saved until it is confirmed.
    pub fn propose_keys(&self) -> Html {
        let owner = Key::generate(&BrowserRandom);
        let nanny = Key::generate(&BrowserRandom);
        let code = RecoveryCode::of(&owner);
        *self.proposed.borrow_mut() = Some((owner, nanny));
        view::recovery(code.as_str())
    }

    /// The owner typed the code's last group: keep the keys, publish her key (sealed), sync.
    pub async fn confirm_keys(self: &Rc<Self>, last: &str) -> Result<(), String> {
        let Some((owner, nanny)) = self.proposed.borrow().clone() else {
            return Err("Start the set-up again.".into());
        };
        let code = RecoveryCode::of(&owner);
        let want = code.as_str().rsplit('-').next().unwrap_or_default();
        if !last.trim().eq_ignore_ascii_case(want) {
            return Err(
                "That is not the last group of the code. Check what you wrote down.".into(),
            );
        }
        self.save_key(OWNER_KEY, &owner).await?;
        self.save_key(NANNY_KEY, &nanny).await?;
        self.proposed.borrow_mut().take();
        self.install(Some(owner), Some(nanny));
        self.publish_her_key().await?;
        self.sync(true).await;
        Ok(())
    }

    async fn publish_her_key(&self) -> Result<(), String> {
        let (Some(owner), Some(nanny)) = (self.owner_space(), self.nanny_space()) else {
            return Err("No keys in this browser.".into());
        };
        let file = KeysFile {
            nanny: nanny.key().to_link_text(),
        };
        let json = serde_json::to_vec(&file).expect("keys serialize");
        owner
            .put(KEYS, "keys.json", JSON, &json)
            .await
            .map_err(|e| e.0)?;
        Ok(())
    }

    /// The recovery code typed in: find the keys object it opens, and keep both keys.
    pub async fn recover(&self, typed: &str) -> Result<(), String> {
        let owner = RecoveryCode::parse(typed).map_err(|e| e.to_string())?;
        let id = object_id(&owner, KEYS);
        let sealed = self
            .owner_api
            .get(&id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("No cloud copy opens with that code.")?;
        let (_, body) = open_file(&owner, KEYS, &sealed).map_err(|e| e.to_string())?;
        let file: KeysFile = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        let nanny = Key::from_link_text(&file.nanny).ok_or("The keys file is damaged.")?;
        self.save_key(OWNER_KEY, &owner).await?;
        self.save_key(NANNY_KEY, &nanny).await?;
        self.install(Some(owner), Some(nanny));
        Ok(())
    }

    /// Replace her key: delete everything in her space, then write it all again under a new key.
    pub async fn rotate(self: &Rc<Self>) -> Result<(), String> {
        let ids = self.nanny_api.list().await.map_err(|e| e.to_string())?;
        for id in &ids {
            self.nanny_api.remove(id).await.map_err(|e| e.0)?;
        }
        self.nanny_api.flush().await.map_err(|e| e.to_string())?;
        let nanny = Key::generate(&BrowserRandom);
        self.save_key(NANNY_KEY, &nanny).await?;
        let owner = self.owner_space().map(|s| s.key().clone());
        self.install(owner, Some(nanny));
        self.publish_her_key().await?;
        self.sync(true).await;
        Ok(())
    }

    /// Her link and its QR code, for the owner's screen.
    pub fn her_link(&self) -> Option<Html> {
        let key = self.nanny_space()?.key().clone();
        let link = logic::her_link(&page_url(), &key);
        let svg = qrcode::QrCode::with_error_correction_level(&link, qrcode::EcLevel::M)
            .ok()?
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .quiet_zone(true)
            .build();
        Some(view::link(&svg, &link))
    }

    // ---------- Owner: sync and restore ----------

    /// Write the whole archive (only what changed, unless `force`), then flush once.
    pub async fn sync(self: &Rc<Self>, force: bool) {
        if !self.writing() {
            return;
        }
        if force {
            for s in [self.owner_space(), self.nanny_space()]
                .into_iter()
                .flatten()
            {
                s.forget();
            }
        }
        self.batching.set(true);
        let synced = crate::app().sync_archive().await;
        self.batching.set(false);
        self.refresh();
        self.flush().await;
        if let Err(e) = synced {
            crate::flash_error(&format!("Could not read the payroll to sync it: {e}"));
        }
    }

    /// The backup in the cloud, as JSON.
    pub async fn cloud_backup(&self) -> Result<String, String> {
        let owner = self.owner_space().ok_or("No keys in this browser.")?;
        let sealed = self
            .owner_api
            .get(&owner.id_of(nanny_archive_files::layout::BACKUP_KEY))
            .await
            .map_err(|e| e.to_string())?
            .ok_or("There is no backup in the cloud yet.")?;
        let (_, body) = open_file(
            owner.key(),
            nanny_archive_files::layout::BACKUP_KEY,
            &sealed,
        )
        .map_err(|e| e.to_string())?;
        String::from_utf8(body).map_err(|e| e.to_string())
    }

    // ---------- Her page ----------

    pub fn has_her_key(&self) -> bool {
        self.nanny_space().is_some()
    }

    /// The owner's browser holds her key too; hers holds only that one.
    pub fn has_owner_key(&self) -> bool {
        self.owner_space().is_some()
    }

    /// To Cognito's page that adds Face ID or a fingerprint to her account, and back.
    pub fn add_passkey(&self) {
        self.passkey_answered();
        let _ = window()
            .location()
            .assign(&self.cfg.passkey_url(&page_url()));
    }

    pub fn passkey_answered(&self) {
        self.just_signed_in.set(false);
        if let Some(st) = local() {
            let _ = st.set_item(PASSKEY_ANSWERED, "yes");
        }
    }

    fn offers_passkey(&self) -> bool {
        self.just_signed_in.get()
            && self.tokens.role() == Some(Role::Reader)
            && local().is_some_and(|s| s.get_item(PASSKEY_ANSWERED).ok().flatten().is_none())
    }

    /// Save the key from her link.
    pub async fn take_her_key(&self, key: Key) -> Result<(), String> {
        self.save_key(NANNY_KEY, &key).await?;
        let owner = self.owner_space().map(|s| s.key().clone());
        self.install(owner, Some(key));
        Ok(())
    }

    async fn read_hers(&self, logical: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        let s = self.nanny_space().ok_or("No key in this browser.")?;
        let Some(sealed) = self
            .nanny_api
            .get(&s.id_of(logical))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let (h, body) = open_file(s.key(), logical, &sealed).map_err(|_| {
            "This statement does not open with the key in this browser. Ask for a new link."
                .to_string()
        })?;
        Ok(Some((h.name, body)))
    }

    async fn her_index(&self, year: i32) -> Result<Option<NannyIndex>, String> {
        match self.read_hers(&index_key(year)).await? {
            Some((_, b)) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    /// Her page for `year` (the newest when `None`), or one statement of it.
    pub async fn mine(
        &self,
        year: Option<i32>,
        statement: Option<&str>,
        today: Date,
    ) -> Result<Html, String> {
        if !self.has_her_key() {
            return Ok(view::mine(&MineView::NoKey));
        }
        match self.tokens.role() {
            None => return Ok(view::mine(&MineView::SignIn)),
            Some(Role::Neither) => return Ok(view::mine(&MineView::NotAllowed)),
            _ => {}
        }
        if let (Some(y), Some(id)) = (year, statement)
            && let Some(index) = self.her_index(y).await?
            && let Some(entry) = index
                .statements
                .iter()
                .find(|e| layout::safe(&e.run_id) == id)
        {
            return Ok(view::mine(&MineView::Statement { year: y, entry }));
        }
        let years: NannyYears = match self.read_hers(nanny_archive_files::YEARS_KEY).await? {
            Some((_, b)) => serde_json::from_slice(&b).map_err(|e| e.to_string())?,
            None => NannyYears::default(),
        };
        let Some(y) = year.or_else(|| years.years.first().copied()) else {
            return Ok(view::mine(&MineView::Empty));
        };
        let Some(index) = self.her_index(y).await? else {
            return Ok(view::mine(&MineView::Empty));
        };
        // Every finished year's W-2, whichever year is showing: in January the page opens on the
        // new year, and last year's form is what she comes for.
        let mut tax_forms = Vec::new();
        for &n in years.years.iter().filter(|n| **n < today.year) {
            let ready = if n == y {
                index.w2
            } else {
                self.her_index(n).await?.is_some_and(|i| i.w2)
            };
            tax_forms.push(TaxFormYear { year: n, ready });
        }
        Ok(view::mine(&MineView::Year {
            index: &index,
            years: &years.years,
            tax_forms: &tax_forms,
            offer_passkey: self.offers_passkey(),
        }))
    }

    /// Hand her one of her files.
    async fn offer_hers(&self, logical: &str, missing: &str) -> Result<(), String> {
        let (name, pdf) = self.read_hers(logical).await?.ok_or(missing)?;
        let file = name.rsplit('/').next().unwrap_or("statement.pdf");
        crate::platform::share_or_download(file, &pdf, "application/pdf").await;
        Ok(())
    }

    pub async fn download_hers(&self, run_id: &str) -> Result<(), String> {
        self.offer_hers(
            &nanny_statement_key(run_id),
            "That statement is not here yet. Try again later.",
        )
        .await
    }

    pub async fn download_her_w2(&self, year: i32) -> Result<(), String> {
        self.offer_hers(
            &w2_key(year),
            "That W-2 is not here yet. Ask your employer.",
        )
        .await
    }
}

/// This page's address without query or fragment: where Cognito sends the browser back.
fn page_url() -> String {
    let loc = window().location();
    format!(
        "{}{}",
        loc.origin().unwrap_or_default(),
        loc.pathname().unwrap_or_default()
    )
}

/// If the address is Cognito's answer (`?code=…&state=…`), take it out of the address bar and
/// history at once and go back to the page the sign-in started from. Call before anything else
/// reads the URL.
pub fn take_code_answer() -> Option<CodeAnswer> {
    let loc = window().location();
    let query = loc.search().unwrap_or_default();
    let st = session();
    let expected = st.as_ref().and_then(|s| s.get_item(STATE).ok().flatten());
    let answer = logic::code_answer(&query, expected.as_deref())?;
    let back = st
        .as_ref()
        .and_then(|s| s.get_item(RETURN).ok().flatten())
        .filter(|h| h.starts_with("#/"))
        .unwrap_or_else(|| "#/settings".into());
    if let Some(s) = &st {
        let _ = s.remove_item(STATE);
        let _ = s.remove_item(RETURN);
    }
    let clean = format!("{}{back}", loc.pathname().unwrap_or_default());
    let _ = window()
        .history()
        .and_then(|h| h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&clean)));
    Some(answer)
}

/// If the address is her link (`#/mine?key=…`), take the key out of the address bar at once.
/// `Some(None)` for a link whose key is damaged.
pub fn take_key_link() -> Option<Option<Key>> {
    let loc = window().location();
    let found = logic::key_in_fragment(&loc.hash().unwrap_or_default())?;
    let clean = format!(
        "{}{}#/mine",
        loc.pathname().unwrap_or_default(),
        loc.search().unwrap_or_default()
    );
    let _ = window()
        .history()
        .and_then(|h| h.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&clean)));
    Some(found)
}

/// One space of the archive in the browser: nothing unless this browser is the signed-in owner
/// with keys; otherwise sealed and queued, with a background flush after each change.
#[derive(Clone)]
pub struct CloudBlobs(pub Option<Rc<Cloud>>, pub Space);

impl CloudBlobs {
    fn target(&self) -> Option<(&Rc<Cloud>, Sealed)> {
        let c = self.0.as_ref().filter(|c| c.writing())?;
        let s = match self.1 {
            Space::Owner => c.owner_space(),
            Space::Nanny => c.nanny_space(),
        }?;
        Some((c, s))
    }
}

impl BlobStore for CloudBlobs {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        let Some((c, s)) = self.target() else {
            return Ok(());
        };
        s.put(key, name, mime, bytes).await?;
        c.schedule_flush();
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        let Some((c, s)) = self.target() else {
            return Ok(());
        };
        s.remove(key).await?;
        c.schedule_flush();
        Ok(())
    }

    fn is_active(&self) -> bool {
        self.target().is_some()
    }
}

/// The settings page's cloud section, or nothing when the cloud is not built in.
pub fn settings_section() -> Html {
    match cloud() {
        Some(c) => maud::html! { div #cloud { (view::section(&c.view())) } },
        None => maud::html! {},
    }
}
