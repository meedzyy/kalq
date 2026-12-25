//! a dynamic PIVOT (no `IN` list) in saved SQL gets its own `invalid_sql` code and
//! an actionable message instead of `read_only`; real read-only refusals keep `read_only`; and one
//! bad saved chart does not fail the whole legacy `kalq dashboard` render.
use kalq_cli::ops::{self, ChartArgs, DashboardArgs, ImportArgs};
use kalq_cli::Ctx;

fn project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("t")).unwrap();
    std::fs::write(
        d.path().join("sales.csv"),
        "Region,Product,Amount\nEast,Widget,10\nWest,Widget,20\nEast,Gadget,5\n",
    )
    .unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("sales.csv").display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, ctx)
}

fn save(ctx: &mut Ctx, name: &str, sql: &str, y: &str) -> kalq_cli::Result<ops::ChartOptionOut> {
    ops::chart_option(
        ctx,
        &ChartArgs {
            sql: Some(sql.into()),
            mark: Some("bar".into()),
            x: Some("Product".into()),
            y: Some(y.into()),
            save: Some(name.into()),
            ..Default::default()
        },
    )
}

const DYNAMIC: [&str; 4] = [
    "PIVOT Sales ON Region USING sum(Amount) GROUP BY Product",
    "pivot Sales on Region using sum(Amount) group by Product;",
    "-- note\nWITH s AS (SELECT * FROM Sales) PIVOT s ON Region USING sum(Amount) GROUP BY Product",
    "SELECT * FROM (PIVOT Sales ON Region USING sum(Amount) GROUP BY Product)",
];

/// Saving a chart over a dynamic PIVOT is still refused, but with `invalid_sql` and a message that
/// says to add `IN (...)`, not "read-only mode".
#[test]
fn saved_dynamic_pivot_says_add_an_in_list() {
    let (d, mut ctx) = project();
    for sql in DYNAMIC {
        let err = save(&mut ctx, "dyn", sql, "East").unwrap_err();
        assert_eq!(err.code, "invalid_sql", "{sql}: {err:?}");
        assert!(err.message.contains("IN ("), "{sql}: {}", err.message);
        assert!(
            err.message.contains("ON Region IN ('East', 'West')")
                || err.message.contains("IN ('a', 'b')"),
            "an example: {}",
            err.message
        );
        assert!(!err.message.contains("read-only"), "{}", err.message);
        assert!(
            !err.message.contains("serialized to json"),
            "{}",
            err.message
        );
    }
    assert!(!d.path().join("charts/dyn.yaml").exists());
    // The same PIVOT with an IN list saves.
    save(
        &mut ctx,
        "fixed",
        "PIVOT Sales ON Region IN ('East', 'West') USING sum(Amount) GROUP BY Product",
        "East",
    )
    .unwrap();
}

/// Statements that are not one SELECT keep `read_only`; plain syntax errors are `invalid_sql`.
#[test]
fn other_refusals_keep_their_codes() {
    let (_d, mut ctx) = project();
    for sql in [
        "DELETE FROM Sales",
        "SELECT 1 AS Product, 2 AS East; SELECT 3",
        "CREATE TABLE \"pivot\" AS SELECT 1",
        "INSERT INTO Sales SELECT * FROM Sales WHERE Region = 'pivot'",
        "UPDATE Sales SET Region = 'x' WHERE Product IN (SELECT Product FROM Sales PIVOT_x)",
    ] {
        let err = save(&mut ctx, "bad", sql, "East").unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
    }
    let err = save(&mut ctx, "bad", "SELEC Product FROM Sales", "East").unwrap_err();
    assert_eq!(err.code, "invalid_sql", "{err:?}");
    assert!(err.message.contains("syntax error"), "{}", err.message);
}

/// a write statement keeps `read_only` (403) even when it mentions `pivot` and
/// even when DuckDB reports it as a syntax error; write intent is classified first.
#[test]
fn writes_mentioning_pivot_stay_read_only() {
    let (_d, mut ctx) = project();
    for sql in [
        "WITH p AS (PIVOT Sales ON Region USING sum(Amount)) DELETE FROM Sales",
        "WITH pivot AS (SELECT 1) DELETE FROM Sales",
        "WITH s AS (SELECT 1) INSERT INTO pivot VALUES (1)",
        "WITH s AS (SELECT 1) UPDATE Sales SET pivot = 1",
        "WITH s AS (SELECT * FROM Sales PIVOT_WIDER x) INSERT INTO Sales SELECT 1",
    ] {
        let err = save(&mut ctx, "bad", sql, "East").unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
    }
}

/// Unsaved queries keep accepting a dynamic PIVOT (owner default).
#[test]
fn unsaved_dynamic_pivot_still_runs() {
    let (_d, mut ctx) = project();
    let r = ops::chart_option(
        &mut ctx,
        &ChartArgs {
            sql: Some(DYNAMIC[0].into()),
            mark: Some("bar".into()),
            x: Some("Product".into()),
            y: Some("East".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(r.rows, 2);
}

/// One saved chart whose SQL is refused shows its error in its own card; the others render.
#[test]
fn legacy_dashboard_renders_around_a_bad_chart() {
    let (d, mut ctx) = project();
    save(
        &mut ctx,
        "good",
        "SELECT Product, sum(Amount) AS total FROM Sales GROUP BY 1",
        "total",
    )
    .unwrap();
    // A hand-written saved chart with a dynamic PIVOT.
    std::fs::write(
        d.path().join("charts/bad.yaml"),
        "mark: bar\ntitle: Bad pivot\nencodings:\n  x: {field: Product}\n  y: {field: East}\nsource:\n  sql: \"PIVOT Sales ON Region USING sum(Amount) GROUP BY Product\"\n",
    )
    .unwrap();
    let mut project = ctx.project.clone();
    project.charts.push(kalq_core::ChartDef {
        name: "bad".into(),
        spec_path: "charts/bad.yaml".into(),
    });
    project.save().unwrap();
    let ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    let out = d.path().join("dash.html");
    let r = ops::dashboard(
        &ctx,
        &DashboardArgs {
            charts: None,
            out: out.clone(),
            title: None,
        },
    )
    .unwrap();
    assert_eq!(r.charts, vec!["good".to_string(), "bad".to_string()]);
    let failed = serde_json::to_value(&r).unwrap()["failed"].clone();
    assert_eq!(failed.as_array().map(Vec::len), Some(1), "{failed}");
    assert_eq!(failed[0]["chart"], "bad");
    assert_eq!(failed[0]["code"], "invalid_sql");
    let html = std::fs::read_to_string(&out).unwrap();
    assert!(html.contains("kalq-chart-0"), "the good chart renders");
    assert!(
        html.contains("kalq-card-error"),
        "the bad one shows an error card"
    );
    assert!(html.contains("IN ("), "with the actionable message");
    // The studio's legacy dashboard HTML takes the same path.
    let html = ops::dashboard_html(&ctx, None, None).unwrap();
    assert!(html.contains("kalq-chart-0") && html.contains("kalq-card-error"));
    // Only bad charts: still an error, nothing to show.
    let err = ops::dashboard(
        &ctx,
        &DashboardArgs {
            charts: Some(vec!["bad".into()]),
            out: d.path().join("only-bad.html"),
            title: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_sql");
}

/// N3: `kalq chart` without `--out` writes into the project's `.cache/charts/`, never into the
/// current working directory (which may be a repository).
#[test]
fn chart_without_out_writes_into_project_cache_not_cwd() {
    let (d, _ctx) = project();
    let cwd = tempfile::tempdir().unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(cwd.path())
        .args(["--json", "--project"])
        .arg(d.path())
        .args([
            "chart", "Sales", "--mark", "bar", "--x", "Product", "--y", "Amount",
        ])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        std::fs::read_dir(cwd.path()).unwrap().count(),
        0,
        "cwd stays clean"
    );
    let written = std::path::PathBuf::from(v["data"]["out"].as_str().unwrap());
    let cache = kalq_core::paths::canonical(d.path())
        .unwrap()
        .join(".cache/charts");
    assert_eq!(written, cache.join("chart.html"), "{v}");
    assert!(written.exists());
    // An explicit --out is still relative to the working directory.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(cwd.path())
        .arg("--project")
        .arg(d.path())
        .args([
            "chart",
            "Sales",
            "--mark",
            "bar",
            "--x",
            "Product",
            "--y",
            "Amount",
            "--out",
            "here.html",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(cwd.path().join("here.html").exists());
}

fn kalq_chart(
    project: &std::path::Path,
    cwd: &std::path::Path,
    extra: &[&str],
) -> serde_json::Value {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(cwd)
        .args(["--json", "--project"])
        .arg(project)
        .args([
            "chart", "Sales", "--mark", "bar", "--x", "Product", "--y", "Amount",
        ])
        .args(extra)
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
        panic!(
            "not JSON: {} {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// the default `.cache/charts/<file>` output never writes through a link at its
/// last component, whether the link points outside the project or at another project file.
#[cfg(unix)]
#[test]
fn chart_cache_output_refuses_a_symlinked_leaf() {
    let (d, _ctx) = project();
    let cwd = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join("victim.txt");
    std::fs::write(&victim, "keep me").unwrap();
    let charts = d.path().join(".cache/charts");
    std::fs::create_dir_all(&charts).unwrap();
    std::os::unix::fs::symlink(&victim, charts.join("chart.html")).unwrap();
    let v = kalq_chart(d.path(), cwd.path(), &[]);
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "forbidden", "{v}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
    assert!(std::fs::symlink_metadata(charts.join("chart.html"))
        .unwrap()
        .file_type()
        .is_symlink());

    // A link to a file inside the project is not written through either.
    let yaml = d.path().join("project.yaml");
    let before = std::fs::read_to_string(&yaml).unwrap();
    std::os::unix::fs::symlink(&yaml, charts.join("inside.html")).unwrap();
    let v = kalq_chart(d.path(), cwd.path(), &["--save", "inside"]);
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(std::fs::read_to_string(&yaml).unwrap(), before);
    assert!(std::fs::read_dir(cwd.path()).unwrap().next().is_none());
}

/// a --save name that is a path is refused before any path is built, and
/// nothing is written outside the project.
#[test]
fn chart_save_name_must_be_a_plain_name() {
    let (d, _ctx) = project();
    let cwd = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let abs = outside.path().join("x").display().to_string();
    for name in ["../x", "../../x", abs.as_str(), "a/b", "..", "."] {
        let v = kalq_chart(d.path(), cwd.path(), &["--save", name]);
        assert_eq!(v["ok"], false, "{name}: {v}");
        assert_eq!(v["error"]["code"], "invalid", "{name}: {v}");
    }
    assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
    assert!(std::fs::read_dir(cwd.path()).unwrap().next().is_none());
    assert!(!d.path().join(".cache/x.html").exists());
    assert!(!d.path().join("x.html").exists());
    // A plain name still works and lands in the cache.
    let v = kalq_chart(d.path(), cwd.path(), &["--save", "ok_name"]);
    assert_eq!(v["ok"], true, "{v}");
    assert!(d.path().join(".cache/charts/ok_name.html").is_file());
}

/// in a studio session an explicit --out inside the project is confined by its
/// folder and its last component is not followed, so a link there (even to a project file) is
/// refused; a plain new file still works.
#[cfg(unix)]
#[test]
fn studio_out_inside_project_refuses_a_symlinked_leaf() {
    let (d, mut ctx) = project();
    let yaml = d.path().join("project.yaml");
    let before = std::fs::read_to_string(&yaml).unwrap();
    std::fs::create_dir_all(d.path().join("output")).unwrap();
    std::os::unix::fs::symlink(&yaml, d.path().join("output/link.html")).unwrap();
    let args = |out: &str| ChartArgs {
        table: Some("Sales".into()),
        mark: Some("bar".into()),
        x: Some("Product".into()),
        y: Some("Amount".into()),
        out: Some(out.into()),
        ..Default::default()
    };
    let err = ops::chart_in_project(&mut ctx, &args("output/link.html")).unwrap_err();
    assert_eq!(err.code, "forbidden", "{err:?}");
    assert_eq!(std::fs::read_to_string(&yaml).unwrap(), before);
    let ok = ops::chart_in_project(&mut ctx, &args("output/plain.html")).unwrap();
    assert!(ok.out.unwrap().ends_with("output/plain.html"));
    assert!(d.path().join("output/plain.html").is_file());
    let err = ops::chart_in_project(&mut ctx, &args("../escape.html")).unwrap_err();
    assert_eq!(err.code, "forbidden", "{err:?}");
}

/// a `kalq chart` that fails leaves no empty `.cache/charts` folder behind.
#[test]
fn failed_chart_creates_no_cache_folder() {
    let (d, _ctx) = project();
    let cwd = tempfile::tempdir().unwrap();
    let v = kalq_chart(d.path(), cwd.path(), &["--color", "NoSuchColumn"]);
    assert_eq!(v["ok"], false, "{v}");
    assert!(!d.path().join(".cache/charts").exists());
}
