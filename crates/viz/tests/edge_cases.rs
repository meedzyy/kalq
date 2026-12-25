use kalq_viz::{
    aggregation_sql, render_dashboard_html, render_html, to_echarts_option, Aggregate, BinSpec,
    ChartSpec, DataTable, Encoding, Mark, SortOrder, Theme, ECHARTS_GL_JS,
};
use serde_json::json;

#[test]
fn data_table_helpers() {
    let t = DataTable::new(
        vec!["ColA".into(), "colb".into()],
        vec![vec![json!(1), json!(2)]],
    );
    assert_eq!(t.len(), 1);
    assert!(!t.is_empty());
    assert_eq!(t.col_index("ColA"), Some(0));
    assert_eq!(t.col_index("cola"), None);
    assert_eq!(t.col_index_ignore_case("cola"), Some(0));
    assert!(DataTable::default().is_empty());
}

#[test]
fn mark_helper_predicates() {
    assert!(Mark::Bar.is_cartesian());
    assert!(Mark::Candlestick.is_cartesian());
    assert!(!Mark::Pie.is_cartesian());
    assert!(!Mark::Scatter3d.is_cartesian());
    assert!(Mark::Scatter.is_scatter_like());
    assert!(Mark::Bubble.is_scatter_like());
    assert!(Mark::Scatter3d.is_scatter_like());
    assert!(!Mark::Bar.is_scatter_like());
    assert!(Mark::Scatter3d.requires_gl());
    assert!(!Mark::Scatter.requires_gl());
}

#[test]
fn encoding_builder_and_display_title() {
    let e = Encoding::new("rev")
        .with_aggregate(Aggregate::Sum)
        .with_sort(SortOrder::Desc);
    assert_eq!(e.display_title(), "rev");
    let e2 = e.with_title("Total Revenue");
    assert_eq!(e2.display_title(), "Total Revenue");
    assert!(e2.aggregate.is_aggregated());
    assert!(!Aggregate::None.is_aggregated());
}

#[test]
fn bin_spec_zero_count_clamps_to_one() {
    assert_eq!(BinSpec::Count(0).bin_count(), Some(1));
    assert_eq!(
        BinSpec::Config {
            max_bins: Some(0),
            step: None
        }
        .bin_count(),
        Some(1)
    );
    assert_eq!(
        BinSpec::Config {
            max_bins: None,
            step: Some(-2.0)
        }
        .step(),
        None
    );
}

#[test]
fn sql_binned_bar_triggers_histogram_sql() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("price").with_bin(BinSpec::Count(8)));
    spec.encodings.y = Some(Encoding::new("qty").with_aggregate(Aggregate::Sum));
    let sql = aggregation_sql(&spec, "items", 200);
    assert!(sql.contains("8.0"));
    assert!(sql.contains("SUM(\"qty\") AS \"qty\""));
}

#[test]
fn sql_histogram_with_time_orders_by_time_first() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("duration").with_bin(BinSpec::Enabled(true)));
    spec.encodings.time = Some(Encoding::new("day").with_sort(SortOrder::Desc));
    let sql = aggregation_sql(&spec, "logs", 500);
    assert!(sql.contains("ORDER BY \"day\" DESC, 1 ASC"));
}

#[test]
fn sql_deduplicates_identical_fields() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("cat"));
    spec.encodings.color = Some(Encoding::new("cat"));
    spec.encodings.y = Some(Encoding::new("val").with_aggregate(Aggregate::Sum));
    let sql = aggregation_sql(&spec, "t", 100);
    assert_eq!(
        sql,
        "SELECT \"cat\", SUM(\"val\") AS \"val\" FROM \"t\" GROUP BY \"cat\" ORDER BY \"cat\" ASC LIMIT 100"
    );
}

#[test]
fn sql_raw_includes_tooltip_fields() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.tooltip = vec![Encoding::new("label"), Encoding::new("x")];
    let sql = aggregation_sql(&spec, "pts", 1000);
    assert!(sql.starts_with("SELECT \"x\", \"y\", \"label\" FROM"));
    assert!(sql.ends_with("LIMIT 1000"));
}

#[test]
fn sql_raw_empty_encodings_selects_star() {
    let spec = ChartSpec::new(Mark::Bar);
    let sql = aggregation_sql(&spec, "raw_tbl", 50);
    assert_eq!(sql, "SELECT * FROM \"raw_tbl\" LIMIT 50");
}

#[test]
fn option_subtitle_and_palette_applied() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.title = Some("Main".into());
    spec.subtitle = Some("Sub".into());
    spec.palette = Some("colorblind".into());
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    let table = DataTable::new(
        vec!["x".into(), "y".into()],
        vec![vec![json!("A"), json!(1)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["title"]["subtext"], "Sub");
    assert_eq!(opt["color"][0], "#0072B2");
}

#[test]
fn option_tooltip_extra_fields_recorded() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.tooltip = vec![Encoding::new("note").with_title("Notes")];
    let table = DataTable::new(
        vec!["x".into(), "y".into(), "note".into()],
        vec![vec![json!("A"), json!(5), json!("ok")]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["tooltip"]["extraFields"], json!(["Notes"]));
}

#[test]
fn option_line_hides_symbols_above_50_points() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("t"));
    spec.encodings.y = Some(Encoding::new("v"));
    let rows = (0..60).map(|i| vec![json!(i), json!(i * 2)]).collect();
    let table = DataTable::new(vec!["t".into(), "v".into()], rows);
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["showSymbol"], false);
}

#[test]
fn option_histogram_constant_values_single_bin() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("v"));
    let table = DataTable::new(
        vec!["v".into()],
        vec![vec![json!(7.0)], vec![json!(7.0)], vec![json!(7.0)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["xAxis"]["data"].as_array().unwrap().len(), 1);
    assert_eq!(opt["series"][0]["data"], json!([3]));
}

#[test]
fn option_boxplot_multiple_groups_and_even_count() {
    let mut spec = ChartSpec::new(Mark::Boxplot);
    spec.encodings.x = Some(Encoding::new("g"));
    spec.encodings.y = Some(Encoding::new("v"));
    let table = DataTable::new(
        vec!["g".into(), "v".into()],
        vec![
            vec![json!("A"), json!(1)],
            vec![json!("A"), json!(2)],
            vec![json!("A"), json!(3)],
            vec![json!("A"), json!(4)],
            vec![json!("B"), json!(10)],
            vec![json!("B"), json!(20)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["xAxis"]["data"], json!(["A", "B"]));
    assert_eq!(opt["series"][0]["data"][0][2], 2.5);
    assert_eq!(opt["series"][0]["data"][1][2], 15.0);
}

#[test]
fn option_treemap_flat_without_parent() {
    let mut spec = ChartSpec::new(Mark::Treemap);
    spec.encodings.x = Some(Encoding::new("name"));
    spec.encodings.y = Some(Encoding::new("val"));
    let table = DataTable::new(
        vec!["name".into(), "val".into()],
        vec![vec![json!("X"), json!(10)], vec![json!("Y"), json!(20)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["data"][0]["name"], "X");
    assert_eq!(opt["series"][0]["data"][0]["value"], 10);
}

#[test]
fn option_radar_single_series() {
    let mut spec = ChartSpec::new(Mark::Radar);
    spec.encodings.x = Some(Encoding::new("axis"));
    spec.encodings.y = Some(Encoding::new("val").with_title("Score"));
    let table = DataTable::new(
        vec!["axis".into(), "val".into()],
        vec![
            vec![json!("A"), json!(80)],
            vec![json!("B"), json!(60)],
            vec![json!("C"), json!(90)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["radar"]["indicator"].as_array().unwrap().len(), 3);
    assert_eq!(opt["series"][0]["data"][0]["name"], "Score");
}

#[test]
fn option_gauge_with_color_label() {
    let mut spec = ChartSpec::new(Mark::Gauge);
    spec.encodings.y = Some(Encoding::new("pct"));
    spec.encodings.color = Some(Encoding::new("metric"));
    let table = DataTable::new(
        vec!["metric".into(), "pct".into()],
        vec![vec![json!("Uptime"), json!(99.9)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["data"][0]["name"], "Uptime");
    assert_eq!(opt["series"][0]["data"][0]["value"], 99.9);
}

#[test]
fn option_faceted_2d_row_and_col() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("t"));
    spec.encodings.y = Some(Encoding::new("v"));
    spec.encodings.facet_row = Some(Encoding::new("r"));
    spec.encodings.facet_col = Some(Encoding::new("c"));
    let table = DataTable::new(
        vec!["t".into(), "v".into(), "r".into(), "c".into()],
        vec![
            vec![json!("1"), json!(10), json!("R1"), json!("C1")],
            vec![json!("1"), json!(20), json!("R1"), json!("C2")],
            vec![json!("1"), json!(30), json!("R2"), json!("C1")],
            vec![json!("1"), json!(40), json!("R2"), json!("C2")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["grid"].as_array().unwrap().len(), 4);
    assert_eq!(opt["series"].as_array().unwrap().len(), 4);
}

#[test]
fn option_timeline_with_scatter_and_subtitle() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.title = Some("Evolution".into());
    spec.subtitle = Some("Region".into());
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.time = Some(Encoding::new("yr"));
    let table = DataTable::new(
        vec!["yr".into(), "x".into(), "y".into()],
        vec![
            vec![json!(2020), json!(1), json!(2)],
            vec![json!(2021), json!(3), json!(4)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["options"][0]["title"]["subtext"], "Region — 2020");
    assert_eq!(opt["options"][1]["title"]["subtext"], "Region — 2021");
}

#[test]
fn option_scatter_categorical_x_axis() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("label"));
    spec.encodings.y = Some(Encoding::new("val"));
    let table = DataTable::new(
        vec!["label".into(), "val".into()],
        vec![vec![json!("low"), json!(1)], vec![json!("high"), json!(9)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["xAxis"]["type"], "category");
}

#[test]
fn html_dashboard_without_3d_omits_echarts_gl() {
    let mut c1 = ChartSpec::new(Mark::Pie);
    c1.theme = Theme::Dark;
    let mut c2 = ChartSpec::new(Mark::Line);
    c2.theme = Theme::Dark;
    let table = DataTable::new(
        vec!["a".into(), "b".into()],
        vec![vec![json!("X"), json!(10)]],
    );
    let html = render_dashboard_html("2D Only", &[(c1, table.clone()), (c2, table)]);
    assert!(!html.contains(ECHARTS_GL_JS));
    assert!(html.contains("data-theme=\"dark\""));
    assert_eq!(html.matches("</script>").count(), 2);
}

#[test]
fn html_timeline_chart_renders_valid_html() {
    let mut spec = ChartSpec::new(Mark::BarRace);
    spec.title = Some("Race".into());
    spec.encodings.x = Some(Encoding::new("v"));
    spec.encodings.y = Some(Encoding::new("k"));
    spec.encodings.time = Some(Encoding::new("t"));
    let table = DataTable::new(
        vec!["t".into(), "k".into(), "v".into()],
        vec![
            vec![json!("T1"), json!("A"), json!(10)],
            vec![json!("T2"), json!("A"), json!(20)],
        ],
    );
    let html = render_html(&spec, &table);
    assert!(html.contains("realtimeSort"));
    assert!(html.contains("baseOption"));
}

/// the dashboard's phone rules come after the base `.kalq-card` and
/// `.kalq-chart` rules, so with equal specificity they win at narrow widths.
#[test]
fn html_dashboard_phone_rules_follow_the_base_rules() {
    let table = DataTable::new(
        vec!["a".into(), "b".into()],
        vec![vec![json!("X"), json!(10)]],
    );
    let html = render_dashboard_html("Phone", &[(ChartSpec::new(Mark::Bar), table)]);
    let media = html.find("@media (max-width: 520px)").expect("phone rules");
    // Base rules start a line; the phone overrides inside the block are indented.
    for base in ["\n.kalq-card {", "\n.kalq-chart {"] {
        let last = html.rfind(base).expect(base);
        assert!(last < media, "{base} is declared after the phone rules");
    }
}
