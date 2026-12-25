//! The Air feature paths (custom visuals, dashboard parameters, offline export)
//! keep the HEAD side's saved-SQL validation and project containment.
use kalq_cli::ops::{self, ChartArgs, ImportArgs};
use kalq_cli::Ctx;
use serde_json::Value;

fn project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("t")).unwrap();
    std::fs::write(d.path().join("a.csv"), "x,v\nA,1\nB,2\n").unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("a.csv").display().to_string(),
            name: Some("A".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, ctx)
}

/// A path as text inside double quotes in YAML, where a backslash starts an escape: Windows also
/// takes forward slashes.
fn in_yaml(path: &std::path::Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn custom_visual(name: &str) -> Value {
    let mut v =
        serde_json::to_value(kalq_viz::visual::builtin_visual("lollipop").unwrap()).unwrap();
    let o = v.as_object_mut().unwrap();
    o.remove("builtin");
    o.insert("name".into(), Value::from(name));
    v
}

/// A saved custom-visual chart whose SQL reads a file is refused (saved SQL is validated).
#[test]
fn saved_custom_visual_chart_sql_is_validated() {
    let (d, ctx) = project();
    // Write the saved chart directly: mark custom with a built-in visual and file-reading SQL.
    let leak = d.path().join("a.csv");
    std::fs::create_dir_all(d.path().join("charts")).unwrap();
    std::fs::write(
        d.path().join("charts/evil.yaml"),
        format!(
            "mark: custom\nvisual: lollipop\nencoding:\n  slots:\n    category: {{field: x}}\n    value: {{field: v, aggregate: sum}}\nsource:\n  sql: \"SELECT * FROM read_csv('{}')\"\n",
            in_yaml(&leak)
        ),
    )
    .unwrap();
    let mut project = ctx.project.clone();
    project.charts.push(kalq_core::ChartDef {
        name: "evil".into(),
        spec_path: "charts/evil.yaml".into(),
    });
    project.save().unwrap();
    let ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    let err = ops::chart_saved_option(&ctx, "evil").unwrap_err();
    assert_eq!(err.code, "read_only", "{err:?}");
}

/// Saving a chart from the builder validates its SQL even without `validate_sql`.
#[test]
fn saving_a_chart_validates_its_sql() {
    let (d, mut ctx) = project();
    let err = ops::chart_option(
        &mut ctx,
        &ChartArgs {
            sql: Some(format!(
                "SELECT * FROM read_csv('{}')",
                d.path().join("a.csv").display()
            )),
            mark: Some("bar".into()),
            x: Some("x".into()),
            y: Some("v".into()),
            save: Some("s".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "read_only", "{err:?}");
    assert!(!d.path().join("charts/s.yaml").exists());
}

/// Project visual types round-trip inside the project.
#[test]
fn project_visual_round_trip() {
    let (_d, mut ctx) = project();
    ops::visual_put(&mut ctx, "mine", &custom_visual("mine")).unwrap();
    assert_eq!(ops::visual_get(&ctx, "mine").unwrap().name, "mine");
    assert!(ops::visual_list(&ctx)
        .unwrap()
        .iter()
        .any(|v| v.name == "mine"));
    ops::visual_delete(&mut ctx, "mine").unwrap();
    assert!(ops::visual_get(&ctx, "mine").is_err());
}

/// A `visuals` folder linked out of the project is neither read nor written.
#[cfg(unix)]
#[test]
fn visuals_folder_linked_outside_the_project_is_refused() {
    let (d, mut ctx) = project();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        outside.path().join("mine.json"),
        serde_json::to_string(&custom_visual("mine")).unwrap(),
    )
    .unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join("visuals")).unwrap();
    assert_eq!(ops::visual_get(&ctx, "mine").unwrap_err().code, "forbidden");
    // B3: the linked folder is not listed through either.
    assert_eq!(ops::visual_list(&ctx).unwrap_err().code, "forbidden");
    assert!(ops::visual_put(&mut ctx, "other", &custom_visual("other")).is_err());
    assert!(ops::visual_delete(&mut ctx, "mine").is_err());
    let mut left: Vec<_> = std::fs::read_dir(outside.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    left.sort();
    assert_eq!(left, vec![std::ffi::OsString::from("mine.json")]);
}

/// Dashboard parameter values (`values: {sql}`) are validated like any saved SQL.
#[test]
fn dashboard_parameter_values_sql_is_validated() {
    let (d, ctx) = project();
    let dash = kalq_core::Dashboard::from_yaml(&format!(
        "parameters:\n- id: p\n  kind: select\n  values: {{sql: \"SELECT * FROM read_csv('{}')\"}}\npages:\n- id: main\n  tiles: []\n",
        in_yaml(&d.path().join("a.csv"))
    ))
    .unwrap();
    let err = ops::dashboards::put(&ctx, "d", &dash).unwrap_err();
    assert!(err.message.contains("parameter 'p' values"), "{err:?}");
    assert!(!d.path().join("dashboards/d.yaml").exists());
}

/// Offline export runs tile SQL through the same validation. The tile reads `data/a.csv`,
/// which the locked catalog itself may read, so only SQL validation can refuse it (A5).
#[test]
fn offline_export_validates_tile_sql() {
    let (d, ctx) = project();
    let data_file = d.path().join("data/a.csv");
    assert!(data_file.is_file());
    std::fs::create_dir_all(d.path().join("dashboards")).unwrap();
    std::fs::write(
        d.path().join("dashboards/x.yaml"),
        format!(
            "pages:\n- id: main\n  tiles:\n  - id: t\n    kind: table\n    sql: \"SELECT * FROM read_csv('{}')\"\n",
            in_yaml(&data_file)
        ),
    )
    .unwrap();
    let payload = ops::dashboards::export_payload(&ctx, "x").unwrap();
    let state = &payload["tiles"]["main:t"]["states"]["[]"];
    assert!(state.get("table").is_none(), "{state}");
    assert!(
        state["error"]
            .as_str()
            .is_some_and(|e| e.contains("disabled in read-only mode")),
        "{state}"
    );
}

fn star() -> (tempfile::TempDir, Ctx) {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = Ctx::open(tmp.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE fact AS SELECT * FROM (VALUES ('AUS',10),('NZL',5),('USA',60)) t(iso3,v); \
             CREATE TABLE dim AS SELECT * FROM (VALUES ('AUS','Oceania'),('NZL','Oceania'),('USA','Americas')) t(iso3,grp); \
             CREATE TABLE dim2 AS SELECT iso3, 'X' grp FROM dim",
        )
        .unwrap();
    for to in ["dim", "dim2"] {
        ops::model::relationship_add(
            &mut ctx,
            &serde_json::json!({"from":{"table":"fact","column":"iso3"},"to":{"table":to,"column":"iso3"},"cardinality":"many_to_one"}),
        )
        .unwrap();
    }
    (tmp, ctx)
}

/// B4: a click on a parameterized tile is resolved through that tile's own (substituted)
/// source, on the rendered page, so the ambiguous `grp` (dim / dim2) is disambiguated.
#[test]
fn cross_filter_source_uses_substituted_tile_on_the_rendered_page() {
    let (_tmp, ctx) = star();
    let d = kalq_core::Dashboard::from_yaml(
        r#"parameters:
- {id: minv, kind: select, values: [0, 1], default: 0}
pages:
- id: main
  tiles:
  - {id: bygrp, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim USING (iso3) WHERE v >= {{minv}} GROUP BY grp"}
  - {id: k, kind: kpi, sql: "SELECT sum(v) v FROM fact"}
- id: other
  tiles:
  - {id: bygrp, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim2 USING (iso3) GROUP BY grp"}
"#,
    )
    .unwrap();
    ops::dashboards::put(&ctx, "p", &d).unwrap();
    let req = serde_json::json!({"page": "main", "cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]});
    let r = ops::dashboards::render(&ctx, "p", &serde_json::from_value(req).unwrap()).unwrap();
    let k = r["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "k")
        .unwrap();
    assert_eq!(k["kpi"]["value"], 15.0, "{r}");
}

/// B5: SQL ending in a `--` line comment still works where it is wrapped as a subquery.
#[test]
fn trailing_line_comment_survives_subquery_wrapping() {
    let (_d, ctx) = project();
    let kinds = ops::field_kinds(
        &ctx,
        &ops::FieldKindsArgs {
            sql: Some("SELECT x, v FROM A -- all rows".into()),
            ..Default::default()
        },
        true,
    )
    .unwrap();
    assert_eq!(kinds.len(), 2);
    let dash = kalq_core::Dashboard::from_yaml(
        "parameters:\n- id: p\n  kind: select\n  values: {sql: \"SELECT x FROM A -- the x values\"}\npages:\n- id: main\n  tiles: []\n",
    )
    .unwrap();
    ops::dashboards::put(&ctx, "c", &dash).unwrap();
    let params = ops::dashboards::params(&ctx, "c").unwrap();
    assert_eq!(params[0]["values"], serde_json::json!(["A", "B"]));
}
