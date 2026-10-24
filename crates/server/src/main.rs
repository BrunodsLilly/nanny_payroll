mod htmx;

use axum::{
    Json, Router,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use nanny_payroll::{PayRequest, calculate};
use serde::Serialize;

const INDEX_HTML: &str = include_str!("../static/index.html");
const HTMX_HTML: &str = include_str!("../static/htmx.html");
// Vendored (htmx 2.0.4, 0BSD; see static/htmx.LICENSE) so the demo works offline.
const HTMX_JS: &str = include_str!("../static/htmx.min.js");

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

/// Same path as the CLI: PayRequest -> PayrollInput -> calculate().
async fn calc(Json(request): Json<PayRequest>) -> Response {
    match request.into_input() {
        Ok(input) => Json(calculate(&input)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody { error: e.to_string() }),
        )
            .into_response(),
    }
}

fn app() -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/api/calc", post(calc))
        .route("/htmx", get(|| async { Html(HTMX_HTML) }))
        .route("/htmx/calc", post(htmx::calc))
        .route(
            "/static/htmx.min.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], HTMX_JS) }),
        )
}

#[tokio::main]
async fn main() {
    // Loopback only: this has no auth and handles payroll data.
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".into());
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    println!("nanny_payroll_server listening on http://{addr}");
    axum::serve(listener, app()).await.expect("server error");
}
