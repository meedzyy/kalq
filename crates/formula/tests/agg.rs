mod common;
use common::*;

// ---------------------------------------------------------------- basic aggregates

#[test]
fn owner_example_sumifs_yes() {
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\")",
        15.0
    );
}
#[test]
fn owner_example_double_bracket_names() {
    assert_num!(
        "=SUMIFS(Table1[[Money Amount]], Table1[[Category 1]], \"YES\")",
        15.0
    );
}
#[test]
fn names_are_case_insensitive() {
    assert_num!(
        "=sumifs(TABLE1[money amount], table1[CATEGORY 1], \"yes\")",
        15.0
    );
}
#[test]
fn sum_basic() {
    assert_num!("=SUM(Table1[Money Amount])", 46.0);
}
#[test]
fn sum_with_scalar_arg() {
    assert_num!("=SUM(Table1[Money Amount], 100)", 146.0);
}
#[test]
fn sum_of_scalars_needs_no_table() {
    assert_num!("=SUM(1,2,3)", 6.0);
}
#[test]
fn sum_two_columns() {
    assert_num!("=SUM(Table1[Money Amount], Table1[Qty])", 243.0);
}
#[test]
fn sum_column_range_spec() {
    assert_num!("=SUM(Table1[[Money Amount]:[Category 1]])", 46.0);
}
#[test]
fn sum_of_range_expression() {
    assert_num!("=SUM(Table1[Money Amount]*2)", 92.0);
}
#[test]
fn sum_of_product_of_columns() {
    assert_num!("=SUM(Table1[Money Amount]*Table1[Qty])", 1214.0);
}
#[test]
fn sum_text_column_is_zero() {
    assert_num!("=SUM(Table1[Name])", 0.0);
}
#[test]
fn average_basic() {
    assert_num!("=AVERAGE(Table1[Money Amount])", 46.0 / 6.0);
}
#[test]
fn average_with_scalar_mixes_counts() {
    assert_num!("=AVERAGE(Table1[Money Amount], 4)", 50.0 / 7.0);
}
#[test]
fn min_max() {
    assert_num!("=MIN(Table1[Money Amount])", 1.0);
    assert_num!("=MAX(Table1[Money Amount])", 20.0);
}
#[test]
fn min_max_with_scalars() {
    assert_num!("=MAX(Table1[Money Amount], 50)", 50.0);
    assert_num!("=MIN(Table1[Money Amount], 0)", 0.0);
    assert_num!("=MAX(3, 9, 4)", 9.0);
}
#[test]
fn max_of_dates_keeps_date_type() {
    let c = scalar("=MAX(Table1[Date])");
    assert_eq!(c.ty, "DATE");
    assert_eq!(c.text(), "2026-04-01");
    assert_eq!(scalar("=MIN(Table1[Date])").text(), "2025-12-31");
}
#[test]
fn count_numbers_only() {
    assert_num!("=COUNT(Table1[Money Amount])", 6.0);
    assert_num!("=COUNT(Table1[Name])", 0.0);
    assert_num!("=COUNT(Table1[Date])", 6.0);
}
#[test]
fn counta_counts_non_blank() {
    assert_num!("=COUNTA(Table1[Money Amount])", 6.0);
    assert_num!("=COUNTA(Table1[Name])", 6.0);
}
#[test]
fn countblank() {
    assert_num!("=COUNTBLANK(Table1[Money Amount])", 1.0);
    assert_num!("=COUNTBLANK(Table1[Category 1])", 1.0);
    assert_num!("=COUNTBLANK(Table1[Date])", 1.0);
}
#[test]
fn count_scalars() {
    assert_num!("=COUNT(1,2,\"a\")", 2.0);
    assert_num!("=COUNTA(1,2,\"a\")", 3.0);
}
#[test]
fn median_even_count() {
    assert_num!("=MEDIAN(Table1[Money Amount])", 6.0);
}
fn amounts() -> Vec<f64> {
    vec![10.0, 5.0, 7.0, 3.0, 20.0, 1.0]
}
fn var(xs: &[f64], sample: bool) -> f64 {
    let m = xs.iter().sum::<f64>() / xs.len() as f64;
    let ss: f64 = xs.iter().map(|x| (x - m).powi(2)).sum();
    ss / (xs.len() as f64 - if sample { 1.0 } else { 0.0 })
}
#[test]
fn stdev_and_var() {
    let xs = amounts();
    assert_num!("=VAR.S(Table1[Money Amount])", var(&xs, true));
    assert_num!("=VAR.P(Table1[Money Amount])", var(&xs, false));
    assert_num!("=STDEV.S(Table1[Money Amount])", var(&xs, true).sqrt());
    assert_num!("=STDEV.P(Table1[Money Amount])", var(&xs, false).sqrt());
}
#[test]
fn stdev_legacy_aliases() {
    let xs = amounts();
    assert_num!("=STDEV(Table1[Money Amount])", var(&xs, true).sqrt());
    assert_num!("=VARP(Table1[Money Amount])", var(&xs, false));
}
#[test]
fn percentile_and_quartile() {
    assert_num!("=PERCENTILE.INC(Table1[Money Amount], 0.25)", 3.5);
    assert_num!("=PERCENTILE.INC(Table1[Money Amount], 0)", 1.0);
    assert_num!("=PERCENTILE.INC(Table1[Money Amount], 1)", 20.0);
    assert_num!("=QUARTILE.INC(Table1[Money Amount], 3)", 9.25);
    assert_num!("=QUARTILE.INC(Table1[Money Amount], 2)", 6.0);
}
#[test]
fn percentile_out_of_range_is_num_error() {
    assert_eq!(
        err_code("=PERCENTILE.INC(Table1[Money Amount], 1.5)"),
        Some(6)
    );
}
#[test]
fn correl_perfect() {
    assert_num!("=CORREL(Table1[Money Amount], Table1[Qty])", 1.0);
}
#[test]
fn text_aggregates() {
    assert_eq!(text("=TEXTJOIN(\"-\", TRUE, \"a\", \"\", \"b\")"), "a-b");
    assert_eq!(text("=TEXTJOIN(\"-\", FALSE, \"a\", \"\", \"b\")"), "a--b");
    assert_eq!(
        text("=TEXTJOIN(\",\", TRUE, Table1[Category 1])"),
        "YES,yes,NO,YES,Yes ,x"
    );
    assert_eq!(
        text("=CONCAT(Table1[Name])"),
        "AppleavocadoBananaA_b%caba*b"
    );
}
#[test]
fn and_or_over_ranges() {
    assert!(!boolean("=AND(Table1[Flag])"));
    assert!(boolean("=OR(Table1[Flag])"));
}
#[test]
fn multi_table_scalar() {
    assert_num!("=SUM(Table1[Money Amount])+SUM(Orders[Amount])", 256.0);
}
#[test]
fn aggregates_inside_scalar_functions() {
    assert_num!("=ROUND(AVERAGE(Table1[Money Amount]), 2)", 7.67);
    assert_num!(
        "=SUM(Table1[Money Amount])/COUNT(Table1[Money Amount])",
        46.0 / 6.0
    );
}

// ---------------------------------------------------------------- *IFS / criteria

#[test]
fn sumifs_not_yes_includes_blanks() {
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"<>YES\")",
        31.0
    );
}
#[test]
fn countifs_not_yes_matches_blank_cells() {
    assert_num!("=COUNTIFS(Table1[Category 1], \"<>YES\")", 4.0);
}
#[test]
fn countif_yes_case_insensitive() {
    assert_num!("=COUNTIF(Table1[Category 1], \"YES\")", 3.0);
    assert_num!("=COUNTIF(Table1[Category 1], \"yEs\")", 3.0);
}
#[test]
fn criteria_trailing_space_does_not_match() {
    assert_num!("=COUNTIF(Table1[Category 1], \"yes \")", 1.0);
}
#[test]
fn numeric_comparison_criteria() {
    assert_num!("=COUNTIFS(Table1[Money Amount], \">=10\")", 2.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \">5\")", 3.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \"<=5\")", 3.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \"<5\")", 2.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \"=7\")", 1.0);
}
#[test]
fn numeric_not_equal_counts_blanks() {
    assert_num!("=COUNTIFS(Table1[Money Amount], \"<>7\")", 6.0);
}
#[test]
fn numeric_literal_criteria() {
    assert_num!("=COUNTIFS(Table1[Money Amount], 7)", 1.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \"7\")", 1.0);
}
#[test]
fn criteria_built_with_concat() {
    assert_num!("=COUNTIFS(Table1[Money Amount], \">=\"&5)", 4.0);
}
#[test]
fn criteria_with_nested_aggregate() {
    assert_num!(
        "=COUNTIFS(Table1[Money Amount], \">\"&AVERAGE(Table1[Money Amount]))",
        2.0
    );
}
#[test]
fn multiple_criteria_and() {
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\", Table1[Money Amount], \">=10\")",
        10.0
    );
}
#[test]
fn averageifs() {
    assert_num!(
        "=AVERAGEIFS(Table1[Money Amount], Table1[Category 1], \"YES\")",
        7.5
    );
}
#[test]
fn averageifs_no_match_is_div0() {
    let c = scalar("=AVERAGEIFS(Table1[Money Amount], Table1[Category 1], \"zzz\")");
    assert_eq!(c.err, Some(2));
    assert!(c.is_null());
}
#[test]
fn empty_matches_return_zero() {
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"zzz\")",
        0.0
    );
    assert_num!(
        "=MAXIFS(Table1[Money Amount], Table1[Category 1], \"zzz\")",
        0.0
    );
    assert_num!(
        "=MINIFS(Table1[Money Amount], Table1[Category 1], \"zzz\")",
        0.0
    );
    assert_num!("=COUNTIFS(Table1[Category 1], \"zzz\")", 0.0);
}
#[test]
fn maxifs_minifs() {
    assert_num!(
        "=MAXIFS(Table1[Money Amount], Table1[Category 1], \"<>YES\")",
        20.0
    );
    assert_num!(
        "=MINIFS(Table1[Money Amount], Table1[Category 1], \"<>YES\")",
        1.0
    );
}
#[test]
fn blank_criteria() {
    assert_num!("=COUNTIFS(Table1[Category 1], \"\")", 1.0);
    assert_num!("=COUNTIFS(Table1[Category 1], \"=\")", 1.0);
    assert_num!("=COUNTIFS(Table1[Category 1], \"<>\")", 6.0);
    assert_num!("=COUNTIFS(Table1[Money Amount], \"=\")", 1.0);
}
#[test]
fn wildcard_star() {
    assert_num!("=COUNTIFS(Table1[Name], \"A*\")", 4.0);
    assert_num!("=COUNTIFS(Table1[Name], \"*b\")", 2.0);
    assert_num!("=COUNTIFS(Table1[Name], \"*\")", 6.0);
}
#[test]
fn wildcard_question_mark() {
    assert_num!("=COUNTIFS(Table1[Name], \"?a*\")", 2.0);
    assert_num!("=COUNTIFS(Table1[Name], \"???\")", 2.0);
}
#[test]
fn wildcard_sql_metacharacters_are_literal() {
    assert_num!("=COUNTIFS(Table1[Name], \"A_b*\")", 1.0);
    assert_num!("=COUNTIFS(Table1[Name], \"a_b%\")", 1.0);
    assert_num!("=COUNTIFS(Table1[Name], \"A%\")", 0.0);
}
#[test]
fn wildcard_tilde_escape() {
    assert_num!("=COUNTIFS(Table1[Name], \"a~*b\")", 1.0);
    assert_num!("=COUNTIFS(Table1[Name], \"a~?b\")", 0.0);
}
#[test]
fn negated_wildcard_matches_blank_names() {
    assert_num!("=COUNTIFS(Table1[Name], \"<>A*\")", 3.0);
}
#[test]
fn text_criteria_on_numeric_column_never_match() {
    assert_num!("=COUNTIFS(Table1[Money Amount], \"abc\")", 0.0);
    assert_num!("=COUNTIFS(Table1[Name], 5)", 0.0);
}
#[test]
fn date_criteria_from_function() {
    assert_num!("=COUNTIFS(Table1[Date], \">=\"&DATE(2026,2,1))", 4.0);
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Date], \">=\"&DATE(2026,1,1))",
        23.0
    );
}
#[test]
fn date_criteria_iso_string() {
    assert_num!(
        "=SUMIFS(Table1[Money Amount], Table1[Date], \">=2026-01-01\")",
        23.0
    );
    assert_num!("=COUNTIFS(Table1[Date], \"<2026-01-01\")", 1.0);
}
#[test]
fn boolean_criteria() {
    assert_num!("=COUNTIFS(Table1[Flag], TRUE)", 3.0);
    assert_num!("=COUNTIFS(Table1[Flag], \"=FALSE\")", 3.0);
    assert_num!("=COUNTIFS(Table1[Flag], \"<>TRUE\")", 4.0);
}
#[test]
fn sumif_and_averageif() {
    assert_num!(
        "=SUMIF(Table1[Category 1], \"YES\", Table1[Money Amount])",
        15.0
    );
    assert_num!("=SUMIF(Table1[Money Amount], \">5\")", 37.0);
    assert_num!("=AVERAGEIF(Table1[Money Amount], \">5\")", 37.0 / 3.0);
    assert_num!(
        "=AVERAGEIF(Table1[Category 1], \"YES\", Table1[Money Amount])",
        7.5
    );
    assert_num!("=COUNTIF(Table1[Money Amount], \">5\")", 3.0);
}
#[test]
fn criteria_range_expression() {
    assert_num!("=COUNTIFS(Table1[Money Amount]*2, \">=20\")", 2.0);
}

// ---------------------------------------------------------------- cross-file references

#[test]
fn cross_file_bare() {
    assert_num!("=SUM(sales.parquet!Orders[Amount])", 3000.0);
}
#[test]
fn cross_file_quoted() {
    assert_num!("=SUM('Q3 sales.xlsx'!Orders[Amount])", 1200.0);
    assert_num!("=SUM('sales.parquet'!Orders[Amount])", 3000.0);
}
#[test]
fn cross_file_bracket_alias() {
    assert_num!("=SUM([sales.parquet]Orders[Amount])", 3000.0);
}
#[test]
fn cross_file_does_not_shadow_local_table() {
    assert_num!("=SUM(Orders[Amount])", 210.0);
    assert_num!(
        "=SUM(Orders[Amount])+SUM(sales.parquet!Orders[Amount])",
        3210.0
    );
}
#[test]
fn cross_file_sumifs() {
    assert_num!(
        "=SUMIFS(sales.parquet!Orders[Amount], sales.parquet!Orders[id], \">1\")",
        2000.0
    );
}
#[test]
fn cross_file_case_insensitive() {
    assert_num!("=SUM(SALES.PARQUET!orders[AMOUNT])", 3000.0);
}

// ---------------------------------------------------------------- lookups (scalar)

#[test]
fn xlookup_scalar_exact_case_insensitive() {
    assert_eq!(
        text("=XLOOKUP(\"c2\", 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region])"),
        "South"
    );
}
#[test]
fn xlookup_first_match_wins() {
    assert_eq!(
        text("=XLOOKUP(\"c1\", 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region])"),
        "North"
    );
}
#[test]
fn xlookup_last_to_first() {
    assert_eq!(
        text("=XLOOKUP(\"c1\", 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region], , 0, -1)"),
        "DUP"
    );
}
#[test]
fn xlookup_if_not_found() {
    assert_eq!(
        text("=XLOOKUP(\"zz\", 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region], \"none\")"),
        "none"
    );
}
#[test]
fn xlookup_not_found_is_na() {
    let c = scalar("=XLOOKUP(\"zz\", 'crm.xlsx'!Customers[ID], 'crm.xlsx'!Customers[Region])");
    assert_eq!(c.err, Some(7));
    assert!(c.is_null());
}
#[test]
fn xlookup_numeric_key() {
    assert_num!("=XLOOKUP(50, Rates[MinAmt], Rates[Rate])", 0.05);
}
#[test]
fn xlookup_next_smaller_and_larger() {
    assert_num!("=XLOOKUP(75, Rates[MinAmt], Rates[Rate], , -1)", 0.05);
    assert_num!("=XLOOKUP(75, Rates[MinAmt], Rates[Rate], , 1)", 0.10);
}
#[test]
fn xlookup_below_smallest_is_na() {
    assert_eq!(
        err_code("=XLOOKUP(-5, Rates[MinAmt], Rates[Rate], , -1)"),
        Some(7)
    );
}
#[test]
fn vlookup_exact() {
    assert_num!("=VLOOKUP(100, Rates, 2, FALSE)", 0.10);
    assert_eq!(err_code("=VLOOKUP(75, Rates, 2, FALSE)"), Some(7));
}
#[test]
fn vlookup_approximate_default() {
    assert_num!("=VLOOKUP(75, Rates, 2)", 0.05);
    assert_num!("=VLOOKUP(75, Rates, 2, TRUE)", 0.05);
    assert_num!("=VLOOKUP(1000, Rates, 2, TRUE)", 0.10);
    assert_num!("=VLOOKUP(0, Rates, 2, TRUE)", 0.0);
}
#[test]
fn vlookup_column_one_returns_key() {
    assert_num!("=VLOOKUP(50, Rates, 1, FALSE)", 50.0);
}
#[test]
fn index_match_exact() {
    assert_num!("=INDEX(Rates[Rate], MATCH(50, Rates[MinAmt], 0))", 0.05);
    assert_eq!(
        text("=INDEX(Table1[Name], MATCH(\"banana\", Table1[Name], 0))"),
        "Banana"
    );
}
#[test]
fn match_types() {
    assert_num!("=MATCH(50, Rates[MinAmt], 0)", 2.0);
    assert_num!("=MATCH(75, Rates[MinAmt], 1)", 2.0);
    assert_num!("=MATCH(75, Rates[MinAmt])", 2.0);
    assert_eq!(err_code("=MATCH(51, Rates[MinAmt], 0)"), Some(7));
}
#[test]
fn index_out_of_range_is_ref_error() {
    assert_eq!(err_code("=INDEX(Rates[Rate], 9)"), Some(4));
    assert_eq!(err_code("=INDEX(Rates[Rate], -1)"), Some(4));
}
#[test]
fn index_on_table_with_column_number() {
    assert_num!("=INDEX(Rates, 2, 2)", 0.05);
    assert_num!("=INDEX(Rates[Rate], 3)", 0.10);
}
#[test]
fn index_match_not_found_propagates_na() {
    assert_eq!(
        err_code("=INDEX(Rates[Rate], MATCH(51, Rates[MinAmt], 0))"),
        Some(7)
    );
    assert_num!(
        "=IFERROR(INDEX(Rates[Rate], MATCH(51, Rates[MinAmt], 0)), -1)",
        -1.0
    );
}

// ---------------------------------------------------------------- fusion

#[test]
fn fused_scalar_formulas_share_one_scan() {
    let cat = catalog();
    let opts = kalq_formula::CompileOptions::default();
    let f1 = kalq_formula::compile(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\")",
        kalq_formula::Syntax::Excel,
        &cat,
        &opts,
    )
    .unwrap();
    let f2 = kalq_formula::compile(
        "=COUNTIFS(Table1[Name], \"A*\")",
        kalq_formula::Syntax::Excel,
        &cat,
        &opts,
    )
    .unwrap();
    let f3 = kalq_formula::compile(
        "=AVERAGEIFS(Table1[Money Amount], Table1[Category 1], \"zzz\")",
        kalq_formula::Syntax::Excel,
        &cat,
        &opts,
    )
    .unwrap();
    let sql = kalq_formula::fuse_scalar(&[("a", &f1), ("b", &f2), ("c", &f3)]).unwrap();
    assert_eq!(sql.matches("FROM").count(), 1, "{sql}");
    let conn = db();
    let (a, b, c, ce): (f64, i64, Option<f64>, Option<i64>) = conn
        .query_row(&sql, [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(a, 15.0);
    assert_eq!(b, 4);
    assert_eq!(c, None);
    assert_eq!(ce, Some(2));
}
#[test]
fn fusion_refuses_different_tables() {
    let cat = catalog();
    let opts = kalq_formula::CompileOptions::default();
    let f1 = kalq_formula::compile(
        "=SUM(Table1[Money Amount])",
        kalq_formula::Syntax::Excel,
        &cat,
        &opts,
    )
    .unwrap();
    let f2 = kalq_formula::compile(
        "=SUM(Orders[Amount])",
        kalq_formula::Syntax::Excel,
        &cat,
        &opts,
    )
    .unwrap();
    assert!(kalq_formula::fuse_scalar(&[("a", &f1), ("b", &f2)]).is_none());
}
#[test]
fn single_formula_with_many_aggregates_is_one_scan() {
    let c = compile_with(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\") + COUNTIFS(Table1[Name], \"A*\") + MAX(Table1[Qty])",
        None,
    )
    .unwrap();
    assert_eq!(c.query_sql.matches("FROM").count(), 1, "{}", c.query_sql);
    let conn = db();
    assert_eq!(exec(&conn, &c)[0].num(), 15.0 + 4.0 + 99.0);
}

#[test]
fn review_numeric_wildcard() {
    assert_eq!(num("=COUNTIF(Table1[id],\"*\")"), 0.0);
}
#[test]
fn review_dynamic_criterion() {
    assert_eq!(num("=COUNTIF(Table1[id],LOWER(\">1\"))"), 6.0);
}
#[test]
fn review_criterion_error() {
    assert_eq!(err_code("=COUNTIF(Table1[id],NA())"), Some(7));
}

#[test]
fn review_dynamic_patterns_and_empty_errors() {
    assert_eq!(num("=COUNTIF(Table1[Name],LOWER(\"a*\"))"), 4.0);
    assert_eq!(num("=COUNTIF(Table1[Name],LOWER(\"a~*b\"))"), 1.0);
    assert_eq!(num("=COUNTIF(Table1[id],LOWER(\"*\"))"), 0.0);
    let conn = db();
    conn.execute_batch("DELETE FROM Table1").unwrap();
    let compiled = compile_with("=COUNTIF(Table1[id],NA())", None).unwrap();
    assert_eq!(exec(&conn, &compiled)[0].err, Some(7));
}

#[test]
fn aggregate_scalar_compositions_return_one_row() {
    use kalq_formula::{compile, CompileOptions, Grain, Syntax};
    for formula in [
        "=SUM(Table1[Money Amount])/0",
        "=SUM(Table1[Money Amount])/COUNT(Table1[Money Amount])",
        "=IFERROR(SUM(Table1[Money Amount])/0,\"n/a\")",
        "=ROUND(AVERAGE(Table1[Money Amount]),2)",
        "=IF(SUM(Table1[Money Amount])>0,SUM(Table1[Money Amount])/0,0)",
    ] {
        let c = compile(
            formula,
            Syntax::Excel,
            &catalog(),
            &CompileOptions::default(),
        )
        .unwrap();
        assert_eq!(c.grain, Grain::Scalar, "{formula}");
        let db = db();
        let cells = exec(&db, &c);
        assert_eq!(cells.len(), 1, "{formula}: {}", c.query_sql);
        if formula.contains("IFERROR") {
            assert_eq!(cells[0].text(), "n/a");
        } else if formula.contains("/0") {
            assert_eq!(cells[0].err, Some(2));
        } else if formula.contains("ROUND") {
            assert!((cells[0].num() - 7.67).abs() < 1e-10);
        } else {
            assert!((cells[0].num() - 46.0 / 6.0).abs() < 1e-10);
        }
        db.execute_batch("DELETE FROM Table1").unwrap();
        assert_eq!(exec(&db, &c).len(), 1, "empty input: {formula}");
    }
}

#[test]
fn range_dimensions() {
    assert_num!("=ROWS(Table1[Money Amount])", 7.0);
    assert_num!("=ROWS(Table1)", 7.0);
    assert_num!("=COLUMNS(Table1[Money Amount])", 1.0);
    assert_num!("=COLUMNS(Table1)", 7.0);
    assert_num!("=COLUMNS(Table1[[id]:[Name]])", 4.0);
    assert_num!("=LET(t,Table1,ROWS(t))", 7.0);
}
