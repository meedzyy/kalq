//! Tests for Phase 1C + 2A Foundation:
//! - IR source spans (`Expr.span`)
//! - Deterministic plain-English explain (`explain_text`, `ExplainPhrase`)
//! - First-class measures (`MeasureInfo`, `MeasureCatalog`, `CompiledMeasure`, `compile_measure_expr`)

use duckdb::Connection;
use kalq_formula::*;

struct SalesCatalog {
    measures: Vec<MeasureInfo>,
}

impl SalesCatalog {
    fn new() -> Self {
        Self {
            measures: Vec::new(),
        }
    }

    fn with_measures(mut self, measures: Vec<MeasureInfo>) -> Self {
        self.measures = measures;
        self
    }
}

impl Catalog for SalesCatalog {
    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
        if file.is_some() {
            return None;
        }
        let cols: &[(&str, ScalarType)] = match table.to_ascii_lowercase().as_str() {
            "sales" => &[
                ("Region", ScalarType::Text),
                ("Category", ScalarType::Text),
                ("Amount", ScalarType::Number),
                ("Profit", ScalarType::Number),
                ("Qty", ScalarType::Number),
                ("Date", ScalarType::Date),
            ],
            "targets" => &[("Region", ScalarType::Text), ("Goal", ScalarType::Number)],
            _ => return None,
        };
        let canonical = if table.eq_ignore_ascii_case("sales") {
            "Sales"
        } else {
            "Targets"
        };
        Some(TableInfo {
            sql_name: format!("\"{canonical}\""),
            columns: cols
                .iter()
                .map(|(n, ty)| ColumnInfo {
                    name: (*n).to_string(),
                    ty: *ty,
                })
                .collect(),
        })
    }

    fn measures(&self) -> Vec<MeasureInfo> {
        self.measures.clone()
    }
}

fn sales_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
CREATE TABLE "Sales"(
    "Region" VARCHAR,
    "Category" VARCHAR,
    "Amount" DOUBLE,
    "Profit" DOUBLE,
    "Qty" DOUBLE,
    "Date" DATE
);
INSERT INTO "Sales" VALUES
    ('North', 'YES', 100.0, 30.0, 12.0, DATE '2026-01-10'),
    ('North', 'NO',  200.0, 60.0, 18.0, DATE '2026-02-15'),
    ('South', 'YES', 400.0, 40.0, 25.0, DATE '2026-03-01'),
    ('South', 'NO',  100.0, 10.0, 15.0, DATE '2026-03-20'),
    ('Zero',  'NO',    0.0,  0.0,  5.0, DATE '2026-04-01');
CREATE TABLE "Targets"("Region" VARCHAR, "Goal" DOUBLE);
INSERT INTO "Targets" VALUES ('North', 500.0), ('South', 500.0);
"#,
    )
    .unwrap();
    conn
}

// ------------------------------------------------------------------------- Measures

#[test]
fn simple_agg_measures_execute_in_group_by() {
    let cat = SalesCatalog::new();
    let db = sales_db();

    // SUM
    let total = compile_measure_expr(&cat, "Sales", "=SUM(Sales[Amount])").unwrap();
    assert_eq!(total.scalar_type, ScalarType::Number);
    assert_eq!(total.referenced_tables, vec!["Sales"]);
    assert!(
        !total.sql_expr.to_uppercase().contains("SELECT"),
        "expected grouped aggregate expression, got: {}",
        total.sql_expr
    );
    let q = format!(
        "SELECT \"Region\", {} AS \"Total\" FROM \"Sales\" GROUP BY \"Region\" ORDER BY \"Region\"",
        total.sql_expr
    );
    let mut stmt = db.prepare(&q).unwrap();
    let rows: Vec<(String, f64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        vec![
            ("North".into(), 300.0),
            ("South".into(), 500.0),
            ("Zero".into(), 0.0),
        ]
    );

    // AVERAGE
    let avg = compile_measure_expr(&cat, "Sales", "=AVERAGE(Sales[Amount])").unwrap();
    let q = format!(
        "SELECT \"Region\", {} AS \"Avg\" FROM \"Sales\" GROUP BY \"Region\" ORDER BY \"Region\"",
        avg.sql_expr
    );
    let mut stmt = db.prepare(&q).unwrap();
    let rows: Vec<(String, f64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        vec![
            ("North".into(), 150.0),
            ("South".into(), 250.0),
            ("Zero".into(), 0.0),
        ]
    );

    // COUNTIFS
    let cnt = compile_measure_expr(
        &cat,
        "Sales",
        "=COUNTIFS(Sales[Category], \"<>YES\", Sales[Qty], \"10..20\")",
    )
    .unwrap();
    assert_eq!(cnt.referenced_tables, vec!["Sales"]);
    let q = format!(
        "SELECT \"Region\", {} AS \"Cnt\" FROM \"Sales\" GROUP BY \"Region\" ORDER BY \"Region\"",
        cnt.sql_expr
    );
    let mut stmt = db.prepare(&q).unwrap();
    let rows: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        vec![("North".into(), 1), ("South".into(), 1), ("Zero".into(), 0)]
    );
}

#[test]
fn ratio_measure_guards_div_by_zero_and_aggregates_correctly() {
    let cat = SalesCatalog::new();
    let db = sales_db();

    let margin =
        compile_measure_expr(&cat, "Sales", "=SUM(Sales[Profit]) / SUM(Sales[Amount])").unwrap();
    assert_eq!(margin.scalar_type, ScalarType::Number);
    assert_eq!(margin.referenced_tables, vec!["Sales"]);
    assert!(
        margin.sql_expr.to_uppercase().contains("NULLIF"),
        "division must guard zero denominator with NULLIF: {}",
        margin.sql_expr
    );

    let q = format!(
        "SELECT \"Region\", {} AS \"Margin\" FROM \"Sales\" GROUP BY \"Region\" ORDER BY \"Region\"",
        margin.sql_expr
    );
    let mut stmt = db.prepare(&q).unwrap();
    let rows: Vec<(String, Option<f64>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows[0].0, "North");
    assert!((rows[0].1.unwrap() - 0.30).abs() < 1e-9);
    assert_eq!(rows[1].0, "South");
    assert!((rows[1].1.unwrap() - 0.10).abs() < 1e-9);
    assert_eq!(rows[2].0, "Zero");
    assert_eq!(rows[2].1, None, "0/0 must yield NULL, not Inf/NaN");
}

#[test]
fn measure_composition_bare_and_table_qualified() {
    let base = SalesCatalog::new();
    let mut cat = MeasureCatalog::new(&base).with_measures(vec![
        MeasureInfo {
            name: "Total Sales".into(),
            table: "Sales".into(),
            formula: "=SUM(Sales[Amount])".into(),
        },
        MeasureInfo {
            name: "Total Profit".into(),
            table: "Sales".into(),
            formula: "=SUM([Profit])".into(),
        },
    ]);
    cat.add_measure(MeasureInfo {
        name: "Margin".into(),
        table: "Sales".into(),
        formula: "=[Total Profit] / Sales[Total Sales]".into(),
    });

    // Compile a composed measure referencing [Margin] (3 levels deep)
    let margin_pct = compile_measure_expr(&cat, "Sales", "=[Margin] * 100").unwrap();
    assert_eq!(margin_pct.referenced_tables, vec!["Sales"]);
    assert!(!margin_pct.sql_expr.to_uppercase().contains("SELECT"));

    let db = sales_db();
    let q = format!(
        "SELECT \"Region\", {} AS \"MarginPct\" FROM \"Sales\" GROUP BY \"Region\" ORDER BY \"Region\"",
        margin_pct.sql_expr
    );
    let mut stmt = db.prepare(&q).unwrap();
    let rows: Vec<(String, Option<f64>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!((rows[0].1.unwrap() - 30.0).abs() < 1e-9);
    assert!((rows[1].1.unwrap() - 10.0).abs() < 1e-9);
    assert_eq!(rows[2].1, None);

    // Measure referenced inside regular `compile(...)` without current_table
    let compiled = compile("=[Margin]", Syntax::Excel, &cat, &CompileOptions::default()).unwrap();
    assert_eq!(compiled.grain, Grain::Scalar);
    let scalar: f64 = db.query_row(&compiled.query_sql, [], |r| r.get(0)).unwrap();
    // Overall profit = 140, overall amount = 800 -> 0.175
    assert!((scalar - 0.175).abs() < 1e-9);
}

#[test]
fn measure_cycle_detection_direct_and_indirect() {
    let cat = SalesCatalog::new().with_measures(vec![
        MeasureInfo {
            name: "SelfLoop".into(),
            table: "Sales".into(),
            formula: "=[SelfLoop] + 1".into(),
        },
        MeasureInfo {
            name: "A".into(),
            table: "Sales".into(),
            formula: "=[B] + 1".into(),
        },
        MeasureInfo {
            name: "B".into(),
            table: "Sales".into(),
            formula: "=[C] * 2".into(),
        },
        MeasureInfo {
            name: "C".into(),
            table: "Sales".into(),
            formula: "=[A] - 1".into(),
        },
    ]);

    let err_self = compile_measure_expr(&cat, "Sales", "=[SelfLoop]").unwrap_err();
    assert_eq!(err_self.code, ErrorCode::Ref);
    assert!(
        err_self.message.contains("SelfLoop -> SelfLoop"),
        "expected cycle path in error: {}",
        err_self.message
    );

    let err_chain = compile_measure_expr(&cat, "Sales", "=[A]").unwrap_err();
    assert_eq!(err_chain.code, ErrorCode::Ref);
    assert!(
        err_chain.message.contains("A -> B -> C -> A"),
        "expected full cycle path in error: {}",
        err_chain.message
    );
}

#[test]
fn measure_rejects_row_grain_and_table_formulas() {
    let cat = SalesCatalog::new();

    let err = compile_measure_expr(&cat, "Sales", "=[@Amount] * 2").unwrap_err();
    assert_eq!(err.code, ErrorCode::Value);
    assert!(
        err.message.to_lowercase().contains("calculated column"),
        "expected suggestion to use a calculated column, got: {}",
        err.message
    );

    let err_col = compile_measure_expr(&cat, "Sales", "=Sales[Amount]").unwrap_err();
    assert_eq!(err_col.code, ErrorCode::Spill);

    let err_tbl =
        compile_measure_expr(&cat, "Sales", "=FILTER(Sales, Sales[Amount]>10)").unwrap_err();
    assert_eq!(err_tbl.code, ErrorCode::Value);
}

// ------------------------------------------------------------------------- IR Spans

#[test]
fn ir_spans_populated_for_every_subexpression() {
    let cat = SalesCatalog::new();

    // 1. Ratio of aggregates
    let src = "=SUM(Sales[Profit]) / SUM(Sales[Amount])";
    let compiled = compile(src, Syntax::Excel, &cat, &CompileOptions::default()).unwrap();
    let mut seen = Vec::new();
    compiled.ir.walk(&mut |node| {
        let (s, e) = node
            .span
            .unwrap_or_else(|| panic!("missing span on IR node: {:?}", node.kind));
        assert!(s < e && e <= src.len(), "bad span ({s}, {e}) for {src}");
        seen.push(&src[s..e]);
    });
    assert!(seen.contains(&"SUM(Sales[Profit]) / SUM(Sales[Amount])"));
    assert!(seen.contains(&"SUM(Sales[Profit])"));
    assert!(seen.contains(&"Sales[Profit]"));
    assert!(seen.contains(&"SUM(Sales[Amount])"));
    assert!(seen.contains(&"Sales[Amount]"));

    // 2. Row-grain IF with arithmetic & comparison
    let row_src = "=IF([@Amount] > 100, [@Profit] * 2, 0)";
    let row_compiled = compile(
        row_src,
        Syntax::Excel,
        &cat,
        &CompileOptions {
            current_table: Some("Sales"),
            output_name: None,
        },
    )
    .unwrap();
    let mut row_slices = Vec::new();
    row_compiled.ir.walk(&mut |node| {
        let (s, e) = node
            .span
            .unwrap_or_else(|| panic!("missing span on IR node: {:?}", node.kind));
        row_slices.push(&row_src[s..e]);
    });
    assert!(row_slices.contains(&"IF([@Amount] > 100, [@Profit] * 2, 0)"));
    assert!(row_slices.contains(&"[@Amount] > 100"));
    assert!(row_slices.contains(&"[@Amount]"));
    assert!(row_slices.contains(&"100"));
    assert!(row_slices.contains(&"[@Profit] * 2"));
    assert!(row_slices.contains(&"[@Profit]"));
    assert!(row_slices.contains(&"0"));

    // 3. Expanded measure keeps spans within the outer formula
    let mcat = SalesCatalog::new().with_measures(vec![MeasureInfo {
        name: "Rev".into(),
        table: "Sales".into(),
        formula: "=SUM(Sales[Amount])".into(),
    }]);
    let outer = "=[Rev] + 10";
    let mc = compile(outer, Syntax::Excel, &mcat, &CompileOptions::default()).unwrap();
    mc.ir.walk(&mut |node| {
        let (s, e) = node.span.expect("expanded measure node must have span");
        assert!(s < e && e <= outer.len(), "span ({s},{e}) out of bounds");
    });
}

// ------------------------------------------------------------------------- Plain-English Explain

fn render_explain(phrases: &[ExplainPhrase]) -> String {
    phrases.iter().map(|p| p.text.as_str()).collect()
}

#[test]
fn explain_text_covers_core_constructs_and_criteria() {
    let cat = SalesCatalog::new();
    let row_opts = CompileOptions {
        current_table: Some("Sales"),
        output_name: None,
    };

    // Conditional aggregate with <>YES, 10..20, and relative date
    let f1 = "=SUMIFS(Sales[Amount], Sales[Category], \"<>YES\", Sales[Qty], \"10..20\", Sales[Date], \"last 30 days\")";
    let c1 = compile(f1, Syntax::Excel, &cat, &CompileOptions::default()).unwrap();
    let p1 = explain_text(&c1.ir);
    let t1 = render_explain(&p1);
    assert!(t1.contains("Sum of Amount in Sales"), "got: {t1}");
    assert!(t1.contains("Category is not \"YES\""), "got: {t1}");
    assert!(t1.contains("Qty is between 10 and 20"), "got: {t1}");
    assert!(t1.contains("Date is in the last 30 days"), "got: {t1}");
    // Serializable JSON with spans
    let json = serde_json::to_value(&p1).unwrap();
    assert!(json.is_array());
    assert!(p1.iter().all(|p| p.span.is_some()));

    // COUNTIFS & AVERAGEIFS
    let f2 = "=COUNTIFS(Sales[Region], \"North|South\")";
    let c2 = compile(f2, Syntax::Excel, &cat, &CompileOptions::default()).unwrap();
    let t2 = render_explain(&explain_text(&c2.ir));
    assert!(t2.contains("Count of rows in Sales"), "got: {t2}");
    assert!(
        t2.contains("Region is \"North\" or is \"South\""),
        "got: {t2}"
    );

    // IF and IFS
    let f3 = "=IF([@Amount] > 100, \"High\", \"Low\")";
    let c3 = compile(f3, Syntax::Excel, &cat, &row_opts).unwrap();
    let t3 = render_explain(&explain_text(&c3.ir));
    assert_eq!(
        t3,
        "If this row's Amount is greater than 100, then \"High\", otherwise \"Low\""
    );

    let f4 = "=IFS([@Amount] >= 500, \"A\", [@Amount] >= 100, \"B\")";
    let c4 = compile(f4, Syntax::Excel, &cat, &row_opts).unwrap();
    let t4 = render_explain(&explain_text(&c4.ir));
    assert!(
        t4.contains("If this row's Amount is at least 500, then \"A\"; otherwise if this row's Amount is at least 100, then \"B\"; otherwise #N/A"),
        "got: {t4}"
    );

    // XLOOKUP
    let f5 = "=XLOOKUP([@Region], Targets[Region], Targets[Goal], 0)";
    let c5 = compile(f5, Syntax::Excel, &cat, &row_opts).unwrap();
    let t5 = render_explain(&explain_text(&c5.ir));
    assert_eq!(
        t5,
        "Look up this row's Region in Targets[Region] and return Targets[Goal] (defaulting to 0)"
    );

    // Ratio arithmetic
    let f6 = "=SUM(Sales[Profit]) / SUM(Sales[Amount])";
    let c6 = compile(f6, Syntax::Excel, &cat, &CompileOptions::default()).unwrap();
    let t6 = render_explain(&explain_text(&c6.ir));
    assert_eq!(
        t6,
        "Sum of Profit in Sales divided by Sum of Amount in Sales"
    );
}
