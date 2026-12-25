use kalq_cli::ops::{
    self,
    analysis::{execute, AnalysisRequest},
};
use serde_json::{json, Value};
fn run(ctx: &ops::Ctx, v: Value) -> Value {
    execute(ctx, &serde_json::from_value::<AnalysisRequest>(v).unwrap()).unwrap()
}
#[test]
fn interactive_contract_sql_and_catalog() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("analysis")).unwrap();
    let ctx = ops::Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE t AS SELECT i::DOUBLE x, (CASE WHEN i=20 THEN 500 ELSE 2*i+CASE WHEN i%3=0 THEN 1 ELSE 0 END END)::DOUBLE y, 2000+i yr, CASE WHEN i%2=0 THEN 'A' ELSE 'B' END region, CASE WHEN i%4=0 THEN 'c' ELSE 'd' END country FROM generate_series(1,40) s(i)").unwrap();
    for v in [
        json!({"op":"forecast","table":"t","date":"yr","value":"y","horizon":3,"group":"region"}),
        json!({"op":"trend","table":"t","x":"x","y":"y","group":"region"}),
        json!({"op":"column_profile_deep","table":"t","column":"y"}),
        json!({"op":"decompose","table":"t","measure":"y","agg":"sum","dims":["region","country"]}),
        json!({"op":"anomalies","table":"t","date":"yr","value":"y"}),
        json!({"op":"key_drivers","table":"t","target":"y","candidates":["x","region"]}),
        json!({"op":"goal_seek","formula":"x^2","variable":"x","target":25,"lower":0,"upper":10}),
        json!({"op":"data_table_1d","formula":"x^2","inputs":[{"name":"x","start":1,"end":3,"steps":3}]}),
        json!({"op":"data_table_2d","formula":"x*y","inputs":[{"name":"x","start":1,"end":3,"steps":3},{"name":"y","start":2,"end":4,"steps":3}]}),
        json!({"op":"tornado","formula":"x*y","baseline":{"x":10,"y":20},"percent":10}),
    ] {
        let r = run(&ctx, v);
        assert!(r["provenance"]["sql"].is_array());
        assert!(r["viz_spec"]["mark"].is_string());
        let name = r["result_table"]["name"].as_str().unwrap();
        let rows = ctx
            .engine
            .query(&format!("SELECT * FROM \"{name}\""))
            .unwrap();
        assert!(!rows.rows.is_empty());
    }
    let r = run(
        &ctx,
        json!({"op":"decompose","table":"t","measure":"y","dims":["region","country"],"filters":{"region":"A"}}),
    );
    let rs = &r["result_table"]["rows"];
    assert!(rs.as_array().unwrap().iter().all(|r| r[0] != "region"));
    assert!(execute(&ctx,&serde_json::from_value(json!({"op":"data_table_1d","formula":"read_csv('secret')","inputs":[{"name":"x","start":1,"end":2,"steps":2}]})).unwrap()).is_err());
}
#[test]
fn cli_has_named_analysis_subcommands() {
    for command in [
        "forecast",
        "trend",
        "column-profile-deep",
        "decompose",
        "anomalies",
        "goal-seek",
        "data-table-1d",
        "data-table-2d",
        "tornado",
        "key-drivers",
    ] {
        assert_cmd::Command::cargo_bin("kalq")
            .unwrap()
            .args(["analyze", command, "--help"])
            .assert()
            .success();
    }
}
