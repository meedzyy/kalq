//! Amounts written as text: read right or not at all, and never emptied without a word.
use kalq_cli::ops::{self, cleanse, Ctx, ImportArgs};
use kalq_engine::EngineConfig;
use serde_json::{json, Value};

fn open_with(csv: &str) -> (tempfile::TempDir, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("amounts")).unwrap();
    let file = dir.path().join("t.csv");
    std::fs::write(&file, csv).unwrap();
    let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: file.to_string_lossy().into_owned(),
            name: Some("t".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (dir, ctx)
}

/// The suggested step for the column Amount, applied: the cells and the warnings.
fn convert(ctx: &Ctx, step: Value) -> (Vec<Option<f64>>, Vec<String>) {
    let query = json!({"source": "t", "steps": [step]});
    let p = cleanse::query_preview(ctx, &query, None, 100, true).unwrap();
    assert!(p["error"].is_null(), "{}", p["error"]);
    let at = p["columns"]
        .as_array()
        .unwrap()
        .iter()
        .position(|c| c["name"] == "Amount")
        .unwrap();
    let cells = p["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[at].as_f64())
        .collect();
    let warnings = p["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap().to_string())
        .collect();
    (cells, warnings)
}

fn suggested(ctx: &Ctx) -> Option<Value> {
    let all = cleanse::suggest_steps(ctx, "t").unwrap();
    let list = all.as_array().unwrap().clone();
    list.into_iter().find(|s| s["kind"] == "numbers_as_text")
}

fn table(cells: &[&str]) -> String {
    let rows = cells.iter().map(|c| format!("x;\"{c}\"\n"));
    format!("Item;Amount\n{}", rows.collect::<String>())
}

#[test]
fn a_decimal_comma_is_seen_and_read() {
    let (_dir, ctx) = open_with(&table(&["1.234,50", "12,75", "999,00"]));
    let s = suggested(&ctx).unwrap();
    assert_eq!(s["step"]["decimal"], ",");
    let (cells, warnings) = convert(&ctx, s["step"].clone());
    assert_eq!(cells, [Some(1234.5), Some(12.75), Some(999.0)]);
    assert!(warnings.is_empty(), "{warnings:?}");
    // The old step, without a decimal sign, must not make 1275 out of 12,75.
    let (cells, warnings) = convert(
        &ctx,
        json!({"op": "change_type", "column": "Amount", "to": "number"}),
    );
    assert_eq!(cells, [None, None, None]);
    assert!(warnings[0].contains("3 of 3"), "{warnings:?}");
}

#[test]
fn negative_amounts_stay_negative() {
    let (_dir, ctx) = open_with(&table(&[
        "100.00",
        "(45.20)",
        "45.20-",
        "-$1,204.50",
        "$450",
    ]));
    let s = suggested(&ctx).unwrap();
    let (cells, warnings) = convert(&ctx, s["step"].clone());
    let want = [100.0, -45.2, -45.2, -1204.5, 450.0].map(Some);
    assert_eq!(cells, want);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn what_cannot_be_read_is_counted() {
    let (_dir, ctx) = open_with(&table(&["1,204.50 DR", "7.50", "n/a", "12 75", "1,5,0"]));
    let (cells, warnings) = convert(
        &ctx,
        json!({"op": "change_type", "column": "Amount", "to": "number"}),
    );
    assert_eq!(cells, [None, Some(7.5), None, None, None]);
    assert!(
        warnings[0].contains("4 of 5") && warnings[0].contains("become empty"),
        "{warnings:?}"
    );
}

#[test]
fn contradicting_or_open_decimal_signs() {
    let (_dir, ctx) = open_with(&table(&["12,75", "1,234.50", "7.25", "8.50"]));
    assert!(suggested(&ctx).is_none(), "both signs are proven");
    let (_dir, ctx) = open_with(&table(&["$1,234", "$2,500"]));
    let s = suggested(&ctx).unwrap();
    assert!(s["reason"]
        .as_str()
        .unwrap()
        .contains("check the decimal sign"));
}

#[test]
fn account_numbers_are_not_rounded() {
    let (_dir, ctx) = open_with(&table(&["12345678901234567 ", "a", "98765432109876543"]));
    let (cells, warnings) = convert(
        &ctx,
        json!({"op": "change_type", "column": "Amount", "to": "integer"}),
    );
    assert_eq!(cells, [None, None, None]);
    assert!(warnings[0].contains("3 of 3"), "{warnings:?}");
}
