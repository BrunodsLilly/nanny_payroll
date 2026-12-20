//! The encrypted-file API, as an Axum [`Router`] (a driving adapter).
//!
//! | method | path | who |
//! |---|---|---|
//! | `PUT` | `/v1/{space}/{id}` | `writer` |
//! | `GET` | `/v1/{space}/{id}` | `writer`; `reader` in `nanny` only |
//! | `DELETE` | `/v1/{space}/{id}` | `writer` |
//! | `GET` | `/v1/{space}?after={id}` | `writer`; `reader` in `nanny` only |
//!
//! `space` is `owner` or `nanny`; `id` is 32 lowercase hex characters (an HMAC the browser
//! computes); a body is an `NPE1` envelope of at most [`MAX_BODY`] bytes. The server stores and
//! returns bytes: it holds no key and can open nothing. Who calls comes through the [`Identify`]
//! port (the JWT claims API Gateway checked, in Lambda); storage through [`ObjectStore`] (S3, or
//! memory in tests).

mod memory;
#[cfg(test)]
mod tests;

pub use axum::body::Bytes;
pub use memory::MemoryObjects;

use axum::body::{Body, to_bytes};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::future::Future;
use std::sync::Arc;

/// Largest envelope accepted. API Gateway hands Lambda binary bodies as base64 (a third larger)
/// and Lambda's payload limit is 6 MB.
pub const MAX_BODY: usize = 4 * 1024 * 1024;
/// Ids per page of a listing (S3 lists 1000 at a time too).
pub const PAGE: usize = 1000;
const MAGIC: &[u8; 4] = b"NPE1";
/// Magic, nonce, tag: the smallest envelope.
const MIN_ENVELOPE: usize = 4 + 12 + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Space {
    Owner,
    Nanny,
}

impl Space {
    pub fn parse(s: &str) -> Option<Space> {
        match s {
            "owner" => Some(Space::Owner),
            "nanny" => Some(Space::Nanny),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Space::Owner => "owner",
            Space::Nanny => "nanny",
        }
    }
}

/// Who is calling, as the authorizer saw them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub subject: String,
    pub groups: Vec<String>,
}

impl Caller {
    fn in_group(&self, g: &str) -> bool {
        self.groups.iter().any(|x| x == g)
    }

    /// Writers do everything in both spaces; readers only read `nanny`.
    pub fn may(&self, op: Op, space: Space) -> bool {
        self.in_group("writer")
            || (op == Op::Read && space == Space::Nanny && self.in_group("reader"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Read,
    Write,
}

/// `cognito:groups` as API Gateway passes JWT claims to Lambda (`"[writer reader]"`), or as a
/// JSON array (`["writer","reader"]`), or a single name.
pub fn parse_groups(raw: &str) -> Vec<String> {
    let t = raw.trim();
    if let Ok(v) = serde_json::from_str::<Vec<String>>(t) {
        return v;
    }
    t.trim_start_matches('[')
        .trim_end_matches(']')
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|s| s.trim_matches('"'))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Port: who made this request, or `None` when nobody verified is calling.
pub trait Identify: Send + Sync + 'static {
    fn identify(&self, request: &Parts) -> Option<Caller>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

/// Port: where envelopes live, by space and id.
pub trait ObjectStore: Send + Sync + 'static {
    fn put(
        &self,
        space: Space,
        id: &str,
        body: Bytes,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn get(
        &self,
        space: Space,
        id: &str,
    ) -> impl Future<Output = Result<Option<Bytes>, StoreError>> + Send;
    /// Deleting an id that is not there is not an error.
    fn delete(&self, space: Space, id: &str)
    -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Up to `limit` ids greater than `after`, in order.
    fn list(
        &self,
        space: Space,
        after: Option<&str>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<String>, StoreError>> + Send;
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

struct Api<S, I> {
    store: S,
    identify: I,
}

/// The API's routes over `store`, trusting `identify` for who calls.
pub fn router<S: ObjectStore, I: Identify>(store: S, identify: I) -> Router {
    let api = Arc::new(Api { store, identify });
    Router::new()
        .route("/v1/{space}", get(list::<S, I>))
        .route(
            "/v1/{space}/{id}",
            get(get_object::<S, I>)
                .put(put_object::<S, I>)
                .delete(delete_object::<S, I>),
        )
        .fallback(|| async { problem(StatusCode::NOT_FOUND, "no such route") })
        .with_state(api)
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub ids: Vec<String>,
    /// Pass as `after` for the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Deserialize)]
struct ListQuery {
    after: Option<String>,
}

fn problem(status: StatusCode, message: &str) -> Response {
    let mut r = (status, Json(serde_json::json!({ "error": message }))).into_response();
    no_store(&mut r);
    r
}

fn no_store(r: &mut Response) {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
}

fn store_failed(e: StoreError) -> Response {
    // The detail goes to the log, not the caller.
    eprintln!("store error: {e}");
    problem(StatusCode::BAD_GATEWAY, "storage failed")
}

/// A request refused before it reaches the store.
struct Refusal(StatusCode, &'static str);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        problem(self.0, self.1)
    }
}

/// Who calls, and may they do `op` in `space`.
fn authorize<S, I: Identify>(
    api: &Api<S, I>,
    parts: &Parts,
    op: Op,
    space: &str,
) -> Result<Space, Refusal> {
    let Some(caller) = api.identify.identify(parts) else {
        return Err(Refusal(StatusCode::UNAUTHORIZED, "sign in first"));
    };
    let Some(space) = Space::parse(space) else {
        return Err(Refusal(StatusCode::NOT_FOUND, "no such space"));
    };
    if !caller.may(op, space) {
        return Err(Refusal(StatusCode::FORBIDDEN, "not allowed"));
    }
    Ok(space)
}

fn check_id(id: &str) -> Result<(), Refusal> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(Refusal(StatusCode::BAD_REQUEST, "bad id"))
    }
}

async fn list<S: ObjectStore, I: Identify>(
    State(api): State<Arc<Api<S, I>>>,
    Path(space): Path<String>,
    Query(q): Query<ListQuery>,
    req: Request,
) -> Response {
    let (parts, _) = req.into_parts();
    let space = match authorize(&api, &parts, Op::Read, &space) {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    if let Some(a) = &q.after
        && let Err(r) = check_id(a)
    {
        return r.into_response();
    }
    match api.store.list(space, q.after.as_deref(), PAGE).await {
        Ok(ids) => {
            let next = (ids.len() == PAGE).then(|| ids[PAGE - 1].clone());
            let mut r = Json(Listing { ids, next }).into_response();
            no_store(&mut r);
            r
        }
        Err(e) => store_failed(e),
    }
}

async fn get_object<S: ObjectStore, I: Identify>(
    State(api): State<Arc<Api<S, I>>>,
    Path((space, id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let (parts, _) = req.into_parts();
    let space = match authorize(&api, &parts, Op::Read, &space) {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    if let Err(r) = check_id(&id) {
        return r.into_response();
    }
    match api.store.get(space, &id).await {
        Ok(Some(bytes)) => {
            let mut r = Response::new(Body::from(bytes));
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            no_store(&mut r);
            r
        }
        Ok(None) => problem(StatusCode::NOT_FOUND, "no such object"),
        Err(e) => store_failed(e),
    }
}

async fn put_object<S: ObjectStore, I: Identify>(
    State(api): State<Arc<Api<S, I>>>,
    Path((space, id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let (parts, body) = req.into_parts();
    let space = match authorize(&api, &parts, Op::Write, &space) {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    if let Err(r) = check_id(&id) {
        return r.into_response();
    }
    let Ok(bytes) = to_bytes(body, MAX_BODY).await else {
        return problem(StatusCode::PAYLOAD_TOO_LARGE, "body too large");
    };
    if bytes.len() < MIN_ENVELOPE || &bytes[..4] != MAGIC {
        return problem(StatusCode::BAD_REQUEST, "body is not a sealed envelope");
    }
    match api.store.put(space, &id, bytes).await {
        Ok(()) => {
            let mut r = StatusCode::NO_CONTENT.into_response();
            no_store(&mut r);
            r
        }
        Err(e) => store_failed(e),
    }
}

async fn delete_object<S: ObjectStore, I: Identify>(
    State(api): State<Arc<Api<S, I>>>,
    Path((space, id)): Path<(String, String)>,
    req: Request,
) -> Response {
    let (parts, _) = req.into_parts();
    let space = match authorize(&api, &parts, Op::Write, &space) {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    if let Err(r) = check_id(&id) {
        return r.into_response();
    }
    match api.store.delete(space, &id).await {
        Ok(()) => {
            let mut r = StatusCode::NO_CONTENT.into_response();
            no_store(&mut r);
            r
        }
        Err(e) => store_failed(e),
    }
}

/// Identity from test headers (`x-test-subject`, `x-test-groups`). For tests and local mocks
/// only: anyone could send these headers, so it must never be wired into a deployed server.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct HeaderIdentify;

#[cfg(any(test, feature = "test-support"))]
impl Identify for HeaderIdentify {
    fn identify(&self, request: &Parts) -> Option<Caller> {
        let h = |n: &str| request.headers.get(n).and_then(|v| v.to_str().ok());
        Some(Caller {
            subject: h("x-test-subject")?.to_string(),
            groups: parse_groups(h("x-test-groups").unwrap_or("")),
        })
    }
}
