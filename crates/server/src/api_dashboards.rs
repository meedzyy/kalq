//! Dashboard HTTP shapes backed by the shared CLI operations.
use crate::api::{json_err, json_ok, run_op, run_read_op};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kalq_cli::ops::dashboards as ops;
use kalq_cli::{OpError, Result};
use kalq_core::Dashboard;
use serde_json::{json, Value};

fn document(ctx: &kalq_cli::ops::Ctx, name: &str) -> Result<Value> {
    let d = ops::get(ctx, name)?;
    Ok(json!({"name":name,"yaml":d.to_yaml()?,"dashboard":d}))
}

pub async fn list(State(state): State<AppState>) -> Response {
    match run_op(state, |ctx| {
        Ok(ops::list(ctx)?
            .into_iter()
            .map(|d| {
                let tiles: usize = d.pages.iter().map(|p| p.tiles.len()).sum();
                json!({"name":d.name,"title":d.title,"pages":d.pages.len(),"tiles":tiles})
            })
            .collect::<Vec<_>>())
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn get(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| document(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn put(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    match run_op(state, move |ctx| {
        let yaml = match body.get("yaml").and_then(Value::as_str) {
            Some(yaml) => yaml.to_owned(),
            None => serde_yaml::to_string(
                body.get("dashboard")
                    .ok_or_else(|| OpError::invalid("body needs yaml or dashboard"))?,
            )?,
        };
        let d = Dashboard::from_yaml(&yaml).map_err(|e| OpError::invalid(e.to_string()))?;
        ops::put(ctx, &name, &d)?;
        document(ctx, &name)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn remove(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| {
        let d = ops::get(ctx, &name)?;
        ops::delete(ctx, &name)?;
        Ok(json!({"name":name,"yaml":d.to_yaml()?}))
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn render(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    match run_read_op(state, move |ctx| {
        let request = serde_json::from_value(body).map_err(|e| OpError::invalid(e.to_string()))?;
        ops::render(ctx, &name, &request)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn filter_values(
    State(state): State<AppState>,
    Path((name, filter_id)): Path<(String, String)>,
) -> Response {
    match run_read_op(state, move |ctx| {
        let mut values = serde_json::to_value(ops::filter_values(ctx, &name, &filter_id)?)?;
        // Studio's numeric range controls consume floating-point bounds.
        for key in ["min", "max"] {
            if let Some(n) = values.get(key).and_then(Value::as_f64) {
                values[key] = json!(n);
            }
        }
        Ok(values)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn params(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_read_op(state, move |ctx| ops::params(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// Studio's offline renderer and stylesheets, read from the embedded web assets at export time.
fn offline_assets() -> ops::OfflineAssets {
    let text = |path: &str| {
        crate::WebAssets::get(path).map(|f| String::from_utf8_lossy(&f.data).into_owned())
    };
    ops::OfflineAssets {
        renderer_js: text("js/dash-offline.js"),
        css: ["styles.css", "dashboards.css"]
            .into_iter()
            .filter_map(text)
            .collect(),
    }
}

pub async fn export(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let filename = format!("attachment; filename=\"{name}.html\"");
    let assets = offline_assets();
    match run_read_op(state, move |ctx| ops::export_with(ctx, &name, &assets)).await {
        Ok(html) => (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
                (header::CONTENT_DISPOSITION, filename),
            ],
            html,
        )
            .into_response(),
        Err(e) => json_err(e),
    }
}
