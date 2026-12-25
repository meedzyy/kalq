//! Integration tests for kalq-server HTTP API using `tower::ServiceExt::oneshot`.

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use kalq_cli::ops::{self, Ctx, ImportArgs};
use kalq_engine::EngineConfig;
use kalq_server::{build_router, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;

const TEST_TOKEN: &str = "test-secret-token-1234567890";

fn setup_app() -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("StudioTest")).unwrap();
    let csv = dir.path().join("sales.csv");
    std::fs::write(
        &csv,
        "Region,Category 1,Money Amount,Units\n\
         North,YES,100,10\n\
         South,NO,50,5\n\
         East,YES,250,25\n\
         West,YES,150,15\n\
         Central,NO,80,8\n",
    )
    .unwrap();
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let state = AppState::new(ctx, TEST_TOKEN.to_string());
    (dir, build_router(state))
}

async fn body_json(res: axum::response::Response) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

fn authed_json_req(method: Method, uri: &str, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-kalq-token", TEST_TOKEN);
    let body = match body {
        Some(v) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).unwrap())
        }
        None => Body::empty(),
    };
    builder.body(body).unwrap()
}

#[tokio::test]
async fn rejects_missing_and_wrong_token() {
    let (_dir, app) = setup_app();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tables")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().contains_key(header::CONTENT_SECURITY_POLICY));
    assert_eq!(
        res.headers()
            .get(header::X_FRAME_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    let j = body_json(res).await;
    assert_eq!(j["ok"], false);
    assert_eq!(j["error"]["code"], "unauthorized");

    // DNS rebinding guard: reject non-loopback Host headers
    let evil = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/tables")
                .header(header::HOST, "evil.example.com")
                .header("x-kalq-token", TEST_TOKEN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(evil.status(), StatusCode::FORBIDDEN);

    let res2 = app
        .oneshot(
            Request::builder()
                .uri("/api/tables")
                .header("x-kalq-token", "wrong-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn tables_describe_and_rows_paging_sort_filter() {
    let (_dir, app) = setup_app();

    // Project info
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/project", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let proj = body_json(res).await;
    assert_eq!(proj["ok"], true);
    assert_eq!(proj["data"]["name"], "StudioTest");

    // Tables
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/tables", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let tables = body_json(res).await;
    assert_eq!(tables["data"][0]["name"], "Sales");

    // Describe
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/tables/Sales/describe",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let desc = body_json(res).await;
    assert_eq!(desc["data"]["row_count"], 5);

    // Paged + sorted + filtered rows
    let res = app
        .oneshot(authed_json_req(
            Method::POST,
            "/api/tables/Sales/rows",
            Some(json!({
                "offset": 1,
                "limit": 2,
                "sort_col": "Money Amount",
                "sort_dir": "desc",
                "filters": [{"column": "Category 1", "op": "eq", "value": "YES"}]
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rows = body_json(res).await;
    assert_eq!(rows["data"]["total_rows"], 5);
    assert_eq!(rows["data"]["filtered_rows"], 3);
    assert_eq!(rows["data"]["rows"].as_array().unwrap().len(), 2);
    assert_eq!(rows["data"]["rows"][0][0], "West");
    assert_eq!(rows["data"]["rows"][1][0], "North");
}

#[tokio::test]
async fn eval_sumifs_and_row_formula_save() {
    let (_dir, app) = setup_app();

    // Scalar SUMIFS: 100 + 250 + 150 = 500
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/eval",
            Some(json!({
                "formula": r#"=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")"#,
                "table": "Sales",
                "show_sql": true
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], true);
    assert_eq!(j["data"]["grain"], "scalar");
    assert_eq!(j["data"]["value"].as_f64().unwrap(), 500.0);

    // Row formula preview + save as calculated column
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/eval",
            Some(json!({
                "formula": "=[@[Money Amount]]*1.1",
                "table": "Sales",
                "save": "WithTax"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], true);
    assert_eq!(j["data"]["grain"], "row");
    assert_eq!(j["data"]["saved"], "WithTax");
    assert_eq!(j["data"]["view"], "Sales__calc");
}

#[tokio::test]
async fn chart_option_save_list_and_dashboard_html() {
    let (_dir, app) = setup_app();

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "table": "Sales",
                "spec": {
                    "mark": "bar",
                    "title": "Revenue by Region",
                    "encodings": {
                        "x": {"field": "Region"},
                        "y": {"field": "Money Amount", "aggregate": "sum"}
                    }
                },
                "save": "rev_region"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], true);
    assert_eq!(j["data"]["rows"], 5);
    assert!(j["data"]["option"]["series"].is_array());
    assert_eq!(j["data"]["saved"], "rev_region");

    // List charts
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/charts", None))
        .await
        .unwrap();
    let list = body_json(res).await;
    assert_eq!(list["data"][0]["name"], "rev_region");

    // Dashboard HTML
    let res = app
        .oneshot(authed_json_req(Method::GET, "/api/dashboard/html", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("echarts"));
    // exported dashboards carry the same layout polish as the Studio (legend/axis-title spacing)
    assert!(html.contains("function polishOption") && html.contains("containLabel"));
}

#[tokio::test]
async fn import_multipart_upload() {
    let (_dir, app) = setup_app();

    let boundary = "----kalqBoundary7MA4YWxkTrZu0gW";
    let csv_body = "Item,Price\nWidget,12.5\nGadget,25.0\n";
    let payload = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"products.csv\"\r\n\
         Content-Type: text/csv\r\n\r\n\
         {csv_body}\r\n\
         --{boundary}--\r\n"
    );

    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/import")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(payload))
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], true);
    assert_eq!(j["data"]["table"], "products");
    assert_eq!(j["data"]["row_count"], 2);
}

/// Uploads stage under the project's `.cache/uploads`; a link from there out of
/// the project is refused and nothing is written at its target.
#[cfg(unix)]
#[tokio::test]
async fn import_upload_refuses_staging_folder_linked_outside_the_project() {
    let (dir, app) = setup_app();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".cache")).unwrap();
    let uploads = dir.path().join(".cache/uploads");
    let _ = std::fs::remove_dir_all(&uploads);
    std::os::unix::fs::symlink(outside.path(), &uploads).unwrap();
    let boundary = "----kalqBoundary7MA4YWxkTrZu0gW";
    let payload = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"products.csv\"\r\n\
         Content-Type: text/csv\r\n\r\n\
         Item,Price\nWidget,12.5\r\n\
         --{boundary}--\r\n"
    );
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/import")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(payload))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_ne!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], false, "{j}");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

// ---------------------------------------------------------------- upload staging

fn upload_req(extra_fields: &[(&str, String)], csv: &str) -> Request<Body> {
    let boundary = "----kalqBoundary7MA4YWxkTrZu0gW";
    let mut payload = String::new();
    for (name, value) in extra_fields {
        payload.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        ));
    }
    payload.push_str(&format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"products.csv\"\r\n\
         Content-Type: text/csv\r\n\r\n\
         {csv}\r\n\
         --{boundary}--\r\n"
    ));
    Request::builder()
        .method(Method::POST)
        .uri("/api/import")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(payload))
        .unwrap()
}

/// Studio uploads read text dates day-first by default; the `date_order` field
/// overrides and is saved with the table.
#[tokio::test]
async fn import_upload_reads_text_dates_day_first_unless_told_otherwise() {
    let csv = "Item,When\nWidget,03/04/2026\nGadget,05/06/2026\n";
    let (dir, app) = setup_app();
    let res = app.clone().oneshot(upload_req(&[], csv)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["date_order"], "auto", "{j}");
    assert_eq!(j["data"]["dates"][0]["column"], "When", "{j}");
    assert_eq!(j["data"]["dates"][0]["order"], "dmy", "{j}");
    let (st, q) = call(
        &app,
        Method::POST,
        "/api/query",
        Some(json!({"sql": "SELECT CAST(\"When\" AS VARCHAR) AS w FROM products ORDER BY w"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{q}");
    assert!(q.to_string().contains("2026-04-03"), "{q}");
    drop(dir);

    let (dir, app) = setup_app();
    let res = app
        .clone()
        .oneshot(upload_req(&[("date_order", "mdy".into())], csv))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["date_order"], "mdy", "{j}");
    assert_eq!(j["data"]["dates"][0]["order"], "mdy", "{j}");
    let yaml = std::fs::read_to_string(dir.path().join("project.yaml")).unwrap();
    assert!(yaml.contains("date_order"), "{yaml}");
    let (st, q) = call(
        &app,
        Method::POST,
        "/api/query",
        Some(json!({"sql": "SELECT CAST(\"When\" AS VARCHAR) AS w FROM products ORDER BY w"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{q}");
    assert!(q.to_string().contains("2026-03-04"), "{q}");

    // An unknown order is refused, and nothing is imported.
    let (_dir, app) = setup_app();
    let res = app
        .clone()
        .oneshot(upload_req(&[("date_order", "dym".into())], csv))
        .await
        .unwrap();
    assert_ne!(res.status(), StatusCode::OK);
}

/// Every file below `dir` (recursively), for "nothing was written" checks.
fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                out.extend(files_under(&p));
            }
            out.push(p);
        }
    }
    out
}

/// B2: a read-only server refuses `POST /import` before writing anything: no
/// `.cache/uploads` folder, no staged file.
#[tokio::test]
async fn import_upload_on_read_only_server_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("RO")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), true).unwrap();
    let before = files_under(dir.path());
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let res = app
        .oneshot(upload_req(&[], "Item,Price\nWidget,12.5\n"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(!dir.path().join(".cache/uploads").exists());
    assert_eq!(files_under(dir.path()), before);
}

/// B1: `.cache` linked outside the project: refused, and no `uploads` folder (or file) is
/// created at the link target.
#[cfg(unix)]
#[tokio::test]
async fn import_upload_refuses_cache_linked_outside_the_project() {
    let (dir, app) = setup_app();
    let outside = tempfile::tempdir().unwrap();
    let cache = dir.path().join(".cache");
    let _ = std::fs::remove_dir_all(&cache);
    std::os::unix::fs::symlink(outside.path(), &cache).unwrap();
    let res = app
        .oneshot(upload_req(&[], "Item,Price\nWidget,12.5\n"))
        .await
        .unwrap();
    // Exactly 403 (the refusal used to surface as a 500).
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        files_under(outside.path()),
        Vec::<std::path::PathBuf>::new()
    );
}

/// B1: `.cache` linked into the project's `data/` is refused too (no `data/uploads`).
#[cfg(unix)]
#[tokio::test]
async fn import_upload_refuses_cache_linked_into_data() {
    let (dir, app) = setup_app();
    let cache = dir.path().join(".cache");
    let _ = std::fs::remove_dir_all(&cache);
    std::os::unix::fs::symlink(dir.path().join("data"), &cache).unwrap();
    let res = app
        .oneshot(upload_req(&[], "Item,Price\nWidget,12.5\n"))
        .await
        .unwrap();
    // Exactly 403 (the refusal used to surface as a 500).
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(!dir.path().join("data/uploads").exists());
}

/// B2: the upload route has a finite body limit (413 past it) and leaves no staged file.
#[tokio::test]
async fn import_upload_body_limit_returns_413() {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("Cap")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()).with_max_upload_bytes(1024));
    let big = format!("Item,Price\n{}", "Widget,12.5\n".repeat(1000));
    let res = app.oneshot(upload_req(&[], &big)).await.unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let staged: Vec<_> = files_under(&dir.path().join(".cache/uploads"));
    assert!(staged.is_empty(), "{staged:?}");
    const { assert!(kalq_server::DEFAULT_MAX_UPLOAD_BYTES >= 1 << 30) };
}

/// an upload whose declared Content-Length is over the cap is refused with 413
/// before anything is staged: no `.cache/uploads` folder is created.
#[tokio::test]
async fn import_upload_over_declared_length_is_refused_before_staging() {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("Cap")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()).with_max_upload_bytes(1024));
    let big = format!("Item,Price\n{}", "Widget,12.5\n".repeat(1000));
    let mut req = upload_req(&[], &big);
    let len = req_len(&big);
    req.headers_mut()
        .insert(header::CONTENT_LENGTH, len.to_string().parse().unwrap());
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let j = body_json(res).await;
    assert_eq!(j["error"]["code"], "too_large", "{j}");
    assert!(
        !dir.path().join(".cache/uploads").exists(),
        "staging folder created for a known-oversized upload"
    );
}

/// Byte length of the multipart body `upload_req` builds around `csv`.
fn req_len(csv: &str) -> usize {
    let boundary = "----kalqBoundary7MA4YWxkTrZu0gW";
    format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"products.csv\"\r\n\
         Content-Type: text/csv\r\n\r\n\
         {csv}\r\n\
         --{boundary}--\r\n"
    )
    .len()
}

/// `GET /api/bundle` with a table reading a file outside the project is
/// refused (409, `outside_sources`) with the copy offer; `POST /api/bundle` with
/// `{"copy_outside": true}` copies the file into `data/` and returns the bundle.
#[tokio::test]
async fn bundle_offers_and_performs_the_outside_copy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("B")).unwrap();
    let outside = dir.path().join("outside.csv");
    std::fs::write(&outside, "s\nout\n").unwrap();
    let mut p = kalq_core::Project::load(&root).unwrap();
    p.add_table(kalq_core::TableDef {
        name: "Ext".into(),
        source: kalq_core::Source {
            path: Some("../outside.csv".into()),
            ..Default::default()
        },
        format: kalq_core::Format::Csv,
        options: Default::default(),
        schema: None,
    })
    .unwrap();
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/bundle", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let j = body_json(res).await;
    assert_eq!(j["error"]["code"], "outside_sources", "{j}");
    // without the flag (`{}`, `false` or no body at all), POST does
    // not copy: it answers like GET, and the table still reads the outside file.
    let still_outside = || {
        let p = kalq_core::Project::load(&root).unwrap();
        assert_eq!(
            p.table("Ext").unwrap().source.path.as_deref(),
            Some("../outside.csv")
        );
        let copies = std::fs::read_dir(root.join("data"))
            .map(|d| d.count())
            .unwrap_or(0);
        assert_eq!(copies, 0, "nothing copied into data/");
    };
    for body in [Some(json!({})), Some(json!({"copy_outside": false})), None] {
        let res = app
            .clone()
            .oneshot(authed_json_req(Method::POST, "/api/bundle", body.clone()))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::CONFLICT, "{body:?}");
        let j = body_json(res).await;
        assert_eq!(j["error"]["code"], "outside_sources", "{body:?}: {j}");
        still_outside();
    }
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/bundle",
            Some(json!({"copy_outside": true})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()[header::CONTENT_TYPE].to_str().unwrap(),
        "application/zip"
    );
    let saved = kalq_core::Project::load(&root).unwrap();
    let to = saved.table("Ext").unwrap().source.path.clone().unwrap();
    assert!(to.starts_with("data/"), "{to}");
    assert!(root.join(&to).is_file());
}

/// a `POST /api/bundle` body that is not valid JSON, or is sent
/// with a content type other than JSON, is refused with 400 instead of being read as "no
/// flag"; nothing is copied or bundled.
#[tokio::test]
async fn bundle_post_rejects_a_malformed_body() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("B")).unwrap();
    std::fs::write(dir.path().join("outside.csv"), "s\nout\n").unwrap();
    let mut p = kalq_core::Project::load(&root).unwrap();
    p.add_table(kalq_core::TableDef {
        name: "Ext".into(),
        source: kalq_core::Source {
            path: Some("../outside.csv".into()),
            ..Default::default()
        },
        format: kalq_core::Format::Csv,
        options: Default::default(),
        schema: None,
    })
    .unwrap();
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let req = |ct: Option<&str>, body: &str| {
        let mut b = Request::builder()
            .method(Method::POST)
            .uri("/api/bundle")
            .header("x-kalq-token", TEST_TOKEN);
        if let Some(ct) = ct {
            b = b.header(header::CONTENT_TYPE, ct);
        }
        b.body(Body::from(body.to_owned())).unwrap()
    };
    for (ct, body) in [
        (Some("application/json"), "{\"copy_outside\": tru"),
        (Some("application/json"), "not json"),
        (Some("application/json"), "{\"copy_outside\": \"yes\"}"),
        (Some("text/plain"), "{\"copy_outside\": true}"),
        (None, "{\"copy_outside\": true}"),
    ] {
        let res = app.clone().oneshot(req(ct, body)).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{ct:?} {body}");
        let j = body_json(res).await;
        assert!(j["error"]["code"].is_string(), "{ct:?} {body}: {j}");
        let p = kalq_core::Project::load(&root).unwrap();
        assert_eq!(
            p.table("Ext").unwrap().source.path.as_deref(),
            Some("../outside.csv"),
            "{ct:?} {body}"
        );
    }
    // The studio's own request (JSON with a charset) still works.
    let res = app
        .oneshot(req(
            Some("application/json; charset=utf-8"),
            "{\"copy_outside\": true}",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

/// B6: metadata fields are bounded even under the large upload limit.
#[tokio::test]
async fn import_upload_bounds_metadata_fields() {
    let (_dir, app) = setup_app();
    let res = app
        .oneshot(upload_req(
            &[("name", "n".repeat(100 * 1024))],
            "Item,Price\nWidget,12.5\n",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn export_refuses_unsafe_sql_over_http() {
    let (dir, app) = setup_app();
    let leak = dir.path().join("leak.csv");
    for sql in [
        "SELECT current_setting('temp_directory') AS t".to_string(),
        format!("SELECT 1 AS x; COPY (SELECT 1) TO '{}'", leak.display()),
        "SELECT * FROM read_text('/etc/hostname')".to_string(),
        format!(
            "SELECT * FROM read_csv('{}')",
            dir.path().join("data/sales.csv").display()
        ),
    ] {
        let res = app
            .clone()
            .oneshot(authed_json_req(
                Method::POST,
                "/api/export",
                Some(json!({"sql": sql, "format": "csv"})),
            ))
            .await
            .unwrap();
        assert_ne!(res.status(), StatusCode::OK, "{sql}");
        let body = body_json(res).await;
        assert_eq!(body["error"]["code"], "read_only", "{sql}: {body}");
    }
    assert!(!leak.exists());
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/export",
            Some(json!({"sql": "SELECT Region FROM Sales", "format": "csv"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn export_download_bundle_and_analyze() {
    let (_dir, app) = setup_app();

    // CSV export
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/export",
            Some(json!({"table": "Sales", "format": "csv"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let csv_bytes = res.into_body().collect().await.unwrap().to_bytes();
    let csv_txt = String::from_utf8(csv_bytes.to_vec()).unwrap();
    assert!(csv_txt.contains("North"));
    assert!(csv_txt.contains("250"));

    // Bundle zip
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/bundle", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let zip_bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(zip_bytes.starts_with(b"PK"));

    // Analyze describe & corr & regress
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/analyze",
            Some(json!({"kind": "describe", "table": "Sales", "column": "Money Amount"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let desc = body_json(res).await;
    assert_eq!(desc["data"]["count"], 5);

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/analyze",
            Some(json!({"kind": "corr", "table": "Sales", "x": "Money Amount", "y": "Units"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let corr = body_json(res).await;
    assert!((corr["data"]["r"].as_f64().unwrap() - 1.0).abs() < 1e-9);

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/analyze",
            Some(json!({"kind": "regress", "table": "Sales", "y": "Money Amount", "x": ["Units"]})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let reg = body_json(res).await;
    assert!(reg["data"]["r2"].as_f64().unwrap() > 0.99);

    // Static assets & vendored ECharts
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .oneshot(
            Request::builder()
                .uri("/vendor/echarts.min.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn save_calc_columns_twice_shows_on_base_table() {
    let (_d, app) = setup_app();
    for (f, name, table) in [
        (
            r#"=IF([@[Money Amount]]>100,"Big","Small")"#,
            "Size",
            "Sales",
        ),
        ("=[@[Money Amount]]*0.9", "Net", "Sales__calc"),
    ] {
        let res = app
            .clone()
            .oneshot(authed_json_req(
                Method::POST,
                "/api/eval",
                Some(json!({"formula": f, "table": table, "save": name})),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{name}");
    }
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/tables/Sales/rows",
            Some(json!({"limit": 5})),
        ))
        .await
        .unwrap();
    let j = body_json(res).await;
    let cols: Vec<&str> = j["data"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        cols,
        [
            "Region",
            "Category 1",
            "Money Amount",
            "Units",
            "Size",
            "Net"
        ]
    );
}

#[tokio::test]
async fn import_rejects_plain_text() {
    let (_d, app) = setup_app();
    let boundary = "XBOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"notes.txt\"\r\nContent-Type: text/plain\r\n\r\nthis is just prose\r\nmore prose\r\n--{boundary}--\r\n"
    );
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/import")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let j = body_json(res).await;
    assert!(j["error"]["message"]
        .as_str()
        .unwrap()
        .contains("does not look like a data table"));
}

// ---------------------------------------------------------------- /api/run

fn venv_python() -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../example-projects/.venv/bin/python");
    p.exists().then_some(p)
}

#[tokio::test]
async fn run_endpoint_python_with_input_table() {
    let Some(py) = venv_python() else {
        eprintln!("skipping: example-projects/.venv/bin/python not present");
        return;
    };
    std::env::set_var("KALQ_PYTHON", py);
    let (_d, app) = setup_app();
    let res = app
        .oneshot(authed_json_req(
            Method::POST,
            "/api/run",
            Some(json!({"lang": "python", "inputs": ["Sales"],
                "code": "df = kalq.tables['Sales']\nprint(len(df))\nkalq.result(float(df['Money Amount'].sum()))\nkalq.output('top', df.nlargest(2, 'Money Amount'))"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["data"]["stdout"], "5\n");
    assert_eq!(v["data"]["value"], 630.0);
    assert_eq!(v["data"]["tables"][0]["name"], "top");
    assert_eq!(v["data"]["tables"][0]["row_count"], 2);
    assert_eq!(v["data"]["tables"][0]["rows"][0][2], 250.0);
}

#[tokio::test]
async fn run_endpoint_errors_and_auth() {
    let (_d, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/run",
            Some(json!({"lang": "cobol", "code": "x"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let v = body_json(res).await;
    assert_eq!(v["error"]["code"], "usage");
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/run")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"lang": "python", "code": "1"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn run_endpoint_forbidden_in_read_only_and_kernels_listing() {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("RO")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), true).unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/run",
            Some(json!({"lang": "python", "code": "1"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = app
        .oneshot(authed_json_req(Method::GET, "/api/kernels", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["data"].as_array().unwrap().len(), 4);
}

// ---------------------------------------------------------------- upload error hygiene

fn multipart_upload(filename: &str, content: &[u8]) -> Request<Body> {
    let boundary = "XBOUNDARYX";
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(content);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Request::builder()
        .method(Method::POST)
        .uri("/api/import")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn invalid_upload_error_hides_temp_paths_and_names_the_file() {
    let (_d, app) = setup_app();
    let res = app
        .oneshot(multipart_upload(
            "not_data.txt",
            &[0u8, 1, 2, 3, 0xff, 0xfe, 0, 7, 9],
        ))
        .await
        .unwrap();
    assert!(res.status().is_client_error() || res.status().is_server_error());
    let v = body_json(res).await;
    let msg = v["error"]["message"].as_str().unwrap();
    assert!(msg.contains("not_data.txt"), "{msg}");
    for bad in [
        "/var/folders",
        "/tmp",
        ".tmp",
        "/private",
        std::env::temp_dir().to_str().unwrap(),
    ] {
        assert!(!msg.contains(bad), "leaks {bad}: {msg}");
    }
}

#[tokio::test]
async fn duplicate_table_upload_error_has_no_paths() {
    let (_d, app) = setup_app();
    let req = multipart_upload("extra.csv", b"a,b\n1,2\n");
    let res = app.clone().oneshot(req).await.unwrap();
    let v = body_json(res).await;
    assert_eq!(v["ok"], true, "{v}");
    let res = app
        .oneshot(multipart_upload("extra.csv", b"a,b\n1,2\n"))
        .await
        .unwrap();
    let v = body_json(res).await;
    let msg = v["error"]["message"].as_str().unwrap_or("");
    assert!(
        !msg.contains(std::env::temp_dir().to_str().unwrap()),
        "{msg}"
    );
}

#[tokio::test]
async fn column_formats_endpoint_roundtrip() {
    let (_d, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/tables/Sales/formats",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    assert_eq!(v["data"]["suggested"]["Money Amount"]["kind"], "currency");
    assert!(v["data"]["formats"].as_object().unwrap().is_empty());

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/tables/Sales/formats",
            Some(json!({"column": "Units", "format": {"kind": "number", "decimals": 1, "thousands": true}})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/tables/Sales/formats",
            None,
        ))
        .await
        .unwrap();
    let v = body_json(res).await;
    assert_eq!(v["data"]["formats"]["Units"]["decimals"], 1);

    let res = app
        .oneshot(authed_json_req(
            Method::POST,
            "/api/tables/Sales/formats",
            Some(json!({"column": "Units", "format": null})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn saved_chart_reports_its_source_table() {
    let (_dir, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "table": "Sales",
                "spec": {"mark": "bar", "encodings": {"x": {"field": "Region"}, "y": {"field": "Units", "aggregate": "sum"}}},
                "save": "units_chart"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .oneshot(authed_json_req(
            Method::GET,
            "/api/charts/units_chart",
            None,
        ))
        .await
        .unwrap();
    let j = body_json(res).await;
    assert_eq!(j["data"]["source"]["table"], "Sales", "{j}");
}

#[tokio::test]
async fn text_y_with_sum_gives_friendly_error() {
    let (_dir, app) = setup_app();
    let res = app
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "table": "Sales",
                "spec": {"mark": "bar", "encodings": {"x": {"field": "Category 1"}, "y": {"field": "Region", "aggregate": "sum"}}}
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let j = body_json(res).await;
    let msg = j["error"]["message"].as_str().unwrap();
    assert!(!msg.contains("Binder") && !msg.contains("VARCHAR"), "{msg}");
    assert!(
        msg.contains("Region") && msg.to_lowercase().contains("count"),
        "{msg}"
    );
}

#[tokio::test]
async fn plugin_live_lifecycle() {
    let (_dir, app) = setup_app();
    let session = body_json(
        app.clone()
            .oneshot(authed_json_req(
                Method::POST,
                "/api/query",
                Some(json!({"sql":"CREATE TEMP TABLE plugin_session AS SELECT 42 AS marker"})),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(session["ok"], true, "{session}");
    let mut body = String::new();
    for (name, text) in [
        (
            "plugin.toml",
            include_str!("../../plugins/examples/finance-udf/plugin.toml"),
        ),
        (
            "plugin.wat",
            include_str!("../../plugins/examples/finance-udf/plugin.wat"),
        ),
    ] {
        body.push_str(&format!("--plugin-boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n{text}\r\n"));
    }
    body.push_str("--plugin-boundary\r\nContent-Disposition: form-data; name=\"consent\"\r\n\r\ntrue\r\n--plugin-boundary--\r\n");
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/plugins/install")
        .header("x-kalq-token", TEST_TOKEN)
        .header(
            header::CONTENT_TYPE,
            "multipart/form-data; boundary=plugin-boundary",
        )
        .body(Body::from(body))
        .unwrap();
    let j = body_json(app.clone().oneshot(req).await.unwrap()).await;
    assert_eq!(j["ok"], true, "{j}");
    for (uri, args) in [
        (
            "/api/query",
            json!({"sql":"SELECT discount(\"Money Amount\",0.05,3) FROM Sales"}),
        ),
        (
            "/api/eval",
            json!({"formula":"=discount([@[Money Amount]],0.05,3)","table":"Sales"}),
        ),
    ] {
        let j = body_json(
            app.clone()
                .oneshot(authed_json_req(Method::POST, uri, Some(args)))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["ok"], true, "{j}");
    }
    // Saved calculated columns and charts are listed before uninstall, and restored on enable.
    let saved = body_json(
        app.clone()
            .oneshot(authed_json_req(
                Method::POST,
                "/api/eval",
                Some(json!({
                    "formula":"=discount ([@[Money Amount]],0.05,3)","table":"Sales","save":"PV"
                })),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(saved["ok"], true, "{saved}");
    let chart = body_json(app.clone().oneshot(authed_json_req(Method::POST, "/api/chart", Some(json!({
        "table":"Sales__calc", "spec":{"mark":"bar","encodings":{"x":{"field":"Region"},"y":{"field":"PV","aggregate":"sum"}}},"save":"plugin_chart"
    })))).await.unwrap()).await;
    assert_eq!(chart["ok"], true, "{chart}");
    let listed = body_json(
        app.clone()
            .oneshot(authed_json_req(Method::GET, "/api/plugins", None))
            .await
            .unwrap(),
    )
    .await;
    let plugin = &listed["data"][0];
    assert_eq!(plugin["name"], "finance");
    assert_eq!(plugin["licence"], "Apache-2.0");
    assert_eq!(plugin["functions"][1]["args"], json!(["f64", "f64", "i64"]));
    assert_eq!(
        plugin["dependencies"].as_array().unwrap().len(),
        2,
        "{listed}"
    );
    for (uri, args) in [
        ("/api/query", json!({"sql":"SELECT discount(1,2)"})),
        (
            "/api/query",
            json!({"sql":"SELECT discount('text',0.05,3)"}),
        ),
        ("/api/eval", json!({"formula":"=discount(1,2)"})),
    ] {
        let j = body_json(
            app.clone()
                .oneshot(authed_json_req(Method::POST, uri, Some(args)))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["ok"], false, "{j}");
        let message = j["error"]["message"].as_str().unwrap();
        assert!(
            message.contains("finance") && message.contains("discount(f64, f64, i64)"),
            "{j}"
        );
    }
    let null = body_json(
        app.clone()
            .oneshot(authed_json_req(
                Method::POST,
                "/api/query",
                Some(json!({"sql":"SELECT discount(NULL,0.05,3)"})),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(null["data"]["rows"][0][0], Value::Null, "{null}");
    for enabled in [false, true] {
        let j = body_json(
            app.clone()
                .oneshot(authed_json_req(
                    Method::POST,
                    "/api/plugins/finance/enabled",
                    Some(json!({"enabled":enabled})),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["ok"], true, "{j}");
        let j = body_json(
            app.clone()
                .oneshot(authed_json_req(
                    Method::POST,
                    "/api/query",
                    Some(json!({"sql":"SELECT discount(100,0.05,3)"})),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(j["ok"], enabled, "{j}");
        let formula = body_json(
            app.clone()
                .oneshot(authed_json_req(
                    Method::POST,
                    "/api/eval",
                    Some(json!({"formula":"=discount(100,0.05,3)"})),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(formula["ok"], enabled, "{formula}");
        let session = body_json(
            app.clone()
                .oneshot(authed_json_req(
                    Method::POST,
                    "/api/query",
                    Some(json!({"sql":"SELECT marker FROM plugin_session"})),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(
            session["data"]["rows"][0][0], 42,
            "engine session was replaced: {session}"
        );

        if enabled {
            let calc = body_json(
                app.clone()
                    .oneshot(authed_json_req(
                        Method::POST,
                        "/api/query",
                        Some(json!({"sql":"SELECT PV FROM Sales__calc"})),
                    ))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(calc["ok"], true, "{calc}");
            assert!(
                (calc["data"]["rows"][0][0].as_f64().unwrap() - 100.0 / 1.05_f64.powi(3)).abs()
                    < 1e-8
            );
        }
    }
    let j = body_json(
        app.clone()
            .oneshot(authed_json_req(
                Method::DELETE,
                "/api/plugins/finance",
                None,
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j["ok"], true, "{j}");
    let j = body_json(
        app.oneshot(authed_json_req(
            Method::POST,
            "/api/query",
            Some(json!({"sql":"SELECT discount(100,0.05,3)"})),
        ))
        .await
        .unwrap(),
    )
    .await;
    assert_eq!(j["ok"], false, "{j}");
}

// ---------------------------------------------------------------- studio UX endpoints

async fn save_test_chart(app: &axum::Router, name: &str) {
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "table": "Sales",
                "spec": {
                    "mark": "bar",
                    "title": "Revenue by Region",
                    "encodings": {
                        "x": {"field": "Region"},
                        "y": {"field": "Money Amount", "aggregate": "sum"}
                    }
                },
                "save": name
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn chart_delete_returns_yaml_and_put_restores_it() {
    let (dir, app) = setup_app();
    save_test_chart(&app, "rev").await;
    assert!(dir.path().join("charts/rev.yaml").exists());

    let res = app
        .clone()
        .oneshot(authed_json_req(Method::DELETE, "/api/charts/rev", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["removed"], "rev");
    let yaml = j["data"]["yaml"].as_str().unwrap().to_string();
    assert!(yaml.contains("Revenue by Region"));
    assert!(!dir.path().join("charts/rev.yaml").exists());

    let list = body_json(
        app.clone()
            .oneshot(authed_json_req(Method::GET, "/api/charts", None))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(list["data"].as_array().unwrap().len(), 0);

    // Undo: restore the exact YAML
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::PUT,
            "/api/charts/rev",
            Some(json!({ "yaml": yaml })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/charts/rev", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["spec"]["title"], "Revenue by Region");
    assert_eq!(j["data"]["rows"], 5);
}

#[tokio::test]
async fn chart_delete_unknown_is_404_and_restore_rejects_bad_yaml() {
    let (_dir, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::DELETE, "/api/charts/nope", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::PUT,
            "/api/charts/bad",
            Some(json!({ "yaml": "mark: [unclosed" })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = app
        .oneshot(authed_json_req(
            Method::PUT,
            "/api/charts/bad%20name",
            Some(json!({ "yaml": "mark: bar" })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sample_data_loads_once_and_is_queryable() {
    let (_dir, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::POST, "/api/sample", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["table"], "sample_sales");
    assert_eq!(j["data"]["row_count"], 60);
    assert_eq!(j["data"]["already_loaded"], false);

    let res = app
        .clone()
        .oneshot(authed_json_req(Method::POST, "/api/sample", None))
        .await
        .unwrap();
    let j = body_json(res).await;
    assert_eq!(j["data"]["table"], "sample_sales");
    assert_eq!(j["data"]["already_loaded"], true);

    let res = app
        .oneshot(authed_json_req(
            Method::POST,
            "/api/tables/sample_sales/rows",
            Some(json!({"limit": 3})),
        ))
        .await
        .unwrap();
    let j = body_json(res).await;
    assert_eq!(j["data"]["columns"][0]["name"], "Year");
    assert_eq!(j["data"]["total_rows"], 60);
}

#[tokio::test]
async fn plugin_upload_requires_consent_and_valid_files() {
    let (_dir, app) = setup_app();
    for (file, consent) in [("plugin.toml", false), ("sales.csv", true)] {
        let manifest = include_str!("../../plugins/examples/finance-udf/plugin.toml");
        let body = format!("--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file}\"\r\n\r\n{manifest}\r\n--b\r\nContent-Disposition: form-data; name=\"consent\"\r\n\r\n{consent}\r\n--b--\r\n");
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/plugins/install")
            .header("x-kalq-token", TEST_TOKEN)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=b")
            .body(Body::from(body))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }
    let j = body_json(
        app.oneshot(authed_json_req(Method::GET, "/api/plugins", None))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(j["data"], json!([]));
}

// ---------------------------------------------------------------- chart studio: storytelling, views, export

async fn call(
    app: &axum::Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(authed_json_req(method, uri, body))
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn chart_response_discloses_meta_and_names_every_plotted_field() {
    let (_dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(
            json!({"table": "Sales", "spec": {"mark": "scatter", "encodings": {
            "x": {"field": "Units"}, "y": {"field": "Money Amount", "aggregate": "none"},
            "color": {"field": "Region"}, "size": {"field": "Units"}}}}),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let d = &j["data"];
    assert_eq!(d["meta"]["rows_source"], 5, "{d}");
    assert_eq!(d["meta"]["rows_plotted"], 5);
    assert_eq!(d["meta"]["sampled"], false);
    // the data table keeps one named column per encoded field, so a scatter is auditable
    let cols: Vec<&str> = d["table"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    for want in ["Units", "Money Amount", "Region"] {
        assert!(cols.contains(&want), "missing {want} in {cols:?}");
    }
    assert_eq!(d["table"]["rows"].as_array().unwrap().len(), 5);
    assert_eq!(d["table"]["total"], 5);
}

#[tokio::test]
async fn animated_chart_table_has_the_time_field_for_each_frame() {
    let (_dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(
            json!({"table": "Sales", "spec": {"mark": "scatter", "encodings": {
            "x": {"field": "Units"}, "y": {"field": "Money Amount", "aggregate": "none"},
            "time": {"field": "Units"}}}}),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let cols = j["data"]["table"]["columns"].as_array().unwrap();
    assert!(cols.iter().any(|c| c == "Units"), "{cols:?}");
}

#[tokio::test]
async fn views_persist_chart_and_validate() {
    let (dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/views",
        Some(json!({"name": "by_region", "sql": "SELECT Region, SUM(Units) AS units FROM Sales GROUP BY 1;"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["row_count"], 5);
    // persisted in project.yaml under views:
    let yaml = std::fs::read_to_string(dir.path().join("project.yaml")).unwrap();
    assert!(
        yaml.contains("views:") && yaml.contains("by_region"),
        "{yaml}"
    );
    // listed, describable, and chartable like a table
    let (_, l) = call(&app, Method::GET, "/api/views", None).await;
    assert_eq!(l["data"][0]["name"], "by_region");
    let (st, d) = call(&app, Method::GET, "/api/tables/by_region/describe", None).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["data"]["columns"].as_array().unwrap().len(), 2);
    let (st, c) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(
            json!({"table": "by_region", "spec": {"mark": "bar", "encodings": {
            "x": {"field": "Region"}, "y": {"field": "units", "aggregate": "sum"}}}}),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{c}");
    // a reopened project registers the view again
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    assert_eq!(
        ctx.engine
            .query("SELECT COUNT(*) FROM by_region")
            .unwrap()
            .rows[0][0],
        json!(5)
    );
    // validation: bad name, writes, table name clash
    for body in [
        json!({"name": "bad name", "sql": "SELECT 1"}),
        json!({"name": "v2", "sql": "DROP TABLE Sales"}),
        json!({"name": "Sales", "sql": "SELECT 1"}),
    ] {
        let (st, j) = call(&app, Method::POST, "/api/views", Some(body.clone())).await;
        assert_ne!(st, StatusCode::OK, "{body} -> {j}");
    }
    // removal
    let (st, _) = call(&app, Method::DELETE, "/api/views/by_region", None).await;
    assert_eq!(st, StatusCode::OK);
    let (_, l) = call(&app, Method::GET, "/api/views", None).await;
    assert_eq!(l["data"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn chart_over_sql_source_and_per_chart_html_export() {
    let (_dir, app) = setup_app();
    let spec = json!({"mark": "bar", "title": "Units", "encodings": {
        "x": {"field": "Region"}, "y": {"field": "Units", "aggregate": "sum"}}});
    // an unsaved spec exports as standalone HTML
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart/html",
            Some(json!({"sql": "SELECT * FROM Sales WHERE Units > 5", "spec": spec})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("Units.html"));
    let html =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>") && html.contains("echarts"));
    assert!(
        html.contains("function polishOption"),
        "exports apply the layout polish"
    );
    // a saved chart exports too
    let (st, _) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table": "Sales", "spec": spec, "save": "units_bar"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/charts/units_bar/html",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let (st, j) = call(&app, Method::GET, "/api/charts/nope/html", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND, "{j}");
}

#[tokio::test]
async fn probe_recognises_whole_number_columns() {
    let (_dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart/probe",
        Some(json!({"table": "Sales", "field": "Units"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["whole_number"], true);
    assert_eq!(j["data"]["distinct"], 5);
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/chart/probe",
        Some(json!({"sql": "SELECT Units + 0.5 AS u FROM Sales", "field": "u"})),
    )
    .await;
    assert_eq!(j["data"]["whole_number"], false);
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/chart/probe",
        Some(json!({"sql": "SELECT CAST(substr('2001-01-01', 1, 4) AS DOUBLE) AS year", "field": "year"})),
    )
    .await;
    assert_eq!(
        j["data"]["whole_number"], true,
        "calculated whole-number year"
    );
}

#[tokio::test]
async fn new_spec_fields_roundtrip_through_a_saved_chart() {
    let (_dir, app) = setup_app();
    let spec = json!({
        "mark": "bar", "title": "T", "subtitle": "sub", "source_note": "from sales.csv",
        "encodings": {"x": {"field": "Region"}, "y": {"field": "Units", "aggregate": "sum"}},
        "style": {"opacity": 0.5, "show_labels": true},
        "annotations": [{"kind": "yline", "y": 20, "label": "target"}],
        "top_n": {"channel": "x", "n": 3, "other_label": "Other"}
    });
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table": "Sales", "spec": spec, "save": "story"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = call(&app, Method::GET, "/api/charts/story", None).await;
    let s = &j["data"]["spec"];
    assert_eq!(s["subtitle"], "sub", "{s}");
    assert_eq!(s["source_note"], "from sales.csv", "{s}");
    assert_eq!(s["annotations"][0]["label"], "target", "{s}");
    assert_eq!(s["style"]["opacity"], 0.5, "{s}");
    assert_eq!(s["top_n"]["n"], 3, "{s}");
}

// ---------------------------------------------------------------- dashboards v2

const DASH_YAML: &str = r#"name: sales
title: Sales overview
version: 2
filters:
  - id: region
    field: Region
    label: Region
    kind: list
  - id: units
    field: Units
    label: Units
    kind: range
cross_filter: true
pages:
  - id: overview
    title: Overview
    columns: 12
    tiles:
      - id: total
        kind: kpi
        x: 0
        y: 0
        w: 3
        h: 2
        title: Revenue
        sql: 'SELECT Region, "Money Amount" AS v FROM Sales ORDER BY 1'
      - id: bars
        kind: chart
        x: 3
        y: 0
        w: 6
        h: 4
        chart: rev_by_region
      - id: tbl
        kind: table
        x: 0
        y: 4
        w: 6
        h: 3
        sql: 'SELECT Region, Units FROM Sales'
      - id: note
        kind: text
        x: 6
        y: 4
        w: 3
        h: 2
        markdown: '**hello**'
      - id: broken
        kind: chart
        x: 9
        y: 0
        w: 3
        h: 3
        chart: no_such_chart
"#;

async fn put_dash(app: &axum::Router) {
    save_test_chart(app, "rev_by_region").await;
    let (st, j) = call(
        app,
        Method::PUT,
        "/api/dashboards/sales",
        Some(json!({"yaml": DASH_YAML})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

fn tile<'a>(j: &'a Value, id: &str) -> &'a Value {
    j["data"]["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("tile {id} missing in {j}"))
}

#[tokio::test]
async fn dashboards_crud_roundtrip_and_v1_upgrade() {
    let (dir, app) = setup_app();
    let (_, j) = call(&app, Method::GET, "/api/dashboards", None).await;
    assert_eq!(j["data"], json!([]));
    put_dash(&app).await;
    let (_, j) = call(&app, Method::GET, "/api/dashboards", None).await;
    assert_eq!(j["data"][0]["name"], "sales");
    assert_eq!(j["data"][0]["title"], "Sales overview");
    let (st, j) = call(&app, Method::GET, "/api/dashboards/sales", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        j["data"]["dashboard"]["pages"][0]["tiles"][0]["id"],
        "total"
    );
    assert!(j["data"]["yaml"]
        .as_str()
        .unwrap()
        .contains("Sales overview"));
    // JSON body is serialised back to YAML on disk
    let mut d = j["data"]["dashboard"].clone();
    d["title"] = json!("Renamed");
    let (st, _) = call(
        &app,
        Method::PUT,
        "/api/dashboards/sales",
        Some(json!({"dashboard": d})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let on_disk = std::fs::read_to_string(dir.path().join("dashboards/sales.yaml")).unwrap();
    assert!(on_disk.contains("Renamed"));
    // bad names and bad yaml rejected
    let (st, _) = call(
        &app,
        Method::PUT,
        "/api/dashboards/..%2Fevil",
        Some(json!({"yaml": DASH_YAML})),
    )
    .await;
    assert_ne!(st, StatusCode::OK);
    let (st, _) = call(
        &app,
        Method::PUT,
        "/api/dashboards/bad",
        Some(json!({"yaml": "pages: [ : :"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // v1 flat list upgrades to one page
    std::fs::write(
        dir.path().join("dashboards/old.yaml"),
        "name: old\ncharts:\n  - rev_by_region\n  - other\n",
    )
    .unwrap();
    let (_, j) = call(&app, Method::GET, "/api/dashboards/old", None).await;
    let pages = j["data"]["dashboard"]["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["tiles"].as_array().unwrap().len(), 2);
    assert_eq!(pages[0]["tiles"][0]["chart"], "rev_by_region");
    // delete
    let (st, _) = call(&app, Method::DELETE, "/api/dashboards/sales", None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&app, Method::GET, "/api/dashboards/sales", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn dashboard_render_filters_narrow_and_errors_stay_per_tile() {
    let (_dir, app) = setup_app();
    put_dash(&app).await;
    let url = "/api/dashboards/sales/render";
    let (st, all) = call(&app, Method::POST, url, Some(json!({"page": "overview"}))).await;
    assert_eq!(st, StatusCode::OK, "{all}");
    assert_eq!(
        tile(&all, "tbl")["table"]["rows"].as_array().unwrap().len(),
        5
    );
    assert!(tile(&all, "bars")["option"].is_object());
    assert_eq!(tile(&all, "bars")["meta"]["fields"]["x"], "Region");
    assert_eq!(tile(&all, "bars")["meta"]["title"], "Revenue by Region");
    let kpi = &tile(&all, "total")["kpi"];
    assert_eq!(kpi["value"], 150.0, "last row (West) is 150: {kpi}");
    assert_eq!(kpi["delta"], 100.0);
    assert_eq!(kpi["spark"].as_array().unwrap().len(), 5);
    assert!(tile(&all, "broken")["error"].is_string());
    assert!(tile(&all, "bars")["error"].is_null());

    let (_, f) = call(
        &app,
        Method::POST,
        url,
        Some(json!({"page":"overview","filters":{"region":["North","East"]}})),
    )
    .await;
    assert_eq!(
        tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len(),
        2
    );

    let (_, f) = call(
        &app,
        Method::POST,
        url,
        Some(json!({"page":"overview","filters":{"units":[10,25]}})),
    )
    .await;
    assert_eq!(
        tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len(),
        3
    );

    // cross filter skips its origin tile
    let (_, f) = call(
        &app,
        Method::POST,
        url,
        Some(json!({"page":"overview","cross":[{"field":"Region","values":["South"],"from":"bars"}]})),
    )
    .await;
    assert_eq!(
        tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len(),
        1
    );

    assert_eq!(
        tile(&f, "bars")["option"]["series"][0]["data"]
            .as_array()
            .unwrap()
            .len(),
        tile(&all, "bars")["option"]["series"][0]["data"]
            .as_array()
            .unwrap()
            .len()
    );

    let (_, saved) = call(&app, Method::GET, "/api/dashboards/sales", None).await;
    let mut draft = saved["data"]["dashboard"].clone();
    draft["pages"][0]["tiles"][0]["sql"] = json!("SELECT 999::DOUBLE v");
    let (st, preview) = call(&app, Method::POST, url, Some(json!({"dashboard":draft}))).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(tile(&preview, "total")["kpi"]["value"], 999.0);
    let (_, saved_render) = call(&app, Method::POST, url, Some(json!({}))).await;
    assert_eq!(tile(&saved_render, "total")["kpi"]["value"], 150.0);

    let (st, _) = call(
        &app,
        Method::POST,
        "/api/dashboards/nope/render",
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn dashboard_filter_values_and_injection_is_inert() {
    let (_dir, app) = setup_app();
    put_dash(&app).await;
    let (st, j) = call(
        &app,
        Method::GET,
        "/api/dashboards/sales/filter-values/region",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let vals = j["data"]["values"].as_array().unwrap();
    assert_eq!(vals.len(), 5);
    assert!(vals.contains(&json!("North")));
    let (_, j) = call(
        &app,
        Method::GET,
        "/api/dashboards/sales/filter-values/units",
        None,
    )
    .await;
    assert_eq!(j["data"]["min"], 5.0);
    assert_eq!(j["data"]["max"], 25.0);
    let (st, _) = call(
        &app,
        Method::GET,
        "/api/dashboards/sales/filter-values/missing",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    for evil in [
        "x'; DROP TABLE Sales; --",
        "' OR '1'='1",
        "North') OR 1=1 --",
    ] {
        let (st, f) = call(
            &app,
            Method::POST,
            "/api/dashboards/sales/render",
            Some(json!({"page":"overview","filters":{"region":[evil]},
                         "cross":[{"field":"Region\"; DROP TABLE Sales; --","values":[evil]}]})),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{f}");
        assert_eq!(
            tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len(),
            0,
            "injection value must match nothing, not everything: {evil}"
        );
    }
    // the table survived
    let (_, f) = call(
        &app,
        Method::POST,
        "/api/dashboards/sales/render",
        Some(json!({"page":"overview"})),
    )
    .await;
    assert_eq!(
        tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len(),
        5
    );
    // non-numeric range bound is rejected per tile, not injected
    let (_, f) = call(
        &app,
        Method::POST,
        "/api/dashboards/sales/render",
        Some(json!({"page":"overview","filters":{"units":["0 OR 1=1","9"]}})),
    )
    .await;
    assert!(
        tile(&f, "tbl")["error"].is_string()
            || tile(&f, "tbl")["table"]["rows"].as_array().unwrap().len() == 5
    );
}

#[tokio::test]
async fn dashboard_offline_download() {
    let (_dir, app) = setup_app();
    put_dash(&app).await;
    // Snapshots are per tile: 32 region subsets x 16 unit ranges = 512 states for the data
    // tiles (under the 800-per-tile cap); the text tile needs one.
    let response = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/dashboards/sales/export",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains(r#""deps":["region","units"]"#));
    assert!(html.contains(r#""overview:note":{"deps":[],"states":{"[]":"#));
    let (_, saved) = call(&app, Method::GET, "/api/dashboards/sales", None).await;
    let mut dashboard = saved["data"]["dashboard"].clone();
    dashboard["filters"] = json!([]);
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/dashboards/sales",
        Some(json!({"dashboard": dashboard})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let response = app
        .clone()
        .oneshot(authed_json_req(
            Method::GET,
            "/api/dashboards/sales/export",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["content-type"],
        "text/html; charset=utf-8"
    );
    assert_eq!(
        response.headers()["content-disposition"],
        "attachment; filename=\"sales.html\""
    );
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains("\"states\""));
    assert!(html.contains("echarts"));
    // Studio's offline renderer is embedded and mounted.
    assert!(html.contains("KalqOffline.mount(payload"));
}

// ---------------------------------------------------------------- formula / table quality of life

#[tokio::test]
async fn formula_catalog_lists_documented_functions() {
    let (_dir, app) = setup_app();
    let (st, j) = call(&app, Method::GET, "/api/formulas", None).await;
    assert_eq!(st, StatusCode::OK);
    let docs = j["data"].as_array().unwrap();
    assert!(docs.len() > 20);
    let f = docs
        .iter()
        .find(|d| d["name"] == "SUMIFS")
        .expect("SUMIFS documented");
    assert!(f["signature"].as_str().unwrap().starts_with("SUMIFS("));
    assert!(!f["args"].as_array().unwrap().is_empty());
    assert!(!f["examples"].as_array().unwrap().is_empty());
    assert!(!f["description"].as_str().unwrap().is_empty());
    // the saved-formula list moved off this path
    let (st, j) = call(&app, Method::GET, "/api/saved-formulas", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(j["data"].is_array());
}

#[tokio::test]
async fn formula_validate_reports_ok_preview_and_errors() {
    let (_dir, app) = setup_app();
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/validate",
        Some(json!({"table":"Sales","formula":r#"=SUMIFS(Sales[Money Amount], Sales[Units], ">10")"#})),
    )
    .await;
    assert_eq!(j["data"]["ok"], true, "{j}");
    assert_eq!(j["data"]["preview"]["value"].as_f64().unwrap(), 400.0);
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/validate",
        Some(json!({"table":"Sales","formula":"=SUMM(Sales[Units])"})),
    )
    .await;
    assert_eq!(j["data"]["ok"], false);
    assert!(j["data"]["error"].as_str().is_some_and(|e| !e.is_empty()));
}

#[tokio::test]
async fn formula_complete_offers_functions_columns_and_signature() {
    let (_dir, app) = setup_app();
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/complete",
        Some(json!({"table":"Sales","text":"=SUMI","cursor":5})),
    )
    .await;
    let items = j["data"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|i| i["label"] == "SUMIFS" && i["kind"] == "function"),
        "{j}"
    );
    let text = "=SUMIFS(Sales[Money Amount], ";
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/complete",
        Some(json!({"table":"Sales","text":text,"cursor":text.len()})),
    )
    .await;
    assert_eq!(j["data"]["signature"]["name"], "SUMIFS");
    assert_eq!(j["data"]["signature"]["active_arg"], 1);
    let text = "=SUM(Sales[";
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/complete",
        Some(json!({"table":"Sales","text":text,"cursor":text.len()})),
    )
    .await;
    assert!(j["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["label"] == "Money Amount" && i["kind"] == "column"));
}

#[tokio::test]
async fn formula_intent_returns_previewed_candidates() {
    let (_dir, app) = setup_app();
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/formula/intent",
        Some(json!({"table":"Sales","text":"sum money amount where region is north"})),
    )
    .await;
    let c = j["data"]["candidates"].as_array().unwrap();
    assert!(!c.is_empty(), "{j}");
    assert!(c[0]["formula"]
        .as_str()
        .unwrap()
        .to_uppercase()
        .contains("SUMIFS"));
    assert_eq!(c[0]["preview"]["ok"], true, "{j}");
    assert_eq!(c[0]["preview"]["value"].as_f64().unwrap(), 100.0);
}

#[tokio::test]
async fn table_preview_guards_sql_before_using_it_as_a_relation() {
    let (_dir, app) = setup_app();
    let (status, response) = call(
        &app,
        Method::POST,
        "/api/tables/preview",
        Some(json!({"from": {"sql": "SELECT current_setting('threads') AS workers"}})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    assert_eq!(response["error"]["code"], "read_only");
}

#[tokio::test]
async fn create_table_with_filter_calc_and_preview() {
    let (_dir, app) = setup_app();
    let body = json!({
        "name": "BigSales",
        "from": {"table": "Sales"},
        "columns": ["Region", "Money Amount", "Units"],
        "filter": "=[@Units]>10",
        "calc": [{"name": "Net", "formula": "=[@[Money Amount]]*0.9"}],
        "materialize": false
    });
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/tables/preview",
        Some(body.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["row_count"], 2);
    let (st, j) = call(&app, Method::POST, "/api/tables", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["table"], "BigSales");
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/tables/BigSales/rows",
        Some(json!({"limit": 10})),
    )
    .await;
    assert_eq!(j["data"]["total_rows"], 2, "{j}");
    let names: Vec<_> = j["data"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["Region", "Money Amount", "Units", "Net"]);
    // the new table is listed (sidebar) and survives a reopen
    let (_, j) = call(&app, Method::GET, "/api/tables", None).await;
    assert!(
        j["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "BigSales"),
        "{j}"
    );
    // duplicate names are rejected
    let (st, _) = call(
        &app,
        Method::POST,
        "/api/tables",
        Some(json!({"name":"BigSales","from":{"table":"Sales"}})),
    )
    .await;
    assert_ne!(st, StatusCode::OK);
    // blank and pasted sources
    let (st, j) = call(&app, Method::POST, "/api/tables", Some(json!({"name":"Empty1","from":{"empty":[{"name":"id","type":"int"},{"name":"label","type":"text"}]}}))).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/tables",
        Some(json!({"name":"Pasted1","from":{"paste":"a,b\n1,x\n2,y\n"}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
}

#[tokio::test]
async fn calc_column_crud() {
    let (_dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/tables/Sales/calc",
        Some(json!({"name":"Net","formula":"=[@[Money Amount]]*0.9"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = call(&app, Method::GET, "/api/tables/Sales/calc", None).await;
    let list = j["data"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{j}");
    assert_eq!(list[0]["name"], "Net");
    assert!(list[0]["error"].is_null());
    // edit formula
    let (st, j) = call(
        &app,
        Method::PATCH,
        "/api/tables/Sales/calc/Net",
        Some(json!({"formula":"=[@[Money Amount]]*0.8"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    // rename
    let (st, j) = call(
        &app,
        Method::PATCH,
        "/api/tables/Sales/calc/Net",
        Some(json!({"name":"Net80"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, j) = call(&app, Method::GET, "/api/tables/Sales/calc", None).await;
    assert_eq!(j["data"][0]["name"], "Net80");
    assert!(j["data"][0]["formula"].as_str().unwrap().contains("0.8"));
    // the grid shows it
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/tables/Sales/rows",
        Some(json!({"limit": 5})),
    )
    .await;
    assert!(j["data"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["name"] == "Net80"));
    // delete
    let (st, j) = call(&app, Method::DELETE, "/api/tables/Sales/calc/Net80", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["removed"], true);
    let (_, j) = call(&app, Method::GET, "/api/tables/Sales/calc", None).await;
    assert!(j["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn saved_scalar_formulas_are_not_calc_columns() {
    let (_dir, app) = setup_app();
    call(
        &app,
        Method::POST,
        "/api/tables/Sales/calc",
        Some(json!({"name":"Net","formula":"=[@[Money Amount]]*0.9"})),
    )
    .await;
    // saved scalar formulas are not columns
    call(
        &app,
        Method::POST,
        "/api/eval",
        Some(json!({"formula":"=SUM(Sales[Units])","table":"Sales","save":"TotalUnits"})),
    )
    .await;
    let (_, j) = call(&app, Method::GET, "/api/tables/Sales/calc", None).await;
    assert_eq!(j["data"].as_array().unwrap().len(), 1, "{j}");
}

#[tokio::test]
async fn rows_accept_excel_style_criteria() {
    let (_dir, app) = setup_app();
    let count = |crit: &str, col: &str| {
        let app = app.clone();
        let body = json!({"limit": 50, "criteria": [{"column": col, "text": crit}]});
        async move {
            let (st, j) = call(&app, Method::POST, "/api/tables/Sales/rows", Some(body)).await;
            assert_eq!(st, StatusCode::OK, "{j}");
            (
                j["data"]["filtered_rows"].as_u64().unwrap(),
                j["data"]["total_rows"].as_u64().unwrap(),
            )
        }
    };
    assert_eq!(count(">10", "Units").await, (2, 5));
    assert_eq!(count("10..20", "Units").await, (2, 5));
    assert_eq!(count(">=8,<=10", "Units").await, (2, 5));
    assert_eq!(count("North|South", "Region").await, (2, 5));
    assert_eq!(count("No*", "Region").await, (1, 5));
    assert_eq!(count("<>YES", "Category 1").await, (2, 5));
    assert_eq!(count("north", "Region").await, (1, 5));
    // injection-looking text is just a literal
    assert_eq!(count("x' OR '1'='1", "Region").await, (0, 5));
    // criteria compose with column filters and sorting
    let (_, j) = call(
        &app,
        Method::POST,
        "/api/tables/Sales/rows",
        Some(json!({"criteria":[{"column":"Units","text":">5"}],"filters":[{"column":"Region","op":"neq","value":"West"}],"sort_col":"Units","sort_dir":"desc"})),
    )
    .await;
    assert_eq!(j["data"]["filtered_rows"], 3, "{j}");
    assert_eq!(j["data"]["rows"][0][0], "East");
}

// ---------------------------------------------------------------- data model (stopgap adapter)

fn setup_model_app() -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("ModelTest")).unwrap();
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    for (name, body) in [
        (
            "orders",
            "Order ID,Customer ID,Amount\n1,C1,10\n2,C1,20\n3,C2,30\n4,C9,40\n5,C3,50\n6,C1,60\n7,C2,70\n8,C3,80\n9,C4,90\n10,C1,100\n",
        ),
        (
            "customers",
            "Customer ID,Name\nC1,Ann\nC2,Bob\nC3,Cy\nC4,Di\n",
        ),
    ] {
        let csv = dir.path().join(format!("{name}.csv"));
        std::fs::write(&csv, body).unwrap();
        ops::import(
            &mut ctx,
            &ImportArgs {
                path: csv.display().to_string(),
                name: Some(name.into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let state = AppState::new(ctx, TEST_TOKEN.to_string());
    (dir, build_router(state))
}

#[tokio::test]
async fn model_lists_tables_and_marks_keys() {
    let (_d, app) = setup_model_app();
    let res = app
        .oneshot(authed_json_req(Method::GET, "/api/model", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    let tables = v["data"]["tables"].as_array().unwrap();
    assert_eq!(tables.len(), 2);
    let orders = tables.iter().find(|t| t["name"] == "orders").unwrap();
    assert_eq!(orders["kind"], "table");
    assert_eq!(orders["rows"], 10);
    let key = orders["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Customer ID")
        .unwrap();
    assert_eq!(key["is_key_guess"], true);
    assert!(v["data"]["relationships"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn model_suggests_then_creates_relationship_and_persists() {
    let (dir, app) = setup_model_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/model/suggest", None))
        .await
        .unwrap();
    let v = body_json(res).await;
    let s = &v["data"]["suggestions"][0];
    assert_eq!(s["relationship"]["from"]["table"], "orders");
    assert_eq!(s["relationship"]["to"]["table"], "customers");
    assert_eq!(s["relationship"]["to"]["column"], "Customer ID");
    assert!(s["confidence"].as_f64().unwrap() >= 0.8);
    assert!(!s["reason"].as_str().unwrap().is_empty());

    // dry run: analysis only, nothing saved.
    let body = json!({"from": {"table":"orders","column":"Customer ID"},
                      "to": {"table":"customers","column":"Customer ID"}, "dry_run": true});
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/model/relationships",
            Some(body),
        ))
        .await
        .unwrap();
    let v = body_json(res).await;
    assert_eq!(v["data"]["saved"], false);
    assert_eq!(v["data"]["analysis"]["detected_cardinality"], "many_to_one");
    assert_eq!(v["data"]["analysis"]["orphans"], 1);

    // Reverse orientation is re-oriented so the many side is the source.
    let body = json!({"from": {"table":"customers","column":"Customer ID"},
                      "to": {"table":"orders","column":"Customer ID"}});
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/model/relationships",
            Some(body),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    let rel = &v["data"]["relationship"];
    assert_eq!(rel["from"]["table"], "orders");
    assert_eq!(rel["cardinality"], "many_to_one");
    let id = rel["id"].as_str().unwrap().to_string();

    // Duplicate rejected.
    let body = json!({"from": {"table":"orders","column":"Customer ID"},
                      "to": {"table":"customers","column":"Customer ID"}});
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/model/relationships",
            Some(body),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Persisted in project.yaml, other keys intact.
    let yaml = std::fs::read_to_string(dir.path().join("project.yaml")).unwrap();
    assert!(yaml.contains("relationships:") && yaml.contains("name: ModelTest"));

    // Accepted relationships leave the suggestion list.
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/model/suggest", None))
        .await
        .unwrap();
    let v = body_json(res).await;
    assert!(v["data"]["suggestions"].as_array().unwrap().is_empty());

    // Patch: deactivate + both directions.
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::PATCH,
            &format!("/api/model/relationships/{id}"),
            Some(json!({"active": false, "cross_filter": "both"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/model", None))
        .await
        .unwrap();
    let v = body_json(res).await;
    assert_eq!(v["data"]["relationships"][0]["active"], false);
    assert_eq!(v["data"]["relationships"][0]["cross_filter"], "both");

    // Delete, then 404 on a repeat.
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::DELETE,
            &format!("/api/model/relationships/{id}"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .oneshot(authed_json_req(
            Method::DELETE,
            &format!("/api/model/relationships/{id}"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn model_layout_persists_and_validates() {
    let (_d, app) = setup_model_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::PUT,
            "/api/model/layout",
            Some(json!({"layout": {"orders": {"x": 120.4, "y": 40}}})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/model", None))
        .await
        .unwrap();
    let v = body_json(res).await;
    assert_eq!(v["data"]["layout"]["orders"]["x"], 120.0);
    let res = app
        .oneshot(authed_json_req(
            Method::PUT,
            "/api/model/layout",
            Some(json!({"layout": {"orders": {"x": "no"}}})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn model_rejects_unknown_columns_and_requires_token() {
    let (_d, app) = setup_model_app();
    let body = json!({"from": {"table":"orders","column":"Nope"},
                      "to": {"table":"customers","column":"Customer ID"}});
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/model/relationships",
            Some(body),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/model")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------- Clean (data cleansing)

fn setup_messy_app() -> (tempfile::TempDir, axum::Router) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("CleanTest")).unwrap();
    let csv =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/messy_sales.csv");
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("messy_sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let state = AppState::new(ctx, TEST_TOKEN.to_string());
    (dir, build_router(state))
}

fn clean_col<'a>(profile: &'a Value, name: &str) -> &'a Value {
    profile["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["column"] == name)
        .unwrap_or_else(|| panic!("no column {name} in {profile}"))
}

#[tokio::test]
async fn clean_profile_reports_quality_and_issues() {
    let (_d, app) = setup_messy_app();
    let (st, p) = call(&app, Method::GET, "/api/clean/profile/messy_sales", None).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let region = clean_col(&p, "Region");
    assert_eq!(region["rows"], 64);
    let kinds: Vec<&str> = region["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"whitespace"), "{kinds:?}");
    assert!(kinds.contains(&"mixed_case"), "{kinds:?}");
    assert!(kinds.contains(&"blanks"), "{kinds:?}");
    assert!(region["top_values"].as_array().unwrap().len() >= 4);
    // day-first text dates are read as dates on import,
    // so "Order Date" (dd/mm/yyyy) arrives as a DATE column, not as text to fix. Dates kept
    // as text are still detected: see clean_detects_day_first_dates_stored_as_text.
    let date = clean_col(&p, "Order Date");
    assert_eq!(date["inferred_type"], "date");
    assert_eq!(date["date_format"], Value::Null, "{date}");
    assert!(date["valid_pct"].as_f64().unwrap() > 95.0);
    let amount = clean_col(&p, "Amount");
    assert!(amount["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["kind"] == "outliers"));
    assert!(amount["histogram"]["counts"].as_array().unwrap().len() == 20);
    let country = clean_col(&p, "Country");
    assert!(country["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["kind"] == "near_duplicates"));
    let (st, one) = call(
        &app,
        Method::GET,
        "/api/clean/profile/messy_sales?column=Customer",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(one["data"]["column"], "Customer");
    let (st, _) = call(&app, Method::GET, "/api/clean/profile/nope", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn clean_suggest_lists_fixes_with_impact() {
    let (_d, app) = setup_messy_app();
    let (st, s) = call(&app, Method::GET, "/api/clean/suggest/messy_sales", None).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    let list = s["data"].as_array().unwrap();
    let kind = |k: &str| {
        list.iter()
            .find(|x| x["kind"] == k)
            .unwrap_or_else(|| panic!("no {k} in {s}"))
    };
    assert_eq!(kind("whitespace")["step"]["op"], "trim");
    assert!(kind("whitespace")["impact_rows"].as_i64().unwrap() > 0);
    // "Order Date" is imported as a DATE (see clean_profile_reports_quality_and_issues),
    // so there is no dates-as-text fix to offer for it.
    assert!(!list.iter().any(|x| x["kind"] == "dates_as_text"), "{s}");
    assert_eq!(kind("duplicates")["step"]["op"], "dedupe");
    assert!(kind("empty_rows")["impact_rows"].as_i64().unwrap() >= 1);
    let near = kind("near_duplicates");
    assert_eq!(near["column"], "Country");
    assert!(!near["step"]["mapping"].as_object().unwrap().is_empty());
    assert_eq!(kind("outliers")["column"], "Amount");
    assert!(list
        .iter()
        .any(|x| x["kind"] == "blanks" && x["column"] == "Customer"));
}

async fn preview(app: &axum::Router, steps: Value, upto: Option<i64>) -> Value {
    let (st, j) = call(
        app,
        Method::POST,
        "/api/clean/preview",
        Some(json!({"source": "messy_sales", "steps": steps, "upto": upto})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    j["data"].clone()
}

#[tokio::test]
async fn clean_preview_runs_many_ops_with_counts_and_highlights() {
    let (_d, app) = setup_messy_app();
    let steps = json!([
        {"op": "drop_nulls"},
        {"op": "dedupe"},
        {"op": "trim", "columns": ["Region", "Country"]},
        {"op": "case", "columns": ["Region"], "to": "title"},
        {"op": "change_type", "column": "Order Date", "to": "date", "format": "%d/%m/%Y"},
        {"op": "standardize", "column": "Country", "mapping": {"U.S.": "USA"}},
        {"op": "split", "column": "Customer", "by": " ", "into": ["First", "Last"]},
        {"op": "fill", "columns": ["Amount"], "strategy": "median"},
        {"op": "filter", "formula": "=[@Units]>2"},
        {"op": "calc", "name": "Net", "formula": "=[@Amount]*0.9"},
        {"op": "extract", "column": "Order Date", "parts": ["year", "month"]},
        {"op": "outliers", "column": "Amount", "method": "iqr", "threshold": 3, "action": "cap"},
        {"op": "rename", "map": {"Units": "Qty"}},
        {"op": "merge", "columns": ["First", "Last"], "into": "Full", "sep": "-"},
        {"op": "drop_columns", "columns": ["Category"]},
        {"op": "reorder", "columns": ["Order ID"]},
        {"op": "sql", "sql": "SELECT * FROM input WHERE Qty < 100"}
    ]);
    let p = preview(&app, steps.clone(), None).await;
    assert!(p["error"].is_null(), "{p}");
    assert_eq!(p["source_rows"], 64);
    let counts: Vec<i64> = p["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["rows_after"].as_i64().unwrap())
        .collect();
    assert!(counts[0] < 64, "empty row dropped: {counts:?}");
    assert!(counts[1] < counts[0], "duplicates dropped: {counts:?}");
    let names: Vec<&str> = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names[0], "Order ID");
    for n in ["Net", "Order Date year", "Order Date month", "Qty", "Full"] {
        assert!(names.contains(&n), "{n} in {names:?}");
    }
    assert!(!names.contains(&"First") && !names.contains(&"Category") && !names.contains(&"__rn"));
    // Highlights: step 3 (case) changes some Region cells.
    let p = preview(&app, steps.clone(), Some(3)).await;
    let changed = p["changed"].as_array().unwrap();
    assert!(
        changed.iter().any(|r| !r.as_array().unwrap().is_empty()),
        "{changed:?}"
    );
    let region_idx = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .position(|c| c["name"] == "Region")
        .unwrap();
    assert!(changed.iter().all(|r| r
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c[0] == json!(region_idx))));
    // Flagging outliers adds a Boolean column and keeps every row; capping keeps rows too.
    let p = preview(&app, json!([{"op": "outliers", "column": "Amount", "method": "iqr", "threshold": 3, "action": "flag"}]), None).await;
    assert!(p["error"].is_null(), "{p}");
    let names: Vec<&str> = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Amount outlier"), "{names:?}");
    assert_eq!(p["row_count"], 64);
    let p = preview(&app, json!([{"op": "outliers", "column": "Amount", "method": "iqr", "threshold": 3, "action": "drop"}]), None).await;
    assert_eq!(p["row_count"], 63, "one extreme outlier dropped");
    let p = preview(&app, json!([{"op": "unpivot", "id_columns": ["Order ID"], "value_columns": ["Amount", "Units"], "name": "k", "value": "v"}]), None).await;
    assert!(p["error"].is_null(), "{p}");
    let n = p["row_count"].as_i64().unwrap();
    assert!((100..=128).contains(&n), "unpivot skips blanks: {n}");
    let p = preview(&app, json!([{"op": "pivot", "index": ["Region"], "column": "Category", "values": "Amount", "agg": "sum"}]), None).await;
    assert!(p["error"].is_null(), "{p}");
    // Source preview (-1) has the raw rows.
    let p = preview(&app, steps, Some(-1)).await;
    assert_eq!(p["row_count"], 64);
    assert_eq!(p["rows"].as_array().unwrap().len(), 64);
}

#[tokio::test]
async fn clean_preview_reports_step_errors_inline() {
    let (_d, app) = setup_messy_app();
    let steps = json!([
        {"op": "trim", "columns": ["Region"]},
        {"op": "trim", "columns": ["NoSuchColumn"]},
        {"op": "case", "columns": ["Region"], "to": "upper"},
        {"op": "teleport"}
    ]);
    let p = preview(&app, steps, None).await;
    assert_eq!(p["error"]["index"], 1);
    assert!(p["error"]["message"]
        .as_str()
        .unwrap()
        .contains("NoSuchColumn"));
    let s = p["steps"].as_array().unwrap();
    assert!(s[0]["error"].is_null());
    assert!(s[1]["error"].as_str().unwrap().contains("unknown column"));
    assert_eq!(s[2]["skipped"], true);
    assert_eq!(p["shown_upto"], 0);
    let p = preview(&app, json!([{"op": "teleport"}]), None).await;
    assert!(p["steps"][0]["error"]
        .as_str()
        .unwrap()
        .contains("unknown step op"));
    // Disabled steps are skipped, so a broken disabled step does no harm.
    let p = preview(
        &app,
        json!([{"op": "trim", "columns": ["Nope"], "enabled": false}]),
        None,
    )
    .await;
    assert!(p["error"].is_null(), "{p}");
}

#[tokio::test]
async fn clean_save_as_view_reopen_edit_and_delete() {
    let (dir, app) = setup_messy_app();
    let steps = json!([
        {"op": "drop_nulls"},
        {"op": "dedupe"},
        {"op": "trim", "columns": ["Region"]},
        {"op": "change_type", "column": "Order Date", "to": "date", "format": "%d/%m/%Y"}
    ]);
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/queries/messy_sales_clean",
        Some(json!({"source": "messy_sales", "steps": steps, "materialize": false})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["rows_before"], 64);
    let after = j["data"]["rows_after"].as_i64().unwrap();
    assert!(after < 64 && after > 40, "{after}");
    // Queryable as a table with real types.
    let (st, d) = call(
        &app,
        Method::GET,
        "/api/tables/messy_sales_clean/describe",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let ty = |n: &str| {
        d["data"]["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == n)
            .unwrap()["type"]
            .clone()
    };
    assert_eq!(ty("Order Date"), "DATE");
    assert!(d["data"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["name"] != "__rn"));
    // Stored in project.yaml under `queries:` and other keys survive.
    let yaml = std::fs::read_to_string(dir.path().join("project.yaml")).unwrap();
    assert!(
        yaml.contains("queries:") && yaml.contains("messy_sales_clean") && yaml.contains("tables:"),
        "{yaml}"
    );
    // Another op that saves the project (chart/view save) must not lose the query.
    let (st, _) = call(
        &app,
        Method::POST,
        "/api/views",
        Some(json!({"name": "other_view", "sql": "SELECT 1 AS x"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, list) = call(&app, Method::GET, "/api/queries", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list["data"].as_array().unwrap().len(), 1);
    // Reopen, edit steps (disable one, add one) and save again.
    let (st, q) = call(&app, Method::GET, "/api/queries/messy_sales_clean", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(q["data"]["source"], "messy_sales");
    let mut steps2 = q["data"]["steps"].as_array().unwrap().clone();
    assert_eq!(steps2.len(), 4);
    steps2[1]["enabled"] = json!(false);
    steps2.push(json!({"op": "filter", "column": "Units", "criteria": ">10"}));
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/queries/messy_sales_clean",
        Some(json!({"source": "messy_sales", "steps": steps2})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (_, c) = call(
        &app,
        Method::POST,
        "/api/query",
        Some(json!({"sql": "SELECT min(Units) AS m FROM messy_sales_clean"})),
    )
    .await;
    assert!(c["data"]["rows"][0][0].as_i64().unwrap() > 10, "{c}");
    // Broken steps are rejected with the step number, nothing is saved.
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/queries/bad_one",
        Some(json!({"source": "messy_sales", "steps": [{"op": "trim", "columns": ["Nope"]}]})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(
        j["error"]["message"].as_str().unwrap().contains("step 1"),
        "{j}"
    );
    let (st, _) = call(
        &app,
        Method::PUT,
        "/api/queries/bad%20name",
        Some(json!({"source": "messy_sales", "steps": []})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // Delete removes the query and its view.
    let (st, _) = call(&app, Method::DELETE, "/api/queries/messy_sales_clean", None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&app, Method::GET, "/api/queries/messy_sales_clean", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(
        &app,
        Method::GET,
        "/api/tables/messy_sales_clean/describe",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn clean_materialize_and_profile_after_steps() {
    let (dir, app) = setup_messy_app();
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/queries/messy_frozen",
        Some(json!({"source": "messy_sales", "materialize": true,
                    "steps": [{"op": "drop_nulls"}, {"op": "dedupe"}]})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["materialized"], true);
    assert!(dir
        .path()
        .join("data/cleaned/messy_frozen.parquet")
        .exists());
    let (_, c) = call(
        &app,
        Method::POST,
        "/api/query",
        Some(json!({"sql": "SELECT count(*) FROM messy_frozen"})),
    )
    .await;
    assert_eq!(c["data"]["rows"][0][0], j["data"]["rows_after"]);
    // Profiling the query output reflects the steps (no more whitespace after trim).
    let (st, p) = call(
        &app,
        Method::POST,
        "/api/clean/profile",
        Some(json!({"source": "messy_sales", "steps": [{"op": "trim", "columns": ["Region"]}]})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let region = clean_col(&p, "Region");
    assert!(!region["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["kind"] == "whitespace"));
    let (st, s) = call(
        &app,
        Method::POST,
        "/api/clean/suggest",
        Some(json!({"source": "messy_sales", "steps": [{"op": "trim"}]})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(!s["data"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["kind"] == "whitespace"));
}

#[tokio::test]
async fn clean_endpoints_require_token() {
    let (_d, app) = setup_messy_app();
    for uri in ["/api/clean/profile/messy_sales", "/api/queries"] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[tokio::test]
async fn cancel_endpoint_and_concurrent_reads() {
    let (_d, app) = setup_app();
    let (r1, r2, r3) = tokio::join!(
        app.clone()
            .oneshot(authed_json_req(Method::GET, "/api/tables", None)),
        app.clone().oneshot(authed_json_req(
            Method::GET,
            "/api/tables/Sales/describe",
            None
        )),
        app.clone()
            .oneshot(authed_json_req(Method::POST, "/api/cancel", None)),
    );
    assert_eq!(r1.unwrap().status(), StatusCode::OK);
    assert_eq!(r2.unwrap().status(), StatusCode::OK);
    let cancel_res = r3.unwrap();
    assert_eq!(cancel_res.status(), StatusCode::OK);
    let j = body_json(cancel_res).await;
    assert_eq!(j["data"]["cancelled"], true);
}

#[tokio::test]
async fn measures_crud_eval_and_formula_explain() {
    let (_d, app) = setup_app();
    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/measures",
            Some(json!({
                "name": "Total Sales",
                "table": "Sales",
                "formula": "=SUM(Sales[Money Amount])",
                "description": "Sum of Money Amount"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["ok"], true);

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/measures/Total%20Sales/eval",
            Some(json!({"filter": "\"Category 1\" = 'YES'"})),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert_eq!(j["data"]["value"].as_f64(), Some(500.0));

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "table": "Sales",
                "mark": "bar",
                "x": "Region",
                "y": "measure:Total Sales"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::POST,
            "/api/formula/explain",
            Some(json!({
                "table": "Sales",
                "formula": "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")"
            })),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let j = body_json(res).await;
    assert!(!j["data"]["plain_english"].as_str().unwrap().is_empty());
    assert!(!j["data"]["nodes"].as_array().unwrap().is_empty());

    let res = app
        .clone()
        .oneshot(authed_json_req(Method::GET, "/api/model/health", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let res = app
        .clone()
        .oneshot(authed_json_req(
            Method::DELETE,
            "/api/measures/Total%20Sales",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

// ---------------------------------------------------------------- maps, field kinds, visuals

fn setup_geo_app() -> (tempfile::TempDir, axum::Router) {
    let (dir, _) = setup_app();
    let csv = dir.path().join("places.csv");
    std::fs::write(
        &csv,
        "country,city,lat,lon,longitude,day,year,amount,active,note\n\
         United States,New York,40.7,-74.0,286.0,2024-01-05,2020,10.5,true,short\n\
         USA,Boston,42.4,-71.1,288.9,2024-02-05,2021,4.5,false,short\n\
         Germany,Berlin,52.5,13.4,13.4,2024-03-05,2022,7,true,short\n\
         Czechia,Prague,50.1,14.4,14.4,2024-04-05,2023,3,true,short\n\
         Narnia,Cair Paravel,0,0,0,2024-05-05,2024,1,false,short\n",
    )
    .unwrap();
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("Places".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let state = AppState::new(ctx, TEST_TOKEN.to_string());
    (dir, build_router(state))
}

#[tokio::test]
async fn field_kinds_detects_country_coordinates_time_and_measures() {
    let (_dir, app) = setup_geo_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/fields/kinds",
        Some(json!({"table":"Places"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let kinds: std::collections::HashMap<String, (String, String)> = j["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            assert!(f["type"].is_string());
            (
                f["name"].as_str().unwrap().to_string(),
                (
                    f["kind"].as_str().unwrap().to_string(),
                    f["role"].as_str().unwrap().to_string(),
                ),
            )
        })
        .collect();
    let k = |n: &str| kinds[n].0.as_str();
    assert_eq!(k("country"), "country");
    assert_eq!(k("city"), "category");
    assert_eq!(k("lat"), "latitude");
    assert_eq!(k("lon"), "longitude");
    // 0–360 longitudes (common in climate/ocean data) are still longitudes.
    assert_eq!(k("longitude"), "longitude");
    assert_eq!(k("day"), "time");
    assert_eq!(k("year"), "time");
    assert_eq!(k("amount"), "number");
    assert_eq!(kinds["amount"].1, "measure");
    assert_eq!(kinds["country"].1, "dimension");
    assert_eq!(k("active"), "boolean");
    // SQL source with renamed columns: country detected from values, not the name.
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/fields/kinds",
        Some(json!({"sql":"SELECT country AS place, repeat('lorem ipsum ', 6) AS body FROM Places WHERE country <> 'Narnia'"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"][0]["kind"], "country");
    assert_eq!(j["data"][1]["kind"], "text");
}

#[tokio::test]
async fn choropleth_by_country_names_merges_aliases_and_reports_unmatched() {
    let (_dir, app) = setup_geo_app();
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table":"Places","spec":{"mark":"choropleth","encodings":{"geo":{"field":"country"},"color":{"field":"amount"}}}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let data = j["data"]["option"]["series"][0]["data"]
        .as_array()
        .unwrap()
        .clone();
    let usa = data.iter().find(|d| d["name"] == "USA").expect("USA row");
    assert_eq!(usa["value"], 15.0, "United States + USA summed: {data:?}");
    assert!(data.iter().any(|d| d["name"] == "CZE"));
    assert_eq!(j["data"]["meta"]["unmatched_geo"], 1);
    // The Studio's ECharts bundle registers the world map itself.
    let res = app
        .clone()
        .oneshot(
            Request::get("/vendor/echarts.min.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let js = res.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&js).contains("echarts.registerMap('world'"));
    // geo_scatter on lat/lon still renders.
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table":"Places","spec":{"mark":"geo_scatter","encodings":{"latitude":{"field":"lat"},"longitude":{"field":"lon"},"size":{"field":"amount"}}}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["option"]["series"][0]["coordinateSystem"], "geo");
    assert!(j["data"]["meta"].get("unmatched_geo").is_none());
    // New echarts-gl marks compile through the API.
    for (mark, ty) in [
        ("globe", "scatter3D"),
        ("surface3d", "surface"),
        ("line3d", "line3D"),
    ] {
        let enc = if mark == "globe" {
            json!({"latitude":{"field":"lat"},"longitude":{"field":"lon"}})
        } else if mark == "surface3d" {
            json!({"x":{"field":"lon"},"y":{"field":"lat"},"z":{"field":"amount"}})
        } else {
            json!({"x":{"field":"lon"},"y":{"field":"lat"},"z":{"field":"amount"},"time":{"field":"day"}})
        };
        let (st, j) = call(
            &app,
            Method::POST,
            "/api/chart",
            Some(json!({"table":"Places","spec":{"mark":mark,"encodings":enc}})),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{mark}: {j}");
        assert_eq!(j["data"]["option"]["series"][0]["type"], ty, "{mark}");
    }
}

#[tokio::test]
async fn visuals_crud_builtins_and_rendering() {
    let (dir, app) = setup_app();
    let (st, j) = call(&app, Method::GET, "/api/visuals", None).await;
    assert_eq!(st, StatusCode::OK);
    let names: Vec<&str> = j["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(&names[..4], ["waterfall", "dumbbell", "lollipop", "slope"]);
    assert!(j["data"]
        .as_array()
        .unwrap()
        .iter()
        .all(|d| d["builtin"] == true));

    // Built-in names are reserved.
    let def = json!({"name":"waterfall","label":"X","slots":[{"id":"a","label":"A","kind":"number"}],"option":{}});
    let (st, _) = call(&app, Method::PUT, "/api/visuals/waterfall", Some(def)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    let (st, _) = call(&app, Method::DELETE, "/api/visuals/waterfall", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Validation.
    let bad = json!({"name":"bars","slots":[{"id":"v","kind":"number"}],"option":{"tooltip":{"formatter":"<script>x</script>"}}});
    let (st, _) = call(&app, Method::PUT, "/api/visuals/bars", Some(bad)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let mismatch = json!({"name":"other","slots":[{"id":"v","kind":"number"}],"option":{}});
    let (st, _) = call(&app, Method::PUT, "/api/visuals/bars", Some(mismatch)).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Create a project visual and render it.
    let def = json!({
        "name":"bars","label":"Bars","description":"Simple bars","group":"Mine",
        "slots":[{"id":"cat","label":"Category","kind":"category","required":true},
                 {"id":"val","label":"Amount","kind":"number","required":true,"aggregate":"sum"}],
        "option":{"xAxis":{"type":"category","name":"{{slot.cat}}"},"yAxis":{"type":"value","name":"{{slot.val}}"},
                  "series":[{"type":"bar","encode":{"x":"cat","y":"val"}}]}
    });
    let (st, j) = call(&app, Method::PUT, "/api/visuals/bars", Some(def)).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"], json!({"ok":true,"name":"bars"}));
    assert!(dir.path().join("visuals/bars.json").exists());
    let (st, j) = call(&app, Method::GET, "/api/visuals/bars", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(j["data"]["builtin"], false);
    let (_, j) = call(&app, Method::GET, "/api/visuals", None).await;
    assert_eq!(
        j["data"].as_array().unwrap().last().unwrap()["name"],
        "bars"
    );

    let spec = json!({"mark":"custom","visual":"bars","encodings":{"slots":{"cat":{"field":"Region"},"val":{"field":"Money Amount"}}}});
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table":"Sales","spec":spec,"save":"bars_chart"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let opt = &j["data"]["option"];
    assert_eq!(opt["xAxis"]["name"], "Region");
    assert_eq!(opt["dataset"]["source"][0], json!(["cat", "val"]));
    assert_eq!(opt["dataset"]["source"][1][0], "Central");
    assert_eq!(opt["dataset"]["source"][1][1].as_f64(), Some(80.0));
    assert!(j["data"]["meta"]["aggregated"].as_bool().unwrap());

    // Missing required slot -> friendly error.
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table":"Sales","spec":{"mark":"custom","visual":"bars","encodings":{"slots":{"cat":{"field":"Region"}}}}})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(j["error"]["message"], "Fill the Amount slot");

    // Built-in waterfall through the API.
    let (st, j) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({"table":"Sales","spec":{"mark":"custom","visual":"waterfall","theme":"dark","encodings":{"slots":{"category":{"field":"Region"},"value":{"field":"Units"}}}}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let src = j["data"]["option"]["dataset"]["source"].as_array().unwrap();
    assert_eq!(src.last().unwrap()[0], "Total");
    assert_eq!(src.last().unwrap()[5], 63.0);

    // Saved chart renders from the project (saved option + HTML export + dashboard export).
    let (st, j) = call(&app, Method::GET, "/api/charts/bars_chart", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    assert_eq!(j["data"]["option"]["series"][0]["encode"]["y"], "val");
    for uri in ["/api/charts/bars_chart/html", "/api/dashboard/html"] {
        let res = app
            .clone()
            .oneshot(authed_json_req(Method::GET, uri, None))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{uri}");
        let html = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
            .unwrap();
        assert!(html.contains("\"cat\""), "{uri}");
    }

    // Delete.
    let (st, _) = call(&app, Method::DELETE, "/api/visuals/bars", None).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(&app, Method::DELETE, "/api/visuals/bars", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = call(&app, Method::GET, "/api/visuals/bars", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn large_upload_streams_past_default_body_limit_and_cleans_staging() {
    let (d, app) = setup_app();
    // ~12 MB CSV: far above axum's 2 MB default body limit.
    let mut csv = String::from("id,label,amount\n");
    let mut i = 0u64;
    while csv.len() < 12 * 1024 * 1024 {
        csv.push_str(&format!("{i},row-{i},{}.5\n", i % 997));
        i += 1;
    }
    let res = app
        .clone()
        .oneshot(multipart_upload("big.csv", csv.as_bytes()))
        .await
        .unwrap();
    let st = res.status();
    let v = body_json(res).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["data"]["rows"]
            .as_u64()
            .or(v["data"]["row_count"].as_u64()),
        Some(i),
        "{v}"
    );
    let uploads = d.path().join(".cache/uploads");
    let leftovers = std::fs::read_dir(&uploads).map(|r| r.count()).unwrap_or(0);
    assert_eq!(leftovers, 0, "staged upload not removed");
}

#[tokio::test]
async fn clean_detects_day_first_dates_stored_as_text() {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("CleanDates")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE txt_dates AS SELECT * FROM (VALUES \
             ('11/03/2024', 1), ('28/03/2024', 2), ('02/02/2024', 3), ('13/12/2024', 4), (NULL, 5)) t(d, n)",
        )
        .unwrap();
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let (st, p) = call(&app, Method::GET, "/api/clean/profile/txt_dates", None).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let d = clean_col(&p, "d");
    assert_eq!(d["inferred_type"], "date", "{d}");
    assert_eq!(d["date_format"], "%d/%m/%Y", "{d}");
    let (st, s) = call(&app, Method::GET, "/api/clean/suggest/txt_dates", None).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    let fix = s["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["kind"] == "dates_as_text")
        .unwrap_or_else(|| panic!("no dates_as_text in {s}"));
    assert_eq!(fix["step"]["format"], "%d/%m/%Y");
}

// ---------------------------------------------------------------- dashboard parameters

const PARAM_DASH_YAML: &str = r#"name: params
parameters:
  - {id: region, label: Region, kind: select, values: {sql: "SELECT DISTINCT Region FROM Sales ORDER BY 1"}, default: North}
  - {id: measure, label: Measure, kind: select, options: [{label: Revenue, value: '"Money Amount"', format: {prefix: "$"}}, {label: Units, value: Units}]}
  - {id: regions, label: Regions, kind: multi, values: {sql: "SELECT DISTINCT Region FROM Sales ORDER BY 1"}, default: [East, West], max: 3}
pages:
  - id: main
    tiles:
      - {id: total, kind: kpi, title: "{{measure.label}} in {{region.label}}", sql: "SELECT sum({{measure}}) v FROM Sales WHERE Region = {{region}}", on_click: {set: measure, value: Units}}
      - {id: top, kind: rank, sql: "SELECT Region label, {{measure}} value FROM Sales WHERE Region IN {{regions}} ORDER BY 2 DESC", limit: 2}
"#;

#[tokio::test]
async fn dashboard_params_endpoint_render_and_rejection() {
    let (_dir, app) = setup_app();
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/dashboards/params",
        Some(json!({ "yaml": PARAM_DASH_YAML })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let (st, j) = call(&app, Method::GET, "/api/dashboards/params/params", None).await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let p = j["data"].as_array().unwrap();
    assert_eq!(p[0]["id"], "region");
    assert_eq!(
        p[0]["values"],
        json!(["Central", "East", "North", "South", "West"])
    );
    assert!(p[0]["options"].is_null());
    assert_eq!(p[1]["options"][0]["label"], "Revenue");
    assert!(p[1]["values"].is_null());
    assert_eq!(p[1]["default"], "\"Money Amount\"");
    assert_eq!(p[2]["kind"], "multi");
    assert_eq!(p[2]["default"], json!(["East", "West"]));
    assert_eq!(p[2]["max"], 3);
    assert_eq!(p[2]["play"], false);
    let url = "/api/dashboards/params/render";
    let (st, j) = call(
        &app,
        Method::POST,
        url,
        Some(json!({"params":{"region":"East","measure":"Units","regions":["North","South"]}})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{j}");
    let total = tile(&j, "total");
    assert_eq!(total["kpi"]["value"], 25.0, "{total}");
    assert_eq!(total["title"], "Units in East");
    assert_eq!(total["on_click"], json!({"set":"measure","value":"Units"}));
    assert_eq!(
        tile(&j, "top")["rank"],
        json!({"rows":[{"label":"North","value":10},{"label":"South","value":5}],"total":2})
    );
    let (_, j) = call(&app, Method::POST, url, Some(json!({}))).await;
    assert_eq!(tile(&j, "total")["kpi"]["value"], 100.0);
    assert_eq!(tile(&j, "total")["format"]["prefix"], "$");
    for bad in [
        json!({"region":"North' OR '1'='1"}),
        json!({"measure":"1; DROP TABLE Sales"}),
        json!({"regions":["North","South","East","West"]}),
        json!({"nope":1}),
    ] {
        let (st, j) = call(&app, Method::POST, url, Some(json!({ "params": bad }))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}: {j}");
        assert!(j["error"]["message"].is_string());
    }
    let (st, _) = call(&app, Method::GET, "/api/dashboards/nope/params", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // invalid parameter definitions are rejected on save with a friendly message
    let (st, j) = call(
        &app,
        Method::PUT,
        "/api/dashboards/bad",
        Some(json!({ "yaml": PARAM_DASH_YAML.replace("default: [East, West]", "default: [Atlantis]") })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{j}");
    assert!(j["error"]["message"].as_str().unwrap().contains("Atlantis"));
}

/// saving a chart over a dynamic PIVOT (no `IN` list) is refused with 400
/// `invalid_sql` and a message naming `IN (...)`, not 403 `read_only`; a real read-only refusal
/// (a statement that is not a SELECT) keeps 403 `read_only`.
#[tokio::test]
async fn saved_dynamic_pivot_is_invalid_sql_not_read_only() {
    let (dir, app) = setup_app();
    let save = |sql: &str| {
        authed_json_req(
            Method::POST,
            "/api/chart",
            Some(json!({
                "sql": sql,
                "spec": {"mark": "bar", "encodings": {"x": {"field": "Category 1"}, "y": {"field": "North"}}},
                "save": "dyn"
            })),
        )
    };
    let res = app
        .clone()
        .oneshot(save(
            "PIVOT Sales ON Region USING sum(Units) GROUP BY \"Category 1\"",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let body = body_json(res).await;
    assert_eq!(body["error"]["code"], "invalid_sql", "{body}");
    assert!(
        body["error"]["message"].as_str().unwrap().contains("IN ("),
        "{body}"
    );
    assert!(!dir.path().join("charts/dyn.yaml").exists());
    let res = app
        .clone()
        .oneshot(save("DELETE FROM Sales"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await["error"]["code"], "read_only");
    // a write that mentions pivot stays 403 read_only, never 400 invalid_sql.
    for sql in [
        "WITH p AS (PIVOT Sales ON Region USING sum(Units)) DELETE FROM Sales",
        "WITH pivot AS (SELECT 1) DELETE FROM Sales",
        "WITH s AS (SELECT 1) INSERT INTO pivot VALUES (1)",
    ] {
        let res = app.clone().oneshot(save(sql)).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{sql}");
        assert_eq!(body_json(res).await["error"]["code"], "read_only", "{sql}");
    }
}

/// the studio's copy offer carries no CLI command, and an outside file written as
/// an absolute path is shown relative to the project; the CLI message keeps its hint.
#[tokio::test]
async fn bundle_copy_offer_is_studio_worded_with_project_relative_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("B")).unwrap();
    std::fs::create_dir_all(dir.path().join("shared")).unwrap();
    let outside = dir.path().join("shared/outside.csv");
    std::fs::write(&outside, "s\nout\n").unwrap();
    let mut p = kalq_core::Project::load(&root).unwrap();
    p.add_table(kalq_core::TableDef {
        name: "Ext".into(),
        source: kalq_core::Source {
            path: Some(
                kalq_core::paths::canonical(&outside)
                    .unwrap()
                    .display()
                    .to_string(),
            ),
            ..Default::default()
        },
        format: kalq_core::Format::Csv,
        options: Default::default(),
        schema: None,
    })
    .unwrap();
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let cli = ops::bundle(&ctx, &dir.path().join("b.zip")).unwrap_err();
    assert!(cli.message.contains("kalq bundle --copy-outside"), "{cli}");
    let app = build_router(AppState::new(ctx, TEST_TOKEN.to_string()));
    let res = app
        .oneshot(authed_json_req(Method::GET, "/api/bundle", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let j = body_json(res).await;
    let msg = j["error"]["message"].as_str().unwrap();
    assert!(!msg.contains("kalq bundle"), "{msg}");
    assert!(!msg.contains("studio"), "{msg}");
    let rel = std::path::Path::new("..")
        .join("shared")
        .join("outside.csv");
    assert!(msg.contains(&format!("'Ext' ({})", rel.display())), "{msg}");
    assert!(!msg.contains(&dir.path().display().to_string()), "{msg}");
}

#[tokio::test]
async fn generated_chart_rank_reaches_live_and_saved_options() {
    let (_dir, app) = setup_app();
    let (status, live) = call(
        &app,
        Method::POST,
        "/api/chart",
        Some(json!({
            "table": "Sales",
            "save": "ranked_regions",
            "spec": {
                "mark": "bar",
                "encodings": {
                    "x": {"field": "Region"},
                    "y": {"field": "Units", "aggregate": "sum"}
                },
                "top_n": {"channel": "x", "n": 2, "other_label": "Other"}
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{live}");
    let (status, saved) = call(&app, Method::GET, "/api/charts/ranked_regions", None).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    for response in [live, saved] {
        assert_eq!(
            response["data"]["option"]["xAxis"]["data"],
            json!(["East", "West", "Other"])
        );
    }
}

#[cfg(not(feature = "db-connect"))]
#[tokio::test]
async fn release_database_upload_refuses() {
    let (_dir, app) = setup_app();
    let response = app
        .oneshot(multipart_upload("History", b"SQLite format 3\0synthetic"))
        .await
        .unwrap();
    assert!(!response.status().is_success());
    let value = body_json(response).await;
    assert_eq!(value["error"]["message"], kalq_core::DATABASE_UNAVAILABLE);
}

/// Every Studio data route tells the user about failed calculated rows.
#[tokio::test]
async fn failed_formula_rows_are_reported_by_every_studio_route() {
    let (_dir, app) = setup_app();
    let post = |url: &'static str, body: Value| call(&app, Method::POST, url, Some(body));
    let (st, saved) = post(
        "/api/eval",
        json!({"formula": "=[@Units]/([@Units]-10)", "table": "Sales", "save": "Ratio"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{saved}");
    let want = json!(["Sales.Ratio: 1 row has an error and is left out of totals"]);
    assert_eq!(saved["data"]["warnings"], want);
    let sql = "SELECT Region, Ratio FROM Sales__calc";
    let spec =
        json!({"mark": "bar", "encodings": {"x": {"field": "Region"}, "y": {"field": "Ratio"}}});
    for (url, body) in [
        ("/api/tables/Sales/rows", json!({"limit": 5})),
        ("/api/query", json!({"sql": sql})),
        (
            "/api/chart",
            json!({"sql": sql, "spec": spec, "save": "ratio"}),
        ),
    ] {
        let (st, out) = post(url, body).await;
        assert_eq!(st, StatusCode::OK, "{url}: {out}");
        assert_eq!(out["data"]["warnings"], want, "{url}");
    }
    let (st, out) = call(&app, Method::GET, "/api/charts/ratio", None).await;
    assert_eq!(st, StatusCode::OK, "{out}");
    assert_eq!(out["data"]["warnings"], want);
}
