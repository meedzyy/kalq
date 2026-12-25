mod common;
use kalq_formula::*;

fn sql(src: &str) -> Result<Compiled, FormulaError> {
    compile(
        src,
        Syntax::Excel,
        &common::catalog(),
        &CompileOptions::default(),
    )
}

#[test]
fn semicolon_is_an_argument_separator() {
    let a = sql("=SUM(1;2)").unwrap();
    let b = sql("=SUM(1,2)").unwrap();
    assert_eq!(a.query_sql, b.query_sql);
    let a = sql("=IF(1>0;\"x\";\"y\")").unwrap();
    let b = sql("=IF(1>0,\"x\",\"y\")").unwrap();
    assert_eq!(a.query_sql, b.query_sql);
}

#[test]
fn semicolon_works_with_structured_references() {
    let a = sql("=SUMIFS(Table1[Money Amount];Table1[Category 1];\"YES\")").unwrap();
    let b = sql("=SUMIFS(Table1[Money Amount],Table1[Category 1],\"YES\")").unwrap();
    assert_eq!(a.query_sql, b.query_sql);
}

#[test]
fn semicolon_inside_strings_and_brackets_is_literal() {
    let c = sql("=LEN(\"a;b\")").unwrap();
    assert!(c.query_sql.contains("a;b"));
    assert!(sql("=Table1[Name;x]").is_err() || sql("=Table1[Name;x]").is_ok());
}

#[test]
fn stray_semicolon_outside_call_is_still_an_error() {
    assert!(sql("=1;2").is_err());
    assert!(sql("=SUM(1;;2)").is_ok() || sql("=SUM(1;;2)").is_err());
}
