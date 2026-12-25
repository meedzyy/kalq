#![allow(dead_code)]
//! Shared fixtures: an in-memory DuckDB with small Excel-like tables and a matching `Catalog`.

use duckdb::Connection;
use kalq_formula::*;

pub struct TestCatalog {
    pub tables: Vec<(Option<String>, String, TableInfo)>,
}

impl Catalog for TestCatalog {
    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
        self.tables
            .iter()
            .find(|(f, t, _)| {
                f.as_deref().map(|x| x.to_lowercase()) == file.map(|x| x.to_lowercase())
                    && t.to_lowercase() == table.to_lowercase()
            })
            .map(|(_, _, i)| i.clone())
    }
}

fn info(sql_name: &str, cols: &[(&str, ScalarType)]) -> TableInfo {
    TableInfo {
        sql_name: sql_name.to_string(),
        columns: cols
            .iter()
            .map(|(n, t)| ColumnInfo {
                name: n.to_string(),
                ty: *t,
            })
            .collect(),
    }
}

pub fn catalog() -> TestCatalog {
    use ScalarType::*;
    let t1 = info(
        "\"Table1\"",
        &[
            ("id", Number),
            ("Money Amount", Number),
            ("Category 1", Text),
            ("Name", Text),
            ("Date", Date),
            ("Qty", Number),
            ("Flag", Bool),
        ],
    );
    let orders = info(
        "\"Orders\"",
        &[
            ("id", Number),
            ("CustomerID", Text),
            ("Amount", Number),
            ("Qty", Number),
            ("Date", Date),
        ],
    );
    let rates = info("\"Rates\"", &[("MinAmt", Number), ("Rate", Number)]);
    let customers = info(
        "\"crm.xlsx\".\"Customers\"",
        &[("ID", Text), ("Region", Text)],
    );
    let sales_orders = info(
        "\"sales.parquet\".\"Orders\"",
        &[("id", Number), ("Amount", Number)],
    );
    let q3_orders = info(
        "\"Q3 sales.xlsx\".\"Orders\"",
        &[("id", Number), ("Amount", Number)],
    );
    TestCatalog {
        tables: vec![
            (None, "Table1".into(), t1),
            (None, "Orders".into(), orders),
            (None, "Rates".into(), rates),
            (Some("crm.xlsx".into()), "Customers".into(), customers),
            (Some("sales.parquet".into()), "Orders".into(), sales_orders),
            (Some("Q3 sales.xlsx".into()), "Orders".into(), q3_orders),
        ],
    }
}

pub fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        r#"
CREATE TABLE "Table1"(id INTEGER, "Money Amount" DOUBLE, "Category 1" VARCHAR, "Name" VARCHAR, "Date" DATE, "Qty" DOUBLE, "Flag" BOOLEAN);
INSERT INTO "Table1" VALUES
 (1, 10,   'YES',  'Apple',   DATE '2026-01-15', 21, TRUE),
 (2, 5,    'yes',  'avocado', DATE '2026-02-10', 11, FALSE),
 (3, 7,    'NO',   'Banana',  DATE '2026-03-05', 15, TRUE),
 (4, NULL, 'YES',  'A_b%',    DATE '2026-03-20', 99, NULL),
 (5, 3,    NULL,   'cab',     DATE '2025-12-31', 7,  FALSE),
 (6, 20,   'Yes ', NULL,      NULL,              41, TRUE),
 (7, 1,    'x',    'a*b',     DATE '2026-04-01', 3,  FALSE);
CREATE TABLE "Orders"(id INTEGER, "CustomerID" VARCHAR, "Amount" DOUBLE, "Qty" DOUBLE, "Date" DATE);
INSERT INTO "Orders" VALUES
 (1, 'C1', 100, 4,    DATE '2026-01-05'),
 (2, 'c1', 50,  0,    DATE '2026-02-05'),
 (3, 'C2', 20,  NULL, DATE '2026-01-20'),
 (4, NULL, NULL, 2,   DATE '2026-03-01'),
 (5, 'C3', 30,  3,    DATE '2025-12-01'),
 (6, 'C2', 10,  5,    DATE '2026-02-02');
CREATE TABLE "Rates"("MinAmt" DOUBLE, "Rate" DOUBLE);
INSERT INTO "Rates" VALUES (0, 0.0), (50, 0.05), (100, 0.10);
CREATE SCHEMA "crm.xlsx";
CREATE TABLE "crm.xlsx"."Customers"("ID" VARCHAR, "Region" VARCHAR);
INSERT INTO "crm.xlsx"."Customers" VALUES ('C1','North'), ('c1','DUP'), ('C2','South'), ('C4','East');
CREATE SCHEMA "sales.parquet";
CREATE TABLE "sales.parquet"."Orders"(id INTEGER, "Amount" DOUBLE);
INSERT INTO "sales.parquet"."Orders" VALUES (1, 1000), (2, 2000);
CREATE SCHEMA "Q3 sales.xlsx";
CREATE TABLE "Q3 sales.xlsx"."Orders"(id INTEGER, "Amount" DOUBLE);
INSERT INTO "Q3 sales.xlsx"."Orders" VALUES (1, 300), (2, 400), (3, 500);
"#,
    )
    .unwrap();
    c
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub s: Option<String>,
    pub ty: String,
    pub err: Option<u8>,
}

impl Cell {
    pub fn num(&self) -> f64 {
        self.s
            .as_ref()
            .unwrap_or_else(|| panic!("NULL cell (err {:?})", self.err))
            .parse()
            .unwrap_or_else(|_| panic!("not a number: {:?}", self.s))
    }
    pub fn text(&self) -> String {
        self.s
            .clone()
            .unwrap_or_else(|| panic!("NULL cell (err {:?})", self.err))
    }
    pub fn is_null(&self) -> bool {
        self.s.is_none()
    }
    pub fn boolean(&self) -> bool {
        match self.text().as_str() {
            "true" => true,
            "false" => false,
            o => panic!("not a bool: {o}"),
        }
    }
}

pub fn compile_with(f: &str, current: Option<&str>) -> Result<Compiled, FormulaError> {
    let cat = catalog();
    let opts = CompileOptions {
        current_table: current,
        output_name: None,
    };
    compile(f, Syntax::Excel, &cat, &opts)
}

/// Execute a compiled query; rows ordered by `id` when the host table has one (row grain).
pub fn exec(conn: &Connection, c: &Compiled) -> Vec<Cell> {
    let order = match c.grain {
        Grain::Row { .. } => " ORDER BY id",
        Grain::Scalar | Grain::Table => "",
    };
    let err_part = if c.err_sql.is_some() {
        format!(", \"{}$err\"", c.output_name)
    } else {
        ", NULL".to_string()
    };
    let wrapped = format!(
        "SELECT CAST(\"{0}\" AS VARCHAR), typeof(\"{0}\"){1} FROM ({2}) AS q{3}",
        c.output_name, err_part, c.query_sql, order
    );
    let mut stmt = conn
        .prepare(&wrapped)
        .unwrap_or_else(|e| panic!("prepare failed: {e}\nSQL: {}", c.query_sql));
    let rows = stmt
        .query_map([], |r| {
            let err: Option<i64> = r.get(2)?;
            Ok(Cell {
                s: r.get(0)?,
                ty: r.get(1)?,
                err: err.map(|x| x as u8),
            })
        })
        .unwrap_or_else(|e| panic!("query failed: {e}\nSQL: {}", c.query_sql));
    rows.map(|r| r.unwrap_or_else(|e| panic!("row failed: {e}\nSQL: {}", c.query_sql)))
        .collect()
}

pub fn scalar(f: &str) -> Cell {
    let conn = db();
    let c = compile_with(f, None).unwrap_or_else(|e| panic!("compile {f}: {e}"));
    let mut v = exec(&conn, &c);
    assert_eq!(v.len(), 1, "scalar must produce one row: {f}");
    v.pop().unwrap()
}

pub fn column(f: &str, table: &str) -> Vec<Cell> {
    let conn = db();
    let c = compile_with(f, Some(table)).unwrap_or_else(|e| panic!("compile {f}: {e}"));
    exec(&conn, &c)
}

pub fn num(f: &str) -> f64 {
    let c = scalar(f);
    assert!(c.err.is_none(), "{f} -> error {:?}", c.err);
    c.num()
}

pub fn text(f: &str) -> String {
    let c = scalar(f);
    assert!(c.err.is_none(), "{f} -> error {:?}", c.err);
    c.text()
}

pub fn boolean(f: &str) -> bool {
    let c = scalar(f);
    assert!(c.err.is_none(), "{f} -> error {:?}", c.err);
    c.boolean()
}

pub fn err_code(f: &str) -> Option<u8> {
    scalar(f).err
}

pub fn nums(f: &str, table: &str) -> Vec<f64> {
    column(f, table).iter().map(|c| c.num()).collect()
}

pub fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9 * (1.0 + b.abs())
}

#[macro_export]
macro_rules! assert_num {
    ($f:expr, $want:expr) => {{
        let got = $crate::common::num($f);
        assert!(
            $crate::common::approx(got, $want),
            "{} => {} (want {})",
            $f,
            got,
            $want
        );
    }};
}
