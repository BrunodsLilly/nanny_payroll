use super::*;
use axum::http::Method;
use tower::ServiceExt as _;

const ID: &str = "0123456789abcdef0123456789abcdef";

fn envelope(n: usize) -> Vec<u8> {
    let mut v = b"NPE1".to_vec();
    v.resize(n.max(MIN_ENVELOPE), 7);
    v
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    groups: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>, Option<String>) {
    let mut b = Request::builder().method(method).uri(path);
    if let Some(g) = groups {
        b = b
            .header("x-test-subject", "someone")
            .header("x-test-groups", g);
    }
    let res = app
        .clone()
        .oneshot(b.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let cache = res
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes, cache)
}

fn app() -> (Router, MemoryObjects) {
    let store = MemoryObjects::default();
    (router(store.clone(), HeaderIdentify), store)
}

#[test]
fn groups_parse_from_every_shape() {
    let both = vec!["writer".to_string(), "reader".to_string()];
    assert_eq!(parse_groups("[writer reader]"), both);
    assert_eq!(parse_groups(r#"["writer","reader"]"#), both);
    assert_eq!(parse_groups("writer, reader"), both);
    assert_eq!(parse_groups("[reader]"), vec!["reader".to_string()]);
    assert!(parse_groups("").is_empty());
    assert!(parse_groups("[]").is_empty());
}

#[test]
fn ids_are_32_lowercase_hex() {
    assert!(valid_id(ID));
    assert!(!valid_id(&ID.to_uppercase()));
    assert!(!valid_id(&ID[..31]));
    assert!(!valid_id("../../../../etc/passwd0123456789a"));
    assert!(!valid_id("0123456789abcdef0123456789abcdeg"));
}

/// Every (who, method, space): what the status is.
#[tokio::test]
async fn who_may_do_what() {
    let callers = [
        (None, "nobody"),
        (Some("[]"), "no group"),
        (Some("[reader]"), "reader"),
        (Some("[writer]"), "writer"),
        (Some("[writer reader]"), "both"),
    ];
    for (groups, who) in callers {
        for space in ["owner", "nanny"] {
            let (app, store) = app();
            store
                .put(Space::parse(space).unwrap(), ID, Bytes::from(envelope(40)))
                .await
                .unwrap();
            let obj = format!("/v1/{space}/{ID}");
            let list = format!("/v1/{space}");
            let writer = who == "writer" || who == "both";
            let reads = writer || (who == "reader" && space == "nanny");
            let expect = |allowed: bool, ok: StatusCode| match (groups, allowed) {
                (None, _) => StatusCode::UNAUTHORIZED,
                (_, true) => ok,
                (_, false) => StatusCode::FORBIDDEN,
            };
            let cases = [
                (
                    Method::GET,
                    obj.clone(),
                    vec![],
                    expect(reads, StatusCode::OK),
                ),
                (
                    Method::GET,
                    list.clone(),
                    vec![],
                    expect(reads, StatusCode::OK),
                ),
                (
                    Method::PUT,
                    obj.clone(),
                    envelope(50),
                    expect(writer, StatusCode::NO_CONTENT),
                ),
                (
                    Method::DELETE,
                    obj.clone(),
                    vec![],
                    expect(writer, StatusCode::NO_CONTENT),
                ),
            ];
            for (method, path, body, want) in cases {
                let (got, _, cache) = call(&app, method.clone(), &path, groups, body).await;
                assert_eq!(got, want, "{who} {method} {path}");
                assert_eq!(cache.as_deref(), Some("no-store"), "{who} {method} {path}");
            }
        }
    }
}

#[tokio::test]
async fn round_trip_and_listing() {
    let (app, store) = app();
    let w = Some("[writer]");
    let body = envelope(100);
    let (s, _, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/nanny/{ID}"),
        w,
        body.clone(),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(store.ids(), vec![(Space::Nanny, ID.to_string())]);

    let (s, got, _) = call(
        &app,
        Method::GET,
        &format!("/v1/nanny/{ID}"),
        Some("[reader]"),
        vec![],
    )
    .await;
    assert_eq!((s, got), (StatusCode::OK, body));
    // Spaces are separate.
    let (s, _, _) = call(&app, Method::GET, &format!("/v1/owner/{ID}"), w, vec![]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, got, _) = call(&app, Method::GET, "/v1/nanny", w, vec![]).await;
    assert_eq!(s, StatusCode::OK);
    let l: Listing = serde_json::from_slice(&got).unwrap();
    assert_eq!(
        l,
        Listing {
            ids: vec![ID.to_string()],
            next: None
        }
    );

    let (s, _, _) = call(&app, Method::DELETE, &format!("/v1/nanny/{ID}"), w, vec![]).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(store.ids().is_empty());
    // Deleting again is fine.
    let (s, _, _) = call(&app, Method::DELETE, &format!("/v1/nanny/{ID}"), w, vec![]).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn listing_pages_past_a_thousand() {
    let (app, store) = app();
    for i in 0..(PAGE + 5) {
        let id = format!("{i:032x}");
        store
            .put(Space::Owner, &id, Bytes::from_static(b"x"))
            .await
            .unwrap();
    }
    let w = Some("[writer]");
    let (_, got, _) = call(&app, Method::GET, "/v1/owner", w, vec![]).await;
    let first: Listing = serde_json::from_slice(&got).unwrap();
    assert_eq!(first.ids.len(), PAGE);
    let next = first.next.unwrap();
    assert_eq!(next, format!("{:032x}", PAGE - 1));
    let (_, got, _) = call(
        &app,
        Method::GET,
        &format!("/v1/owner?after={next}"),
        w,
        vec![],
    )
    .await;
    let second: Listing = serde_json::from_slice(&got).unwrap();
    assert_eq!(second.ids.len(), 5);
    assert_eq!(second.next, None);
    let (s, _, _) = call(&app, Method::GET, "/v1/owner?after=nothex", w, vec![]).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn bad_requests() {
    let (app, store) = app();
    let w = Some("[writer]");
    let cases = [
        (
            Method::PUT,
            "/v1/owner/ABC".to_string(),
            envelope(40),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::GET,
            "/v1/owner/0123".to_string(),
            vec![],
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            format!("/v1/other/{ID}"),
            envelope(40),
            StatusCode::NOT_FOUND,
        ),
        (
            Method::GET,
            "/v1/other".to_string(),
            vec![],
            StatusCode::NOT_FOUND,
        ),
        (
            Method::PUT,
            format!("/v1/owner/{ID}"),
            b"plain text, not sealed at all....".to_vec(),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            format!("/v1/owner/{ID}"),
            b"NPE1short".to_vec(),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            format!("/v1/owner/{ID}"),
            envelope(MAX_BODY + 1),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            Method::GET,
            "/somewhere".to_string(),
            vec![],
            StatusCode::NOT_FOUND,
        ),
        (
            Method::POST,
            format!("/v1/owner/{ID}"),
            envelope(40),
            StatusCode::METHOD_NOT_ALLOWED,
        ),
    ];
    for (method, path, body, want) in cases {
        let (got, _, _) = call(&app, method.clone(), &path, w, body).await;
        assert_eq!(got, want, "{method} {path}");
    }
    assert!(store.ids().is_empty());
    // The largest allowed body is accepted.
    let (got, _, _) = call(
        &app,
        Method::PUT,
        &format!("/v1/owner/{ID}"),
        w,
        envelope(MAX_BODY),
    )
    .await;
    assert_eq!(got, StatusCode::NO_CONTENT);
}
