//! Chart-adjacent endpoints: per-chart standalone HTML export and saved SQL views.

use crate::api::{json_err, json_ok, run_op, run_read_op};
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kalq_cli::ops::{self, ChartArgs, FieldKindsArgs, ProbeArgs, ViewArgs};
use serde_json::{json, Value};

/// The same layout polish the Studio applies on screen (`web/js/chart-fix.js`), embedded into exported HTML.
/// A tiny shim wraps `echarts.init` as soon as the library is defined, so every chart in the page (single
/// chart or dashboard) gets title/legend/axis-title spacing without depending on the generated markup.
pub fn polish_export_html(html: String) -> String {
    const SRC: &str = include_str!("../web/js/chart-fix.js");
    let src = SRC.replace("export function", "function");
    let shim = format!(
        r#"<script>
(function() {{
{src}
var real, patched = false;
function wrap(e) {{
  if (patched || !e || typeof e.init !== "function") return;
  patched = true;
  var init = e.init;
  e.init = function() {{
    var inst = init.apply(this, arguments);
    var set = inst.setOption;
    inst.setOption = function(o, a, b) {{
      try {{ o = polishOption(o, {{}}); }} catch (err) {{}}
      return set.call(this, o, a, b);
    }};
    return inst;
  }};
}}
Object.defineProperty(window, "echarts", {{
  configurable: true,
  get: function() {{ wrap(real); return real; }},
  set: function(v) {{ real = v; }}
}});
}})();
</script>
"#
    );
    match html.find("<head>") {
        Some(i) => {
            let at = i + "<head>".len();
            let mut out = String::with_capacity(html.len() + shim.len() + 1);
            out.push_str(&html[..at]);
            out.push('\n');
            out.push_str(&shim);
            out.push_str(&html[at..]);
            out
        }
        None => html,
    }
}

fn html_attachment(name: &str, html: String) -> Response {
    let html = polish_export_html(html);
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe}.html\""),
            ),
        ],
        html,
    )
        .into_response()
}

/// POST /api/chart/html: standalone interactive HTML for an unsaved spec.
pub async fn chart_html(
    State(state): State<AppState>,
    Json(mut args): Json<ChartArgs>,
) -> Response {
    args.out = None;
    args.spec_file = None;
    args.save = None;
    args.validate_sql = true;
    args.inline = true;
    let name = args
        .spec
        .as_ref()
        .and_then(|s| s.get("title"))
        .and_then(|t| t.as_str())
        .unwrap_or("chart")
        .to_string();
    match run_op(state, move |ctx| ops::chart(ctx, &args)).await {
        Ok(out) => html_attachment(&name, out.html.unwrap_or_default()),
        Err(e) => json_err(e),
    }
}

/// GET /api/charts/{name}/html: standalone interactive HTML for a saved chart.
pub async fn chart_saved_html(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let n = name.clone();
    match run_op(state, move |ctx| ops::chart_saved_html(ctx, &n)).await {
        Ok(html) => html_attachment(&name, html),
        Err(e) => json_err(e),
    }
}

pub async fn views_list(State(state): State<AppState>) -> Response {
    match run_op(state, |ctx| Ok(ops::view_list(ctx))).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn view_save(State(state): State<AppState>, Json(args): Json<ViewArgs>) -> Response {
    match run_op(state, move |ctx| ops::view_save(ctx, &args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn view_remove(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| ops::view_remove(ctx, &name)).await {
        Ok(()) => json_ok(&serde_json::json!({ "removed": true })),
        Err(e) => json_err(e),
    }
}

/// POST /api/chart/probe: whole-number / distinct-count stats for one field.
pub async fn chart_probe(State(state): State<AppState>, Json(args): Json<ProbeArgs>) -> Response {
    match run_op(state, move |ctx| ops::probe_field(ctx, &args, true)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// POST /api/fields/kinds: `{table}` or `{sql}` -> `[{name, type, kind, role}]`.
pub async fn field_kinds(
    State(state): State<AppState>,
    Json(args): Json<FieldKindsArgs>,
) -> Response {
    match run_read_op(state, move |ctx| ops::field_kinds(ctx, &args, true)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// GET /api/visuals: built-in visual types first, then the project's `visuals/*.json`.
pub async fn visuals_list(State(state): State<AppState>) -> Response {
    match run_read_op(state, ops::visual_list).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// GET /api/visuals/{name}
pub async fn visual_get(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_read_op(state, move |ctx| ops::visual_get(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// PUT /api/visuals/{name}: body is the definition; 409 for built-in names.
pub async fn visual_put(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    match run_op(state, move |ctx| ops::visual_put(ctx, &name, &body)).await {
        Ok(name) => json_ok(&json!({"ok": true, "name": name})),
        Err(e) => json_err(e),
    }
}

/// DELETE /api/visuals/{name}: 404 for missing or built-in names.
pub async fn visual_delete(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| ops::visual_delete(ctx, &name)).await {
        Ok(()) => json_ok(&json!({"ok": true, "removed": true})),
        Err(e) => json_err(e),
    }
}
