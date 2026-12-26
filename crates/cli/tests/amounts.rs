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
    // A step that names no sign looks at the whole column too.
    let by_hand = json!({"op": "change_type", "column": "Amount", "to": "number"});
    assert_eq!(convert(&ctx, by_hand).0, cells);
    // The wrong sign, named on purpose, must not make 1275 out of 12,75.
    let (cells, warnings) = convert(
        &ctx,
        json!({"op": "change_type", "column": "Amount", "to": "number", "decimal": "."}),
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
    let by_hand = json!({"op": "change_type", "column": "Amount", "to": "number"});
    let query = json!({"source": "t", "steps": [by_hand]});
    let p = cleanse::query_preview(&ctx, &query, None, 100, true).unwrap();
    assert!(
        p["error"].to_string().contains("choose the decimal sign"),
        "{p}"
    );
    let (_dir, ctx) = open_with(&table(&["$1,234", "$2,500"]));
    let s = suggested(&ctx).unwrap();
    assert!(s["reason"]
        .as_str()
        .unwrap()
        .contains("check the decimal sign"));
}

#[test]
fn the_whole_column_decides_by_hand_too() {
    let number = json!({"op": "change_type", "column": "Amount", "to": "number"});
    let (_dir, ctx) = open_with(&table(&["0,5", "0,25", "3,125"]));
    assert_eq!(
        convert(&ctx, number.clone()).0,
        [0.5, 0.25, 3.125].map(Some)
    );
    // Three digits behind every sign: the leading zero alone proves what it is, both ways.
    let (_dir, ctx) = open_with(&table(&["1,250", "0,125", "-3,500", "(0,075)"]));
    let want = [1.25, 0.125, -3.5, -0.075].map(Some);
    assert_eq!(convert(&ctx, number.clone()).0, want);
    let (_dir, ctx) = open_with(&table(&["1.250", "0.125 ", "x"]));
    let mut comma = number.clone();
    comma["decimal"] = json!(",");
    let (cells, warnings) = convert(&ctx, comma);
    assert_eq!(cells, [Some(1250.0), None, None]);
    assert!(warnings[0].contains("the comma is read"), "{warnings:?}");
    // One cell fits neither reading: it is named, and so is the way the others were read.
    let (_dir, ctx) = open_with(&table(&["1,23,4", "5,6789", "2,5"]));
    let (cells, warnings) = convert(&ctx, number.clone());
    assert_eq!(cells, [None, Some(5.6789), Some(2.5)]);
    assert!(
        warnings[0].contains("the comma is read") && warnings[0].contains("1,23,4"),
        "{warnings:?}"
    );
    let (_dir, ctx) = open_with(&table(&["1.234.567", "12.000", "5"]));
    assert_eq!(convert(&ctx, number).0, [1234567.0, 12000.0, 5.0].map(Some));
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

/// Written by a second person before the repair: every cell right, or empty and said so.
#[test]
fn no_wrong_number_and_no_silent_loss() {
    type Case = (
        &'static str,
        &'static [&'static str],
        &'static [Option<f64>],
    );
    let cases: &[Case] = &[
        (
            "comma-decimals",
            &["1.234,50", "12,75", "999,00"],
            &[Some(1234.5), Some(12.75), Some(999.0)],
        ),
        (
            "comma-decimals-small",
            &["0,5", "0,25", "3,125"],
            &[Some(0.5), Some(0.25), Some(3.125)],
        ),
        (
            "comma-decimals-negative",
            &["-1.234,50", "(12,75)", "7,00"],
            &[Some(-1234.5), Some(-12.75), Some(7.0)],
        ),
        (
            "comma-decimals-blank-thousands",
            &["1 234,50", "12 000,00", "3,10"],
            &[Some(1234.5), Some(12000.0), Some(3.1)],
        ),
        (
            "swiss",
            &["1'234.50", "12'000.00", "3.10"],
            &[Some(1234.5), Some(12000.0), Some(3.1)],
        ),
        (
            "point-decimals",
            &["1,234.50", "12.75", "999.00"],
            &[Some(1234.5), Some(12.75), Some(999.0)],
        ),
        (
            "millions",
            &["1,234,567", "12,000", "5"],
            &[Some(1234567.0), Some(12000.0), Some(5.0)],
        ),
        (
            "millions-points",
            &["1.234.567", "12.000", "5"],
            &[Some(1234567.0), Some(12000.0), Some(5.0)],
        ),
        (
            "india",
            &["12,34,567.50", "1,00,000", "5"],
            &[Some(1234567.5), Some(100000.0), Some(5.0)],
        ),
        (
            "brackets",
            &["(45.20)", "12.50", "(7.75)"],
            &[Some(-45.2), Some(12.5), Some(-7.75)],
        ),
        (
            "brackets-dollar",
            &["($1,045.20)", "$12.50", "$(7.75)"],
            &[Some(-1045.2), Some(12.5), Some(-7.75)],
        ),
        (
            "minus-behind",
            &["45.20-", "12.50", "7.75-"],
            &[Some(-45.2), Some(12.5), Some(-7.75)],
        ),
        (
            "minus-dollar",
            &["-$45.20", "$-12.50", "$3"],
            &[Some(-45.2), Some(-12.5), Some(3.0)],
        ),
        (
            "long-minus",
            &["\u{2212}45.20", "12.50", "\u{2212}7.75"],
            &[Some(-45.2), Some(12.5), Some(-7.75)],
        ),
        (
            "debit-credit",
            &["1,204.50 DR", "2,300.00 CR", "5.00 CR"],
            &[None, None, None],
        ),
        (
            "fixed-blank",
            &["12\u{a0}500.00", "1\u{202f}234.50", "7"],
            &[Some(12500.0), Some(1234.5), Some(7.0)],
        ),
        (
            "codes",
            &["AUD 45.20", "AUD 12.50", "AUD 7"],
            &[Some(45.2), Some(12.5), Some(7.0)],
        ),
        (
            "euro-behind",
            &["45,20 \u{20ac}", "12,50 \u{20ac}", "7,00 \u{20ac}"],
            &[Some(45.2), Some(12.5), Some(7.0)],
        ),
        (
            "plus",
            &["+45.20", "+7", "-3"],
            &[Some(45.2), Some(7.0), Some(-3.0)],
        ),
        (
            "not-numbers",
            &["12-34", "1/2", "3 for 5"],
            &[None, None, None],
        ),
        (
            "versions",
            &["1.2.3", "2.0.1", "10.4.0"],
            &[None, None, None],
        ),
        ("times", &["12:30", "07:45", "23:59"], &[None, None, None]),
        (
            "phone",
            &["0412 345 678", "0498 765 432", "02 9876 5432"],
            &[None, None, None],
        ),
        (
            "one-word",
            &["5", "n/a", "7"],
            &[Some(5.0), None, Some(7.0)],
        ),
        (
            "dashes-for-none",
            &["5", "-", "7"],
            &[Some(5.0), None, Some(7.0)],
        ),
        (
            "tenth-or-thousand",
            &["1,234", "5,678", "9,012"],
            &[Some(1234.0), Some(5678.0), Some(9012.0)],
        ),
    ];
    for (name, cells, right) in cases {
        let (_dir, ctx) = open_with(&table(cells));
        let step = json!({"op": "change_type", "column": "Amount", "to": "number"});
        let (got, warnings) = convert(&ctx, step);
        assert_eq!(got.len(), right.len(), "{name}");
        for (g, r) in got.iter().zip(*right) {
            assert!(g.is_none() || g == r, "{name}: {g:?} instead of {r:?}");
        }
        // Something to say: a cell became empty, or the column leaves the decimal sign open.
        let open = *name == "tenth-or-thousand";
        assert_eq!(
            got.contains(&None) || open,
            !warnings.is_empty(),
            "{name}: {got:?} {warnings:?}"
        );
    }
}

/// Long account numbers are opened as exact whole numbers; no step may round them in silence.
#[test]
fn long_whole_numbers_keep_every_digit() {
    let long = ["12345678901234567890", "98765432109876543210"];
    let (_dir, ctx) = open_with(&table(&long));
    let step = |to: &str| json!({"op": "change_type", "column": "Amount", "to": to});
    let query = json!({"source": "t", "steps": [step("number")]});
    let p = cleanse::query_preview(&ctx, &query, None, 100, true).unwrap();
    assert!(p["error"].to_string().contains("more digits"), "{p}");
    let query = json!({"source": "t", "steps": [step("integer")]});
    let p = cleanse::query_preview(&ctx, &query, None, 100, true).unwrap();
    assert!(p["error"].is_null(), "{}", p["error"]);
    assert!(p["rows"].to_string().contains(long[0]), "{}", p["rows"]);
}

#[test]
fn zeros_and_swiss_amounts() {
    let number = json!({"op": "change_type", "column": "Amount", "to": "number"});
    let read = |cells: &[&str]| {
        let (_dir, ctx) = open_with(&table(cells));
        convert(&ctx, number.clone())
    };
    // Only zeros: every reading gives 0, nothing to refuse and nothing to say.
    assert_eq!(
        read(&["0,000", "0.000 ", "0"]),
        ([0.0; 3].map(Some).to_vec(), vec![])
    );
    // A zero is a hint for the others when nothing stronger is there.
    assert_eq!(
        read(&["0,00", "1.250", "x"]).0,
        [Some(0.0), Some(1250.0), None]
    );
    assert_eq!(
        read(&["0.00", "1,250", "x"]).0,
        [Some(0.0), Some(1250.0), None]
    );
    // Swiss apostrophes, straight and curly.
    assert_eq!(
        read(&["1'234.50", "12\u{2019}000.00", "3.10"]).0,
        [1234.5, 12000.0, 3.1].map(Some)
    );
    assert_eq!(read(&["5'11", "0'125", "7"]).0, [None, None, Some(7.0)]);
}
