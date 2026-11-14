mod htmx;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use nanny_payroll::{PayRequest, Rates, calculate};
use serde::Serialize;

const INDEX_HTML: &str = include_str!("../static/index.html");
const HTMX_HTML: &str = include_str!("../static/htmx.html");
// Vendored (htmx 2.0.4, 0BSD; see static/htmx.LICENSE) so the demo works offline.
const HTMX_JS: &str = include_str!("../static/htmx.min.js");

/// Env var naming a JSON rates file (partial; omitted fields keep the 2026 defaults).
const RATES_ENV: &str = "NANNY_PAYROLL_RATES";

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

/// Same path as the CLI: PayRequest -> PayrollInput -> calculate().
/// A request without `rates` uses the server's configured rates.
async fn calc(State(rates): State<Arc<Rates>>, Json(mut request): Json<PayRequest>) -> Response {
    request.rates.get_or_insert_with(|| (*rates).clone());
    match request.into_input() {
        Ok(input) => Json(calculate(&input)).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(ErrorBody { error: e.to_string() }),
        )
            .into_response(),
    }
}

async fn get_rates(State(rates): State<Arc<Rates>>) -> Json<Rates> {
    Json((*rates).clone())
}

fn app(rates: Rates) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route("/api/calc", post(calc))
        .route("/api/rates", get(get_rates))
        .route("/htmx", get(|| async { Html(HTMX_HTML) }))
        .route("/htmx/calc", post(htmx::calc))
        .route(
            "/static/htmx.min.js",
            get(|| async { ([(header::CONTENT_TYPE, "text/javascript")], HTMX_JS) }),
        )
        .with_state(Arc::new(rates))
}

fn load_rates() -> Result<Rates, String> {
    let Ok(path) = std::env::var(RATES_ENV) else {
        return Ok(Rates::default());
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let rates: Rates = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    rates.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(rates)
}

#[tokio::main]
async fn main() {
    let rates = load_rates().unwrap_or_else(|e| {
        eprintln!("Error: {e}");
        std::process::exit(1);
    });
    // Loopback only: this has no auth and handles payroll data.
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".into());
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .unwrap_or_else(|e| panic!("cannot bind {addr}: {e}"));
    println!("nanny_payroll_server listening on http://{addr}");
    axum::serve(listener, app(rates)).await.expect("server error");
}
