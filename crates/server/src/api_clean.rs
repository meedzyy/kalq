//! Clean (data cleansing) endpoints delegating directly to `kalq_cli::ops::cleanse`.
//!
//! - `GET  /api/clean/profile/{table}[?column=X]`, `GET /api/clean/suggest/{table}`
//! - `POST /api/clean/profile`, `/suggest`, `/preview` with `{source, steps, upto?, limit?}`
//! - `GET /api/queries`, `GET|PUT|DELETE /api/queries/{name}`

use crate::api::{json_err, json_ok, run_op, run_read_op};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use kalq_cli::ops::cleanse as ad;
use serde::Deserialize;
use serde_json::Value;

macro_rules! respond {
    ($state:expr, $f:expr) => {
        match run_op($state, $f).await {
            Ok(v) => json_ok(&v),
            Err(e) => json_err(e),
        }
    };
}

macro_rules! respond_read {
    ($state:expr, $f:expr) => {
        match run_read_op($state, $f).await {
            Ok(v) => json_ok(&v),
            Err(e) => json_err(e),
        }
    };
}

#[derive(Debug, Default, Deserialize)]
pub struct ProfileQuery {
    pub column: Option<String>,
    pub sample: Option<usize>,
}

pub async fn profile_get(
    State(state): State<AppState>,
    Path(table): Path<String>,
    Query(q): Query<ProfileQuery>,
) -> Response {
    respond_read!(state, move |ctx| match &q.column {
        Some(c) => {
            let base = ctx.source_sql(Some(&table), None)?;
            ad::profile_column(ctx, &base, c)
        }
        None => ad::profile(ctx, &table, q.sample),
    })
}

pub async fn suggest_get(State(state): State<AppState>, Path(table): Path<String>) -> Response {
    respond_read!(state, move |ctx| ad::suggest_steps(ctx, &table))
}

#[derive(Debug, Deserialize)]
pub struct StepsBody {
    #[serde(flatten)]
    pub query: Value,
    #[serde(default)]
    pub upto: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub column: Option<String>,
    /// Also count (exactly) the rows the selected step changes.
    #[serde(default)]
    pub affected: bool,
}

pub async fn profile_post(State(state): State<AppState>, Json(b): Json<StepsBody>) -> Response {
    respond!(state, move |ctx| match &b.column {
        Some(c) => {
            let (source, steps) = (
                b.query["source"].as_str().unwrap_or("").to_string(),
                b.query["steps"].as_array().cloned().unwrap_or_default(),
            );
            let comp = ad::query_compile(ctx, &source, &steps, None)?;
            let n = comp.steps.len() as i64;
            let eff = b
                .upto
                .unwrap_or(n - 1)
                .clamp(-1, n - 1)
                .min(comp.last_good());
            ad::profile_column(ctx, &comp.select_sql(eff), c)
        }
        None => ad::query_profile(ctx, &b.query, b.upto),
    })
}

pub async fn suggest_post(State(state): State<AppState>, Json(b): Json<StepsBody>) -> Response {
    respond!(state, move |ctx| ad::query_suggest(ctx, &b.query, b.upto))
}

pub async fn preview(State(state): State<AppState>, Json(b): Json<StepsBody>) -> Response {
    respond!(state, move |ctx| ad::query_preview(
        ctx,
        &b.query,
        b.upto,
        b.limit.unwrap_or(1000),
        b.affected
    ))
}

pub async fn list(State(state): State<AppState>) -> Response {
    respond_read!(state, |ctx| ad::query_list(ctx).map(Value::Array))
}

pub async fn summaries(State(state): State<AppState>) -> Response {
    respond_read!(state, ad::query_summaries)
}

pub async fn get(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    respond_read!(state, move |ctx| ad::query_get(ctx, &name))
}

pub async fn put(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    respond!(state, move |ctx| ad::query_save(ctx, &name, &body))
}

pub async fn remove(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    respond!(state, move |ctx| ad::query_delete(ctx, &name))
}
