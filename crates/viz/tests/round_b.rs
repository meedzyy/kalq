use kalq_viz::{aggregation_sql, to_echarts_option, ChartSpec, DataTable};
use serde_json::{json, Value};
fn spec(v: Value) -> ChartSpec {
    serde_json::from_value(v).unwrap()
}
fn rows() -> DataTable {
    DataTable::new(
        vec!["year".into(), "y".into(), "g".into()],
        vec![
            vec![json!(10), json!(100), json!("a")],
            vec![json!(2), json!(2), json!("b")],
            vec![json!(1), json!(1), json!("b")],
        ],
    )
}
#[test]
fn round_b_line_sql_orders_x() {
    let s = spec(
        json!({"mark":"line","encodings":{"x":{"field":"year"},"y":{"field":"y","aggregate":"sum"}}}),
    );
    assert!(aggregation_sql(&s, "t", 0).contains("ORDER BY \"year\" ASC"));
}
#[test]
fn round_b_frames_sort_numerically() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"year"},"y":{"field":"y"},"time":{"field":"year"}}}),
    );
    let o = to_echarts_option(&s, &rows());
    assert_eq!(o["baseOption"]["timeline"]["data"], json!(["1", "2", "10"]));
    assert_eq!(o["options"][0]["series"][0]["data"][0][0], 1);
}
#[test]
fn round_b_line_options_sort_with_values() {
    let s = spec(json!({"mark":"line","encodings":{"x":{"field":"year"},"y":{"field":"y"}}}));
    let o = to_echarts_option(&s, &rows());
    assert_eq!(o["xAxis"]["data"], json!(["1", "2", "10"]));
    assert_eq!(o["series"][0]["data"], json!([1, 2, 100]));
}
#[test]
fn round_b_scatter_budget_and_stratification() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"year"},"y":{"field":"y"},"color":{"field":"g"}}}),
    );
    let (sql, _) = kalq_viz::sql::aggregation_sql_with_meta(&s, "t", 0);
    assert!(sql.contains("50000"), "{sql}");
    assert!(sql.contains("PARTITION BY \"g\""), "{sql}");
    assert!(sql.contains("hash("), "{sql}");
}
#[test]
fn round_b_size_legend_labels_magnitudes() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"year"},"y":{"field":"y"},"size":{"field":"y"}}}),
    );
    let o = to_echarts_option(&s, &rows());
    let vm = &o["visualMap"][0];
    assert_eq!(vm["show"], true);
    assert_eq!(vm["text"], json!(["y: 100", "y: 1"]));
}
#[test]
fn round_b_independent_facet_bounds() {
    let mut s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"year"},"y":{"field":"y"},"facet_row":{"field":"g"}}}),
    );
    let shared = to_echarts_option(&s, &rows());
    assert_eq!(shared["yAxis"][0]["max"], 100.0);
    assert_eq!(shared["yAxis"][1]["max"], 100.0);
    s.facet_opts.shared_x = false;
    s.facet_opts.shared_y = false;
    let o = to_echarts_option(&s, &rows());
    assert_eq!(o["yAxis"][0]["max"], 2.0);
    assert_eq!(o["xAxis"][0]["max"], 2.0);
    assert_eq!(o["yAxis"][1]["max"], 101.0);
    assert_eq!(o["xAxis"][1]["max"], 11.0);
}
#[test]
fn round_b_raw_default_and_explicit_aggregate() {
    for mark in [
        "scatter",
        "bubble",
        "scatter3d",
        "parallel",
        "scatter_matrix",
    ] {
        let mut s = spec(json!({"mark":mark,"encodings":{"x":{"field":"year"},"y":{"field":"y"}}}));
        assert!(!aggregation_sql(&s, "t", 0).contains("GROUP BY"));
        s.encodings.y.as_mut().unwrap().aggregate = kalq_viz::Aggregate::Sum;
        assert!(aggregation_sql(&s, "t", 0).contains("SUM(\"y\")"), "{mark}");
    }
}

#[test]
fn round_b_date_frames_and_shared_facet_lines_are_chronological() {
    let data = DataTable::new(
        vec!["date".into(), "y".into(), "g".into()],
        vec![
            vec![json!("2024-10-03"), json!(30), json!("a")],
            vec![json!("2024-02-10"), json!(10), json!("b")],
            vec![json!("2024-05-22"), json!(20), json!("a")],
        ],
    );
    let s = spec(
        json!({"mark":"line","encodings":{"x":{"field":"date"},"y":{"field":"y"},"facet_row":{"field":"g"}}}),
    );
    let o = to_echarts_option(&s, &data);
    assert_eq!(
        o["xAxis"][0]["data"],
        json!(["2024-02-10", "2024-05-22", "2024-10-03"])
    );
    let series = o["series"].as_array().unwrap();
    assert!(series.iter().any(|s| s["data"] == json!([null, 20, 30])));
    assert!(series.iter().any(|s| s["data"] == json!([10, null, null])));
}

#[test]
fn round_b_size_legend_does_not_overlap_zoom_or_disable_sizes() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"year"},"y":{"field":"y"},"size":{"field":"y"}}}),
    );
    let mut data = rows();
    data.rows = (0..3000)
        .map(|i| vec![json!(i), json!(i % 100), json!("a")])
        .collect();
    let o = to_echarts_option(&s, &data);
    assert_eq!(o["series"][0]["large"], false);
    assert!(o["visualMap"][0]["bottom"].as_u64().unwrap() >= 40);
    assert!(o["grid"]["bottom"].as_u64().unwrap() >= 100);
}
