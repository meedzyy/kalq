//! kalq-server: local HTTP API and embedded web UI for Kalq Studio.
#![forbid(unsafe_code)]

pub mod api;
pub mod api_analysis;
pub mod api_charts;
pub mod api_clean;
pub mod api_dashboards;
pub mod api_formulas;
pub mod api_model;
pub mod api_plugins;
pub mod formula_adapter;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderValue, Request, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use kalq_cli::ops::Ctx;
use kalq_cli::{envelope_err, OpError};
use kalq_engine::InterruptHandle;
use rust_embed::Embed;
use std::sync::{Arc, RwLock};

#[derive(Embed)]
#[folder = "web/"]
pub(crate) struct WebAssets;

#[derive(Clone)]
pub struct AppState {
    pub ctx: Arc<RwLock<Ctx>>,
    pub interrupt: Arc<InterruptHandle>,
    pub token: String,
    /// Largest `/api/import` request body (bytes). Default [`DEFAULT_MAX_UPLOAD_BYTES`],
    /// or `KALQ_MAX_UPLOAD_BYTES` when set.
    pub max_upload_bytes: usize,
}

/// Default upload cap for `/api/import`: 2 GiB (other routes keep axum's 2 MB default).
pub const DEFAULT_MAX_UPLOAD_BYTES: usize = 2 << 30;

impl AppState {
    pub fn new(ctx: Ctx, token: String) -> Self {
        let interrupt = ctx.engine.interrupt_handle();
        let max_upload_bytes = std::env::var("KALQ_MAX_UPLOAD_BYTES")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|&n: &usize| n > 0)
            .unwrap_or(DEFAULT_MAX_UPLOAD_BYTES);
        Self {
            ctx: Arc::new(RwLock::new(ctx)),
            interrupt,
            token,
            max_upload_bytes,
        }
    }

    /// Override the `/api/import` body cap.
    pub fn with_max_upload_bytes(mut self, n: usize) -> Self {
        self.max_upload_bytes = n;
        self
    }
}

/// Generate a cryptographically random 32-byte hex session token.
pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("OS CSPRNG unavailable");
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn require_token(State(state): State<AppState>, req: Request<Body>, next: Next) -> Response {
    let provided = req
        .headers()
        .get("x-kalq-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !constant_time_eq(provided.as_bytes(), state.token.as_bytes()) {
        let body = serde_json::to_string(&envelope_err(&OpError::new(
            "unauthorized",
            "missing or invalid x-kalq-token header",
        )))
        .unwrap_or_else(|_| r#"{"ok":false,"error":{"code":"unauthorized"}}"#.into());
        return (
            StatusCode::UNAUTHORIZED,
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response();
    }
    next.run(req).await
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim();
    if let Some(rest) = h.strip_prefix("[::1]") {
        return rest.is_empty() || rest.starts_with(':');
    }
    let name = h.split(':').next().unwrap_or("");
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1"
}

const STUDIO_CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

async fn security_headers(req: Request<Body>, next: Next) -> Response {
    if let Some(host) = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
    {
        if !host.is_empty() && !is_loopback_host(host) {
            return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
        }
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(STUDIO_CSP),
    );
    res
}

async fn serve_echarts() -> Response {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        kalq_viz::ECHARTS_JS,
    )
        .into_response()
}

async fn serve_echarts_gl() -> Response {
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                "application/javascript; charset=utf-8",
            ),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        kalq_viz::ECHARTS_GL_JS,
    )
        .into_response()
}

async fn serve_static(uri: Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    let path = if raw.is_empty() { "index.html" } else { raw };
    if let Some(file) = WebAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_ref().to_string())],
            file.data.into_owned(),
        )
            .into_response();
    }
    if !path.contains('.') {
        if let Some(index) = WebAssets::get("index.html") {
            return (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8".to_string())],
                index.data.into_owned(),
            )
                .into_response();
        }
    }
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

/// Build the full Axum router with token-protected `/api/*` and embedded web UI.
pub fn build_router(state: AppState) -> Router {
    let api_routes = Router::new()
        .route("/plugins", get(api_plugins::list))
        .route("/plugins/install", post(api_plugins::upload))
        .route("/plugins/help", get(api_plugins::help))
        .route("/plugins/{name}", delete(api_plugins::uninstall))
        .route("/plugins/{name}/enabled", post(api_plugins::enabled))
        .route("/clean/profile", post(api_clean::profile_post))
        .route("/clean/profile/{table}", get(api_clean::profile_get))
        .route("/clean/suggest", post(api_clean::suggest_post))
        .route("/clean/suggest/{table}", get(api_clean::suggest_get))
        .route("/clean/preview", post(api_clean::preview))
        .route("/queries", get(api_clean::list))
        .route("/queries/summary", get(api_clean::summaries))
        .route(
            "/queries/{name}",
            get(api_clean::get)
                .put(api_clean::put)
                .delete(api_clean::remove),
        )
        .route("/dashboards", get(api_dashboards::list))
        .route(
            "/dashboards/{name}",
            get(api_dashboards::get)
                .put(api_dashboards::put)
                .delete(api_dashboards::remove),
        )
        .route("/dashboards/{name}/export", get(api_dashboards::export))
        .route("/dashboards/{name}/render", post(api_dashboards::render))
        .route("/dashboards/{name}/params", get(api_dashboards::params))
        .route(
            "/dashboards/{name}/filter-values/{filter_id}",
            get(api_dashboards::filter_values),
        )
        .route("/model", get(api_model::get))
        .route("/model/suggest", get(api_model::suggest))
        .route("/model/health", get(api_model::health))
        .route("/model/explain", get(api_model::explain))
        .route("/model/layout", axum::routing::put(api_model::layout_put))
        .route(
            "/measures",
            get(api_model::measures_list).post(api_model::measures_upsert),
        )
        .route("/measures/{name}", delete(api_model::measures_delete))
        .route("/measures/{name}/eval", post(api_model::measures_eval))
        .route("/model/relationships", post(api_model::rel_add))
        .route(
            "/model/relationships/{id}",
            axum::routing::patch(api_model::rel_patch).delete(api_model::rel_delete),
        )
        .route("/project", get(api::project_info))
        .route("/tables", get(api::tables).post(api_formulas::create_table))
        .route("/tables/preview", post(api_formulas::preview_table))
        .route(
            "/tables/{name}/calc",
            get(api_formulas::calc_list)
                .post(api_formulas::calc_add)
                .put(api_formulas::calc_order),
        )
        .route(
            "/tables/{name}/calc/{col}",
            axum::routing::patch(api_formulas::calc_patch).delete(api_formulas::calc_delete),
        )
        .route("/formula/validate", post(api_formulas::validate))
        .route("/formula/complete", post(api_formulas::complete))
        .route("/formula/intent", post(api_formulas::intent))
        .route("/formula/explain", post(api_formulas::explain))
        .route("/tables/{name}/describe", get(api::describe))
        .route(
            "/tables/{name}/rows",
            post(api::rows_post).get(api::rows_get),
        )
        .route(
            "/tables/{name}/formats",
            get(api::formats_get).post(api::formats_set),
        )
        .route("/query", post(api::query))
        .route("/eval", post(api::eval))
        .route("/formulas", get(api_formulas::catalog))
        .route("/saved-formulas", get(api::formula_list))
        .route("/formulas/{name}", delete(api::formula_remove))
        .route(
            "/import",
            // Uploads stream to disk: they get their own (large but finite) body limit
            // instead of the default 2 MB.
            post(api::import_upload)
                .layer(axum::extract::DefaultBodyLimit::max(state.max_upload_bytes)),
        )
        .route("/chart", post(api::chart_option))
        .route("/charts", get(api::chart_list))
        .route("/charts/{name}/html", get(api_charts::chart_saved_html))
        .route("/chart/html", post(api_charts::chart_html))
        .route("/chart/probe", post(api_charts::chart_probe))
        .route("/fields/kinds", post(api_charts::field_kinds))
        .route("/visuals", get(api_charts::visuals_list))
        .route(
            "/visuals/{name}",
            get(api_charts::visual_get)
                .put(api_charts::visual_put)
                .delete(api_charts::visual_delete),
        )
        .route(
            "/views",
            get(api_charts::views_list).post(api_charts::view_save),
        )
        .route("/views/{name}", delete(api_charts::view_remove))
        .route(
            "/charts/{name}",
            get(api::chart_saved)
                .delete(api::chart_delete)
                .put(api::chart_restore),
        )
        .route("/sample", post(api::sample_load))
        .route("/dashboard/html", get(api::dashboard_html))
        .route("/export", post(api::export_download))
        .route("/bundle", get(api::bundle_download).post(api::bundle_post))
        .route("/analyze", post(api::analyze))
        .nest("/analysis", api_analysis::router())
        .route("/cancel", post(api::cancel))
        .route("/run", post(api::run))
        .route("/kernels", get(api::kernels))
        .route_layer(middleware::from_fn_with_state(state.clone(), require_token));

    Router::new()
        .nest("/api", api_routes)
        .route("/vendor/echarts.min.js", get(serve_echarts))
        .route("/vendor/echarts-gl.min.js", get(serve_echarts_gl))
        .route("/", get(serve_static))
        .route("/{*path}", get(serve_static))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

/// Start an in-process desktop server on loopback. Port zero selects a free port.
/// The caller must keep the Tokio runtime alive and abort the returned task on exit.
/// Desktop responses restrict content to the local origin via `build_router`'s security headers.
pub async fn start(
    project_dir: &std::path::Path,
    port: u16,
) -> Result<
    (std::net::SocketAddr, String, tokio::task::JoinHandle<()>),
    Box<dyn std::error::Error + Send + Sync>,
> {
    let (addr, token, task, _) = start_shared(project_dir, port).await?;
    Ok((addr, token, task))
}

/// Like [`start`], and also hands out the project the server works on. A program that changes the
/// project itself must do it there: a second copy would undo what the page saves, and the reverse.
#[allow(clippy::type_complexity)]
pub async fn start_shared(
    project_dir: &std::path::Path,
    port: u16,
) -> Result<
    (
        std::net::SocketAddr,
        String,
        tokio::task::JoinHandle<()>,
        Arc<RwLock<Ctx>>,
    ),
    Box<dyn std::error::Error + Send + Sync>,
> {
    let ctx = Ctx::open(project_dir, &kalq_engine::EngineConfig::default(), false)?;
    let token = generate_token();
    let state = AppState::new(ctx, token.clone());
    let shared = state.ctx.clone();
    let app = build_router(state);
    let listener =
        tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let addr = listener.local_addr()?;
    let task = tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            eprintln!("desktop server error: {error}");
        }
    });
    Ok((addr, token, task, shared))
}

/// Source errors exposed to desktop callers without a separate core dependency.
pub use kalq_core::{Error as SourceError, Project as SourceProject};

#[cfg(test)]
mod desktop_start_tests {
    #[tokio::test]
    #[ignore = "needs loopback bind"]
    async fn starts_on_loopback_with_unique_token_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        kalq_cli::ops::init(dir.path(), Some("desktop test")).unwrap();
        let (addr, token, task) = super::start(dir.path(), 0).await.unwrap();
        assert!(addr.ip().is_loopback());
        assert_ne!(addr.port(), 0);
        assert_eq!(token.len(), 64);
        assert_ne!(token, super::generate_token());
        assert!(tokio::net::TcpStream::connect(addr).await.is_ok());
        let response = tokio::task::spawn_blocking(move || {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            stream
                .write_all(
                    b"GET /api/tables HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        })
        .await
        .unwrap();
        assert!(response.starts_with("HTTP/1.1 401"));
        assert!(response.contains("content-security-policy: default-src 'self'"));
        task.abort();
        let _ = task.await;
        assert!(tokio::net::TcpStream::connect(addr).await.is_err());
    }
}
