use kalq_cli::ops::{self, Ctx, EvalArgs, ImportArgs};
use kalq_engine::EngineConfig;
use kalq_viz::{aggregation_sql, to_echarts_option, ChartSpec, DataTable};
use serde_json::json;
#[test]
fn round_c_sql_counts_race() {
    let e = kalq_engine::Engine::open_memory().unwrap();
    e.exec("CREATE TABLE population AS SELECT * FROM (VALUES ('A',2000),('B',2000),('B',2000),('A',2001),('B',2001),('B',2001)) t(geo,year)").unwrap();
    let s: ChartSpec = serde_json::from_value(json!({"mark":"bar_race","encodings":{"x":{"field":"*","aggregate":"count"},"y":{"field":"geo"},"time":{"field":"year"}}})).unwrap();
    let r = e.query(&aggregation_sql(&s, "population", 0)).unwrap();
    let o = to_echarts_option(
        &s,
        &DataTable::new(r.columns.iter().map(|c| c.name.clone()).collect(), r.rows),
    );
    for frame in o["options"].as_array().unwrap() {
        assert_eq!(frame["series"][0]["data"], json!([2, 1]));
    }
}
#[test]
fn round_c_import_flags_and_sales_fixture() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("flags")).unwrap();
    let mut c = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
    let path = d.path().join("flags.csv");
    std::fs::write(
        &path,
        "Category 1,Money Amount,literal\nYES,100,true\nNO,50,false\nYES,25,true\n",
    )
    .unwrap();
    ops::import(
        &mut c,
        &ImportArgs {
            path: path.display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let r = c
        .engine
        .query("SELECT \"Category 1\",literal FROM Sales")
        .unwrap();
    assert_eq!(r.columns[0].ty, "VARCHAR");
    assert_eq!(r.columns[1].ty, "BOOLEAN");
    let result = ops::eval(
        &mut c,
        &EvalArgs {
            formula: "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")".into(),
            table: None,
            save: None,
            syntax: None,
            show_sql: false,
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(result.value.and_then(|v| v.as_f64()), Some(125.0));
    let fixture = d.path().join("orders.csv");
    std::fs::write(&fixture, "Category,Amount\nCategory 1,10\nCategory 2,20\n").unwrap();
    ops::import(
        &mut c,
        &ImportArgs {
            path: fixture.display().to_string(),
            name: Some("Orders".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!c
        .engine
        .query("SELECT * FROM Orders WHERE Category='Category 1'")
        .unwrap()
        .rows
        .is_empty());
}
