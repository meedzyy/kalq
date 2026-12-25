use kalq_viz::{ChartSpec, DataTable, Encoding, Mark, SortOrder};
use serde_json::json;

#[test]
fn generated_query_sort_applies_before_implicit_x() {
    use kalq_viz::echarts::to_echarts_option_with_order;
    use kalq_viz::sql::aggregation_query;
    use kalq_viz::Aggregate;

    let mut owner = ChartSpec::new(Mark::Bar);
    owner.encodings.x = Some(Encoding::new("x"));
    owner.encodings.color = Some(Encoding::new("group"));
    owner.encodings.y = Some(
        Encoding::new("y")
            .with_aggregate(Aggregate::Sum)
            .with_sort(SortOrder::Desc),
    );
    let (sql, intent) = aggregation_query(&owner, "source", 0);
    assert!(sql.contains("ORDER BY \"y\" DESC"), "{sql}");
    assert_eq!(intent.len(), 1);
    let data = DataTable::new(
        ["x", "y", "group"].map(String::from).to_vec(),
        serde_json::from_value(json!([
            ["A", 5, "East"],
            ["M", 5, "West"],
            ["Z", 9, "East"]
        ]))
        .unwrap(),
    );
    // Test the handoff independently of the author spec's explicit directive.
    let production = to_echarts_option_with_order(&owner, &data, &intent);
    let mut spec = owner;
    spec.encodings.y = Some(Encoding::new("y"));
    let option = to_echarts_option_with_order(&spec, &data, &intent);
    assert_eq!(production, option);
    let mut permuted = data.clone();
    permuted.rows.swap(0, 1);
    assert_eq!(
        serde_json::to_vec(&option).unwrap(),
        serde_json::to_vec(&to_echarts_option_with_order(&spec, &permuted, &intent)).unwrap()
    );
    assert_eq!(option["xAxis"]["data"], json!(["Z", "A", "M"]));
}

fn top_n_spec(channel: &str) -> ChartSpec {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y").with_aggregate(kalq_viz::Aggregate::Sum));
    spec.top_n = Some(kalq_viz::spec::TopN {
        channel: channel.into(),
        n: 2,
        ..Default::default()
    });
    spec
}

#[test]
fn top_n_limits_only_the_final_ranked_result() {
    let mut spec = top_n_spec("x");
    spec.max_marks = Some(3);
    spec.top_n.as_mut().unwrap().n = 5;
    let (sql, intent) = kalq_viz::sql::chart_query(&spec, "source", 10000);
    assert_eq!(sql.matches("LIMIT").count(), 1, "{sql}");
    assert!(
        sql.ends_with("ORDER BY __display.__rank ASC NULLS LAST, __result.\"x\" ASC LIMIT 3"),
        "{sql}"
    );
    assert_eq!(intent[0].direction, SortOrder::Data);
    assert_eq!(
        kalq_viz::sql::aggregation_query(&spec, "source", 10000),
        (sql, intent)
    );
}

#[test]
fn top_n_other_stays_last_even_when_the_folded_total_is_largest() {
    let mut spec = top_n_spec("x");
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Desc);
    let data = DataTable::new(
        vec!["x".into(), "y".into()],
        serde_json::from_value(json!([["Z", 30], ["A", 20], ["Other", 50]])).unwrap(),
    );
    let (_, intent) = kalq_viz::sql::chart_query(&spec, "source", 0);
    let option = kalq_viz::echarts::to_echarts_option_with_order(&spec, &data, &intent);
    assert_eq!(option["xAxis"]["data"], json!(["Z", "A", "Other"]));
    assert_eq!(option["series"][0]["data"], json!([30, 20, 50]));
}

fn sparse_top_n(mark: Mark, direction: Option<SortOrder>) -> serde_json::Value {
    let mut spec = top_n_spec("color");
    spec.mark = mark;
    spec.encodings.x.as_mut().unwrap().sort = direction;
    spec.encodings.color = Some(Encoding::new("region"));
    let data = DataTable::new(
        vec!["x".into(), "y".into(), "region".into()],
        serde_json::from_value(json!([
            [2021, 30, "West"],
            [2022, 20, "West"],
            [2020, 7, "East"],
            [2021, 8, "East"],
            [2022, 9, "East"],
            [2020, 4, "Other"]
        ]))
        .unwrap(),
    );
    let (_, intent) = kalq_viz::sql::chart_query(&spec, "source", 10000);
    kalq_viz::echarts::to_echarts_option_with_order(&spec, &data, &intent)
}

#[test]
fn sparse_top_n_color_does_not_reorder_positions() {
    for mark in [Mark::Bar, Mark::Line] {
        let o = sparse_top_n(mark, None);
        assert_eq!(o["xAxis"]["data"], json!(["2020", "2021", "2022"]));
        assert_eq!(o["legend"]["data"], json!(["West", "East", "Other"]));
        assert_eq!(o["series"][0]["data"], json!([null, 30, 20]));
        assert_eq!(o["series"][1]["data"], json!([7, 8, 9]));
    }
}

#[test]
fn sparse_top_n_color_keeps_rank_with_explicit_axis_sort() {
    for dir in [SortOrder::Asc, SortOrder::Desc] {
        let o = sparse_top_n(Mark::Line, Some(dir));
        assert_eq!(o["legend"]["data"], json!(["West", "East", "Other"]));
        let values = if dir == SortOrder::Asc {
            json!([null, 30, 20])
        } else {
            json!([20, 30, null])
        };
        assert_eq!(o["series"][0]["data"], values);
    }
}

#[test]
fn grouped_limit_resolves_dimension_ties_without_changing_render_intent() {
    use kalq_viz::sql::aggregation_query;
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("product"));
    spec.encodings.y = Some(Encoding::new("sales").with_aggregate(kalq_viz::Aggregate::Sum));
    spec.encodings.color = Some(Encoding::new("region"));
    let (unbounded, natural) = aggregation_query(&spec, "source", 0);
    assert!(!unbounded.contains("LIMIT"));
    assert!(!unbounded.contains("ORDER BY"), "{unbounded}");
    let (sql, intent) = aggregation_query(&spec, "source", 3);
    assert_eq!(intent, natural);
    assert_eq!(intent.len(), 1);
    assert_eq!(intent[0].field, "product");
    assert!(
        sql.ends_with(r#"ORDER BY "product" ASC, "region" ASC LIMIT 3"#),
        "{sql}"
    );
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Desc);
    let (ranked, terms) = aggregation_query(&spec, "source", 3);
    assert_eq!(terms.len(), 1);
    assert_eq!(terms[0].field, "sales");
    assert!(
        ranked.ends_with(r#"ORDER BY "sales" DESC, "product" ASC, "region" ASC LIMIT 3"#),
        "{ranked}"
    );
}

#[test]
fn grouped_limit_orders_non_axis_dimensions_and_escapes_identifiers() {
    let mut spec = ChartSpec::new(Mark::Pie);
    spec.encodings.color = Some(Encoding::new("region\"name"));
    spec.encodings.y = Some(Encoding::new("*").with_aggregate(kalq_viz::Aggregate::Count));
    let (sql, intent) = kalq_viz::sql::aggregation_query(&spec, "source", 2);
    assert!(intent.is_empty());
    assert!(
        sql.ends_with(r#"ORDER BY "region""name" ASC LIMIT 2"#),
        "{sql}"
    );
    spec.encodings.color = None;
    let (scalar, _) = kalq_viz::sql::aggregation_query(&spec, "source", 2);
    assert!(!scalar.contains("ORDER BY"), "{scalar}");
}

#[test]
fn string_positions_survive_both_ranked_and_explicit_colour_order() {
    let mut spec = top_n_spec("color");
    spec.encodings.x = Some(Encoding::new("product"));
    spec.encodings.y = Some(Encoding::new("sales").with_aggregate(kalq_viz::Aggregate::Sum));
    spec.encodings.color = Some(Encoding::new("region"));
    let data = DataTable::new(
        ["product", "region", "sales"].map(String::from).to_vec(),
        serde_json::from_value(json!([
            ["Beta", "Zulu", 9],
            ["Gamma", "Zulu", 8],
            ["Alpha", "Birch", 6],
            ["Beta", "Birch", 4],
            ["Alpha", "Other", 2]
        ]))
        .unwrap(),
    );
    for ranked in [true, false] {
        if !ranked {
            spec.top_n = None;
            spec.encodings.color.as_mut().unwrap().sort = Some(SortOrder::Desc);
        }
        let (_, intent) = kalq_viz::sql::chart_query(&spec, "Sales", 10000);
        let o = kalq_viz::echarts::to_echarts_option_with_order(&spec, &data, &intent);
        assert_eq!(o["xAxis"]["data"], json!(["Alpha", "Beta", "Gamma"]));
        let legend = if ranked {
            json!(["Zulu", "Birch", "Other"])
        } else {
            json!(["Zulu", "Other", "Birch"])
        };
        assert_eq!(o["legend"]["data"], legend);
        assert_eq!(o["series"][0]["data"], json!([null, 9, 8]));
    }
}

#[test]
fn capped_top_n_resolves_equal_positions_before_the_outer_limit() {
    let mut spec = top_n_spec("color");
    spec.encodings.color = Some(Encoding::new("region"));
    spec.encodings.facet_row = Some(Encoding::new("panel"));
    let (sql, intent) = kalq_viz::sql::chart_query(&spec, "source", 3);
    assert_eq!(sql.matches(" LIMIT ").count(), 1);
    assert_eq!(
        intent
            .iter()
            .map(|term| term.field.as_str())
            .collect::<Vec<_>>(),
        ["region", "x"]
    );
    assert!(sql.ends_with(r#"ORDER BY __display.__rank ASC NULLS LAST, __result."x" ASC, __result."panel" ASC LIMIT 3"#),"{sql}");
}

#[test]
fn capped_histogram_resolves_ties_within_a_bin() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.color = Some(Encoding::new("region"));
    spec.encodings.time = Some(Encoding::new("year").with_sort(SortOrder::Desc));
    let (sql, intent) = kalq_viz::sql::chart_query(&spec, "source", 2);
    assert_eq!(intent.len(), 2);
    assert!(
        sql.ends_with(r#"ORDER BY "year" DESC, 1 ASC, "region" ASC LIMIT 2"#),
        "{sql}"
    );
}

#[test]
fn capped_raw_sort_uses_every_projected_field_without_changing_intent() {
    use kalq_viz::sql::aggregation_query;
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("product"));
    let mut sales = Encoding::new("sales");
    sales.sort = Some(SortOrder::Desc);
    spec.encodings.y = Some(sales);
    spec.encodings.tooltip = vec![Encoding::new("sales"), Encoding::new("why\"now")];
    let (sql, order) = aggregation_query(&spec, "rows", 2);
    assert!(
        sql.ends_with(r#"ORDER BY "sales" DESC, "product" ASC, "why""now" ASC LIMIT 2"#),
        "{sql}"
    );
    assert_eq!(order.len(), 1);
    assert_eq!(order[0].field, "sales");
    let (uncapped, other) = aggregation_query(&spec, "rows", 0);
    assert!(uncapped.ends_with(r#"ORDER BY "sales" DESC"#), "{uncapped}");
    assert_eq!(other, order);
    spec.encodings.y.as_mut().unwrap().sort = None;
    let (implicit, order) = aggregation_query(&spec, "rows", 2);
    assert!(!implicit.contains("ORDER BY"));
    assert!(order.is_empty());
}

#[test]
fn ranked_sector_labels_keep_other_last_even_if_it_is_largest() {
    use kalq_viz::echarts::to_echarts_option_with_order;
    use kalq_viz::sql::aggregation_query;
    let spec:ChartSpec=serde_json::from_value(json!({
        "mark":"pie","top_n":{"channel":"color","n":2},
        "encodings":{"color":{"field":"region"},"y":{"field":"sales","aggregate":"sum","sort":"desc"}}
    })).unwrap();
    let (_, intent) = aggregation_query(&spec, "rows", 0);
    let rows = DataTable::new(
        vec!["region".into(), "sales".into()],
        serde_json::from_value(json!([["Zulu", 9], ["Birch", 7], ["Other", 12]])).unwrap(),
    );
    let option = to_echarts_option_with_order(&spec, &rows, &intent);
    assert_eq!(
        option["series"][0]["data"],
        json!([
            {"name":"Zulu","value":9},{"name":"Birch","value":7},{"name":"Other","value":12}
        ])
    );
}
