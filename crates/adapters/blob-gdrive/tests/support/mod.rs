//! An in-memory fake of the Drive v3 endpoints the store uses. It answers exactly those
//! requests (anything else panics), logs each one, and can fail chosen requests on purpose.

#![allow(dead_code)]

use nanny_blob_gdrive::{HttpClient, HttpError, HttpRequest, HttpResponse, Method};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

pub const TOKEN: &str = "test-token";
pub const FOLDER: &str = "application/vnd.google-apps.folder";
const HOST: &str = "https://www.googleapis.com";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeFile {
    pub id: String,
    pub name: String,
    pub parents: Vec<String>,
    pub mime: String,
    pub app: BTreeMap<String, String>,
    pub trashed: bool,
    pub content: Vec<u8>,
    /// Drive's `permissions`, besides the owner's own.
    pub shared: Vec<Value>,
}

impl FakeFile {
    pub fn tag(&self) -> Option<&str> {
        self.app.get("nanny_payroll").map(String::as_str)
    }

    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.content).unwrap()
    }
}

/// One request as the fake understood it.
#[derive(Clone, Debug)]
pub struct Logged {
    pub method: Method,
    /// Path without the host, like `/upload/drive/v3/files/f3`.
    pub path: String,
    pub query: BTreeMap<String, String>,
    /// The JSON metadata of a create or update.
    pub meta: Option<Value>,
    pub media: Option<Vec<u8>>,
    pub status: u16,
}

impl Logged {
    /// The `nanny_payroll` app property this request is about: from its metadata, or from the
    /// search query.
    pub fn tag(&self) -> Option<String> {
        if let Some(t) = self
            .meta
            .as_ref()
            .and_then(|m| m["appProperties"]["nanny_payroll"].as_str())
        {
            return Some(t.to_string());
        }
        self.query.get("q").and_then(|q| query_value(q))
    }

    pub fn is_upload(&self) -> bool {
        self.path.starts_with("/upload/")
    }

    pub fn short(&self) -> String {
        format!("{} {}", self.method.as_str(), self.path)
    }
}

type Pred = Box<dyn Fn(&Logged) -> bool>;

struct Fault {
    pred: Pred,
    status: u16,
    body: String,
    times: u32,
}

#[derive(Default)]
struct Inner {
    files: BTreeMap<String, FakeFile>,
    next: u32,
    log: Vec<Logged>,
    faults: Vec<Fault>,
    yielding: bool,
}

#[derive(Clone, Default)]
pub struct FakeDrive {
    inner: Rc<RefCell<Inner>>,
}

impl FakeDrive {
    /// The next `times` requests matching `pred` get `status` (with a Drive-style error body);
    /// status 0 is a network failure (no response at all).
    pub fn fail(&self, times: u32, status: u16, pred: impl Fn(&Logged) -> bool + 'static) {
        let reason = match status {
            401 => "authError",
            403 => "rateLimitExceeded",
            429 => "rateLimitExceeded",
            _ => "backendError",
        };
        let body = json!({ "error": {
            "code": status,
            "message": format!("synthetic {status}"),
            "errors": [{ "reason": reason }],
        }})
        .to_string();
        self.inner.borrow_mut().faults.push(Fault {
            pred: Box::new(pred),
            status,
            body,
            times,
        });
    }

    /// From now on, every request is suspended once before it is answered, like a real network
    /// call, so a test can act while a flush is waiting.
    pub fn set_yielding(&self, on: bool) {
        self.inner.borrow_mut().yielding = on;
    }

    pub fn take_log(&self) -> Vec<Logged> {
        std::mem::take(&mut self.inner.borrow_mut().log)
    }

    pub fn files(&self) -> Vec<FakeFile> {
        self.inner.borrow().files.values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<FakeFile> {
        self.inner.borrow().files.get(id).cloned()
    }

    /// Live (not trashed, directly or through a folder) files and folders with this tag.
    pub fn live(&self, tag: &str) -> Vec<FakeFile> {
        let inner = self.inner.borrow();
        inner
            .files
            .values()
            .filter(|f| f.tag() == Some(tag) && !inner.trashed(&f.id))
            .cloned()
            .collect()
    }

    /// The single live file with this tag.
    pub fn one(&self, tag: &str) -> FakeFile {
        let mut found = self.live(tag);
        assert_eq!(found.len(), 1, "live files tagged {tag}: {found:?}");
        found.remove(0)
    }

    /// The owner trashes a file or folder in Drive.
    pub fn trash(&self, id: &str) {
        self.inner.borrow_mut().files.get_mut(id).unwrap().trashed = true;
    }

    /// The owner shares a file or folder in Drive.
    pub fn share(&self, id: &str, permission: Value) {
        let mut inner = self.inner.borrow_mut();
        inner.files.get_mut(id).unwrap().shared.push(permission);
    }

    /// The owner deletes a file or folder for good (its children go too).
    pub fn delete_forever(&self, id: &str) {
        let mut inner = self.inner.borrow_mut();
        let mut gone = vec![id.to_string()];
        while let Some(g) = gone.pop() {
            inner.files.remove(&g);
            gone.extend(
                inner
                    .files
                    .values()
                    .filter(|f| f.parents.contains(&g))
                    .map(|f| f.id.clone()),
            );
        }
    }
}

impl Inner {
    /// Trashed itself, or inside a trashed folder, as Drive reports it.
    fn trashed(&self, id: &str) -> bool {
        let mut todo = vec![id.to_string()];
        while let Some(i) = todo.pop() {
            if let Some(f) = self.files.get(&i) {
                if f.trashed {
                    return true;
                }
                todo.extend(f.parents.iter().cloned());
            }
        }
        false
    }

    fn new_id(&mut self) -> String {
        self.next += 1;
        format!("f{}", self.next)
    }

    fn create(&mut self, meta: &Value, media: Vec<u8>) -> FakeFile {
        let file = FakeFile {
            id: self.new_id(),
            name: meta["name"].as_str().expect("name").to_string(),
            parents: meta["parents"]
                .as_array()
                .map(|a| a.iter().map(|p| p.as_str().unwrap().to_string()).collect())
                .unwrap_or_default(),
            mime: meta["mimeType"].as_str().expect("mimeType").to_string(),
            app: app_properties(meta),
            trashed: false,
            content: media,
            shared: Vec::new(),
        };
        for p in &file.parents {
            assert!(self.files.contains_key(p), "parent {p} does not exist");
        }
        self.files.insert(file.id.clone(), file.clone());
        file
    }
}

fn app_properties(meta: &Value) -> BTreeMap<String, String> {
    meta["appProperties"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8().unwrap().into_owned()
}

/// Reads a quoted literal starting right after `prefix` in `q`.
fn literal_after(q: &str, prefix: &str) -> Option<String> {
    let start = q.find(prefix)? + prefix.len();
    let mut out = String::new();
    let mut chars = q[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            '\'' => return Some(out),
            c => out.push(c),
        }
    }
    None
}

fn query_value(q: &str) -> Option<String> {
    literal_after(q, "value='")
}

/// Splits a `multipart/related` body into its JSON metadata and its media.
fn parse_multipart(content_type: &str, body: &[u8]) -> (Value, Vec<u8>) {
    let boundary = content_type
        .strip_prefix("multipart/related; boundary=")
        .expect("multipart/related content type");
    let delim = format!("--{boundary}");
    let text = body.to_vec();
    let find = |from: usize, pat: &[u8]| {
        text[from..]
            .windows(pat.len())
            .position(|w| w == pat)
            .map(|p| p + from)
    };
    let p1 = find(0, delim.as_bytes()).unwrap();
    let h1 = find(p1, b"\r\n\r\n").unwrap() + 4;
    let next = format!("\r\n{delim}");
    let p2 = find(h1, next.as_bytes()).unwrap();
    let meta: Value = serde_json::from_slice(&text[h1..p2]).unwrap();
    let head = std::str::from_utf8(&text[p1..h1]).unwrap();
    assert!(head.contains("Content-Type: application/json"));
    let h2 = find(p2 + 2, b"\r\n\r\n").unwrap() + 4;
    let closing = format!("\r\n{delim}--\r\n");
    assert!(text.ends_with(closing.as_bytes()), "closing boundary");
    let media = text[h2..text.len() - closing.len()].to_vec();
    (meta, media)
}

/// Pending on the first poll, ready on the second.
struct YieldOnce(bool);

impl std::future::Future for YieldOnce {
    type Output = ();

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            std::task::Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
}

fn json_resp(status: u16, v: Value) -> HttpResponse {
    HttpResponse {
        status,
        body: v.to_string().into_bytes(),
    }
}

fn not_found() -> HttpResponse {
    json_resp(
        404,
        json!({ "error": { "code": 404, "message": "File not found" } }),
    )
}

impl HttpClient for FakeDrive {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, HttpError> {
        if self.inner.borrow().yielding {
            YieldOnce(false).await;
        }
        let rest = req.url.strip_prefix(HOST).expect("Drive host");
        let (path, qs) = rest.split_once('?').unwrap_or((rest, ""));
        let query: BTreeMap<String, String> = qs
            .split('&')
            .filter(|s| !s.is_empty())
            .map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                (decode(k), decode(v))
            })
            .collect();
        let (meta, media) = match req.header("Content-Type") {
            Some(ct) if ct.starts_with("multipart/related") => {
                let (m, b) = parse_multipart(ct, &req.body);
                (Some(m), Some(b))
            }
            Some(ct) if ct.starts_with("application/json") => {
                (Some(serde_json::from_slice(&req.body).unwrap()), None)
            }
            _ => (None, None),
        };
        let mut logged = Logged {
            method: req.method,
            path: path.to_string(),
            query: query.clone(),
            meta: meta.clone(),
            media: media.clone(),
            status: 0,
        };

        let mut inner = self.inner.borrow_mut();
        let resp = if req.header("Authorization") != Some(&format!("Bearer {TOKEN}")) {
            json_resp(401, json!({ "error": { "code": 401 } }))
        } else if let Some(i) = inner.faults.iter().position(|f| (f.pred)(&logged)) {
            let f = &mut inner.faults[i];
            let resp = HttpResponse {
                status: f.status,
                body: f.body.clone().into_bytes(),
            };
            f.times -= 1;
            if f.times == 0 {
                inner.faults.remove(i);
            }
            resp
        } else {
            route(&mut inner, req.method, path, &query, meta, media)
        };
        logged.status = resp.status;
        inner.log.push(logged);
        if resp.status == 0 {
            return Err(HttpError("synthetic network failure".to_string()));
        }
        Ok(resp)
    }
}

fn route(
    inner: &mut Inner,
    method: Method,
    path: &str,
    query: &BTreeMap<String, String>,
    meta: Option<Value>,
    media: Option<Vec<u8>>,
) -> HttpResponse {
    const FILES: &str = "/drive/v3/files";
    const UPLOAD: &str = "/upload/drive/v3/files";
    let id_in = |prefix: &str| path.strip_prefix(prefix)?.strip_prefix('/').map(decode);
    match method {
        Method::Get if path == FILES => {
            let q = query.get("q").expect("q");
            assert!(q.contains("appProperties has { key='nanny_payroll' and value="));
            assert!(q.contains("trashed=false"), "searches skip trashed files");
            let value = query_value(q).expect("value");
            let parent = literal_after(q, "and '");
            let files: Vec<Value> = inner
                .files
                .values()
                .filter(|f| f.tag() == Some(value.as_str()) && !inner.trashed(&f.id))
                .filter(|f| parent.as_ref().is_none_or(|p| f.parents.contains(p)))
                .map(|f| json!({ "id": f.id, "parents": f.parents }))
                .collect();
            json_resp(200, json!({ "files": files }))
        }
        Method::Get => {
            let id = id_in(FILES).expect("file id");
            match inner.files.get(&id) {
                Some(f) => {
                    let mut answer = json!({ "id": id, "trashed": inner.trashed(&id) });
                    if query
                        .get("fields")
                        .is_some_and(|f| f.contains("permissions("))
                    {
                        let owner = json!({ "type": "user", "role": "owner", "emailAddress": "owner@example.com" });
                        answer["permissions"] =
                            std::iter::once(owner).chain(f.shared.clone()).collect();
                    }
                    json_resp(200, answer)
                }
                None => not_found(),
            }
        }
        Method::Post if path == FILES => {
            let meta = meta.expect("folder metadata");
            assert_eq!(
                meta["mimeType"], FOLDER,
                "only folders are made without upload"
            );
            let f = inner.create(&meta, Vec::new());
            json_resp(200, json!({ "id": f.id }))
        }
        Method::Post if path == UPLOAD => {
            assert_eq!(
                query.get("uploadType").map(String::as_str),
                Some("multipart")
            );
            let f = inner.create(&meta.expect("metadata"), media.expect("media"));
            json_resp(200, json!({ "id": f.id }))
        }
        Method::Patch => {
            assert_eq!(
                query.get("uploadType").map(String::as_str),
                Some("multipart")
            );
            let id = id_in(UPLOAD).expect("upload path with id");
            let meta = meta.expect("metadata");
            if let Some(add) = query.get("addParents") {
                assert!(inner.files.contains_key(add), "added parent exists");
            }
            let Some(f) = inner.files.get_mut(&id) else {
                return not_found();
            };
            f.name = meta["name"].as_str().unwrap().to_string();
            f.mime = meta["mimeType"].as_str().unwrap().to_string();
            f.app = app_properties(&meta);
            if let Some(t) = meta["trashed"].as_bool() {
                f.trashed = t;
            }
            f.content = media.expect("media");
            if let Some(remove) = query.get("removeParents") {
                let remove: Vec<&str> = remove.split(',').collect();
                f.parents.retain(|p| !remove.contains(&p.as_str()));
            }
            if let Some(add) = query.get("addParents") {
                f.parents.push(add.clone());
            }
            json_resp(200, json!({ "id": id }))
        }
        Method::Delete => {
            let id = id_in(FILES).expect("file id");
            match inner.files.remove(&id) {
                Some(_) => HttpResponse {
                    status: 204,
                    body: Vec::new(),
                },
                None => not_found(),
            }
        }
        _ => panic!("unexpected request {} {path}", method.as_str()),
    }
}
