//! Compile-only tests: SQL snapshots, error diagnostics, API shape. No DuckDB needed.
mod common;
use common::*;
use kalq_formula::*;

fn sql(f: &str, cur: Option<&str>) -> String {
    compile_with(f, cur)
        .unwrap_or_else(|e| panic!("{f}: {e}"))
        .query_sql
}
fn expr(f: &str, cur: Option<&str>) -> String {
    compile_with(f, cur)
        .unwrap_or_else(|e| panic!("{f}: {e}"))
        .expr_sql
}
fn error(f: &str, cur: Option<&str>) -> FormulaError {
    match compile_with(f, cur) {
        Ok(c) => panic!("{f} unexpectedly compiled: {}", c.query_sql),
        Err(e) => e,
    }
}

// ---------------------------------------------------------------- SQL snapshots

#[test]
fn snapshot_owner_example() {
    assert_eq!(
        sql("=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\")", None),
        "SELECT COALESCE(sum(t.\"Money Amount\") FILTER (WHERE (lower(t.\"Category 1\") = 'yes')), 0) AS \"result\" FROM \"Table1\" AS t"
    );
}
#[test]
fn snapshot_scalar_expr_is_self_contained() {
    assert_eq!(
        expr("=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\")", None),
        "(SELECT COALESCE(sum(t.\"Money Amount\") FILTER (WHERE (lower(t.\"Category 1\") = 'yes')), 0) FROM \"Table1\" AS t)"
    );
}
#[test]
fn snapshot_ne_uses_is_distinct_from() {
    assert_eq!(
        sql("=COUNTIFS(Table1[Category 1], \"<>YES\")", None),
        "SELECT count(*) FILTER (WHERE (lower(t.\"Category 1\") IS DISTINCT FROM 'yes')) AS \"result\" FROM \"Table1\" AS t"
    );
}
#[test]
fn snapshot_wildcard_pattern() {
    assert_eq!(
        sql("=COUNTIFS(Table1[Name], \"A*\")", None),
        "SELECT count(*) FILTER (WHERE COALESCE(t.\"Name\" ILIKE 'a%' ESCAPE '\\', FALSE)) AS \"result\" FROM \"Table1\" AS t"
    );
}
#[test]
fn snapshot_numeric_criteria() {
    assert_eq!(
        sql("=COUNTIFS(Table1[Money Amount], \">=10\")", None),
        "SELECT count(*) FILTER (WHERE (t.\"Money Amount\" >= 10)) AS \"result\" FROM \"Table1\" AS t"
    );
}
#[test]
fn snapshot_row_division_guard_and_error_column() {
    assert_eq!(
        sql("=[@Amount]/[@Qty]", Some("Orders")),
        "SELECT t.*, (COALESCE(t.\"Amount\", 0) / NULLIF(COALESCE(t.\"Qty\", 0), 0)) AS \"result\", CAST(CASE WHEN COALESCE(t.\"Qty\", 0) = 0 THEN 2 END AS UTINYINT) AS \"result$err\" FROM \"Orders\" AS t"
    );
}
#[test]
fn snapshot_row_blank_is_zero() {
    assert_eq!(
        sql("=[@Amount]*1.1", Some("Orders")),
        "SELECT t.*, (COALESCE(t.\"Amount\", 0) * 1.1e0) AS \"result\" FROM \"Orders\" AS t"
    );
}
#[test]
fn snapshot_window_form() {
    assert_eq!(
        sql("=SUMIFS(Orders[Amount], Orders[CustomerID], [@CustomerID])", Some("Orders")),
        "SELECT t.*, COALESCE(sum(t.\"Amount\") FILTER (WHERE t.\"CustomerID\" IS NOT NULL) OVER (PARTITION BY lower(t.\"CustomerID\")), 0) AS \"result\" FROM \"Orders\" AS t"
    );
}
#[test]
fn snapshot_round_inlines_decimal_cast() {
    let s = sql("=ROUND([@Amount], 2)", Some("Orders"));
    assert!(
        s.contains("CAST(round(CAST(COALESCE(t.\"Amount\", 0) AS DECIMAL(38,12)), 2) AS DOUBLE)"),
        "{s}"
    );
}
#[test]
fn snapshot_vlookup_approx_is_ordered_subquery() {
    let s = expr("=VLOOKUP([@Amount], Rates, 2, TRUE)", Some("Orders"));
    assert_eq!(
        s,
        "(SELECT a1.\"Rate\" FROM \"Rates\" AS a1 WHERE a1.\"MinAmt\" <= COALESCE(t.\"Amount\", 0) ORDER BY a1.\"MinAmt\" DESC LIMIT 1)"
    );
}
#[test]
fn snapshot_cross_file_relation_is_schema_qualified() {
    let s = sql("=SUM(sales.parquet!Orders[Amount])", None);
    assert!(s.contains("FROM \"sales.parquet\".\"Orders\" AS t"), "{s}");
}
#[test]
fn snapshot_multi_aggregate_formula_is_single_scan() {
    let s = sql(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\") + COUNTIFS(Table1[Name], \"A*\")",
        None,
    );
    assert_eq!(s.matches("FROM").count(), 1);
    assert!(s.contains("sum(") && s.contains("count(*)"));
}
#[test]
fn snapshot_two_tables_use_subqueries() {
    let s = sql("=SUM(Table1[Money Amount])+SUM(Orders[Amount])", None);
    assert_eq!(s.matches("(SELECT").count(), 2, "{s}");
    assert!(!s.contains(" AS t"), "{s}");
}
#[test]
fn snapshot_pure_scalar_has_no_from() {
    assert_eq!(sql("=1+2*3", None), "SELECT 7 AS \"result\"");
    assert_eq!(sql("=\"a\"&\"b\"", None), "SELECT 'ab' AS \"result\"");
}
#[test]
fn snapshot_text_equality_lowercases_literal() {
    let s = sql("=[@Name]=\"APPLE\"", Some("Table1"));
    assert!(s.contains("= 'apple'"), "{s}");
}
#[test]
fn snapshot_iferror_removes_error_column() {
    let s = sql("=IFERROR([@Amount]/[@Qty], 0)", Some("Orders"));
    assert!(!s.contains("$err"), "{s}");
    assert!(s.contains("CASE WHEN"), "{s}");
}
#[test]
fn snapshot_mod_floor_form() {
    let s = expr("=MOD(7,3)", None);
    assert!(s.contains("floor"), "{s}");
}
#[test]
fn snapshot_ifs_without_default_adds_na() {
    let c = compile_with("=IFS(1>2,\"a\")", None).unwrap();
    assert!(c.err_sql.is_some());
    assert!(c.may_error().contains(&ErrorCode::Na));
}
#[test]
fn snapshot_if_chain_is_case_expression() {
    let s = sql(
        "=IFS([@Qty]>=100,\"L\",[@Qty]>=50,\"M\",TRUE,\"S\")",
        Some("Orders"),
    );
    assert!(s.contains("CASE WHEN"), "{s}");
    assert!(s.contains("WHEN TRUE THEN 'S'"), "{s}");
    assert!(s.contains("(COALESCE(t.\"Qty\", 0) >= 100)"), "{s}");
}

// ---------------------------------------------------------------- IR / types / grain

#[test]
fn ir_scalar_type_of_results() {
    assert_eq!(compile_with("=1+1", None).unwrap().ty, ScalarType::Number);
    assert_eq!(compile_with("=\"a\"", None).unwrap().ty, ScalarType::Text);
    assert_eq!(compile_with("=1<2", None).unwrap().ty, ScalarType::Bool);
    assert_eq!(
        compile_with("=DATE(2026,1,1)", None).unwrap().ty,
        ScalarType::Date
    );
    assert_eq!(
        compile_with("=MAX(Table1[Date])", None).unwrap().ty,
        ScalarType::Date
    );
    assert_eq!(
        compile_with("=UPPER(\"a\")", None).unwrap().ty,
        ScalarType::Text
    );
}
#[test]
fn ir_constant_folding() {
    let c = compile_with("=2*3+4", None).unwrap();
    assert!(matches!(c.ir.kind, ExprKind::Literal(ir::Literal::Number(v)) if v == 10.0));
    let c = compile_with("=\"a\"&\"b\"&1", None).unwrap();
    assert!(matches!(&c.ir.kind, ExprKind::Literal(ir::Literal::Text(s)) if s == "ab1"));
}
#[test]
fn ir_grain_of_row_formula() {
    let c = compile_with("=[@Qty]+1", Some("Table1")).unwrap();
    assert_eq!(
        c.ir.ty.grain(),
        Grain::Row {
            table: "\"Table1\"".into()
        }
    );
    assert_eq!(
        c.grain,
        Grain::Row {
            table: "Table1".into()
        }
    );
}
#[test]
fn ir_error_mask_div() {
    let c = compile_with("=1/[@Qty]", Some("Table1")).unwrap();
    assert!(c.ir.ty.may_error.contains(ErrorCode::Div0));
    let c = compile_with("=1/2", None).unwrap();
    assert!(c.ir.ty.may_error.is_empty());
}
#[test]
fn ir_error_mask_catch_removes_codes() {
    let c = compile_with("=IFERROR(1/[@Qty], 0)", Some("Table1")).unwrap();
    assert!(c.ir.ty.may_error.is_empty());
    let c = compile_with("=IFNA(1/[@Qty], 0)", Some("Table1")).unwrap();
    assert!(c.ir.ty.may_error.contains(ErrorCode::Div0));
}
#[test]
fn ir_aggregate_filter_has_one_predicate_per_pair() {
    let c = compile_with(
        "=SUMIFS(Table1[Money Amount], Table1[Category 1], \"YES\", Table1[Name], \"A*\")",
        None,
    )
    .unwrap();
    let ExprKind::Aggregate(a) = &c.ir.kind else {
        panic!()
    };
    assert_eq!(a.filter.len(), 2);
    assert_eq!(a.func, ir::AggFunc::Sum);
    assert_eq!(a.table, "\"Table1\"");
}
#[test]
fn ir_criteria_parsed_at_bind_time() {
    let c = compile_with("=COUNTIFS(Table1[Name], \"A*\")", None).unwrap();
    let ExprKind::Aggregate(a) = &c.ir.kind else {
        panic!()
    };
    assert!(
        matches!(&a.filter[0].crit, ir::Criteria::Pattern { like, negate: false } if like == "a%")
    );
}
#[test]
fn ir_dynamic_criteria_for_cell_refs() {
    let c = compile_with(
        "=COUNTIFS(Orders[CustomerID], [@CustomerID])",
        Some("Orders"),
    )
    .unwrap();
    let ExprKind::Aggregate(a) = &c.ir.kind else {
        panic!()
    };
    assert!(matches!(
        &a.filter[0].crit,
        ir::Criteria::Dynamic {
            op: ir::CmpOp::Eq,
            ..
        }
    ));
}
#[test]
fn ir_dynamic_criteria_operator_prefix() {
    let c = compile_with(
        "=COUNTIFS(Orders[Amount], \">=\"&[@Amount])",
        Some("Orders"),
    )
    .unwrap();
    let ExprKind::Aggregate(a) = &c.ir.kind else {
        panic!()
    };
    assert!(matches!(
        &a.filter[0].crit,
        ir::Criteria::Dynamic {
            op: ir::CmpOp::Ge,
            ..
        }
    ));
}
#[test]
fn supported_function_count() {
    let f = supported_functions();
    assert!(f.len() >= 85, "{} functions", f.len());
    for must in [
        "SUM",
        "SUMIFS",
        "XLOOKUP",
        "VLOOKUP",
        "INDEX",
        "MATCH",
        "LET",
        "TEXT",
        "DATEDIF",
        "STDEV.S",
        "PERCENTILE.INC",
        "QUARTILE.INC",
        "CORREL",
        "TEXTJOIN",
        "SWITCH",
        "IFNA",
        "XOR",
        "EOMONTH",
    ] {
        assert!(f.contains(&must), "missing {must}");
    }
}

// ---------------------------------------------------------------- diagnostics

#[test]
fn unknown_function_is_name_error() {
    let e = error("=FOOBAR(1)", None);
    assert_eq!(e.code, ErrorCode::Name);
    assert!(e.message.contains("FOOBAR"));
}
#[test]
fn deferred_functions_are_name_errors_with_message() {
    {
        let f = "=LAMBDA(x,x+1)";
        let e = error(f, None);
        assert_eq!(e.code, ErrorCode::Name, "{f}");
        assert!(e.message.contains("not supported yet"), "{}", e.message);
    }
}
#[test]
fn unknown_table_is_ref_error() {
    let e = error("=SUM(Nope[Amount])", None);
    assert_eq!(e.code, ErrorCode::Ref);
    assert!(e.message.contains("Nope"));
}
#[test]
fn unknown_column_is_ref_error_listing_columns() {
    let e = error("=SUM(Table1[Nope])", None);
    assert_eq!(e.code, ErrorCode::Ref);
    assert!(e.message.contains("Money Amount"), "{}", e.message);
}
#[test]
fn missing_source_is_ref_error() {
    let e = error("=SUM(missing.parquet!Orders[Amount])", None);
    assert_eq!(e.code, ErrorCode::Ref);
    assert!(e.message.contains("missing.parquet"));
}
#[test]
fn host_ref_without_current_table_is_ref_error() {
    assert_eq!(error("=[@Amount]", None).code, ErrorCode::Ref);
    assert_eq!(error("=SUM([Amount])", None).code, ErrorCode::Ref);
}
#[test]
fn this_row_of_another_table_is_value_error_with_hint() {
    let e = error("=Orders[@Amount]", Some("Table1"));
    assert_eq!(e.code, ErrorCode::Value);
    assert!(
        e.message.contains("XLOOKUP") || e.message.contains("SUMIFS"),
        "{}",
        e.message
    );
}
#[test]
fn row_refs_unknown_column() {
    assert_eq!(error("=[@Nope]", Some("Table1")).code, ErrorCode::Ref);
}
#[test]
fn bare_column_is_spill_error() {
    assert_eq!(error("=Table1[Money Amount]", None).code, ErrorCode::Spill);
    assert_eq!(
        error("=Table1[Money Amount]*2", None).code,
        ErrorCode::Spill
    );
}
#[test]
fn whole_table_is_value_error() {
    assert_eq!(error("=Table1", None).code, ErrorCode::Value);
}
#[test]
fn unknown_name_is_name_error() {
    assert_eq!(error("=foo+1", None).code, ErrorCode::Name);
}
#[test]
fn arity_errors() {
    assert_eq!(error("=IF(1)", None).code, ErrorCode::Value);
    assert_eq!(error("=ROUND(1)", None).code, ErrorCode::Value);
    assert_eq!(error("=LEN()", None).code, ErrorCode::Value);
    assert_eq!(error("=IFS(TRUE)", None).code, ErrorCode::Value);
    assert_eq!(
        error("=SUMIFS(Table1[Money Amount], Table1[Name])", None).code,
        ErrorCode::Value
    );
}
#[test]
fn ranges_from_different_tables_cannot_mix() {
    let e = error("=SUM(Table1[Money Amount]*Orders[Amount])", None);
    assert_eq!(e.code, ErrorCode::Value);
    assert!(e.message.contains("different tables"));
    assert_eq!(
        error(
            "=SUMIFS(Table1[Money Amount], Orders[CustomerID], \"x\")",
            None
        )
        .code,
        ErrorCode::Value
    );
}
#[test]
fn criteria_must_be_single_value() {
    assert_eq!(
        error(
            "=SUMIFS(Table1[Money Amount], Table1[Name], Table1[Name])",
            None
        )
        .code,
        ErrorCode::Value
    );
}
#[test]
fn criteria_range_must_be_column() {
    assert_eq!(
        error("=SUMIFS(Table1[Money Amount], \"a\", \"b\")", None).code,
        ErrorCode::Value
    );
}
#[test]
fn vlookup_bounds() {
    assert_eq!(
        error("=VLOOKUP(1, Rates, 3, FALSE)", None).code,
        ErrorCode::Ref
    );
    assert_eq!(
        error("=VLOOKUP(1, Rates, 0, FALSE)", None).code,
        ErrorCode::Ref
    );
    assert_eq!(
        error("=VLOOKUP(1, Rates[Rate], 1, FALSE)", None).code,
        ErrorCode::Value
    );
}
#[test]
fn xlookup_unsupported_modes() {
    assert_eq!(
        error("=XLOOKUP(1, Rates[MinAmt], Rates[Rate], , 3)", None).code,
        ErrorCode::Value
    );
}
#[test]
fn syntax_errors_carry_spans() {
    let e = error("=1 +", None);
    assert_eq!(e.code, ErrorCode::Value);
    let e = error("=SUM(1,,", None);
    assert!(e.span.start <= e.span.end);
    let e = error("=1 + #FOO", None);
    assert_eq!(e.span.start, 5);
}
#[test]
fn error_span_points_at_the_function() {
    let e = error("=1+FOOBAR(2)", None);
    assert_eq!(e.span, Span { start: 3, end: 12 });
}
#[test]
fn error_display_has_excel_code() {
    let e = error("=FOOBAR(1)", None);
    assert!(e.to_string().starts_with("#NAME?"));
}
#[test]
fn unsupported_header_items_are_ref_errors() {
    assert_eq!(
        error("=SUM(Table1[[#Headers],[Name]])", None).code,
        ErrorCode::Ref
    );
    assert_eq!(error("=SUM(Table1[#Totals])", None).code, ErrorCode::Ref);
}
#[test]
fn text_function_static_validation() {
    assert_eq!(error("=TEXT(1, \"General\")", None).code, ErrorCode::Value);
    assert_eq!(error("=TEXT(1, Table1[Name])", None).code, ErrorCode::Value);
    assert_eq!(
        error("=SUBSTITUTE(\"a\",\"a\",\"b\",2)", None).code,
        ErrorCode::Value
    );
    assert!(compile_with("=SEARCH(\"a*\",\"abc\")", None).is_ok());
}
#[test]
fn let_errors() {
    assert_eq!(error("=LET(1,2,3)", None).code, ErrorCode::Name);
    assert_eq!(error("=LET(x,1)", None).code, ErrorCode::Value);
}
#[test]
fn array_literals_are_rejected() {
    assert!(compile_with("={1,2,3}", None).is_err());
}
#[test]
fn a1_references_are_rejected() {
    assert!(compile_with("=A1+B2", None).is_err());
}

// ---------------------------------------------------------------- Syntax::Sql

fn compile_sql(src: &str, cur: Option<&str>) -> Result<Compiled, FormulaError> {
    let cat = catalog();
    let opts = CompileOptions {
        current_table: cur,
        output_name: Some("x"),
    };
    compile(src, Syntax::Sql, &cat, &opts)
}

#[test]
fn sql_expression_row_grain() {
    let c = compile_sql("\"Money Amount\" * 2", Some("Table1")).unwrap();
    assert_eq!(
        c.grain,
        Grain::Row {
            table: "Table1".into()
        }
    );
    assert_eq!(
        c.query_sql,
        "SELECT t.*, (\"Money Amount\" * 2) AS \"x\" FROM \"Table1\" AS t"
    );
}
#[test]
fn sql_expression_scalar_grain() {
    let c = compile_sql("sql: 1 + 2", None).unwrap();
    assert_eq!(c.grain, Grain::Scalar);
    assert_eq!(c.query_sql, "SELECT (1 + 2) AS \"x\"");
    assert_eq!(c.expr_sql, "(1 + 2)");
}
#[test]
fn sql_query_passthrough() {
    let c = compile_sql("SELECT sum(\"Amount\") FROM \"Orders\";", None).unwrap();
    assert_eq!(c.query_sql, "SELECT sum(\"Amount\") FROM \"Orders\"");
    assert_eq!(c.expr_sql, "(SELECT sum(\"Amount\") FROM \"Orders\")");
    assert!(matches!(c.ir.kind, ExprKind::Sql(_)));
}
#[test]
fn sql_validation_errors() {
    assert!(compile_sql("1; DROP TABLE x", None).is_err());
    assert!(compile_sql("(1", None).is_err());
    assert!(compile_sql("", None).is_err());
    assert!(compile_sql("DELETE FROM t", None).is_err());
}
#[test]
fn sql_row_grain_executes() {
    let conn = db();
    let c = compile_sql("\"Money Amount\" * 2", Some("Table1")).unwrap();
    let cells = exec(&conn, &c);
    assert_eq!(cells.len(), 7);
    assert_eq!(cells[0].num(), 20.0);
    assert!(cells[3].is_null());
}
#[test]
fn sql_query_executes() {
    let conn = db();
    let c = compile_sql("SELECT count(*) FROM \"Orders\"", None).unwrap();
    let v: i64 = conn.query_row(&c.query_sql, [], |r| r.get(0)).unwrap();
    assert_eq!(v, 6);
}

// ---------------------------------------------------------------- misc API

#[test]
fn leading_equals_is_optional() {
    assert_eq!(sql("1+1", None), sql("=1+1", None));
}
#[test]
fn quoted_identifiers_escape_double_quotes() {
    use kalq_formula::util::quote_ident;
    assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
}
#[test]
fn compiled_exposes_output_name() {
    assert_eq!(compile_with("=1", None).unwrap().output_name, "result");
}
#[test]
fn error_codes_roundtrip() {
    for c in ErrorCode::ALL {
        assert_eq!(ErrorCode::from_literal(c.literal()), Some(c));
        assert_eq!(ErrorCode::from_code(c.code()), Some(c));
    }
    assert_eq!(ErrorCode::Na.code(), 7);
    assert_eq!(ErrorCode::Div0.code(), 2);
}
#[test]
fn err_mask_basics() {
    let m = ir::ErrMask::of(ErrorCode::Na).union(ir::ErrMask::of(ErrorCode::Num));
    assert_eq!(m.codes(), vec![ErrorCode::Num, ErrorCode::Na]);
    assert!(!m.is_empty());
}
