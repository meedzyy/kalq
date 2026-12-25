use kalq_cli::ops::{self, ChartArgs, Ctx, EvalArgs, ImportArgs};
use kalq_engine::EngineConfig;
use serde_json::json;
fn project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("round B")).unwrap();
    let mut c = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
    let csv = d.path().join("sales.csv");
    std::fs::write(&csv, "Money Amount,year\n100,2024\n200,2000\n").unwrap();
    ops::import(
        &mut c,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, c)
}
fn install(c: &mut Ctx) -> ops::PluginInfo {
    ops::plugin_install(
        c,
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples/finance-udf"),
    )
    .unwrap()
}
#[test]
fn round_b_plugin_numeric_types() {
    let (_d, mut c) = project();
    install(&mut c);
    for amount in [
        "100",
        "100::INTEGER",
        "100::BIGINT",
        "100.0",
        "100::DECIMAL(10,2)",
        "\"Money Amount\"",
    ] {
        let sql = format!("SELECT discount({amount},0.05,3::INTEGER) FROM Sales");
        let r = c
            .engine
            .query(&sql)
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        let got = r.rows[0][0].as_f64().unwrap();
        assert!((got - 100.0 / 1.05f64.powi(3)).abs() < 1e-9, "{sql}: {got}");
    }
}
#[test]
fn round_b_plugin_calc_save_and_reopen() {
    let (d, mut c) = project();
    install(&mut c);
    ops::eval(
        &mut c,
        &EvalArgs {
            formula: "=discount([@[Money Amount]],0.05,3)".into(),
            table: Some("Sales".into()),
            save: Some("PV".into()),
            syntax: None,
            show_sql: false,
            limit: None,
        },
    )
    .unwrap();
    drop(c);
    let c = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    let r = c
        .engine
        .query("SELECT PV FROM Sales__calc ORDER BY PV")
        .unwrap();
    assert_eq!(r.rows.len(), 2);
    assert!((r.rows[0][0].as_f64().unwrap() - 100.0 / 1.05f64.powi(3)).abs() < 1e-9);
}
#[test]
fn round_b_catalog_example() {
    let (_d, mut c) = project();
    let p = install(&mut c);
    let f = p.functions.iter().find(|f| f.name == "discount").unwrap();
    assert_eq!(f.example, "SELECT discount(100, 0.05, 3)");
}
#[test]
fn round_b_switch_to_raw_mark_clears_inherited_sum() {
    let (_d, mut c) = project();
    for mark in [
        "scatter",
        "bubble",
        "scatter3d",
        "parallel",
        "scatter_matrix",
    ] {
        let out=ops::chart_option(&mut c,&ChartArgs{table:Some("Sales".into()),mark:Some(mark.into()),spec:Some(json!({"mark":"bar","encodings":{"x":{"field":"year"},"y":{"field":"Money Amount","aggregate":"sum"}}})),..Default::default()}).unwrap();
        assert!(!out.meta.aggregated, "{mark}");
    }
}

#[test]
fn round_b_full_prime_scatter_and_stratified_sample() {
    let (_d, mut c) = project();
    let a = ChartArgs {
        sql: Some("SELECT i AS x, i%17 AS y FROM range(20000) t(i)".into()),
        mark: Some("scatter".into()),
        x: Some("x".into()),
        y: Some("y".into()),
        ..Default::default()
    };
    let o = ops::chart_option(&mut c, &a).unwrap();
    assert_eq!(o.rows, 20000);
    assert!(!o.meta.sampled);
    assert_eq!(o.option["series"][0]["large"], true);
    c.engine.exec("CREATE TABLE points AS SELECT i AS x, i%17 AS y, CASE WHEN i=9999 THEN 'rare' ELSE 'common' END AS g FROM range(10000) t(i)").unwrap();
    c.engine
        .exec("CREATE TABLE reversed AS SELECT * FROM points ORDER BY x DESC")
        .unwrap();
    let s:kalq_viz::ChartSpec=serde_json::from_value(json!({"mark":"scatter","max_marks":100,"encodings":{"x":{"field":"x"},"y":{"field":"y"},"color":{"field":"g"}}})).unwrap();
    let run = |name: &str| {
        c.engine
            .query(&kalq_viz::aggregation_sql(&s, name, 100))
            .unwrap()
    };
    let first = run("points");
    assert_eq!(first.rows, run("reversed").rows);
    assert_eq!(first.rows.len(), 100);
    assert!(first.rows.iter().any(|r| r[2] == "rare"));
    let m = kalq_viz::sql::chart_meta(&s, Some(10000), first.rows.len() as u64);
    assert!(m.sampled && !m.notes.is_empty());
}

#[test]
fn round_b_finance_plugin_artifact() {
    let (_d, mut c) = project();
    let info = install(&mut c);
    assert_eq!(
        info.functions
            .iter()
            .find(|f| f.name == "discount")
            .unwrap()
            .example,
        "SELECT discount(100, 0.05, 3)"
    );
    let r = c.engine.query("SELECT discount(100,0.05,3) AS pv").unwrap();
    assert!((r.rows[0][0].as_f64().unwrap() - 100.0 / 1.05f64.powi(3)).abs() < 1e-9);
    ops::eval(
        &mut c,
        &EvalArgs {
            formula: "=discount([@[Money Amount]],0.05,3)".into(),
            table: Some("Sales".into()),
            save: Some("PV".into()),
            syntax: None,
            show_sql: false,
            limit: None,
        },
    )
    .unwrap();
    let path = c.project.dir.clone();
    drop(c);
    let c = Ctx::open(&path, &EngineConfig::default(), false).unwrap();
    assert_eq!(
        c.engine
            .query("SELECT COUNT(PV) FROM Sales__calc")
            .unwrap()
            .rows[0][0],
        2
    );
}

#[test]
fn round_b_install_registers_udfs_before_refreshing_saved_calcs() {
    let (_d, mut c) = project();
    c.project.formulas.push(kalq_core::FormulaDef {
        name: "PV".into(),
        table: Some("Sales".into()),
        expr: "=discount([@[Money Amount]],0.05,3)".into(),
        syntax: kalq_core::Syntax::Excel,
    });
    c.project.save().unwrap();
    install(&mut c);
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    assert_eq!(
        c.engine
            .query("SELECT COUNT(PV) FROM Sales__calc")
            .unwrap()
            .rows[0][0],
        2
    );
}

#[test]
fn round_b_explicit_raw_mark_aggregation_and_temporal_sql() {
    let (_d, mut c) = project();
    let out = ops::chart_option(
        &mut c,
        &ChartArgs {
            table: Some("Sales".into()),
            mark: Some("scatter".into()),
            agg: Some("sum".into()),
            x: Some("year".into()),
            y: Some("Money Amount".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(out.meta.aggregated);
    let s:kalq_viz::ChartSpec=serde_json::from_value(json!({"mark":"scatter","max_marks":100,"encodings":{"x":{"field":"year"},"y":{"field":"Money Amount"},"time":{"field":"year"}}})).unwrap();
    let sql = kalq_viz::aggregation_sql(&s, "Sales", 0);
    assert!(sql.ends_with("ORDER BY \"year\" ASC"));
    let r = c.engine.query(&sql).unwrap();
    let ti = r.columns.iter().position(|c| c.name == "year").unwrap();
    assert_eq!(r.rows[0][ti], 2000);
    let mut s = kalq_viz::ChartSpec::new(kalq_viz::Mark::Scatter);
    s.max_marks = Some(1);
    let r = c
        .engine
        .query(&kalq_viz::aggregation_sql(&s, "Sales", 0))
        .unwrap();
    assert_eq!(r.columns.len(), 2);
    assert_eq!(r.rows.len(), 1);
}

#[test]
fn top_n_chart_order_follows_generated_scores() {
    let (_dir, mut ctx) = project();
    let args = ChartArgs {
        sql: Some(
            "SELECT * FROM (VALUES ('A', 1), ('Z', 8), ('M', 4), ('Z', 2)) t(category, amount)"
                .into(),
        ),
        spec: Some(json!({
            "mark": "bar",
            "encodings": {"x": {"field": "category"}, "y": {"field": "amount", "aggregate": "sum"}},
            "top_n": {"channel": "x", "n": 2, "other_label": "Other"}
        })),
        ..Default::default()
    };
    let out = ops::chart_option(&mut ctx, &args).unwrap();
    assert_eq!(out.option["xAxis"]["data"], json!(["Z", "M", "Other"]));
    assert_eq!(out.option["series"][0]["data"], json!([10, 4, 1]));
    assert_eq!(out.table.columns, ["category", "amount"]);
}

#[test]
fn generated_table_queries_use_natural_categories_even_when_input_is_ranked() {
    let (dir, mut ctx) = project();
    let csv = dir.path().join("ranked.csv");
    std::fs::write(&csv, "category,amount\nZ,9\nB,6\nA,1\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("Ranked".into()),
            ..Default::default()
        },
    )
    .unwrap();

    for aggregate in ["none", "sum"] {
        let args = ChartArgs {
            table: Some("Ranked".into()),
            spec: Some(json!({
                "mark": "bar",
                "encodings": {
                    "x": {"field":"category"},
                    "y": {"field":"amount", "aggregate":aggregate}
                }
            })),
            ..Default::default()
        };
        let chart = ops::chart_option(&mut ctx, &args).unwrap();
        assert_eq!(chart.option["xAxis"]["data"], json!(["A", "B", "Z"]));
        assert_eq!(chart.option["series"][0]["data"], json!([1, 6, 9]));
    }
}

#[test]
fn top_n_caps_ranked_categories_after_aggregation() {
    let (_dir, mut ctx) = project();
    for direction in ["ASC", "DESC"] {
        let chart=ops::chart_option(&mut ctx,&ChartArgs {
            sql: Some(format!("SELECT chr(65+i::INTEGER) AS category, i+1 AS amount FROM range(10) t(i) ORDER BY i {direction}")),
            spec:Some(json!({
                "mark":"bar","max_marks":3,
                "encodings":{"x":{"field":"category"},"y":{"field":"amount","aggregate":"sum"}},
                "top_n":{"channel":"x","n":5}
            })),
            ..Default::default()
        }).unwrap();
        assert_eq!(chart.table.rows.len(), 3);
        assert_eq!(chart.option["xAxis"]["data"], json!(["J", "I", "H"]));
        assert_eq!(chart.option["series"][0]["data"], json!([10, 9, 8]));
    }
}

#[test]
fn horizontal_race_rank_and_explicit_bar_data_order_are_distinct() {
    let (dir, mut ctx) = project();
    let csv = dir.path().join("race.csv");
    std::fs::write(&csv, "category,amount\nZ,9\nB,6\nA,6\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: csv.display().to_string(),
            name: Some("Race".into()),
            ..Default::default()
        },
    )
    .unwrap();
    for table_backed in [true, false] {
        let source = || ChartArgs {
            table: table_backed.then(|| "Race".into()),
            sql: (!table_backed).then(|| "SELECT * FROM Race ORDER BY category".into()),
            ..Default::default()
        };
        for aggregate in ["none", "sum"] {
            let c = ops::chart_option(
                &mut ctx,
                &ChartArgs {
                    spec: Some(json!({"mark":"bar_race","encodings":{
                        "x":{"field":"amount","aggregate":aggregate},"y":{"field":"category"}
                    }})),
                    ..source()
                },
            )
            .unwrap();
            assert_eq!(c.option["yAxis"]["data"], json!(["Z", "A", "B"]));
            assert_eq!(c.option["series"][0]["data"], json!([9, 6, 6]));
        }
        let c = ops::chart_option(
            &mut ctx,
            &ChartArgs {
                spec: Some(json!({"mark":"bar","encodings":{
                    "x":{"field":"category","sort":"data"},"y":{"field":"amount"}
                }})),
                ..source()
            },
        )
        .unwrap();
        let incoming: Vec<_> = c.table.rows.iter().map(|r| r[0].clone()).collect();
        assert_eq!(c.option["xAxis"]["data"], json!(incoming));
        if table_backed {
            assert_eq!(
                incoming,
                json!(["Z", "B", "A"]).as_array().unwrap().as_slice()
            );
        }
    }
}

#[test]
fn capped_grouped_chart_selects_the_same_ten_thousand_categories() {
    let (_dir, mut ctx) = project();
    let mut results = Vec::new();
    for direction in ["ASC", "DESC"] {
        let chart=ops::chart_option(&mut ctx,&ChartArgs{
            sql:Some(format!("SELECT 'p' || lpad(i::VARCHAR, 5, '0') AS category, i+1 AS val FROM range(10005) t(i) ORDER BY i {direction}")),
            spec:Some(json!({
              "mark":"bar", "max_marks":10000,
              "encodings":{"x":{"field":"category"},"y":{"field":"val","aggregate":"sum"}}
            })),
            ..Default::default()
        }).unwrap();
        assert_eq!(chart.rows, 10000);
        let labels = chart.option["xAxis"]["data"].as_array().unwrap();
        let selected: std::collections::HashSet<_> =
            labels.iter().map(|v| v.as_str().unwrap()).collect();
        let omitted: Vec<_> = (0..10005)
            .filter(|i| !selected.contains(format!("p{i:05}").as_str()))
            .collect();
        println!("{direction} omitted {omitted:?}");
        results.push((omitted, chart.option));
    }
    for (omitted, option) in &results {
        assert_eq!(omitted, &[10000, 10001, 10002, 10003, 10004]);
        let labels = option["xAxis"]["data"].as_array().unwrap();
        let values = option["series"][0]["data"].as_array().unwrap();
        assert_eq!(labels.len(), 10000);
        assert_eq!(values.len(), 10000);
        for i in 0..10000 {
            assert_eq!(labels[i], format!("p{i:05}"));
            assert_eq!(values[i], i + 1);
        }
    }
    assert!(
        serde_json::to_vec(&results[0].1).unwrap() == serde_json::to_vec(&results[1].1).unwrap()
    );
}

#[test]
fn capped_grouped_chart_breaks_metric_ties_at_the_last_slot() {
    let (_dir, mut ctx) = project();
    for direction in ["ASC", "DESC"] {
        let chart=ops::chart_option(&mut ctx,&ChartArgs{
            sql:Some(format!("SELECT * FROM (VALUES ('A','West',7),('A','East',7),('B','East',7),('Z','West',9)) t(product,region,sales) ORDER BY ALL {direction}")),
            spec:Some(json!({
              "mark":"bar", "max_marks":2,
              "encodings":{"x":{"field":"product"},"y":{"field":"sales","aggregate":"sum","sort":"desc"},"color":{"field":"region"}}
            })),
            ..Default::default()
        }).unwrap();
        assert_eq!(chart.option["xAxis"]["data"], json!(["Z", "A"]));
        assert_eq!(chart.option["legend"]["data"], json!(["West", "East"]));
        assert_eq!(chart.option["series"][0]["data"], json!([9, null]));
        assert_eq!(chart.option["series"][1]["data"], json!([null, 7]));
    }
}

#[test]
fn capped_top_n_keeps_the_same_facet_at_the_boundary() {
    let (_dir, mut ctx) = project();
    for direction in ["ASC", "DESC"] {
        let chart=ops::chart_option(&mut ctx,&ChartArgs{
            sql:Some(format!("SELECT * FROM (VALUES ('A','West','Z',9),('A','West','B',8),('A','West','C',7),('B','East','D',5)) t(product,region,panel,sales) ORDER BY ALL {direction}")),
            spec:Some(json!({
                "mark":"bar", "max_marks":2,
                "encodings":{"x":{"field":"product"},"y":{"field":"sales","aggregate":"sum"},"color":{"field":"region"},"facet_row":{"field":"panel"}},
                "top_n":{"channel":"color","n":1}
            })),
            ..Default::default()
        }).unwrap();
        let panel = chart
            .table
            .columns
            .iter()
            .position(|c| c == "panel")
            .unwrap();
        assert_eq!(
            chart
                .table
                .rows
                .iter()
                .map(|r| &r[panel])
                .collect::<Vec<_>>(),
            [&json!("B"), &json!("C")]
        );
    }
}

#[test]
fn capped_raw_bar_selects_the_same_runner_up_in_both_scan_directions() {
    let (_dir, mut ctx) = project();
    for direction in ["ASC", "DESC"] {
        let sql = format!(
            "SELECT * FROM (VALUES ('Z',9),('B',7),('A',7)) t(product,sales) ORDER BY product {direction}"
        );
        let chart = ops::chart_option(
            &mut ctx,
            &ChartArgs {
                sql: Some(sql),
                spec: Some(json!({
                    "mark":"bar","max_marks":2,
                    "encodings":{"x":{"field":"product"},"y":{"field":"sales","sort":"desc"}}
                })),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(chart.option["xAxis"]["data"], json!(["Z", "A"]));
        assert_eq!(chart.option["series"][0]["data"], json!([9, 7]));
    }
}
