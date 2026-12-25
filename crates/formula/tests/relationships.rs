use kalq_formula::*;
struct Model;
impl Catalog for Model {
    fn resolve_table(&self, _: Option<&str>, t: &str) -> Option<TableInfo> {
        let cols = match t {
            "fact" => vec![("id", ScalarType::Text), ("value", ScalarType::Number)],
            "dim" => vec![("id", ScalarType::Text), ("region", ScalarType::Text)],
            _ => return None,
        };
        Some(TableInfo {
            sql_name: format!("\"{t}\""),
            columns: cols
                .into_iter()
                .map(|(n, ty)| ColumnInfo { name: n.into(), ty })
                .collect(),
        })
    }
    fn relationship_path(&self, from: &str, to: &str) -> Option<Vec<RelationshipJoin>> {
        if (from == "\"fact\"" && to == "\"dim\"") || (from == "\"dim\"" && to == "\"fact\"") {
            Some(vec![RelationshipJoin {
                table: to.into(),
                from_column: "id".into(),
                to_column: "id".into(),
            }])
        } else {
            None
        }
    }
}
#[test]
fn related_and_cross_table_criteria_execute() {
    let db = duckdb::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE fact(id VARCHAR,value INT); INSERT INTO fact VALUES ('A',1),('A',2),('B',3),('X',4); CREATE TABLE dim(id VARCHAR,region VARCHAR); INSERT INTO dim VALUES ('A','Europe'),('B','Asia');").unwrap();
    for (formula, host, expected) in [
        ("=RELATED(dim[region])", Some("fact"), "Europe"),
        ("=SUMIFS(fact[value],dim[region],\"Europe\")", None, "3"),
        ("=COUNTROWS(RELATEDTABLE(fact))", Some("dim"), "2"),
        ("=SUMX(RELATEDTABLE(fact),fact[value])", Some("dim"), "3"),
        ("=SUM(RELATEDTABLE(fact)[value])", Some("dim"), "3"),
    ] {
        let c = compile(
            formula,
            Syntax::Excel,
            &Model,
            &CompileOptions {
                current_table: host,
                output_name: None,
            },
        )
        .unwrap();
        let sql = format!(
            "SELECT CAST(result AS VARCHAR) FROM ({}) q LIMIT 1",
            c.query_sql
        );
        let result: String = db.query_row(&sql, [], |r| r.get(0)).unwrap();
        assert_eq!(result, expected, "{formula}: {}", c.query_sql);
    }
}
#[test]
fn model_functions_are_discoverable() {
    for name in ["RELATED", "RELATEDTABLE", "COUNTROWS", "SUMX"] {
        assert!(supported_functions().contains(&name), "{name}");
    }
}
#[test]
fn relatedtable_multihop_does_not_count_missing_target_rows() {
    struct Hops;
    impl Catalog for Hops {
        fn resolve_table(&self, _: Option<&str>, name: &str) -> Option<TableInfo> {
            let cols = match name {
                "root" => vec![("id", ScalarType::Number)],
                "bridge" => vec![("id", ScalarType::Number), ("fact_id", ScalarType::Text)],
                _ => return Model.resolve_table(None, name),
            };
            Some(TableInfo {
                sql_name: format!("\"{name}\""),
                columns: cols
                    .into_iter()
                    .map(|(n, ty)| ColumnInfo { name: n.into(), ty })
                    .collect(),
            })
        }
        fn relationship_path(&self, from: &str, to: &str) -> Option<Vec<RelationshipJoin>> {
            (from == "\"root\"" && to == "\"fact\"").then(|| {
                vec![
                    RelationshipJoin {
                        table: "\"bridge\"".into(),
                        from_column: "id".into(),
                        to_column: "id".into(),
                    },
                    RelationshipJoin {
                        table: to.into(),
                        from_column: "fact_id".into(),
                        to_column: "id".into(),
                    },
                ]
            })
        }
    }
    let db = duckdb::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE root(id INT);INSERT INTO root VALUES(1),(2);CREATE TABLE bridge(id INT,fact_id VARCHAR); INSERT INTO bridge VALUES(1,'A'),(2,'X');CREATE TABLE fact(id VARCHAR,value INT);INSERT INTO fact VALUES('A',10)").unwrap();
    let compiled = compile(
        "=COUNTROWS(RELATEDTABLE(fact))",
        Syntax::Excel,
        &Hops,
        &CompileOptions {
            current_table: Some("root"),
            output_name: None,
        },
    )
    .unwrap();
    let result: i64 = db
        .query_row(
            &format!("SELECT result FROM ({}) q WHERE id=2", compiled.query_sql),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(result, 0);
}
