mod common;
use kalq_formula::*;

struct WithUdf(common::TestCatalog);
impl Catalog for WithUdf {
    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
        self.0.resolve_table(file, table)
    }
    fn udf(&self, name: &str) -> Option<UdfSig> {
        name.eq_ignore_ascii_case("discount").then(|| UdfSig {
            name: "discount".into(),
            arity: 3,
        })
    }
}

fn sql(src: &str, cat: &dyn Catalog) -> Result<Compiled, FormulaError> {
    compile(src, Syntax::Excel, cat, &CompileOptions::default())
}

#[test]
fn unknown_function_without_udf_is_name_error() {
    let cat = common::catalog();
    let e = sql("=DISCOUNT(1, 2, 3)", &cat).unwrap_err();
    assert_eq!(e.code, ErrorCode::Name);
}

#[test]
fn udf_call_falls_through_to_sql_function() {
    let cat = WithUdf(common::catalog());
    let c = sql("=Discount(100, 0.05, 3)", &cat).unwrap();
    assert!(
        c.query_sql.contains("\"discount\"(100, 5e-2, 3)"),
        "{}",
        c.query_sql
    );
    assert_eq!(c.ty, ScalarType::Number);
}

#[test]
fn udf_arity_is_checked_and_builtins_win() {
    let cat = WithUdf(common::catalog());
    assert_eq!(
        sql("=discount(1, 2)", &cat).unwrap_err().code,
        ErrorCode::Value
    );
    assert!(sql("=ABS(-1)", &cat).is_ok());
}
