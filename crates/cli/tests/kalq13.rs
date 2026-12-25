//! Day-first (31/12/2026) text dates on import.
//! Synthetic data only, in temp folders.
use kalq_cli::ops::{self, ImportArgs};
use kalq_cli::Ctx;
use kalq_engine::{DateOrder, EngineConfig};
use std::path::{Path, PathBuf};

/// `dmy` can only be day-first (13/04), `mdy` only month-first (04/13), `amb` is ambiguous.
const CSV: &str = "id,dmy,mdy,amb,iso\n\
    1,13/04/2026,04/13/2026,03/04/2026,2026-04-03\n\
    2,03/04/2026,03/04/2026,05/06/2026,2026-04-13\n";

fn project() -> (tempfile::TempDir, PathBuf, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(dir.path().join("d.csv"), CSV).unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    (dir, root, ctx)
}

fn import(ctx: &mut Ctx, dir: &Path, order: Option<&str>) -> ops::ImportOut {
    ops::import(
        ctx,
        &ImportArgs {
            path: dir.join("d.csv").display().to_string(),
            name: Some("d".into()),
            date_order: order.map(Into::into),
            ..Default::default()
        },
    )
    .unwrap()
}

fn one(ctx: &Ctx, sql: &str) -> String {
    let r = ctx.engine.query_checked(sql).unwrap();
    r.rows[0][0].as_str().unwrap_or_default().to_owned()
}

fn ty(out: &ops::ImportOut, col: &str) -> String {
    out.columns
        .iter()
        .find(|c| c.name == col)
        .unwrap()
        .ty
        .clone()
}

#[test]
fn import_reads_03_04_2026_as_3_april_by_default() {
    let (dir, root, mut ctx) = project();
    let out = import(&mut ctx, dir.path(), None);
    assert_eq!(out.date_order, DateOrder::Auto);
    assert_eq!(ty(&out, "amb"), "DATE");
    assert_eq!(ty(&out, "dmy"), "DATE");
    assert_eq!(ty(&out, "mdy"), "DATE");
    let orders: Vec<_> = out
        .dates
        .iter()
        .map(|d| (d.column.as_str(), d.order))
        .collect();
    assert!(orders.contains(&("amb", DateOrder::Dmy)), "{orders:?}");
    assert!(orders.contains(&("dmy", DateOrder::Dmy)), "{orders:?}");
    assert!(orders.contains(&("mdy", DateOrder::Mdy)), "{orders:?}");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(
        one(&ctx, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id = 1"),
        "2026-04-03"
    );
    // 13/04/2026 and 04/13/2026 columns: each detected, so 03/04/2026 differs between them.
    assert_eq!(
        one(&ctx, "SELECT CAST(dmy AS VARCHAR) FROM d WHERE id = 2"),
        "2026-04-03"
    );
    assert_eq!(
        one(&ctx, "SELECT CAST(mdy AS VARCHAR) FROM d WHERE id = 2"),
        "2026-03-04"
    );
    assert!(one(&ctx, "SELECT CAST(iso AS VARCHAR) FROM d WHERE id = 2").starts_with("2026-04-13"));
    // The default is not written into the project, and no text override was saved for dates.
    let yaml = std::fs::read_to_string(root.join("project.yaml")).unwrap();
    assert!(!yaml.contains("date_order"), "{yaml}");
    assert!(!yaml.contains("VARCHAR"), "{yaml}");
}

#[test]
fn explicit_mdy_is_saved_and_survives_reopen_and_snapshot_rebuild() {
    let (dir, root, mut ctx) = project();
    let out = import(&mut ctx, dir.path(), Some("mdy"));
    assert_eq!(out.date_order, DateOrder::Mdy);
    assert_eq!(
        one(&ctx, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id = 1"),
        "2026-03-04"
    );
    // 13/04/2026 is not month-first: that column stays text, with a warning.
    assert_eq!(ty(&out, "dmy"), "VARCHAR");
    assert!(
        out.warnings.iter().any(|w| w.contains("'dmy'")),
        "{:?}",
        out.warnings
    );
    let yaml = std::fs::read_to_string(root.join("project.yaml")).unwrap();
    assert!(yaml.contains("date_order: mdy"), "{yaml}");
    drop(ctx);

    // Reopen (cached snapshot), then rebuild the snapshot from scratch: same order.
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert_eq!(
        one(&ctx, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id = 1"),
        "2026-03-04"
    );
    drop(ctx);
    let snaps = root.join(".cache/snapshots");
    for f in std::fs::read_dir(&snaps).unwrap().flatten() {
        std::fs::remove_file(f.path()).unwrap();
    }
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(
        std::fs::read_dir(&snaps).unwrap().count() > 0,
        "snapshot not rebuilt"
    );
    assert_eq!(
        one(&ctx, "SELECT CAST(amb AS VARCHAR) FROM d WHERE id = 1"),
        "2026-03-04"
    );
    assert_eq!(ctx.engine.date_columns(None, "d")[0].order, DateOrder::Mdy);
}

#[test]
fn unknown_date_order_is_refused_before_anything_is_imported() {
    let (dir, root, mut ctx) = project();
    let err = ops::import(
        &mut ctx,
        &ImportArgs {
            path: dir.path().join("d.csv").display().to_string(),
            date_order: Some("dym".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.message.contains("date order"), "{}", err.message);
    assert!(ctx.project.tables.is_empty());
    assert!(!root.join("data/d.csv").exists());
}

#[test]
fn cli_flag_and_import_summary_show_the_chosen_order() {
    let (dir, root, ctx) = project();
    drop(ctx);
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
            .arg("--project")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let csv = dir.path().join("d.csv");
    let csv = csv.to_str().unwrap();
    let out = run(&["import", csv, "--name", "d"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("date order: auto"), "{text}");
    assert!(text.contains("amb read as DATE day-first"), "{text}");
    assert!(text.contains("mdy read as DATE month-first"), "{text}");

    let out = run(&[
        "--json",
        "import",
        csv,
        "--name",
        "e",
        "--date-order",
        "ymd",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["data"]["date_order"], "ymd", "{j}");

    let out = run(&["import", csv, "--name", "f", "--date-order", "dym"]);
    assert!(!out.status.success());
}

/// The date order is refused (not saved, nothing imported) for URLs and for
/// formats Kalq does not convert text dates in.
#[test]
fn date_order_is_refused_where_it_does_not_apply() {
    let (dir, root, mut ctx) = project();
    let parquet = dir.path().join("p.parquet");
    // Written with a plain in-memory engine (the project catalog cannot write files).
    kalq_engine::Engine::open_memory()
        .unwrap()
        .exec(&format!(
            "COPY (SELECT 1 AS id, '03/04/2026' AS d) TO '{}' (FORMAT parquet)",
            parquet.display()
        ))
        .unwrap();
    let json = dir.path().join("j.json");
    std::fs::write(&json, r#"[{"d": "03/04/2026"}]"#).unwrap();
    let cases = [
        "https://example.invalid/data.csv".to_string(),
        parquet.display().to_string(),
        json.display().to_string(),
    ];
    for path in cases {
        let err = ops::import(
            &mut ctx,
            &ImportArgs {
                path: path.clone(),
                date_order: Some("mdy".into()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "usage", "{path}: {}", err.message);
        assert!(
            err.message
                .contains("applies only to local CSV, TSV and Excel"),
            "{path}: {}",
            err.message
        );
    }
    assert!(ctx.project.tables.is_empty());
    let yaml = std::fs::read_to_string(root.join("project.yaml")).unwrap();
    assert!(!yaml.contains("date_order"), "{yaml}");
    // Without --date-order the same files import as before.
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: parquet.display().to_string(),
            ..Default::default()
        },
    )
    .unwrap();
}
