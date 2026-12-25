//! Import auto-detects ISO / `...Z` timestamp text columns as TIMESTAMP.

use kalq_cli::ops::{self, Ctx, ImportArgs};
use kalq_engine::EngineConfig;

const QUAKES: &str =
    "\"time\",\"latitude\",\"longitude\",\"depth\",\"mag\",\"magType\",\"place\"\n\
2000-01-01 01:19:26.990000Z,41.9,20.5,10,4.5,\"mb\",\"Kosovo\"\n\
2000-01-04 16:32:47.280000Z,-6.2,150.8,33,4.6,\"mb\",\"PNG\"\n\
2001-06-30T23:59:59Z,10.0,11.0,5,5.1,\"mw\",\"Somewhere\"\n";

fn open(csv: &str) -> (tempfile::TempDir, Ctx, ops::ImportOut) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("T")).unwrap();
    let path = dir.path().join("quakes.csv");
    std::fs::write(&path, csv).unwrap();
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    let out = ops::import(
        &mut ctx,
        &ImportArgs {
            path: path.display().to_string(),
            name: Some("quakes".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (dir, ctx, out)
}

fn ty(out: &ops::ImportOut, col: &str) -> String {
    out.columns
        .iter()
        .find(|c| c.name == col)
        .unwrap()
        .ty
        .to_uppercase()
}

#[test]
fn iso_z_timestamps_import_as_timestamp() {
    let (dir, ctx, out) = open(QUAKES);
    assert!(
        ty(&out, "time").starts_with("TIMESTAMP"),
        "got {}",
        ty(&out, "time")
    );
    assert_eq!(ty(&out, "place"), "VARCHAR");
    // survives a project reload
    drop(ctx);
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    let r = ctx
        .engine
        .query("SELECT year(time) AS y FROM quakes ORDER BY 1 DESC LIMIT 1")
        .unwrap();
    assert_eq!(r.rows[0][0], serde_json::json!(2001));
}

#[test]
fn plain_text_that_only_looks_dated_stays_text() {
    let (_d, _c, out) = open("note,id\n2000-01-01 is a date,1\nhello,2\n");
    assert_eq!(ty(&out, "note"), "VARCHAR");
}

#[test]
fn round_b_fixture_timestamps_are_values_not_json_nulls() {
    let (_dir, ctx, out) = open(QUAKES);
    assert!(matches!(
        ty(&out, "time").as_str(),
        "TIMESTAMPTZ" | "TIMESTAMP WITH TIME ZONE"
    ));
    let r = ctx
        .engine
        .query("SELECT time, year(time) FROM quakes ORDER BY time")
        .unwrap();
    assert_eq!(r.rows.len() as u64, out.row_count);
    assert!(r.rows.iter().all(|r| r[0].is_string()), "{:?}", r.rows[0]);
    assert!(r.rows[0][0].as_str().unwrap().contains("2000-01-01"));
}

#[test]
fn round_b_import_discloses_lossless_varchar_fallback() {
    let mut csv = String::from("amount,id\n");
    for i in 0..30000 {
        csv.push_str(&format!("42,{i}\n"));
    }
    csv.push_str("bad-number,30000\n");
    let (d, ctx, out) = open(&csv);
    let r = ctx
        .engine
        .query("SELECT amount FROM quakes WHERE id=30000")
        .unwrap();
    assert_eq!(r.rows[0][0], "bad-number");
    assert!(ctx.warnings.iter().any(|w| w.contains("1 non-empty")));
    let v = serde_json::to_value(&out).unwrap();
    assert!(
        v["warnings"].as_array().is_some_and(|w| !w.is_empty()),
        "{v}"
    );
    drop(ctx);
    let ctx = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
    assert_eq!(
        ctx.engine
            .query("SELECT amount FROM quakes WHERE id=30000")
            .unwrap()
            .rows[0][0],
        "bad-number"
    );
}
