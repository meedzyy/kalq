use crate::api::{json_err, json_ok, run_op, run_read_op};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::Json;
use kalq_cli::ops::{measures as ms, model as ad};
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

pub async fn get(State(state): State<AppState>) -> Response {
    respond_read!(state, ad::model)
}

pub async fn suggest(State(state): State<AppState>) -> Response {
    respond_read!(state, ad::relationships_suggest)
}

pub async fn health(State(state): State<AppState>) -> Response {
    respond_read!(state, ad::health)
}

#[derive(Debug, Deserialize)]
pub struct ExplainQuery {
    pub from: String,
    pub to: String,
}

pub async fn explain(State(state): State<AppState>, Query(q): Query<ExplainQuery>) -> Response {
    respond_read!(state, move |ctx| ad::explain_path(ctx, &q.from, &q.to))
}

pub async fn measures_list(State(state): State<AppState>) -> Response {
    respond_read!(state, |ctx| Ok(serde_json::to_value(ms::measure_list(
        ctx
    ))?))
}

pub async fn measures_upsert(
    State(state): State<AppState>,
    Json(def): Json<kalq_core::MeasureDef>,
) -> Response {
    respond!(state, move |ctx| ms::measure_upsert(ctx, def))
}

pub async fn measures_delete(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    respond!(state, move |ctx| ms::measure_delete(ctx, &name))
}

#[derive(Debug, Default, Deserialize)]
pub struct MeasureEvalBody {
    #[serde(default)]
    pub filter: Option<String>,
}

pub async fn measures_eval(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<MeasureEvalBody>,
) -> Response {
    respond_read!(state, move |ctx| ms::measure_eval(
        ctx,
        &name,
        body.filter.as_deref()
    ))
}

pub async fn rel_add(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    respond!(state, move |ctx| ad::relationship_add(ctx, &body))
}

pub async fn rel_patch(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    respond!(state, move |ctx| ad::relationship_update(ctx, &id, &body))
}

pub async fn rel_delete(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    respond!(state, move |ctx| ad::relationship_delete(ctx, &id))
}

pub async fn layout_put(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    // Accept either `{"layout": {...}}` or the bare map.
    let m = body.get("layout").cloned().unwrap_or(body);
    respond!(state, move |ctx| ad::layout_save(ctx, &m))
}
