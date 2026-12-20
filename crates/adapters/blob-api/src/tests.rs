use super::*;
use pollster::block_on;
use std::collections::VecDeque;

const A: &str = "0123456789abcdef0123456789abcdef";
const B: &str = "fedcba9876543210fedcba9876543210";

/// Method, URL and Authorization header of each request.
type Log = Rc<RefCell<Vec<(Method, String, Option<String>)>>>;

/// A fake API: stores bodies per URL, logs requests, and can be told to answer with given
/// statuses first.
#[derive(Clone, Default)]
struct Fake {
    objects: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    log: Log,
    script: Rc<RefCell<VecDeque<Result<u16, String>>>>,
    page: usize,
}

impl HttpClient for Fake {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, HttpError> {
        let auth = req.header("Authorization").map(str::to_string);
        self.log
            .borrow_mut()
            .push((req.method, req.url.clone(), auth));
        if let Some(next) = self.script.borrow_mut().pop_front() {
            match next {
                Ok(status) => {
                    return Ok(HttpResponse {
                        status,
                        body: b"{\"error\":\"scripted\"}".to_vec(),
                    });
                }
                Err(e) => return Err(HttpError(e)),
            }
        }
        let ok = |status, body| Ok(HttpResponse { status, body });
        let mut objects = self.objects.borrow_mut();
        match req.method {
            Method::Put => {
                objects.insert(req.url, req.body);
                ok(204, vec![])
            }
            Method::Delete => {
                objects.remove(&req.url);
                ok(204, vec![])
            }
            Method::Get if req.url.contains("/v1/owner/") || req.url.contains("/v1/nanny/") => {
                match objects.get(&req.url) {
                    Some(b) => ok(200, b.clone()),
                    None => ok(404, vec![]),
                }
            }
            Method::Get => {
                let (path, after) = match req.url.split_once("?after=") {
                    Some((p, a)) => (p.to_string(), Some(a.to_string())),
                    None => (req.url.clone(), None),
                };
                let prefix = format!("{path}/");
                let ids: Vec<String> = objects
                    .keys()
                    .filter_map(|k| k.strip_prefix(&prefix))
                    .filter(|id| after.as_deref().is_none_or(|a| *id > a))
                    .take(self.page)
                    .map(str::to_string)
                    .collect();
                let next = (ids.len() == self.page).then(|| ids.last().unwrap().clone());
                let body = serde_json::json!({ "ids": ids, "next": next });
                ok(200, serde_json::to_vec(&body).unwrap())
            }
            _ => ok(405, vec![]),
        }
    }
}

#[derive(Clone, Default)]
struct Token(Rc<Cell<bool>>);

impl TokenSource for Token {
    async fn access_token(&self) -> Result<String, SyncError> {
        if self.0.get() {
            Err(SyncError::SignIn)
        } else {
            Ok("tok".into())
        }
    }
}

#[derive(Clone, Default)]
struct Waits(Rc<RefCell<Vec<u32>>>);

impl Sleep for Waits {
    async fn sleep(&self, ms: u32) {
        self.0.borrow_mut().push(ms);
    }
}

fn store(fake: &Fake) -> (ApiStore<Fake, Token, Waits>, Token, Waits) {
    let t = Token::default();
    let w = Waits::default();
    (
        ApiStore::new(
            "https://api.example/",
            "owner",
            fake.clone(),
            t.clone(),
            w.clone(),
        ),
        t,
        w,
    )
}

fn env(n: u8) -> Vec<u8> {
    let mut v = b"NPE1".to_vec();
    v.extend(std::iter::repeat_n(n, 40));
    v
}

fn url(id: &str) -> String {
    format!("https://api.example/v1/owner/{id}")
}

#[test]
fn writes_queue_until_flushed_then_go_with_the_token() {
    let fake = Fake::default();
    let (s, _, _) = store(&fake);
    block_on(s.put(A, A, "application/octet-stream", &env(1))).unwrap();
    block_on(s.put(B, B, "application/octet-stream", &env(2))).unwrap();
    block_on(s.put(A, A, "application/octet-stream", &env(3))).unwrap();
    assert!(fake.log.borrow().is_empty(), "nothing sent before flush");
    assert_eq!(s.pending(), 2);

    assert_eq!(block_on(s.flush()), Ok(2));
    assert_eq!(s.pending(), 0);
    let log = fake.log.borrow().clone();
    assert_eq!(
        log,
        vec![
            (Method::Put, url(A), Some("Bearer tok".into())),
            (Method::Put, url(B), Some("Bearer tok".into())),
        ]
    );
    assert_eq!(
        fake.objects.borrow()[&url(A)],
        env(3),
        "the latest change wins"
    );

    block_on(s.remove(A)).unwrap();
    block_on(s.flush()).unwrap();
    assert!(!fake.objects.borrow().contains_key(&url(A)));
}

#[test]
fn plaintext_and_named_keys_are_refused() {
    let fake = Fake::default();
    let (s, _, _) = store(&fake);
    assert!(block_on(s.put("backup", "backup", "application/json", &env(1))).is_err());
    assert!(block_on(s.put(A, A, "application/json", b"{\"plain\":true}")).is_err());
    assert!(block_on(s.remove("statement/run-1")).is_err());
    assert_eq!(s.pending(), 0);
}

#[test]
fn retries_server_errors_then_gives_up_and_keeps_the_queue() {
    let fake = Fake::default();
    let (s, _, waits) = store(&fake);
    block_on(s.put(A, A, "", &env(1))).unwrap();
    fake.script
        .borrow_mut()
        .extend([Ok(503), Err("offline".into()), Ok(429)]);
    assert_eq!(block_on(s.flush()), Ok(1));
    assert_eq!(*waits.0.borrow(), vec![1_000, 2_000, 4_000]);

    block_on(s.put(B, B, "", &env(2))).unwrap();
    fake.script
        .borrow_mut()
        .extend([Ok(500), Ok(500), Ok(500), Ok(500)]);
    assert!(matches!(
        block_on(s.flush()),
        Err(SyncError::Unavailable(_))
    ));
    assert_eq!(s.pending(), 1);
    assert_eq!(block_on(s.flush()), Ok(1));
}

#[test]
fn auth_failures_stop_without_retrying() {
    let fake = Fake::default();
    let (s, token, waits) = store(&fake);
    block_on(s.put(A, A, "", &env(1))).unwrap();
    fake.script.borrow_mut().push_back(Ok(401));
    assert_eq!(block_on(s.flush()), Err(SyncError::SignIn));
    fake.script.borrow_mut().push_back(Ok(403));
    assert_eq!(block_on(s.flush()), Err(SyncError::NotAllowed));
    fake.script.borrow_mut().push_back(Ok(413));
    assert!(matches!(
        block_on(s.flush()),
        Err(SyncError::Refused(413, _))
    ));
    assert!(waits.0.borrow().is_empty());
    token.0.set(true);
    let before = fake.log.borrow().len();
    assert_eq!(block_on(s.flush()), Err(SyncError::SignIn));
    assert_eq!(
        fake.log.borrow().len(),
        before,
        "no request without a token"
    );
    assert_eq!(s.pending(), 1);
}

#[test]
fn get_and_list_follow_pages() {
    let fake = Fake {
        page: 2,
        ..Fake::default()
    };
    let (s, _, _) = store(&fake);
    let ids: Vec<String> = (0..5u8).map(|i| format!("{i:032x}")).collect();
    for id in &ids {
        block_on(s.put(id, id, "", &env(9))).unwrap();
    }
    block_on(s.flush()).unwrap();
    assert_eq!(block_on(s.list()).unwrap(), ids);
    assert_eq!(block_on(s.get(&ids[0])).unwrap(), Some(env(9)));
    assert_eq!(block_on(s.get(A)).unwrap(), None);
    assert_eq!(block_on(s.get("not-an-id")).unwrap(), None);
}

#[test]
fn a_second_flush_while_one_runs_sends_nothing() {
    let fake = Fake::default();
    let (s, _, _) = store(&fake);
    block_on(s.put(A, A, "", &env(1))).unwrap();
    s.flushing.set(true);
    assert_eq!(block_on(s.flush()), Ok(0));
    assert!(fake.log.borrow().is_empty());
    s.flushing.set(false);
    assert_eq!(block_on(s.flush()), Ok(1));
    assert!(!s.is_flushing());
}

#[test]
fn inactive_while_signed_out() {
    let fake = Fake::default();
    let (s, _, _) = store(&fake);
    assert!(s.is_active());
    s.set_active(false);
    assert!(!s.is_active());
}
