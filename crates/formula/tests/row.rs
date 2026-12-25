mod common;
use common::*;

fn approx_vec(got: &[f64], want: &[f64]) -> bool {
    got.len() == want.len() && got.iter().zip(want).all(|(a, b)| approx(*a, *b))
}

fn texts(f: &str, table: &str) -> Vec<String> {
    column(f, table).iter().map(|c| c.text()).collect()
}

fn bools(f: &str, table: &str) -> Vec<bool> {
    column(f, table).iter().map(|c| c.boolean()).collect()
}

// ---------------------------------------------------------------- grain

#[test]
fn row_formula_grain_and_query_shape() {
    let c = compile_with("=[@[Money Amount]]*2", Some("Table1")).unwrap();
    assert_eq!(
        c.grain,
        kalq_formula::Grain::Row {
            table: "Table1".into()
        }
    );
    assert!(c.query_sql.starts_with("SELECT t.*, "), "{}", c.query_sql);
    assert!(
        c.query_sql.contains("FROM \"Table1\" AS t"),
        "{}",
        c.query_sql
    );
    assert!(c.query_sql.contains("AS \"result\""));
}
#[test]
fn scalar_formula_grain_even_with_current_table() {
    let c = compile_with("=SUM([Money Amount])", Some("Table1")).unwrap();
    assert_eq!(c.grain, kalq_formula::Grain::Scalar);
}
#[test]
fn output_name_is_used() {
    let cat = catalog();
    let opts = kalq_formula::CompileOptions {
        current_table: Some("Table1"),
        output_name: Some("Double"),
    };
    let c = kalq_formula::compile("=[@Qty]*2", kalq_formula::Syntax::Excel, &cat, &opts).unwrap();
    assert!(c.query_sql.contains("AS \"Double\""), "{}", c.query_sql);
    assert_eq!(c.output_name, "Double");
}

// ---------------------------------------------------------------- arithmetic per row

#[test]
fn row_arithmetic_blank_is_zero() {
    let v = nums("=[@[Money Amount]]*2", "Table1");
    assert!(
        approx_vec(&v, &[20.0, 10.0, 14.0, 0.0, 6.0, 40.0, 2.0]),
        "{v:?}"
    );
}
#[test]
fn row_this_row_forms_are_equivalent() {
    let a = nums("=[@Qty]+1", "Table1");
    let b = nums("=Table1[@Qty]+1", "Table1");
    let c = nums("=Table1[[#This Row],[Qty]]+1", "Table1");
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert!(approx_vec(&a, &[22.0, 12.0, 16.0, 100.0, 8.0, 42.0, 4.0]));
}
#[test]
fn row_division_by_zero_gives_error_column() {
    let cells = column("=[@Amount]/[@Qty]", "Orders");
    assert_eq!(cells.len(), 6);
    assert!(approx(cells[0].num(), 25.0));
    assert_eq!(cells[0].err, None);
    assert_eq!(cells[1].err, Some(2)); // qty 0
    assert!(cells[1].is_null());
    assert_eq!(cells[2].err, Some(2)); // blank qty counts as 0
    assert!(approx(cells[3].num(), 0.0)); // blank amount is 0
    assert!(approx(cells[4].num(), 10.0));
    assert!(approx(cells[5].num(), 2.0));
}
#[test]
fn row_iferror_removes_error_column() {
    let c = compile_with("=IFERROR([@Amount]/[@Qty], 0)", Some("Orders")).unwrap();
    assert!(c.err_sql.is_none());
    assert!(!c.query_sql.contains("$err"));
    let conn = db();
    let v: Vec<f64> = exec(&conn, &c).iter().map(|c| c.num()).collect();
    assert!(approx_vec(&v, &[25.0, 0.0, 0.0, 0.0, 10.0, 2.0]), "{v:?}");
}
#[test]
fn row_formula_that_cannot_error_has_no_error_column() {
    let c = compile_with("=[@Qty]*2", Some("Table1")).unwrap();
    assert!(c.err_sql.is_none());
    assert!(!c.query_sql.contains("$err"));
    assert!(c.may_error().is_empty());
}
#[test]
fn row_formula_that_can_error_reports_mask() {
    let c = compile_with("=[@Amount]/[@Qty]", Some("Orders")).unwrap();
    assert!(c.err_sql.is_some());
    assert!(c.query_sql.contains("\"result$err\""));
    assert_eq!(c.may_error(), vec![kalq_formula::ErrorCode::Div0]);
}
#[test]
fn row_scalar_broadcast() {
    let v = nums("=[@[Money Amount]]/SUM([Money Amount])", "Table1");
    assert!(approx(v[0], 10.0 / 46.0));
    assert!(approx(v[6], 1.0 / 46.0));
}

// ---------------------------------------------------------------- logic / text / dates per row

#[test]
fn row_ifs_blank_compares_as_zero() {
    let f = "=IFS([@[Money Amount]]>=10,\"L\",[@[Money Amount]]>=5,\"M\",TRUE,\"S\")";
    assert_eq!(texts(f, "Table1"), vec!["L", "M", "M", "S", "S", "L", "S"]);
}
#[test]
fn row_let_with_if() {
    let v = nums("=LET(g,[@[Money Amount]]*1.1, IF(g>5, g, 0))", "Table1");
    assert!(
        approx_vec(&v, &[11.0, 5.5, 7.7, 0.0, 0.0, 22.0, 0.0]),
        "{v:?}"
    );
}
#[test]
fn row_text_functions_treat_blank_as_empty() {
    assert_eq!(
        texts("=UPPER([@Name])", "Table1"),
        vec!["APPLE", "AVOCADO", "BANANA", "A_B%", "CAB", "", "A*B"]
    );
    let lens = nums("=LEN([@Name])", "Table1");
    assert!(approx_vec(&lens, &[5.0, 7.0, 6.0, 4.0, 3.0, 0.0, 3.0]));
}
#[test]
fn row_concat_with_blanks() {
    let v = texts("=[@Name]&\"-\"&[@[Category 1]]", "Table1");
    assert_eq!(v[0], "Apple-YES");
    assert_eq!(v[5], "-Yes ");
    assert_eq!(v[4], "cab-");
}
#[test]
fn row_equality_is_case_insensitive() {
    assert_eq!(
        bools("=[@Name]=\"apple\"", "Table1"),
        vec![true, false, false, false, false, false, false]
    );
    assert_eq!(
        bools("=[@[Category 1]]=\"YES\"", "Table1"),
        vec![true, true, false, true, false, false, false]
    );
}
#[test]
fn row_isblank() {
    assert_eq!(
        bools("=ISBLANK([@Name])", "Table1"),
        vec![false, false, false, false, false, true, false]
    );
}
#[test]
fn row_boolean_column() {
    assert_eq!(
        bools("=NOT([@Flag])", "Table1"),
        vec![false, true, false, true, true, false, true]
    );
    assert_eq!(
        bools("=AND([@Flag], [@Qty]>10)", "Table1"),
        vec![true, false, true, false, false, true, false]
    );
}
#[test]
fn row_date_functions() {
    let v = texts("=TEXT([@Date],\"yyyy-mm\")", "Table1");
    assert_eq!(v[0], "2026-01");
    assert_eq!(v[4], "2025-12");
    let y = nums("=YEAR([@Date])", "Table1");
    assert_eq!(y[0], 2026.0);
    assert_eq!(y[4], 2025.0);
    let n = texts("=[@Date]+1", "Table1");
    assert_eq!(n[0], "2026-01-16");
    let e = texts("=EOMONTH([@Date],0)", "Table1");
    assert_eq!(e[1], "2026-02-28");
}
#[test]
fn row_vs_range_mix_in_one_formula() {
    let v = nums("=[@Qty]-AVERAGE(Table1[Qty])", "Table1");
    let avg = 197.0 / 7.0;
    assert!(approx(v[0], 21.0 - avg));
}

// ---------------------------------------------------------------- correlated aggregates

#[test]
fn sumifs_same_table_equality_uses_window_and_is_case_insensitive() {
    let f = "=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID])";
    let c = compile_with(f, Some("Orders")).unwrap();
    assert!(
        c.expr_sql
            .contains("OVER (PARTITION BY lower(t.\"CustomerID\"))"),
        "{}",
        c.expr_sql
    );
    let v = nums(f, "Orders");
    assert!(
        approx_vec(&v, &[150.0, 150.0, 30.0, 0.0, 30.0, 30.0]),
        "{v:?}"
    );
}
#[test]
fn sumifs_window_with_extra_constant_criteria() {
    let f = "=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID], Orders[Date], \">=\"&DATE(2026,2,1))";
    let v = nums(f, "Orders");
    assert!(approx_vec(&v, &[50.0, 50.0, 10.0, 0.0, 0.0, 10.0]), "{v:?}");
}
#[test]
fn sumifs_window_with_literal_criteria() {
    let f = "=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID], Orders[Amount], \">=50\")";
    let v = nums(f, "Orders");
    assert!(approx_vec(&v, &[150.0, 150.0, 0.0, 0.0, 0.0, 0.0]), "{v:?}");
}
#[test]
fn countifs_row_equality() {
    let v = nums("=COUNTIFS(Orders[CustomerID], [@CustomerID])", "Orders");
    assert!(approx_vec(&v, &[2.0, 2.0, 2.0, 0.0, 1.0, 2.0]), "{v:?}");
}
#[test]
fn countifs_numeric_key() {
    let v = nums("=COUNTIFS(Orders[Qty], [@Qty])", "Orders");
    assert!(approx_vec(&v, &[1.0, 1.0, 0.0, 1.0, 1.0, 1.0]), "{v:?}");
}
#[test]
fn averageifs_row_with_empty_group_is_div0() {
    let cells = column(
        "=AVERAGEIFS(Orders[Amount], Orders[CustomerID], [@CustomerID])",
        "Orders",
    );
    assert!(approx(cells[0].num(), 75.0));
    assert!(approx(cells[2].num(), 15.0));
    assert_eq!(cells[3].err, Some(2));
    assert!(approx(cells[4].num(), 30.0));
}
#[test]
fn running_total_uses_correlated_subquery() {
    let f = "=SUMIFS(Orders[Amount], Orders[id], \"<=\"&[@id])";
    let c = compile_with(f, Some("Orders")).unwrap();
    assert!(!c.expr_sql.contains("OVER"), "{}", c.expr_sql);
    let v = nums(f, "Orders");
    assert!(
        approx_vec(&v, &[100.0, 150.0, 170.0, 170.0, 200.0, 210.0]),
        "{v:?}"
    );
}
#[test]
fn constant_criteria_aggregate_is_uncorrelated() {
    let v = nums(
        "=SUMIFS(Orders[Amount], Orders[CustomerID], \"C1\")",
        "Orders",
    );
    assert!(v.iter().all(|x| approx(*x, 150.0)), "{v:?}");
}
#[test]
fn cross_table_sumifs_from_other_file() {
    let v = nums(
        "=SUMIFS(sales.parquet!Orders[Amount], sales.parquet!Orders[id], [@id])",
        "Orders",
    );
    assert!(
        approx_vec(&v, &[1000.0, 2000.0, 0.0, 0.0, 0.0, 0.0]),
        "{v:?}"
    );
}
#[test]
fn different_column_name_falls_back_to_correlated_subquery() {
    // Orders[Qty] = [@id]: not the same column, so no window rewrite
    let f = "=COUNTIFS(Orders[Qty], [@id])";
    let c = compile_with(f, Some("Orders")).unwrap();
    assert!(!c.expr_sql.contains("OVER"));
    let v = nums(f, "Orders");
    // ids 1..6 vs qty (4,0,NULL,2,3,5): id2 -> qty 2 once, id3 -> once, id4 -> once, id5 -> once
    assert!(approx_vec(&v, &[0.0, 1.0, 1.0, 1.0, 1.0, 0.0]), "{v:?}");
}
#[test]
fn window_and_subquery_agree() {
    let w = nums(
        "=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID])",
        "Orders",
    );
    let s = nums(
        "=SUMIFS(Orders[Amount], Orders[CustomerID], \"\"&[@CustomerID])",
        "Orders",
    );
    // the concat form is a dynamic criterion (no window); results must match except the NULL key,
    // where Excel treats the criterion as "" (matches blanks)
    assert!(approx_vec(&w[..3], &s[..3]));
}

// ---------------------------------------------------------------- lookups per row

#[test]
fn xlookup_row_cross_file_with_default() {
    let f = "=XLOOKUP([@CustomerID], 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region], \"Unknown\")";
    assert_eq!(
        texts(f, "Orders"),
        vec!["North", "North", "South", "Unknown", "Unknown", "South"]
    );
}
#[test]
fn xlookup_row_without_default_is_na() {
    let cells = column(
        "=XLOOKUP([@CustomerID], 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region])",
        "Orders",
    );
    assert_eq!(cells[0].text(), "North");
    assert_eq!(cells[3].err, Some(7));
    assert!(cells[3].is_null());
    assert_eq!(cells[4].err, Some(7));
    assert_eq!(cells[5].text(), "South");
}
#[test]
fn xlookup_row_iferror_wraps_na() {
    let f = "=IFNA(XLOOKUP([@CustomerID], 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region]), \"?\")";
    assert_eq!(
        texts(f, "Orders"),
        vec!["North", "North", "South", "?", "?", "South"]
    );
}
#[test]
fn vlookup_approximate_per_row() {
    let v = nums("=VLOOKUP([@Amount], Rates, 2, TRUE)", "Orders");
    assert!(approx_vec(&v, &[0.10, 0.05, 0.0, 0.0, 0.0, 0.0]), "{v:?}");
}
#[test]
fn vlookup_exact_per_row() {
    let cells = column("=VLOOKUP([@Amount], Rates, 2, FALSE)", "Orders");
    assert!(approx(cells[0].num(), 0.10));
    assert!(approx(cells[1].num(), 0.05));
    assert_eq!(cells[2].err, Some(7));
    assert_eq!(cells[4].err, Some(7));
}
#[test]
fn xlookup_approximate_modes_per_row() {
    let smaller = nums(
        "=XLOOKUP([@Amount], Rates[MinAmt], Rates[Rate], , -1)",
        "Orders",
    );
    assert!(
        approx_vec(&smaller, &[0.10, 0.05, 0.0, 0.0, 0.0, 0.0]),
        "{smaller:?}"
    );
    let larger = nums(
        "=XLOOKUP([@Amount], Rates[MinAmt], Rates[Rate], , 1)",
        "Orders",
    );
    assert!(
        approx_vec(&larger, &[0.10, 0.05, 0.05, 0.0, 0.05, 0.05]),
        "{larger:?}"
    );
}
#[test]
fn index_match_per_row() {
    let v = nums(
        "=INDEX(Rates[Rate], MATCH([@Amount], Rates[MinAmt], 1))",
        "Orders",
    );
    assert!(approx_vec(&v, &[0.10, 0.05, 0.0, 0.0, 0.0, 0.0]), "{v:?}");
}
#[test]
fn lookup_then_arithmetic() {
    let v = nums("=[@Amount]*VLOOKUP([@Amount], Rates, 2, TRUE)", "Orders");
    assert!(approx_vec(&v, &[10.0, 2.5, 0.0, 0.0, 0.0, 0.0]), "{v:?}");
}
#[test]
fn xlookup_row_numeric_exact() {
    let cells = column(
        "=XLOOKUP([@Qty], Orders[Qty], Orders[Amount], -1)",
        "Orders",
    );
    // qty 4 -> 100, 0 -> 50, 3 -> 30, 5 -> 10
    assert!(approx(cells[0].num(), 100.0));
    assert!(approx(cells[1].num(), 50.0));
    assert!(approx(cells[4].num(), 30.0));
    assert!(approx(cells[5].num(), 10.0));
}
