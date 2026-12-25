//! Engine-only analytics endpoints; no web assets or UI behavior.
use crate::{
    api::{json_err, json_ok, run_op},
    AppState,
};
use axum::{
    extract::{Path, State},
    response::Response,
    routing::post,
    Json, Router,
};
use kalq_cli::{
    ops::analysis::{execute, AnalysisRequest},
    OpError,
};
use serde_json::Value;
/// POST /api/analysis/{operation}; body is the operation's parameters (without `op`).
pub fn router() -> Router<AppState> {
    Router::new().route("/{operation}", post(analyze))
}
async fn analyze(
    State(state): State<AppState>,
    Path(operation): Path<String>,
    Json(mut body): Json<Value>,
) -> Response {
    let Some(fields) = body.as_object_mut() else {
        return json_err(OpError::usage("expected JSON object"));
    };
    if fields
        .get("op")
        .is_some_and(|v| v != &Value::String(operation.clone()))
    {
        return json_err(OpError::usage("op does not match endpoint"));
    }
    fields.insert("op".into(), Value::String(operation));
    let spec = match serde_json::from_value::<AnalysisRequest>(body) {
        Ok(v) => v,
        Err(e) => return json_err(OpError::usage(e.to_string())),
    };
    match run_op(state, move |ctx| execute(ctx, &spec)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;
    #[tokio::test]
    async fn goal_seek_endpoint_and_contract() {
        let d = tempfile::tempdir().unwrap();
        kalq_cli::ops::init(d.path(), Some("a")).unwrap();
        let ctx = kalq_cli::ops::Ctx::open(d.path(), &Default::default(), false).unwrap();
        let app = crate::build_router(AppState::new(ctx, "test".into()));
        let r = app
            .oneshot(
                Request::post("/api/analysis/goal_seek")
                    .header("x-kalq-token", "test")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"formula":"x^2","variable":"x","target":25,"lower":0,"upper":10}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(r.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["ok"], true);
        assert!(v["data"]["result_table"]["name"].is_string());
        assert!(v["data"]["viz_spec"].is_object());
    }
}
