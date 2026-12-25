//! JSON and binary HTTP handlers delegating to `kalq_cli::ops` on `spawn_blocking`.

use crate::AppState;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kalq_cli::ops::{
    self, AnalyzeSpec, ChartArgs, EvalArgs, ImportArgs, QueryArgs, RowFilter, RowsArgs,
};
use kalq_cli::{envelope_err, envelope_ok, OpError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

fn err_status(e: &OpError) -> StatusCode {
    match e.code.as_str() {
        "not_found" => StatusCode::NOT_FOUND,
        "conflict" => StatusCode::CONFLICT,
        "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        "read_only" | "forbidden" => StatusCode::FORBIDDEN,
        // A bundle that would read files outside the project: the client may offer the copy.
        "outside_sources" => StatusCode::CONFLICT,
        "unauthorized" => StatusCode::UNAUTHORIZED,
        "usage" | "invalid" | "invalid_sql" | "formula" | "analysis" | "kernel_error" => {
            StatusCode::BAD_REQUEST
        }
        "unavailable" => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub(crate) fn json_ok<T: Serialize>(data: &T) -> Response {
    match serde_json::to_value(data) {
        Ok(v) => (StatusCode::OK, Json(envelope_ok(&v))).into_response(),
        Err(e) => json_err(OpError::from(e)),
    }
}

pub(crate) fn json_err(e: OpError) -> Response {
    (err_status(&e), Json(envelope_err(&e))).into_response()
}

pub(crate) async fn run_op<T, F>(state: AppState, f: F) -> std::result::Result<T, OpError>
where
    T: Send + 'static,
    F: FnOnce(&mut ops::Ctx) -> kalq_cli::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let mut ctx = state
            .ctx
            .write()
            .map_err(|_| OpError::new("internal", "engine lock poisoned"))?;
        f(&mut ctx)
    })
    .await
    .map_err(|e| OpError::new("internal", format!("worker task failed: {e}")))?
}

pub(crate) async fn run_read_op<T, F>(state: AppState, f: F) -> std::result::Result<T, OpError>
where
    T: Send + 'static,
    F: FnOnce(&ops::Ctx) -> kalq_cli::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let ctx = state
            .ctx
            .read()
            .map_err(|_| OpError::new("internal", "engine lock poisoned"))?;
        f(&ctx)
    })
    .await
    .map_err(|e| OpError::new("internal", format!("worker task failed: {e}")))?
}

/// Interrupt any currently executing DuckDB query without waiting for the `Ctx` lock.
pub async fn cancel(State(state): State<AppState>) -> Response {
    state.interrupt.interrupt();
    json_ok(&json!({"cancelled": true}))
}

// ---------------------------------------------------------------- project / tables / describe

pub async fn project_info(State(state): State<AppState>) -> Response {
    let res = run_read_op(state, |ctx| {
        Ok(json!({
            "name": ctx.project.name,
            "dir": ctx.project.dir.display().to_string(),
            "read_only": ctx.read_only,
            "warnings": ctx.warnings,
            "table_count": ctx.project.tables.len(),
            "formula_count": ctx.project.formulas.len(),
            "chart_count": ctx.project.charts.len(),
            "formulas": ops::formula_list(ctx),
        }))
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn tables(State(state): State<AppState>) -> Response {
    match run_read_op(state, ops::tables).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn describe(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_read_op(state, move |ctx| ops::describe(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- rows (paged / sorted / filtered)

#[derive(Debug, Default, Deserialize)]
pub struct RowsBody {
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub sort_col: Option<String>,
    #[serde(default)]
    pub sort_dir: Option<String>,
    #[serde(default)]
    pub filters: Vec<RowFilter>,
    /// Excel-style quick-filter criteria (`>10`, `10..20`, `North|South`, `No*`), see api_formulas.
    #[serde(default)]
    pub criteria: Vec<crate::api_formulas::Criterion>,
}

pub async fn rows_post(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<RowsBody>,
) -> Response {
    let args = RowsArgs {
        table: name,
        offset: body.offset,
        limit: body.limit,
        sort_col: body.sort_col,
        sort_dir: body.sort_dir,
        filters: body.filters,
    };
    let criteria = body.criteria;
    match run_op(state, move |ctx| {
        crate::api_formulas::rows_with_criteria(ctx, args, &criteria)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct RowsQuery {
    pub offset: Option<u64>,
    pub limit: Option<usize>,
    pub sort_col: Option<String>,
    pub sort_dir: Option<String>,
    pub filter_col: Option<String>,
    pub filter_op: Option<String>,
    pub filter_val: Option<String>,
}

pub async fn rows_get(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<RowsQuery>,
) -> Response {
    let filters = match q.filter_col {
        Some(col) if !col.is_empty() => vec![RowFilter {
            column: col,
            op: q.filter_op.unwrap_or_else(|| "contains".into()),
            value: q.filter_val,
        }],
        _ => vec![],
    };
    let args = RowsArgs {
        table: name,
        offset: q.offset.unwrap_or(0),
        limit: q.limit,
        sort_col: q.sort_col,
        sort_dir: q.sort_dir,
        filters,
    };
    match run_op(state, move |ctx| ops::rows(ctx, &args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- query / eval / formulas

pub async fn query(State(state): State<AppState>, Json(args): Json<QueryArgs>) -> Response {
    // Disallow arbitrary server-side filesystem writes via QueryArgs::out from HTTP
    let safe_args = QueryArgs {
        sql: args.sql,
        limit: args.limit,
        out: None,
    };
    match run_op(state, move |ctx| ops::query(ctx, &safe_args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn eval(State(state): State<AppState>, Json(args): Json<EvalArgs>) -> Response {
    match run_op(state, move |ctx| ops::eval(ctx, &args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn formula_list(State(state): State<AppState>) -> Response {
    match run_op(state, |ctx| Ok(ops::formula_list(ctx))).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn formula_remove(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| ops::formula_remove(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- import (multipart upload)

/// Replace server-side paths in a user-facing message (longest first) with the original name.
fn scrub_paths(msg: &str, subs: &[(&str, &str)]) -> String {
    let mut out = msg.to_string();
    for (from, to) in subs {
        if from.is_empty() {
            continue;
        }
        out = out.replace(from, to);
        // macOS reports /private/var for /var and vice versa
        if let Some(rest) = from.strip_prefix("/private") {
            out = out.replace(rest, to);
        } else {
            out = out.replace(&format!("/private{from}"), to);
        }
    }
    out
}

fn sanitize_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("upload.csv");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = clean.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "upload.csv".into()
    } else {
        trimmed.into()
    }
}

/// Largest non-file multipart field (`name`, `format`, `namespace`).
const MAX_UPLOAD_FIELD_BYTES: usize = 64 * 1024;

/// Read a small text field, refusing more than [`MAX_UPLOAD_FIELD_BYTES`].
async fn small_field(
    field: &mut axum::extract::multipart::Field<'_>,
) -> std::result::Result<String, OpError> {
    let mut buf = Vec::new();
    while let Some(chunk) = field.chunk().await.map_err(multipart_error)? {
        if buf.len() + chunk.len() > MAX_UPLOAD_FIELD_BYTES {
            return Err(OpError::new(
                "too_large",
                format!("upload field exceeds {MAX_UPLOAD_FIELD_BYTES} bytes"),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).map_err(|_| OpError::invalid("upload field is not UTF-8"))
}

/// Multipart errors: the body limit becomes 413 (`too_large`), anything else 400.
fn multipart_error(e: axum::extract::multipart::MultipartError) -> OpError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        OpError::new("too_large", format!("upload too large: {e}"))
    } else {
        OpError::invalid(format!("upload read error: {e}"))
    }
}

/// Write one multipart field to `path` chunk by chunk, so memory use is independent of file size.
async fn stream_to_file(
    field: &mut axum::extract::multipart::Field<'_>,
    path: &std::path::Path,
) -> std::result::Result<(), OpError> {
    use tokio::io::AsyncWriteExt;
    let file = tokio::fs::File::create(path)
        .await
        .map_err(|e| OpError::new("io", format!("cannot stage upload: {e}")))?;
    let mut out = tokio::io::BufWriter::with_capacity(1 << 20, file);
    loop {
        match field.chunk().await {
            Ok(Some(chunk)) => out
                .write_all(&chunk)
                .await
                .map_err(|e| OpError::new("io", format!("upload write error: {e}")))?,
            Ok(None) => break,
            Err(e) => return Err(multipart_error(e)),
        }
    }
    out.flush()
        .await
        .map_err(|e| OpError::new("io", format!("upload write error: {e}")))
}

pub async fn import_upload(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    mut multipart: Multipart,
) -> Response {
    // A declared length over the cap is refused before anything is staged (the body limit
    // itself still applies to bodies without, or lying about, a Content-Length).
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > state.max_upload_bytes as u64) {
        return json_err(OpError::new(
            "too_large",
            format!(
                "upload too large: {} bytes declared, the limit is {}",
                declared.unwrap_or_default(),
                state.max_upload_bytes
            ),
        ));
    }
    // Refuse read-only projects before touching the disk or reading the body. Then stage the
    // upload under the project's own .cache (so the import's copy into data/ stays on one
    // volume), creating `.cache/uploads` only as plain folders: never through a link.
    let st = state.clone();
    let staging = tokio::task::spawn_blocking(move || {
        let c = st
            .ctx
            .read()
            .map_err(|_| OpError::new("internal", "engine lock poisoned"))?;
        c.ensure_writable("import")?;
        let root = ops::project_subdir(&c.project.dir, &[".cache", "uploads"])?;
        tempfile::Builder::new()
            .prefix("upload-")
            .tempdir_in(&root)
            .map_err(|e| OpError::new("io", format!("cannot stage upload: {e}")))
    })
    .await;
    let tmp_dir = match staging {
        Ok(Ok(d)) => d,
        Ok(Err(e)) => return json_err(e),
        Err(_) => return json_err(OpError::new("internal", "upload staging failed")),
    };
    let mut staged: Option<std::path::PathBuf> = None;
    let mut file_name: Option<String> = None;
    let mut table_name: Option<String> = None;
    let mut format: Option<String> = None;
    let mut namespace: Option<String> = None;
    let mut date_order: Option<String> = None;

    loop {
        match multipart.next_field().await {
            Ok(Some(mut field)) => {
                let field_name = field.name().unwrap_or("").to_string();
                if field_name == "file" {
                    if staged.is_some() {
                        return json_err(OpError::usage("upload one file per request"));
                    }
                    let fname = sanitize_filename(field.file_name().unwrap_or("upload.csv"));
                    let path = tmp_dir.path().join(&fname);
                    if let Err(e) = stream_to_file(&mut field, &path).await {
                        return json_err(e);
                    }
                    staged = Some(path);
                    file_name = Some(fname);
                } else {
                    let txt = match small_field(&mut field).await {
                        Ok(t) => t,
                        Err(e) => return json_err(e),
                    };
                    let t = txt.trim().to_string();
                    if !t.is_empty() {
                        match field_name.as_str() {
                            "name" => table_name = Some(t),
                            "format" => format = Some(t),
                            "namespace" => namespace = Some(t),
                            "date_order" => date_order = Some(t),
                            _ => {}
                        }
                    }
                }
            }
            Ok(None) => break,
            Err(e) => return json_err(multipart_error(e)),
        }
    }

    let Some(staged) = staged else {
        return json_err(OpError::usage("multipart field 'file' is required"));
    };
    let fname = file_name.unwrap_or_else(|| "upload.csv".into());

    let res = run_op(state, move |ctx| {
        ctx.ensure_writable("import")?;
        let args = ImportArgs {
            path: staged.display().to_string(),
            name: table_name,
            format,
            namespace,
            link: false,
            date_order,
        };
        let staged_str = staged.display().to_string();
        let dir_str = tmp_dir.path().display().to_string();
        let out = ops::import(ctx, &args).map_err(|mut e| {
            e.message = scrub_paths(&e.message, &[(&staged_str, &fname), (&dir_str, "")]);
            e
        });
        drop(tmp_dir); // remove the staged upload (the project keeps its own copy in data/)
        out
    })
    .await;

    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- charts / dashboard

pub async fn chart_option(
    State(state): State<AppState>,
    Json(mut args): Json<ChartArgs>,
) -> Response {
    // Disallow arbitrary file path writes/reads via HTTP
    args.out = None;
    args.spec_file = None;
    args.validate_sql = true;
    let spec_hint = args.spec.clone();
    match run_op(state, move |ctx| ops::chart_option(ctx, &args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(friendly_chart_error(e, spec_hint.as_ref())),
    }
}

/// Replace raw engine binder/type errors with a short, actionable message.
fn friendly_chart_error(e: OpError, spec: Option<&Value>) -> OpError {
    let m = &e.message;
    let typed = m.contains("Binder Error")
        || m.contains("No function matches")
        || m.contains("Conversion Error");
    if !typed {
        return e;
    }
    let y = spec.and_then(|s| s.pointer("/encodings/y"));
    let field = y.and_then(|y| y.get("field")).and_then(Value::as_str);
    let agg = y
        .and_then(|y| y.get("aggregate"))
        .and_then(Value::as_str)
        .unwrap_or("none");
    match field {
        Some(f) if !matches!(agg, "none" | "count" | "min" | "max") => {
            let verb = match agg {
                "sum" => "summed".to_string(),
                "avg" | "mean" => "averaged".to_string(),
                other => format!("aggregated with {other}"),
            };
            OpError::invalid(format!(
                "\"{f}\" can't be {verb} because it isn't numeric. Choose Count as the aggregation, or pick a numeric field for Y."
            ))
        }
        _ => OpError::invalid(
            "These fields can't be combined in this chart. Check that numeric aggregations use numeric fields, or choose Count.",
        ),
    }
}

#[derive(Debug, Serialize)]
struct SavedChartItem {
    name: String,
    spec_path: String,
}

pub async fn chart_list(State(state): State<AppState>) -> Response {
    let res = run_op(state, |ctx| {
        let items: Vec<SavedChartItem> = ctx
            .project
            .charts
            .iter()
            .map(|c| SavedChartItem {
                name: c.name.clone(),
                spec_path: c.spec_path.clone(),
            })
            .collect();
        Ok(items)
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// A saved chart's option plus the `source` (table or SQL) stored in its YAML, so the
/// builder can restore the table the chart was bound to.
pub async fn chart_saved(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let theme = match q.get("theme").map(String::as_str) {
        Some("dark") => Some(kalq_viz::Theme::Dark),
        Some("light") => Some(kalq_viz::Theme::Light),
        _ => None,
    };
    let res = run_op(state, move |ctx| {
        let out = ops::chart_saved_option_themed(ctx, &name, theme)?;
        let source = out
            .spec_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(ctx.project.resolve(p)).ok())
            .and_then(|t| serde_yaml::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("source").cloned())
            .unwrap_or(Value::Null);
        let mut v = serde_json::to_value(&out)?;
        if let Value::Object(m) = &mut v {
            m.insert("source".into(), source);
        }
        Ok(v)
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct DashboardQuery {
    pub title: Option<String>,
    pub charts: Option<String>,
}

pub async fn dashboard_html(
    State(state): State<AppState>,
    Query(q): Query<DashboardQuery>,
) -> Response {
    let names: Option<Vec<String>> = q.charts.map(|s| {
        s.split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    });
    let res = run_op(state, move |ctx| {
        ops::dashboard_html(ctx, names.as_deref(), q.title.as_deref())
    })
    .await;
    match res {
        Ok(html) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"dashboard.html\"",
                ),
            ],
            crate::api_charts::polish_export_html(html),
        )
            .into_response(),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- export / bundle

#[derive(Debug, Deserialize)]
pub struct ExportRequest {
    pub table: Option<String>,
    pub sql: Option<String>,
    pub format: String,
    pub filename: Option<String>,
}

fn export_mime(ext: &str) -> &'static str {
    match ext {
        "csv" => "text/csv; charset=utf-8",
        "tsv" => "text/tab-separated-values; charset=utf-8",
        "parquet" => "application/vnd.apache.parquet",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "json" => "application/json; charset=utf-8",
        "ndjson" => "application/x-ndjson; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub async fn export_download(
    State(state): State<AppState>,
    Json(req): Json<ExportRequest>,
) -> Response {
    let ext = req
        .format
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "csv" | "tsv" | "parquet" | "xlsx" | "json" | "ndjson"
    ) {
        return json_err(OpError::usage(format!(
            "unsupported export format '{}' (use csv, tsv, parquet, xlsx, json, ndjson)",
            req.format
        )));
    }
    let stem = req
        .filename
        .as_deref()
        .or(req.table.as_deref())
        .unwrap_or("export");
    let safe_stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dl_name = format!(
        "{}.{}",
        if safe_stem.is_empty() {
            "export"
        } else {
            &safe_stem
        },
        ext
    );
    let ext_clone = ext.clone();
    let res = run_op(state, move |ctx| {
        let tmp_dir = tempfile::tempdir()?;
        let out_path = tmp_dir.path().join(format!("out.{ext_clone}"));
        let args = ops::ExportArgs {
            table: req.table,
            sql: req.sql,
            out: out_path.clone(),
        };
        // `ops::export` validates the SQL itself.
        ops::export(ctx, &args)?;
        let bytes = std::fs::read(&out_path)?;
        Ok(bytes)
    })
    .await;

    match res {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, export_mime(&ext).to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{dl_name}\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => json_err(e),
    }
}

pub async fn bundle_download(State(state): State<AppState>) -> Response {
    bundle_response(state, false).await
}

#[derive(Debug, Default, Deserialize)]
pub struct BundleRequest {
    /// Copy table files that are outside the project into its `data/` first (the studio asks
    /// before sending this, after `GET /bundle` answered `outside_sources`).
    #[serde(default)]
    pub copy_outside: bool,
}

/// `POST /bundle`: like `GET /bundle`, optionally copying outside files into the project.
/// An empty body means no flag (like `GET`); any other body must be JSON (`Content-Type:
/// application/json`) of the [`BundleRequest`] shape, or the request is refused with 400 rather
/// than read as "no flag".
pub async fn bundle_post(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let copy = match bundle_request(&headers, &body) {
        Ok(copy) => copy,
        Err(e) => return json_err(e),
    };
    bundle_response(state, copy).await
}

/// The `copy_outside` flag of a `POST /bundle` body (see [`bundle_post`]).
fn bundle_request(headers: &axum::http::HeaderMap, body: &[u8]) -> Result<bool, OpError> {
    if body.is_empty() {
        return Ok(false);
    }
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Err(OpError::invalid(
            "a bundle request body must be JSON (Content-Type: application/json)",
        ));
    }
    serde_json::from_slice::<BundleRequest>(body)
        .map(|b| b.copy_outside)
        .map_err(|e| OpError::invalid(format!("invalid bundle request body: {e}")))
}

async fn bundle_response(state: AppState, copy_outside: bool) -> Response {
    let res = run_op(state, move |ctx| {
        let tmp_dir = tempfile::tempdir()?;
        let out_path = tmp_dir.path().join("bundle.zip");
        if copy_outside {
            ops::bundle_copying_outside(ctx, &out_path, true)?;
        } else {
            ops::bundle(ctx, &out_path).map_err(|mut e| {
                // The studio asks its own question about the copy; drop the CLI command.
                if e.code == "outside_sources" {
                    if let Some(m) = e.message.strip_suffix(ops::OUTSIDE_SOURCES_CLI_HINT) {
                        e.message = m.to_owned();
                    }
                }
                e
            })?;
        }
        let bytes = std::fs::read(&out_path)?;
        let safe_name: String = ctx
            .project
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = if safe_name.is_empty() {
            "kalq-bundle.zip".into()
        } else {
            format!("{safe_name}-bundle.zip")
        };
        Ok((name, bytes))
    })
    .await;

    match res {
        Ok((name, bytes)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/zip".to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- display formats

#[derive(Debug, Deserialize)]
pub struct SetFormatBody {
    pub column: String,
    #[serde(default)]
    pub format: Option<kalq_core::ColumnFormat>,
}

pub async fn formats_get(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match run_op(state, move |ctx| ops::formats(ctx, &name)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn formats_set(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<SetFormatBody>,
) -> Response {
    match run_op(state, move |ctx| {
        ops::set_format(ctx, &name, &body.column, body.format)
    })
    .await
    {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// ---------------------------------------------------------------- run (language kernels)

/// Run code in a warm Python/JS/R/Julia kernel. The kernel manager is process-global (one
/// mutex-guarded `KernelManager`), and the run executes on `spawn_blocking` like every op.
pub async fn run(State(state): State<AppState>, Json(args): Json<ops::RunArgs>) -> Response {
    match run_op(state, move |ctx| ops::run(ctx, &args)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

pub async fn kernels() -> Response {
    match tokio::task::spawn_blocking(ops::kernels).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(OpError::new("internal", format!("worker task failed: {e}"))),
    }
}

// ---------------------------------------------------------------- analyze

pub async fn analyze(State(state): State<AppState>, Json(spec): Json<AnalyzeSpec>) -> Response {
    match run_op(state, move |ctx| ops::analyze(ctx, &spec)).await {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

// Keep unused import warning away if Value isn't referenced directly elsewhere
#[allow(dead_code)]
fn _use_value(_: Value) {}

// ---------------------------------------------------------------- studio UX: undoable chart delete, sample data

/// Delete a saved chart. Returns its YAML so the client can offer an undo (`PUT` restores it).
pub async fn chart_delete(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    let res = run_op(state, move |ctx| {
        ctx.ensure_writable("deleting charts")?;
        let pos = ctx
            .project
            .charts
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(&name))
            .ok_or_else(|| OpError::new("not_found", format!("saved chart '{name}'")))?;
        let def = ctx.project.charts.remove(pos);
        let path = ctx.project.resolve(&def.spec_path);
        let yaml = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        ctx.project.save()?;
        Ok(json!({ "removed": def.name, "yaml": yaml }))
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

#[derive(Debug, Deserialize)]
pub struct ChartRestoreBody {
    pub yaml: String,
}

/// Re-create a saved chart from YAML previously returned by [`chart_delete`] (undo).
pub async fn chart_restore(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<ChartRestoreBody>,
) -> Response {
    let res = run_op(state, move |ctx| {
        ctx.ensure_writable("restoring charts")?;
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(OpError::invalid(
                "chart names may only contain letters, digits, '_' and '-'",
            ));
        }
        serde_yaml::from_str::<Value>(&body.yaml)
            .map_err(|e| OpError::invalid(format!("invalid chart YAML: {e}")))?;
        let rel = format!("charts/{name}.yaml");
        let path = ctx.project.resolve(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &body.yaml)?;
        if !ctx
            .project
            .charts
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&name))
        {
            ctx.project.charts.push(kalq_core::ChartDef {
                name: name.clone(),
                spec_path: rel,
            });
        }
        ctx.project.save()?;
        Ok(json!({ "restored": name }))
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}

/// Built-in demo table: 60 deterministic rows (5 years x 4 regions x 3 products).
fn sample_sales_csv() -> String {
    let regions = ["North", "South", "East", "West"];
    let products = ["Widget", "Gadget", "Gizmo"];
    let prices = [1999_u64, 3450, 899];
    let mut out = String::from("Year,Region,Product,Units,Revenue\n");
    for (yi, year) in (2020..=2024).enumerate() {
        for (ri, region) in regions.iter().enumerate() {
            for (pi, product) in products.iter().enumerate() {
                let units = 20 + ((yi * 7 + ri * 13 + pi * 5) % 40) as u64 + (yi as u64) * 3;
                let cents = units * prices[pi] + ((yi * 31 + ri * 17 + pi * 11) % 100) as u64;
                out.push_str(&format!(
                    "{year},{region},{product},{units},{}.{:02}\n",
                    cents / 100,
                    cents % 100
                ));
            }
        }
    }
    out
}

/// Load the built-in demo table (`sample_sales`) so first-run users can explore immediately.
pub async fn sample_load(State(state): State<AppState>) -> Response {
    let res = run_op(state, |ctx| {
        ctx.ensure_writable("loading sample data")?;
        const NAME: &str = "sample_sales";
        if ctx.project.table(NAME).is_some() {
            let n = ctx
                .engine
                .query(&format!("SELECT count(*) FROM {NAME}"))
                .ok()
                .and_then(|t| t.rows.first().and_then(|r| r.first().cloned()))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            return Ok(json!({ "table": NAME, "row_count": n, "already_loaded": true }));
        }
        let tmp = tempfile::tempdir()?;
        let staged = tmp.path().join("sample_sales.csv");
        std::fs::write(&staged, sample_sales_csv())?;
        let out = ops::import(
            ctx,
            &ImportArgs {
                path: staged.display().to_string(),
                name: Some(NAME.into()),
                ..Default::default()
            },
        )?;
        let mut v = serde_json::to_value(&out)?;
        if let Value::Object(m) = &mut v {
            m.insert("already_loaded".into(), json!(false));
        }
        Ok(v)
    })
    .await;
    match res {
        Ok(v) => json_ok(&v),
        Err(e) => json_err(e),
    }
}
