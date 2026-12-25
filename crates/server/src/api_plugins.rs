//! Plugin uploads are staged privately, reviewed before installation, and never use client paths.
use crate::{
    api::{json_err, json_ok, run_op},
    AppState,
};
use axum::{
    extract::{Multipart, Path, State},
    response::Response,
    Json,
};
use kalq_cli::{ops, OpError};
use serde::Deserialize;
use serde_json::{json, Value};

fn upload_error(mut error: OpError) -> Response {
    if matches!(error.code.as_str(), "plugin" | "io" | "exists") {
        error.code = "invalid".into();
    }
    json_err(error)
}

pub async fn list(State(state): State<AppState>) -> Response {
    match run_op(state, |ctx| ops::plugin_list(ctx)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn upload(State(state): State<AppState>, mut multipart: Multipart) -> Response {
    let staged = match tempfile::tempdir() {
        Ok(v) => v,
        Err(e) => return json_err(e.into()),
    };
    let mut consent = false;
    let mut review = false;
    let mut seen = std::collections::HashSet::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(f)) => f,
            Ok(None) => break,
            Err(e) => return json_err(OpError::invalid(format!("invalid plugin upload: {e}"))),
        };
        let key = field.name().unwrap_or("").to_owned();
        if key == "consent" || key == "review" {
            let value = field.text().await.unwrap_or_default() == "true";
            if key == "consent" {
                consent = value;
            } else {
                review = value;
            }
            continue;
        }
        let name = field
            .file_name()
            .unwrap_or("")
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("")
            .to_owned();
        if !matches!(name.as_str(), "plugin.toml" | "plugin.wasm" | "plugin.wat")
            || !seen.insert(name.clone())
        {
            return json_err(OpError::invalid("Upload one plugin.toml and one plugin.wasm or plugin.wat; unexpected or duplicate file"));
        }
        let bytes = match field.bytes().await {
            Ok(b) => b,
            Err(e) => return json_err(OpError::invalid(e.to_string())),
        };
        if let Err(e) = std::fs::write(staged.path().join(name), bytes) {
            return json_err(e.into());
        }
    }
    let res = run_op(state, move |ctx| {
        if review {
            return ops::plugin_review(staged.path())
                .and_then(|v| serde_json::to_value(v).map_err(Into::into));
        }
        if !consent {
            return Err(OpError::invalid(
                "Explicit permission consent is required before Install",
            ));
        }
        ops::plugin_install(ctx, staged.path())
            .and_then(|v| serde_json::to_value(v).map_err(Into::into))
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => upload_error(e),
    }
}

#[derive(Deserialize)]
pub struct Enabled {
    enabled: bool,
}
pub async fn enabled(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<Enabled>,
) -> Response {
    match run_op(state, move |ctx| {
        ops::plugin_set_enabled(ctx, &name, body.enabled)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}
pub async fn uninstall(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| ops::plugin_uninstall(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn help() -> Response {
    let v: Value = json!({"guide": include_str!("../../../docs/guide/plugins.md"), "abi": include_str!("../../plugins/ABI.md")});
    json_ok(&v)
}
