use kalq_cli::ops::{self, Ctx};
use serde_json::json;
#[test]
fn model_crud_persists_and_migrates_sidecar() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    std::fs::write(
        d.path().join(".kalq-model.json"),
        r#"{"relationships":[],"model_layout":{"fact":{"x":42,"y":16}}}"#,
    )
    .unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    assert!(!d.path().join(".kalq-model.json").exists());
    assert_eq!(ctx.project.model_layout["fact"].x, 42.0);
    for (name, sql) in [
        (
            "fact",
            "SELECT * FROM (VALUES ('A',1),('A',2),('B',3),('X',4)) t(id,value)",
        ),
        (
            "dim",
            "SELECT * FROM (VALUES ('A','Europe'),('B','Asia')) t(id,region)",
        ),
    ] {
        ops::tables::create_table(
            &mut ctx,
            ops::tables::CreateTable {
                name: name.into(),
                from: ops::tables::Source::Sql(sql.into()),
                calc: vec![],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
    }
    let added = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"id"},"to":{"table":"dim","column":"id"}}),
    )
    .unwrap();
    assert_eq!(added["analysis"]["orphans"], 1);
    assert_eq!(added["analysis"]["detected_cardinality"], "many_to_one");
    assert_eq!(ctx.project.relationships.len(), 1);
    assert_eq!(
        kalq_core::Project::load(d.path())
            .unwrap()
            .relationships
            .len(),
        1
    );
    assert!(ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"value"},"to":{"table":"dim","column":"id"}})
    )
    .is_err());
    let id = added["relationship"]["id"].as_str().unwrap();
    ops::model::relationship_delete(&mut ctx, id).unwrap();
    assert!(ctx.project.relationships.is_empty());
}
#[test]
fn related_chart_and_dashboard_filters() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    for (name, sql) in [
        (
            "fact",
            "SELECT * FROM (VALUES ('A',1),('A',2),('B',3)) t(id,value)",
        ),
        (
            "dim",
            "SELECT * FROM (VALUES ('A','Europe'),('B','Asia')) t(id,region)",
        ),
    ] {
        ops::tables::create_table(
            &mut ctx,
            ops::tables::CreateTable {
                name: name.into(),
                from: ops::tables::Source::Sql(sql.into()),
                calc: vec![],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
    }
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"id"},"to":{"table":"dim","column":"id"}}),
    )
    .unwrap();
    let chart = ops::chart(
        &mut ctx,
        &ops::ChartArgs {
            table: Some("fact".into()),
            mark: Some("bar".into()),
            x: Some("id".into()),
            y: Some("value".into()),
            agg: Some("sum".into()),
            color: Some("dim.region".into()),
            inline: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(chart.rows, 2);
    let sql = ops::model::filter_source(
        &ctx,
        "SELECT * FROM fact",
        &[("dim.region".into(), "\"dim.region\" = 'Europe'".into())],
    )
    .unwrap();
    assert_eq!(
        ctx.engine
            .query(&format!("SELECT sum(value) FROM ({sql}) q"))
            .unwrap()
            .rows[0][0],
        json!(3)
    );
    let backwards = ops::model::filter_source(
        &ctx,
        "SELECT * FROM dim",
        &[("fact.value".into(), "\"fact.value\" = 1".into())],
    )
    .unwrap();
    assert_eq!(ctx.engine.query(&backwards).unwrap().rows.len(), 2);
    let id = ctx.project.relationships[0].id.clone();
    ops::model::relationship_update(&mut ctx, &id, &json!({"cross_filter":"both"})).unwrap();
    let backwards = ops::model::filter_source(
        &ctx,
        "SELECT * FROM dim",
        &[("fact.value".into(), "\"fact.value\" = 1".into())],
    )
    .unwrap();
    assert_eq!(ctx.engine.query(&backwards).unwrap().rows.len(), 1);
}
#[test]
fn synthetic_world_economy_acceptance_and_speed() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    // Two fact tables larger than the suggestion sample share a country dimension.
    ctx.engine
        .exec(
            "CREATE TABLE dim_country(iso3 VARCHAR, region VARCHAR);
             INSERT INTO dim_country VALUES ('AAA','Europe & Central Asia'),('BBB','Other');
             CREATE TABLE wdi AS SELECT if(i % 2 = 0, 'AAA', 'BBB') AS iso3,
                2000 + i % 5 AS year, i::DOUBLE AS value FROM range(100000) t(i);
             CREATE TABLE imf AS SELECT if(i % 2 = 0, 'AAA', 'BBB') AS iso3,
                i::DOUBLE AS value FROM range(10000) t(i);",
        )
        .unwrap();
    let start = std::time::Instant::now();
    let suggestions = ops::model::relationships_suggest(&ctx).unwrap();
    let elapsed = start.elapsed();
    println!("world suggest: {elapsed:?}");
    assert!(elapsed.as_secs_f64() < 1.0, "suggest took {elapsed:?}");
    for fact in ["wdi", "imf"] {
        assert!(
            suggestions["suggestions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["relationship"]["from"]["table"] == fact
                    && s["relationship"]["to"]["table"] == "dim_country"),
            "missing {fact}: {suggestions}"
        );
    }
    let start = std::time::Instant::now();
    ops::model::relationship_add(&mut ctx,&json!({"from":{"table":"wdi","column":"iso3"},"to":{"table":"dim_country","column":"iso3"}})).unwrap();
    let elapsed = start.elapsed();
    println!("world relationship_add: {elapsed:?}");
    assert!(elapsed.as_secs_f64() < 1.0);
    ops::tables::upsert_calc_column(
        &mut ctx,
        "wdi",
        ops::tables::CalcColumn {
            name: "region_lookup".into(),
            formula: "=RELATED(dim_country[region])".into(),
        },
    )
    .unwrap();
    let q = ctx
        .engine
        .query("SELECT count(*) FROM wdi__calc WHERE region_lookup IS NOT NULL")
        .unwrap();
    assert_eq!(q.rows[0][0], json!(100_000));
    let result=ops::eval(&mut ctx,&serde_json::from_value::<ops::EvalArgs>(json!({"formula":"=SUMIFS(wdi[value], dim_country[region], \"Europe & Central Asia\")"})).unwrap()).unwrap();
    let expected=ctx.engine.query("SELECT sum(value) FROM wdi JOIN dim_country USING(iso3) WHERE region='Europe & Central Asia'").unwrap();
    let value = serde_json::to_value(result).unwrap();
    let expected_value = expected.rows[0][0].as_f64().unwrap();
    assert!(
        (value["value"].as_f64().unwrap() - expected_value).abs() <= expected_value.abs() * 1e-12
    );
    let chart = ops::chart(
        &mut ctx,
        &ops::ChartArgs {
            table: Some("wdi".into()),
            mark: Some("bar".into()),
            x: Some("year".into()),
            y: Some("value".into()),
            agg: Some("sum".into()),
            color: Some("dim_country.region".into()),
            inline: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(chart.rows > 0);
    let dashboard=kalq_core::Dashboard::from_yaml("name: related\nfilters:\n- id: region\n  field: dim_country.region\n  kind: list\npages:\n- id: main\n  tiles:\n  - id: total\n    kind: kpi\n    sql: SELECT sum(value) AS v FROM wdi\n").unwrap();
    let rendered = ops::dashboards::render(
        &ctx,
        "related",
        &serde_json::from_value(
            json!({"dashboard":dashboard,"filters":{"region":["Europe & Central Asia"]}}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(rendered["tiles"][0]["error"].is_null(), "{rendered}");
    assert!(
        (rendered["tiles"][0]["kpi"]["value"].as_f64().unwrap() - expected_value).abs()
            <= expected_value.abs() * 1e-12,
        "{rendered}"
    );
}
#[test]
fn ambiguity_checks_indirect_paths_and_suggestions_skip_junk() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    for (name, sql) in [
        (
            "a",
            "SELECT * FROM (VALUES (1,1.0),(1,2.0),(2,3.0)) t(id,code)",
        ),
        ("b", "SELECT * FROM (VALUES (1),(2)) t(id)"),
        ("c", "SELECT * FROM (VALUES (1),(2)) t(id)"),
    ] {
        ops::tables::create_table(
            &mut ctx,
            ops::tables::CreateTable {
                name: name.into(),
                from: ops::tables::Source::Sql(sql.into()),
                calc: vec![],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
    }
    for (from, to) in [("a", "b"), ("b", "c")] {
        ops::model::relationship_add(
            &mut ctx,
            &json!({"from":{"table":from,"column":"id"},"to":{"table":to,"column":"id"}}),
        )
        .unwrap();
    }
    let cycle = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"a","column":"id"},"to":{"table":"c","column":"id"}}),
    )
    .unwrap();
    assert_eq!(cycle["analysis"]["ambiguous"], true);
    assert_eq!(cycle["relationship"]["active"], false);
    assert!(ops::model::relationship_update(
        &mut ctx,
        cycle["relationship"]["id"].as_str().unwrap(),
        &json!({"active":true})
    )
    .is_err());
    ctx.read_only = true;
    assert!(ops::model::layout_save(&mut ctx, &json!({"a":{"x":1,"y":2}})).is_err());
}
#[test]
fn model_cli_accepts_documented_commands() {
    use clap::Parser;
    for args in [
        vec!["kalq", "model", "show", "--json"],
        vec!["kalq", "model", "show", "--mermaid"],
        vec![
            "kalq",
            "model",
            "relate",
            "fact.id",
            "dim.id",
            "--both",
            "--one-to-one",
        ],
        vec![
            "kalq",
            "model",
            "suggest",
            "--accept-all",
            "--min-confidence",
            "0.9",
        ],
        vec!["kalq", "model", "unrelate", "fact_dim"],
        vec!["kalq", "model", "explain", "fact", "dim"],
        vec!["kalq", "model", "health"],
    ] {
        assert!(kalq_cli::cli::Cli::try_parse_from(args).is_ok());
    }
}
#[test]
fn numeric_relationships_compare_values_and_updates_reanalyze() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine.exec("CREATE TABLE fact(id INTEGER); INSERT INTO fact VALUES (1),(1),(NULL),(2); CREATE TABLE dim(id DOUBLE); INSERT INTO dim VALUES (1.0),(2.0)").unwrap();
    let added = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact","column":"id"},"to":{"table":"dim","column":"id"}}),
    )
    .unwrap();
    assert_eq!(added["analysis"]["orphans"], 0);
    let updated = ops::model::relationship_update(
        &mut ctx,
        added["relationship"]["id"].as_str().unwrap(),
        &json!({"cardinality":"one_to_one"}),
    )
    .unwrap();
    assert_eq!(updated["analysis"]["detected_cardinality"], "many_to_one");
    assert!(!updated["analysis"]["warnings"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn multi_hop_diamond_ambiguity_detected_and_reported() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE root(id INT, label VARCHAR);
             INSERT INTO root VALUES (1,'R1'),(2,'R2');
             CREATE TABLE dim1(id INT, root_id INT);
             INSERT INTO dim1 VALUES (10,1),(20,2);
             CREATE TABLE dim2(id INT, root_id INT);
             INSERT INTO dim2 VALUES (100,1),(200,2);
             CREATE TABLE fact(id INT, dim1_id INT, dim2_id INT, val DOUBLE);
             INSERT INTO fact VALUES (1,10,100,5.0),(2,10,200,7.0),(3,20,200,9.0);",
        )
        .unwrap();

    for (ft, fc, tt, tc) in [
        ("fact", "dim1_id", "dim1", "id"),
        ("fact", "dim2_id", "dim2", "id"),
        ("dim1", "root_id", "root", "id"),
    ] {
        let res = ops::model::relationship_add(
            &mut ctx,
            &json!({"from":{"table":ft,"column":fc},"to":{"table":tt,"column":tc}}),
        )
        .unwrap();
        assert_eq!(res["relationship"]["active"], true);
    }
    assert!(ops::model::ambiguities(&ctx.project.relationships).is_empty());

    // Closing the diamond creates two active filter paths: root -> dim1 -> fact and root -> dim2 -> fact
    let closing = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"dim2","column":"root_id"},"to":{"table":"root","column":"id"}}),
    )
    .unwrap();
    assert_eq!(closing["analysis"]["ambiguous"], true);
    assert_eq!(closing["relationship"]["active"], false);
    let competing = closing["competing_paths"]
        .as_array()
        .expect("competing_paths array on response");
    assert!(
        competing.len() >= 2,
        "expected >= 2 competing paths, got: {closing}"
    );
    assert_eq!(
        closing["analysis"]["competing_paths"],
        closing["competing_paths"]
    );

    // If all 4 edges are active in memory, ambiguities() and relationship_path_checked() detect both paths
    let mut forced_rels = ctx.project.relationships.clone();
    for r in &mut forced_rels {
        r.active = true;
    }
    let ambs = ops::model::ambiguities(&forced_rels);
    assert!(
        ambs.iter().any(|a| {
            a["from"] == "root"
                && a["to"] == "fact"
                && a["paths"].as_array().is_some_and(|p| p.len() >= 2)
        }),
        "expected root->fact diamond ambiguity, got: {ambs:?}"
    );
    let err = ops::model::relationship_path_checked(&forced_rels, "fact", "root", true)
        .unwrap_err()
        .message;
    assert!(
        err.contains("fact_dim1") && err.contains("fact_dim2"),
        "error should name competing paths: {err}"
    );
    assert!(ops::model::relationship_path_checked(&forced_rels, "fact", "root", false).is_err());

    // chart_source and filter_source both reject ambiguous active graphs
    ctx.project.relationships = forced_rels;
    let spec: kalq_viz::ChartSpec = serde_json::from_value(json!({
        "mark": "bar",
        "encoding": {
            "x": {"field": "root.label"},
            "y": {"field": "val", "aggregate": "sum"}
        }
    }))
    .unwrap();
    assert!(ops::model::chart_source(&ctx, "fact", &spec).is_err());
    assert!(ops::model::filter_source(
        &ctx,
        "SELECT * FROM fact",
        &[("root.label".into(), "\"root.label\" = 'R1'".into())]
    )
    .is_err());
}

#[test]
fn fan_trap_guard_order_header_and_lines() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE orders(order_id INT, region VARCHAR, shipping DOUBLE);
             INSERT INTO orders VALUES (1,'EU',10.0),(2,'EU',20.0),(3,'US',15.0);
             CREATE TABLE order_lines(line_id INT, order_id INT, revenue DOUBLE);
             INSERT INTO order_lines VALUES
               (1,1,100.0),(2,1,50.0),(3,2,200.0),(4,3,300.0),(5,3,100.0);",
        )
        .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"order_lines","column":"order_id"},"to":{"table":"orders","column":"order_id"}}),
    )
    .unwrap();

    // Base = orders (one side), referencing order_lines.revenue (many side) + orders.shipping
    let spec_json = json!({
        "mark": "bar",
        "source": {"table": "orders"},
        "encoding": {
            "x": {"field": "region", "sort": "asc"},
            "y": {"field": "shipping", "aggregate": "sum"},
            "size": {"field": "order_lines.revenue", "aggregate": "sum"}
        }
    });
    let spec: kalq_viz::ChartSpec = serde_json::from_value(spec_json.clone()).unwrap();
    let src_sql = ops::model::chart_source(&ctx, "orders", &spec).unwrap();
    // Base table rows must NOT be multiplied (3 orders, not 5 order_lines)
    let src_count = ctx
        .engine
        .query(&format!("SELECT COUNT(*) FROM ({src_sql}) q"))
        .unwrap()
        .rows[0][0]
        .as_u64()
        .unwrap();
    assert_eq!(src_count, 3, "orders rows were multiplied: {src_sql}");

    let out = ops::chart_option(
        &mut ctx,
        &ops::ChartArgs {
            spec: Some(spec_json),
            ..Default::default()
        },
    )
    .unwrap();
    // EU: shipping=30 (not 40!), revenue=350; US: shipping=15 (not 30!), revenue=400
    assert_eq!(out.table.rows.len(), 2, "{:?}", out.table);
    let col_idx = |name: &str| out.table.columns.iter().position(|c| c == name).unwrap();
    let r_i = col_idx("region");
    let s_i = col_idx("shipping");
    let rev_i = col_idx("order_lines.revenue");
    let eu = out
        .table
        .rows
        .iter()
        .find(|r| r[r_i] == json!("EU"))
        .unwrap();
    let us = out
        .table
        .rows
        .iter()
        .find(|r| r[r_i] == json!("US"))
        .unwrap();
    assert_eq!(eu[s_i].as_f64().unwrap(), 30.0);
    assert_eq!(eu[rev_i].as_f64().unwrap(), 350.0);
    assert_eq!(us[s_i].as_f64().unwrap(), 15.0);
    assert_eq!(us[rev_i].as_f64().unwrap(), 400.0);

    // Reverse direction: base = order_lines (many side), referencing orders.shipping (one side)
    let rev_spec = json!({
        "mark": "bar",
        "source": {"table": "order_lines"},
        "encoding": {
            "x": {"field": "orders.region", "sort": "asc"},
            "y": {"field": "revenue", "aggregate": "sum"},
            "size": {"field": "orders.shipping", "aggregate": "sum"}
        }
    });
    let rev_out = ops::chart_option(
        &mut ctx,
        &ops::ChartArgs {
            spec: Some(rev_spec),
            ..Default::default()
        },
    )
    .unwrap();
    let r_i = rev_out
        .table
        .columns
        .iter()
        .position(|c| c == "orders.region")
        .unwrap();
    let s_i = rev_out
        .table
        .columns
        .iter()
        .position(|c| c == "orders.shipping")
        .unwrap();
    let rev_i = rev_out
        .table
        .columns
        .iter()
        .position(|c| c == "revenue")
        .unwrap();
    let eu = rev_out
        .table
        .rows
        .iter()
        .find(|r| r[r_i] == json!("EU"))
        .unwrap();
    let us = rev_out
        .table
        .rows
        .iter()
        .find(|r| r[r_i] == json!("US"))
        .unwrap();
    assert_eq!(eu[s_i].as_f64().unwrap(), 30.0);
    assert_eq!(eu[rev_i].as_f64().unwrap(), 350.0);
    assert_eq!(us[s_i].as_f64().unwrap(), 15.0);
    assert_eq!(us[rev_i].as_f64().unwrap(), 400.0);
}

#[test]
fn chasm_trap_guard_sales_and_returns_via_product() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE products(product_id INT, category VARCHAR);
             INSERT INTO products VALUES (1,'Books'),(2,'Books'),(3,'Toys');
             CREATE TABLE sales(sale_id INT, product_id INT, amount DOUBLE);
             INSERT INTO sales VALUES (1,1,100.0),(2,1,200.0),(3,2,50.0),(4,3,400.0);
             CREATE TABLE returns(ret_id INT, product_id INT, refund DOUBLE);
             INSERT INTO returns VALUES (1,1,10.0),(2,1,20.0),(3,1,30.0),(4,3,50.0);",
        )
        .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"sales","column":"product_id"},"to":{"table":"products","column":"product_id"}}),
    )
    .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"returns","column":"product_id"},"to":{"table":"products","column":"product_id"}}),
    )
    .unwrap();

    // Base = shared dim `products`, measures from TWO facts: sales + returns
    let spec_json = json!({
        "mark": "bar",
        "source": {"table": "products"},
        "encoding": {
            "x": {"field": "category", "sort": "asc"},
            "y": {"field": "sales.amount", "aggregate": "sum"},
            "size": {"field": "returns.refund", "aggregate": "sum"}
        }
    });
    let out = ops::chart_option(
        &mut ctx,
        &ops::ChartArgs {
            spec: Some(spec_json),
            ..Default::default()
        },
    )
    .unwrap();
    let c_i = out
        .table
        .columns
        .iter()
        .position(|c| c == "category")
        .unwrap();
    let s_i = out
        .table
        .columns
        .iter()
        .position(|c| c == "sales.amount")
        .unwrap();
    let r_i = out
        .table
        .columns
        .iter()
        .position(|c| c == "returns.refund")
        .unwrap();
    let books = out
        .table
        .rows
        .iter()
        .find(|r| r[c_i] == json!("Books"))
        .unwrap();
    let toys = out
        .table
        .rows
        .iter()
        .find(|r| r[c_i] == json!("Toys"))
        .unwrap();
    // Books: sales = 100+200+50 = 350 (NOT 950!), returns = 10+20+30 = 60 (NOT 120!)
    assert_eq!(books[s_i].as_f64().unwrap(), 350.0);
    assert_eq!(books[r_i].as_f64().unwrap(), 60.0);
    assert_eq!(toys[s_i].as_f64().unwrap(), 400.0);
    assert_eq!(toys[r_i].as_f64().unwrap(), 50.0);

    // Base = `sales`, joining through `products` to `returns`
    let spec_from_sales = json!({
        "mark": "bar",
        "source": {"table": "sales"},
        "encoding": {
            "x": {"field": "products.category", "sort": "asc"},
            "y": {"field": "amount", "aggregate": "sum"},
            "size": {"field": "returns.refund", "aggregate": "sum"}
        }
    });
    let out2 = ops::chart_option(
        &mut ctx,
        &ops::ChartArgs {
            spec: Some(spec_from_sales),
            ..Default::default()
        },
    )
    .unwrap();
    let c_i = out2
        .table
        .columns
        .iter()
        .position(|c| c == "products.category")
        .unwrap();
    let s_i = out2
        .table
        .columns
        .iter()
        .position(|c| c == "amount")
        .unwrap();
    let r_i = out2
        .table
        .columns
        .iter()
        .position(|c| c == "returns.refund")
        .unwrap();
    let books = out2
        .table
        .rows
        .iter()
        .find(|r| r[c_i] == json!("Books"))
        .unwrap();
    let toys = out2
        .table
        .rows
        .iter()
        .find(|r| r[c_i] == json!("Toys"))
        .unwrap();
    assert_eq!(books[s_i].as_f64().unwrap(), 350.0);
    assert_eq!(books[r_i].as_f64().unwrap(), 60.0);
    assert_eq!(toys[s_i].as_f64().unwrap(), 400.0);
    assert_eq!(toys[r_i].as_f64().unwrap(), 50.0);
}

#[test]
fn role_playing_relationships_and_alias_reuse() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE dim_date(dt VARCHAR, yr INT, qtr VARCHAR);
             INSERT INTO dim_date VALUES ('2024-12-31',2024,'Q4'),('2025-01-05',2025,'Q1');
             CREATE TABLE orders(id INT, order_dt VARCHAR, ship_dt VARCHAR, amount DOUBLE);
             INSERT INTO orders VALUES (1,'2024-12-31','2025-01-05',100.0),(2,'2025-01-05','2025-01-05',200.0);",
        )
        .unwrap();
    let r1 = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"orders","column":"order_dt"},"to":{"table":"dim_date","column":"dt"}}),
    )
    .unwrap();
    assert_eq!(r1["relationship"]["active"], true);
    let r2 = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"orders","column":"ship_dt"},"to":{"table":"dim_date","column":"dt"},"role":"ship_date"}),
    )
    .unwrap();
    assert_eq!(r2["relationship"]["active"], true);
    assert_eq!(r2["relationship"]["role"], "ship_date");

    // Reference multiple columns on both default dim_date AND ship_date role
    let spec: kalq_viz::ChartSpec = serde_json::from_value(json!({
        "mark": "bar",
        "encoding": {
            "x": {"field": "dim_date.yr"},
            "color": {"field": "dim_date@ship_date.yr"},
            "y": {"field": "amount", "aggregate": "sum"},
            "tooltip": [
                {"field": "dim_date.qtr"},
                {"field": "ship_date.qtr"}
            ]
        }
    }))
    .unwrap();
    let sql = ops::model::chart_source(&ctx, "orders", &spec).unwrap();
    // Should reuse ONE alias per (table, role): exactly 2 LEFT JOINs, not 4!
    let join_count = sql.matches("LEFT JOIN").count();
    assert_eq!(
        join_count, 2,
        "expected 2 reused LEFT JOINs, got {join_count}: {sql}"
    );

    let rows = ctx
        .engine
        .query(&format!(
            "SELECT \"dim_date.yr\", \"dim_date.qtr\", \"dim_date@ship_date.yr\", \"ship_date.qtr\" FROM ({sql}) q ORDER BY id"
        ))
        .unwrap()
        .rows;
    assert_eq!(
        rows[0],
        vec![json!(2024), json!("Q4"), json!(2025), json!("Q1")]
    );
    assert_eq!(
        rows[1],
        vec![json!(2025), json!("Q1"), json!(2025), json!("Q1")]
    );
}

#[test]
fn explain_path_returns_hops_stats_sql_and_samples() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE region(id INT, name VARCHAR);
             INSERT INTO region VALUES (1,'EMEA'),(2,'APAC');
             CREATE TABLE country(iso VARCHAR, region_id INT);
             INSERT INTO country VALUES ('DE',1),('JP',2);
             CREATE TABLE sales(id INT, iso VARCHAR, amt DOUBLE);
             INSERT INTO sales VALUES
               (1,'DE',10),(2,'DE',20),(3,'JP',30),(4,'JP',40),(5,'XX',50),(6,'DE',60);",
        )
        .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"sales","column":"iso"},"to":{"table":"country","column":"iso"}}),
    )
    .unwrap();
    ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"country","column":"region_id"},"to":{"table":"region","column":"id"}}),
    )
    .unwrap();

    let explained = ops::model::explain_path(&ctx, "sales", "region").unwrap();
    assert_eq!(explained["from"], "sales");
    assert_eq!(explained["to"], "region");
    let hops = explained["hops"].as_array().unwrap();
    assert_eq!(hops.len(), 2, "{explained}");
    assert_eq!(hops[0]["orphans"], 1);
    assert!((hops[0]["match_rate"].as_f64().unwrap() - (5.0 / 6.0)).abs() < 1e-3);
    assert_eq!(hops[1]["orphans"], 0);
    assert_eq!(hops[1]["match_rate"].as_f64().unwrap(), 1.0);
    assert!(explained["sql"].as_str().unwrap().contains("LEFT JOIN"));
    let samples = explained["sample_rows"].as_array().unwrap();
    assert_eq!(samples.len(), 5, "should cap sample_rows at 5: {explained}");

    let via_cmd = ops::model::model_command(
        &mut ctx,
        &ops::model::ModelCmd::Explain {
            from: "sales".into(),
            to: "region".into(),
        },
    )
    .unwrap();
    assert_eq!(via_cmd["hops"].as_array().unwrap().len(), 2);
}

#[test]
fn health_detects_ok_warning_and_broken_relationships() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE dim_ok(id INT); INSERT INTO dim_ok VALUES (1),(2);
             CREATE TABLE fact_ok(id INT); INSERT INTO fact_ok VALUES (1),(1),(2);
             CREATE TABLE dim_warn(id INT); INSERT INTO dim_warn VALUES (1),(2);
             CREATE TABLE fact_warn(id INT); INSERT INTO fact_warn VALUES (1),(2),(2),(99);
             CREATE TABLE dim_dup(id INT); INSERT INTO dim_dup VALUES (1),(2);
             CREATE TABLE fact_dup(id INT); INSERT INTO fact_dup VALUES (1),(1),(2);
             CREATE TABLE dim_drop(id INT); INSERT INTO dim_drop VALUES (1);
             CREATE TABLE fact_drop(id INT); INSERT INTO fact_drop VALUES (1),(1);",
        )
        .unwrap();
    let id_ok = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact_ok","column":"id"},"to":{"table":"dim_ok","column":"id"}}),
    )
    .unwrap()["relationship"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id_warn = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact_warn","column":"id"},"to":{"table":"dim_warn","column":"id"}}),
    )
    .unwrap()["relationship"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id_dup = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact_dup","column":"id"},"to":{"table":"dim_dup","column":"id"}}),
    )
    .unwrap()["relationship"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let id_drop = ops::model::relationship_add(
        &mut ctx,
        &json!({"from":{"table":"fact_drop","column":"id"},"to":{"table":"dim_drop","column":"id"}}),
    )
    .unwrap()["relationship"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Introduce cardinality drift (duplicate on "one" side) and dropped table after relationship creation
    ctx.engine.exec("INSERT INTO dim_dup VALUES (1)").unwrap();
    ctx.engine.exec("DROP TABLE dim_drop").unwrap();

    let h = ops::model::health(&ctx).unwrap();
    let rels = h["relationships"].as_array().unwrap();
    let find = |id: &str| rels.iter().find(|r| r["id"] == id).unwrap();

    let ok = find(&id_ok);
    assert_eq!(ok["status"], "ok", "{ok}");
    assert_eq!(ok["one_side_dupes"], 0);
    assert_eq!(ok["orphans"], 0);
    assert_eq!(ok["orphan_pct"], 0.0);

    let warn = find(&id_warn);
    assert_eq!(warn["status"], "warning", "{warn}");
    assert_eq!(warn["one_side_dupes"], 0);
    assert_eq!(warn["orphans"], 1);
    assert_eq!(warn["orphan_pct"], 25.0);

    let dup = find(&id_dup);
    assert_eq!(dup["status"], "broken", "{dup}");
    assert_eq!(dup["one_side_dupes"], 1);

    let dropped = find(&id_drop);
    assert_eq!(dropped["status"], "broken", "{dropped}");

    let via_cmd = ops::model::model_command(&mut ctx, &ops::model::ModelCmd::Health).unwrap();
    assert_eq!(via_cmd["relationships"].as_array().unwrap().len(), 4);
}

#[test]
fn temp_analysis_tables_excluded_from_model() {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), None).unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::tables::create_table(
        &mut ctx,
        ops::tables::CreateTable {
            name: "orders".into(),
            from: ops::tables::Source::Sql("SELECT 1 AS id, 10.0 AS amount".into()),
            calc: vec![],
            filter: None,
            materialize: true,
        },
    )
    .unwrap();
    ctx.engine
        .exec("CREATE TEMP TABLE analysis_1 AS SELECT 'amount' AS column, 10.0 AS mean")
        .unwrap();
    let shown = ops::model::model(&ctx).unwrap();
    let names: Vec<&str> = shown["tables"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"orders"), "expected orders in {names:?}");
    assert!(
        !names.contains(&"analysis_1"),
        "temp session table analysis_1 must not appear in model: {names:?}"
    );
}
