use kalq_viz::{
    aggregation_sql, escape_html, quote_ident, render_dashboard_html, render_html, resolve_palette,
    to_echarts_option, to_safe_script_json, Aggregate, BinSpec, ChartSpec, DataTable, Encoding,
    Mark, SortOrder, Theme, ECHARTS_GL_JS, ECHARTS_GL_VERSION, ECHARTS_JS, ECHARTS_VERSION,
};
use serde_json::{json, Value};

fn sample_xy_table() -> DataTable {
    DataTable::new(
        vec!["category".into(), "sales".into()],
        vec![
            vec![json!("A"), json!(100)],
            vec![json!("B"), json!(250)],
            vec![json!("C"), json!(180)],
        ],
    )
}

fn sample_grouped_table() -> DataTable {
    DataTable::new(
        vec!["month".into(), "revenue".into(), "region".into()],
        vec![
            vec![json!("Jan"), json!(100), json!("North")],
            vec![json!("Feb"), json!(140), json!("North")],
            vec![json!("Jan"), json!(80), json!("South")],
            vec![json!("Feb"), json!(160), json!("South")],
        ],
    )
}

fn extract_embedded_option(html: &str) -> Value {
    let marker = "var option = ";
    let start = html.find(marker).expect("missing `var option = `") + marker.len();
    let rest = &html[start..];
    let end = rest.find(";\n").expect("missing option terminator");
    serde_json::from_str(&rest[..end]).expect("embedded option must be valid JSON")
}

// ===========================================================================
// 1. Spec serialization / deserialization (JSON & YAML) & palettes
// ===========================================================================

#[test]
fn spec_json_roundtrip_all_fields() {
    let mut spec = ChartSpec::new(Mark::Bubble);
    spec.title = Some("Gapminder".into());
    spec.subtitle = Some("1952–2007".into());
    spec.theme = Theme::Dark;
    spec.palette = Some("colorblind".into());
    spec.encodings.x = Some(Encoding::new("gdp").with_title("GDP per Capita"));
    spec.encodings.y = Some(Encoding::new("life_exp").with_aggregate(Aggregate::Mean));
    spec.encodings.size = Some(Encoding::new("pop").with_aggregate(Aggregate::Sum));
    spec.encodings.color = Some(Encoding::new("continent"));
    spec.encodings.shape = Some(Encoding::new("region"));
    spec.encodings.opacity = Some(Encoding::new("confidence"));
    spec.encodings.time = Some(Encoding::new("year").with_sort(SortOrder::Asc));
    spec.encodings.tooltip = vec![Encoding::new("country")];

    let json_str = serde_json::to_string(&spec).unwrap();
    let back: ChartSpec = serde_json::from_str(&json_str).unwrap();
    assert_eq!(spec, back);
}

#[test]
fn spec_yaml_deserialization_with_encoding_alias() {
    let yaml = r#"
mark: bar_race
title: Top Languages
theme: auto
palette: vibrant
encoding:
  x:
    field: stars
    aggregate: sum
    sort: desc
  y:
    field: language
  time:
    field: year
    sort: ascending
"#;
    let spec: ChartSpec = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(spec.mark, Mark::BarRace);
    assert_eq!(spec.title.as_deref(), Some("Top Languages"));
    assert_eq!(spec.encodings.x.as_ref().unwrap().aggregate, Aggregate::Sum);
    assert_eq!(
        spec.encodings.x.as_ref().unwrap().sort,
        Some(SortOrder::Desc)
    );
    assert_eq!(
        spec.encodings.time.as_ref().unwrap().sort,
        Some(SortOrder::Asc)
    );
}

#[test]
fn spec_bin_variants_yaml() {
    let y1: Encoding = serde_yaml::from_str("field: price\nbin: true\n").unwrap();
    assert_eq!(y1.bin, Some(BinSpec::Enabled(true)));
    assert_eq!(y1.bin.as_ref().unwrap().bin_count(), Some(20));

    let y2: Encoding = serde_yaml::from_str("field: price\nbin: 15\n").unwrap();
    assert_eq!(y2.bin, Some(BinSpec::Count(15)));
    assert_eq!(y2.bin.as_ref().unwrap().bin_count(), Some(15));

    let y3: Encoding = serde_yaml::from_str("field: price\nbin:\n  step: 5.0\n").unwrap();
    assert_eq!(y3.bin.as_ref().unwrap().step(), Some(5.0));
    assert_eq!(y3.bin.as_ref().unwrap().bin_count(), None);

    let y4: Encoding = serde_yaml::from_str("field: price\nbin: false\n").unwrap();
    assert!(!y4.is_binned());
}

#[test]
fn spec_all_18_marks_serde_snake_case() {
    let all = [
        (Mark::Bar, "\"bar\""),
        (Mark::Line, "\"line\""),
        (Mark::Area, "\"area\""),
        (Mark::Scatter, "\"scatter\""),
        (Mark::Bubble, "\"bubble\""),
        (Mark::Pie, "\"pie\""),
        (Mark::Donut, "\"donut\""),
        (Mark::Heatmap, "\"heatmap\""),
        (Mark::Histogram, "\"histogram\""),
        (Mark::Boxplot, "\"boxplot\""),
        (Mark::Treemap, "\"treemap\""),
        (Mark::Sankey, "\"sankey\""),
        (Mark::Radar, "\"radar\""),
        (Mark::Funnel, "\"funnel\""),
        (Mark::Gauge, "\"gauge\""),
        (Mark::Candlestick, "\"candlestick\""),
        (Mark::Scatter3d, "\"scatter3d\""),
        (Mark::BarRace, "\"bar_race\""),
    ];
    for (mark, expected) in all {
        assert_eq!(serde_json::to_string(&mark).unwrap(), expected);
        assert_eq!(serde_json::from_str::<Mark>(expected).unwrap(), mark);
    }
}

#[test]
fn palettes_resolve_distinct_schemes() {
    let def = resolve_palette(None);
    let vib = resolve_palette(Some("vibrant"));
    let cb = resolve_palette(Some("colorblind"));
    let past = resolve_palette(Some("pastel"));
    let mono = resolve_palette(Some("monochrome"));
    let earth = resolve_palette(Some("earth"));
    assert!(def.len() >= 8);
    assert_ne!(def[0], vib[0]);
    assert_ne!(def[0], cb[0]);
    assert_ne!(past[0], mono[0]);
    assert_ne!(earth[0], def[0]);
}

// ===========================================================================
// 2. Aggregation SQL generation & identifier escaping
// ===========================================================================

#[test]
fn sql_quote_ident_basic_and_embedded_quotes() {
    assert_eq!(quote_ident("sales"), "\"sales\"");
    assert_eq!(quote_ident("my \"weird\" col"), "\"my \"\"weird\"\" col\"");
    assert_eq!(
        quote_ident("a\"; DROP TABLE users; --"),
        "\"a\"\"; DROP TABLE users; --\""
    );
}

#[test]
fn sql_grouped_bar_sum() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("revenue").with_aggregate(Aggregate::Sum));
    let sql = aggregation_sql(&spec, "orders", 1000);
    assert_eq!(
        sql,
        "SELECT \"category\", SUM(\"revenue\") AS \"revenue\" FROM \"orders\" GROUP BY \"category\" ORDER BY \"category\" ASC LIMIT 1000"
    );
}

#[test]
fn sql_grouped_all_aggregates() {
    let cases = [
        (Aggregate::Sum, "SUM(\"v\") AS \"v\""),
        (Aggregate::Mean, "AVG(\"v\") AS \"v\""),
        (Aggregate::Count, "COUNT(\"v\") AS \"v\""),
        (Aggregate::Min, "MIN(\"v\") AS \"v\""),
        (Aggregate::Max, "MAX(\"v\") AS \"v\""),
        (Aggregate::Median, "MEDIAN(\"v\") AS \"v\""),
    ];
    for (agg, expected_frag) in cases {
        let mut spec = ChartSpec::new(Mark::Bar);
        spec.encodings.x = Some(Encoding::new("k"));
        spec.encodings.y = Some(Encoding::new("v").with_aggregate(agg));
        let sql = aggregation_sql(&spec, "t", 500);
        assert!(
            sql.contains(expected_frag),
            "expected `{expected_frag}` in `{sql}`"
        );
    }
}

#[test]
fn sql_grouped_count_star() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("status"));
    spec.encodings.y = Some(Encoding::new("*").with_aggregate(Aggregate::Count));
    let sql = aggregation_sql(&spec, "events", 100);
    assert_eq!(
        sql,
        "SELECT \"status\", COUNT(*) AS \"count\" FROM \"events\" GROUP BY \"status\" ORDER BY \"status\" ASC LIMIT 100"
    );
}

#[test]
fn sql_grouped_with_color_facets_and_time() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("month"));
    spec.encodings.y = Some(Encoding::new("sales").with_aggregate(Aggregate::Mean));
    spec.encodings.color = Some(Encoding::new("region"));
    spec.encodings.facet_row = Some(Encoding::new("segment"));
    spec.encodings.facet_col = Some(Encoding::new("channel"));
    spec.encodings.time = Some(Encoding::new("year"));

    let sql = aggregation_sql(&spec, "fact_sales", 5000);
    assert_eq!(
        sql,
        "SELECT \"month\", \"region\", \"segment\", \"channel\", \"year\", AVG(\"sales\") AS \"sales\" \
         FROM \"fact_sales\" \
         GROUP BY \"month\", \"region\", \"segment\", \"channel\", \"year\" \
         ORDER BY \"year\" ASC, \"month\" ASC, \"region\" ASC, \"segment\" ASC, \"channel\" ASC LIMIT 5000"
    );
}

#[test]
fn sql_grouped_with_explicit_sort() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("country"));
    spec.encodings.y = Some(
        Encoding::new("gdp")
            .with_aggregate(Aggregate::Sum)
            .with_sort(SortOrder::Desc),
    );
    let sql = aggregation_sql(&spec, "world", 20);
    assert_eq!(
        sql,
        "SELECT \"country\", SUM(\"gdp\") AS \"gdp\" FROM \"world\" GROUP BY \"country\" ORDER BY \"gdp\" DESC, \"country\" ASC LIMIT 20"
    );
}

#[test]
fn sql_raw_scatter_uses_deterministic_stratified_sample() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.color = Some(Encoding::new("cluster"));
    let sql = aggregation_sql(&spec, "points", 50_000);
    assert!(sql.contains("PARTITION BY \"cluster\""));
    assert!(sql.contains("hash("));
    assert!(sql.ends_with("LIMIT 50000"));
}

#[test]
fn sql_raw_bubble_and_scatter3d_use_stratified_sample() {
    let mut bubble = ChartSpec::new(Mark::Bubble);
    bubble.encodings.x = Some(Encoding::new("a"));
    bubble.encodings.y = Some(Encoding::new("b"));
    bubble.encodings.size = Some(Encoding::new("s"));
    assert!(aggregation_sql(&bubble, "t", 10_000).ends_with("LIMIT 10000"));

    let mut s3d = ChartSpec::new(Mark::Scatter3d);
    s3d.encodings.x = Some(Encoding::new("x"));
    s3d.encodings.y = Some(Encoding::new("y"));
    s3d.encodings.z = Some(Encoding::new("z"));
    assert!(aggregation_sql(&s3d, "cloud", 25_000).ends_with("LIMIT 25000"));
}

#[test]
fn sql_raw_line_uses_order_and_limit() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("ts").with_sort(SortOrder::Asc));
    spec.encodings.y = Some(Encoding::new("temp"));
    let sql = aggregation_sql(&spec, "sensors", 2000);
    assert_eq!(
        sql,
        "SELECT \"ts\", \"temp\" FROM \"sensors\" ORDER BY \"ts\" ASC, \"temp\" ASC LIMIT 2000"
    );
}

#[test]
fn sql_histogram_default_bins() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("latency_ms"));
    let sql = aggregation_sql(&spec, "requests", 100);
    assert!(sql.starts_with("WITH __bounds AS (SELECT MIN(\"latency_ms\") AS __min, MAX(\"latency_ms\") AS __max FROM \"requests\""));
    assert!(sql.contains("20.0"));
    assert!(sql.contains("COUNT(*) AS \"count\""));
    assert!(sql.contains("GROUP BY 1 ORDER BY 1 ASC LIMIT 100"));
}

#[test]
fn sql_histogram_custom_bin_count_and_color() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("age").with_bin(BinSpec::Count(10)));
    spec.encodings.color = Some(Encoding::new("group"));
    let sql = aggregation_sql(&spec, "users", 500);
    assert!(sql.contains("10.0"));
    assert!(sql.contains(", 9)"));
    assert!(sql.contains("\"group\""));
    assert!(sql.contains("GROUP BY 1, 2"));
}

#[test]
fn sql_histogram_fixed_step() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("score").with_bin(BinSpec::Config {
        max_bins: None,
        step: Some(5.0),
    }));
    let sql = aggregation_sql(&spec, "exams", 0);
    assert_eq!(
        sql,
        "SELECT FLOOR(\"score\" / 5) * 5 AS \"score\", COUNT(*) AS \"count\" FROM \"exams\" WHERE \"score\" IS NOT NULL GROUP BY 1 ORDER BY 1 ASC"
    );
}

#[test]
fn sql_escapes_malicious_relation_and_column_names() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("col\"1"));
    spec.encodings.y = Some(Encoding::new("val\"2").with_aggregate(Aggregate::Sum));
    let sql = aggregation_sql(&spec, "tbl\"; DROP TABLE x;--", 50);
    assert!(sql.contains("\"tbl\"\"; DROP TABLE x;--\""));
    assert!(sql.contains("\"col\"\"1\""));
    assert!(sql.contains("SUM(\"val\"\"2\") AS \"val\"\"2\""));
}

#[test]
fn sql_zero_max_marks_omits_limit() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("k"));
    spec.encodings.y = Some(Encoding::new("v").with_aggregate(Aggregate::Sum));
    let sql = aggregation_sql(&spec, "t", 0);
    assert!(!sql.contains("LIMIT"));
}

// ===========================================================================
// 3. ECharts option building for every mark (18 marks + facets + timeline)
// ===========================================================================

#[test]
fn option_bar_basic() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.title = Some("Sales".into());
    spec.encodings.x = Some(Encoding::new("category").with_title("Category"));
    spec.encodings.y = Some(Encoding::new("sales").with_title("Sales ($)"));
    let opt = to_echarts_option(&spec, &sample_xy_table());
    assert_eq!(opt["title"]["text"], "Sales");
    assert_eq!(opt["xAxis"]["type"], "category");
    assert_eq!(opt["xAxis"]["data"], json!(["A", "B", "C"]));
    assert_eq!(opt["series"][0]["type"], "bar");
    assert_eq!(opt["series"][0]["data"], json!([100, 250, 180]));
    assert!(opt["toolbox"]["feature"]["saveAsImage"].is_object());
}

#[test]
fn option_bar_grouped_by_color() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("month"));
    spec.encodings.y = Some(Encoding::new("revenue"));
    spec.encodings.color = Some(Encoding::new("region"));
    let opt = to_echarts_option(&spec, &sample_grouped_table());
    assert_eq!(opt["series"].as_array().unwrap().len(), 2);
    assert_eq!(opt["series"][0]["name"], "North");
    assert_eq!(opt["series"][1]["name"], "South");
    assert_eq!(opt["legend"]["data"], json!(["North", "South"]));
}

#[test]
fn option_bar_auto_data_zoom_for_long_axis() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("d"));
    spec.encodings.y = Some(Encoding::new("v"));
    let rows = (0..40)
        .map(|i| vec![json!(format!("D{i}")), json!(i)])
        .collect();
    let table = DataTable::new(vec!["d".into(), "v".into()], rows);
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["dataZoom"].as_array().unwrap().len(), 2);
}

#[test]
fn option_line_basic() {
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("sales"));
    let opt = to_echarts_option(&spec, &sample_xy_table());
    assert_eq!(opt["series"][0]["type"], "line");
    assert_eq!(opt["xAxis"]["boundaryGap"], false);
    assert!(opt["series"][0].get("areaStyle").is_none());
}

#[test]
fn option_area_has_area_style() {
    let mut spec = ChartSpec::new(Mark::Area);
    spec.encodings.x = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("sales"));
    let opt = to_echarts_option(&spec, &sample_xy_table());
    assert_eq!(opt["series"][0]["type"], "line");
    assert!(opt["series"][0]["areaStyle"].is_object());
}

#[test]
fn option_scatter_numeric() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    let table = DataTable::new(
        vec!["x".into(), "y".into()],
        vec![vec![json!(1.0), json!(2.5)], vec![json!(3.0), json!(4.5)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["xAxis"]["type"], "value");
    assert_eq!(opt["yAxis"]["type"], "value");
    assert_eq!(opt["series"][0]["type"], "scatter");
    assert_eq!(opt["series"][0]["data"], json!([[1.0, 2.5], [3.0, 4.5]]));
}

#[test]
fn option_scatter_continuous_color_and_opacity_visual_map() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.color = Some(Encoding::new("score"));
    spec.encodings.opacity = Some(Encoding::new("weight"));
    let table = DataTable::new(
        vec!["x".into(), "y".into(), "score".into(), "weight".into()],
        vec![
            vec![json!(1), json!(2), json!(10), json!(0.2)],
            vec![json!(3), json!(4), json!(90), json!(0.9)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    let vms = opt["visualMap"].as_array().unwrap();
    assert_eq!(vms.len(), 2);
}

#[test]
fn option_scatter_shape_encoding() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.shape = Some(Encoding::new("kind"));
    let table = DataTable::new(
        vec!["x".into(), "y".into(), "kind".into()],
        vec![
            vec![json!(1), json!(2), json!("alpha")],
            vec![json!(3), json!(4), json!("beta")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"].as_array().unwrap().len(), 2);
    assert_ne!(opt["series"][0]["symbol"], opt["series"][1]["symbol"]);
}

#[test]
fn option_scatter_enables_large_mode_above_2000_points() {
    let mut spec = ChartSpec::new(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    let rows = (0..2100).map(|i| vec![json!(i), json!(i * 2)]).collect();
    let table = DataTable::new(vec!["x".into(), "y".into()], rows);
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["large"], true);
}

#[test]
fn option_bubble_size_visual_map() {
    let mut spec = ChartSpec::new(Mark::Bubble);
    spec.encodings.x = Some(Encoding::new("gdp"));
    spec.encodings.y = Some(Encoding::new("life"));
    spec.encodings.size = Some(Encoding::new("pop"));
    spec.encodings.color = Some(Encoding::new("continent"));
    let table = DataTable::new(
        vec![
            "gdp".into(),
            "life".into(),
            "pop".into(),
            "continent".into(),
        ],
        vec![
            vec![json!(40000), json!(80), json!(50_000_000), json!("Europe")],
            vec![json!(10000), json!(72), json!(1_400_000_000), json!("Asia")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"].as_array().unwrap().len(), 2);
    assert_eq!(opt["visualMap"][0]["dimension"], 2);
    assert_eq!(
        opt["visualMap"][0]["inRange"]["symbolSize"],
        json!([10, 52])
    );
}

#[test]
fn option_pie() {
    let mut spec = ChartSpec::new(Mark::Pie);
    spec.encodings.color = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("sales"));
    let opt = to_echarts_option(&spec, &sample_xy_table());
    assert_eq!(opt["series"][0]["type"], "pie");
    assert_eq!(opt["series"][0]["radius"], "65%");
    assert_eq!(opt["series"][0]["data"][0]["name"], "A");
    assert_eq!(opt["series"][0]["data"][0]["value"], 100);
}

#[test]
fn option_donut() {
    let mut spec = ChartSpec::new(Mark::Donut);
    spec.encodings.color = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("sales"));
    let opt = to_echarts_option(&spec, &sample_xy_table());
    assert_eq!(opt["series"][0]["type"], "pie");
    assert_eq!(opt["series"][0]["radius"], json!(["42%", "70%"]));
}

#[test]
fn option_heatmap() {
    let mut spec = ChartSpec::new(Mark::Heatmap);
    spec.encodings.x = Some(Encoding::new("day"));
    spec.encodings.y = Some(Encoding::new("hour"));
    spec.encodings.color = Some(Encoding::new("hits"));
    let table = DataTable::new(
        vec!["day".into(), "hour".into(), "hits".into()],
        vec![
            vec![json!("Mon"), json!("09:00"), json!(12)],
            vec![json!("Tue"), json!("10:00"), json!(42)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "heatmap");
    assert_eq!(opt["visualMap"]["min"], 12.0);
    assert_eq!(opt["visualMap"]["max"], 42.0);
    assert_eq!(opt["series"][0]["data"][1], json!([1, 1, 42]));
}

#[test]
fn option_histogram_preaggregated() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("bin"));
    let table = DataTable::new(
        vec!["bin".into(), "count".into()],
        vec![vec![json!(0), json!(5)], vec![json!(10), json!(12)]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "bar");
    assert_eq!(opt["series"][0]["barCategoryGap"], "2%");
    assert_eq!(opt["series"][0]["data"], json!([5, 12]));
}

#[test]
fn option_histogram_raw_fallback_bins_in_rust() {
    let mut spec = ChartSpec::new(Mark::Histogram);
    spec.encodings.x = Some(Encoding::new("v").with_bin(BinSpec::Count(4)));
    let table = DataTable::new(
        vec!["v".into()],
        vec![
            vec![json!(0.0)],
            vec![json!(2.0)],
            vec![json!(5.0)],
            vec![json!(10.0)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["xAxis"]["data"].as_array().unwrap().len(), 4);
    let sum: u64 = opt["series"][0]["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .sum();
    assert_eq!(sum, 4);
}

#[test]
fn option_boxplot_five_number_summary() {
    let mut spec = ChartSpec::new(Mark::Boxplot);
    spec.encodings.x = Some(Encoding::new("grp"));
    spec.encodings.y = Some(Encoding::new("val"));
    let table = DataTable::new(
        vec!["grp".into(), "val".into()],
        vec![
            vec![json!("G1"), json!(10)],
            vec![json!("G1"), json!(20)],
            vec![json!("G1"), json!(30)],
            vec![json!("G1"), json!(40)],
            vec![json!("G1"), json!(50)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "boxplot");
    assert_eq!(
        opt["series"][0]["data"][0],
        json!([10.0, 20.0, 30.0, 40.0, 50.0])
    );
}

#[test]
fn option_treemap_hierarchical() {
    let mut spec = ChartSpec::new(Mark::Treemap);
    spec.encodings.color = Some(Encoding::new("dept"));
    spec.encodings.x = Some(Encoding::new("team"));
    spec.encodings.size = Some(Encoding::new("budget"));
    let table = DataTable::new(
        vec!["dept".into(), "team".into(), "budget".into()],
        vec![
            vec![json!("Eng"), json!("Core"), json!(500)],
            vec![json!("Eng"), json!("Data"), json!(300)],
            vec![json!("Sales"), json!("EMEA"), json!(200)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "treemap");
    assert_eq!(opt["series"][0]["data"][0]["name"], "Eng");
    assert_eq!(
        opt["series"][0]["data"][0]["children"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn option_sankey() {
    let mut spec = ChartSpec::new(Mark::Sankey);
    spec.encodings.x = Some(Encoding::new("source"));
    spec.encodings.y = Some(Encoding::new("target"));
    spec.encodings.size = Some(Encoding::new("value"));
    let table = DataTable::new(
        vec!["source".into(), "target".into(), "value".into()],
        vec![
            vec![json!("Visit"), json!("Signup"), json!(400)],
            vec![json!("Signup"), json!("Paid"), json!(120)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "sankey");
    assert_eq!(opt["series"][0]["data"].as_array().unwrap().len(), 3);
    assert_eq!(opt["series"][0]["links"].as_array().unwrap().len(), 2);
}

#[test]
fn option_radar() {
    let mut spec = ChartSpec::new(Mark::Radar);
    spec.encodings.x = Some(Encoding::new("metric"));
    spec.encodings.y = Some(Encoding::new("score"));
    spec.encodings.color = Some(Encoding::new("model"));
    let table = DataTable::new(
        vec!["metric".into(), "score".into(), "model".into()],
        vec![
            vec![json!("Speed"), json!(90), json!("A")],
            vec![json!("Quality"), json!(80), json!("A")],
            vec![json!("Speed"), json!(70), json!("B")],
            vec![json!("Quality"), json!(95), json!("B")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "radar");
    assert_eq!(opt["radar"]["indicator"].as_array().unwrap().len(), 2);
    assert_eq!(opt["series"][0]["data"].as_array().unwrap().len(), 2);
}

#[test]
fn option_funnel() {
    let mut spec = ChartSpec::new(Mark::Funnel);
    spec.encodings.x = Some(Encoding::new("stage"));
    spec.encodings.y = Some(Encoding::new("users"));
    let table = DataTable::new(
        vec!["stage".into(), "users".into()],
        vec![
            vec![json!("Impressions"), json!(10000)],
            vec![json!("Clicks"), json!(2500)],
            vec![json!("Purchases"), json!(300)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "funnel");
    assert_eq!(opt["series"][0]["data"].as_array().unwrap().len(), 3);
}

#[test]
fn option_gauge() {
    let mut spec = ChartSpec::new(Mark::Gauge);
    spec.encodings.y = Some(Encoding::new("cpu").with_title("CPU %"));
    let table = DataTable::new(vec!["cpu".into()], vec![vec![json!(73.5)]]);
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "gauge");
    assert_eq!(opt["series"][0]["data"][0]["value"], 73.5);
    assert_eq!(opt["series"][0]["data"][0]["name"], "CPU %");
}

#[test]
fn option_candlestick_ohlc_order() {
    let mut spec = ChartSpec::new(Mark::Candlestick);
    spec.encodings.x = Some(Encoding::new("date"));
    let table = DataTable::new(
        vec![
            "date".into(),
            "open".into(),
            "high".into(),
            "low".into(),
            "close".into(),
        ],
        vec![vec![
            json!("2026-01-02"),
            json!(100),
            json!(115),
            json!(95),
            json!(110),
        ]],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "candlestick");
    // ECharts expects [open, close, low, high]
    assert_eq!(opt["series"][0]["data"][0], json!([100, 110, 95, 115]));
}

#[test]
fn option_scatter3d_categorical_and_continuous() {
    let mut spec = ChartSpec::new(Mark::Scatter3d);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.z = Some(Encoding::new("z"));
    spec.encodings.color = Some(Encoding::new("grp"));
    let table = DataTable::new(
        vec!["x".into(), "y".into(), "z".into(), "grp".into()],
        vec![
            vec![json!(1), json!(2), json!(3), json!("A")],
            vec![json!(4), json!(5), json!(6), json!("B")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert!(opt["grid3D"].is_object());
    assert!(opt["xAxis3D"].is_object());
    assert!(opt["yAxis3D"].is_object());
    assert!(opt["zAxis3D"].is_object());
    assert_eq!(opt["series"][0]["type"], "scatter3D");
    assert_eq!(opt["series"].as_array().unwrap().len(), 2);

    // Continuous color
    let table_num = DataTable::new(
        vec!["x".into(), "y".into(), "z".into(), "grp".into()],
        vec![
            vec![json!(1), json!(2), json!(3), json!(10.0)],
            vec![json!(4), json!(5), json!(6), json!(50.0)],
        ],
    );
    let opt_num = to_echarts_option(&spec, &table_num);
    assert_eq!(opt_num["visualMap"]["dimension"], 3);
}

#[test]
fn option_bar_race_uses_realtime_sort() {
    let mut spec = ChartSpec::new(Mark::BarRace);
    spec.encodings.x = Some(Encoding::new("score"));
    spec.encodings.y = Some(Encoding::new("team"));
    let table = DataTable::new(
        vec!["team".into(), "score".into()],
        vec![
            vec![json!("Alpha"), json!(42)],
            vec![json!("Beta"), json!(99)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["series"][0]["type"], "bar");
    assert_eq!(opt["series"][0]["realtimeSort"], true);
    assert_eq!(opt["yAxis"]["inverse"], true);
    assert_eq!(opt["xAxis"]["max"], "dataMax");
    assert_eq!(opt["yAxis"]["data"], json!(["Beta", "Alpha"]));
}

#[test]
fn option_bar_race_accepts_x_category_and_y_value() {
    let mut spec = ChartSpec::new(Mark::BarRace);
    spec.encodings.x = Some(Encoding::new("country"));
    spec.encodings.y = Some(Encoding::new("gdp_tn"));
    spec.encodings.color = Some(Encoding::new("region"));
    spec.encodings.time = Some(Encoding::new("year"));
    let table = DataTable::new(
        vec![
            "year".into(),
            "country".into(),
            "region".into(),
            "gdp_tn".into(),
        ],
        vec![
            vec![
                json!(1980),
                json!("Japan"),
                json!("East Asia"),
                json!(1.127),
            ],
            vec![
                json!(1980),
                json!("United States"),
                json!("North America"),
                json!(2.857_f64 + 1e-12),
            ],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(
        opt["baseOption"]["yAxis"]["data"],
        json!(["United States", "Japan"])
    );
    assert_eq!(opt["baseOption"]["xAxis"]["type"], "value");
    assert_eq!(opt["baseOption"]["xAxis"]["name"], "gdp_tn");
    assert_eq!(opt["baseOption"]["yAxis"]["name"], "country");
    assert_eq!(
        opt["options"][0]["series"][0]["data"][0]["value"],
        json!(2.857)
    );
    assert_eq!(
        opt["options"][0]["series"][0]["data"][1]["value"],
        json!(1.127)
    );
}

#[test]
fn option_time_channel_builds_timeline_and_frames() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.title = Some("Yearly Revenue".into());
    spec.encodings.x = Some(Encoding::new("product"));
    spec.encodings.y = Some(Encoding::new("rev"));
    spec.encodings.time = Some(Encoding::new("year"));
    let table = DataTable::new(
        vec!["year".into(), "product".into(), "rev".into()],
        vec![
            vec![json!(2024), json!("A"), json!(10)],
            vec![json!(2024), json!("B"), json!(20)],
            vec![json!(2025), json!("A"), json!(30)],
            vec![json!(2025), json!("B"), json!(15)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["baseOption"]["timeline"]["autoPlay"], true);
    assert_eq!(
        opt["baseOption"]["timeline"]["controlStyle"]["showPlayBtn"],
        true
    );
    assert_eq!(
        opt["baseOption"]["timeline"]["data"],
        json!(["2024", "2025"])
    );
    assert_eq!(opt["options"].as_array().unwrap().len(), 2);
    assert_eq!(opt["options"][0]["series"][0]["data"], json!([10, 20]));
    assert_eq!(opt["options"][1]["series"][0]["data"], json!([30, 15]));
}

#[test]
fn option_time_channel_with_bar_race_and_desc_sort() {
    let mut spec = ChartSpec::new(Mark::BarRace);
    spec.encodings.x = Some(Encoding::new("val"));
    spec.encodings.y = Some(Encoding::new("name"));
    spec.encodings.time = Some(Encoding::new("year").with_sort(SortOrder::Desc));
    let table = DataTable::new(
        vec!["year".into(), "name".into(), "val".into()],
        vec![
            vec![json!(2020), json!("X"), json!(10)],
            vec![json!(2021), json!("X"), json!(25)],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(
        opt["baseOption"]["timeline"]["data"],
        json!(["2021", "2020"])
    );
    assert_eq!(opt["options"][0]["series"][0]["realtimeSort"], true);
    assert!(opt["options"][0]["yAxis"].is_object());
}

#[test]
fn option_faceted_grid_layout() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.title = Some("Faceted".into());
    spec.encodings.x = Some(Encoding::new("m"));
    spec.encodings.y = Some(Encoding::new("v"));
    spec.encodings.facet_col = Some(Encoding::new("region"));
    let table = DataTable::new(
        vec!["m".into(), "v".into(), "region".into()],
        vec![
            vec![json!("Q1"), json!(10), json!("East")],
            vec![json!("Q2"), json!(20), json!("East")],
            vec![json!("Q1"), json!(15), json!("West")],
            vec![json!("Q2"), json!(25), json!("West")],
        ],
    );
    let opt = to_echarts_option(&spec, &table);
    assert_eq!(opt["grid"].as_array().unwrap().len(), 2);
    assert_eq!(opt["xAxis"].as_array().unwrap().len(), 2);
    assert_eq!(opt["yAxis"].as_array().unwrap().len(), 2);
    assert_eq!(opt["series"].as_array().unwrap().len(), 2);
    assert_eq!(opt["series"][1]["xAxisIndex"], 1);
}

#[test]
fn option_handles_empty_table_for_all_marks_without_panic() {
    let empty = DataTable::default();
    let marks = [
        Mark::Bar,
        Mark::Line,
        Mark::Area,
        Mark::Scatter,
        Mark::Bubble,
        Mark::Pie,
        Mark::Donut,
        Mark::Heatmap,
        Mark::Histogram,
        Mark::Boxplot,
        Mark::Treemap,
        Mark::Sankey,
        Mark::Radar,
        Mark::Funnel,
        Mark::Gauge,
        Mark::Candlestick,
        Mark::Scatter3d,
        Mark::BarRace,
    ];
    for mark in marks {
        let spec = ChartSpec::new(mark);
        let opt = to_echarts_option(&spec, &empty);
        assert!(opt.is_object(), "mark {mark:?} should return JSON object");
        assert!(opt["series"].is_array(), "mark {mark:?} should have series");
    }
}

// ===========================================================================
// 4. HTML rendering, asset inlining, script-injection escaping, dashboards
// ===========================================================================

#[test]
fn vendored_assets_are_non_empty_and_pinned() {
    assert_eq!(ECHARTS_VERSION, "6.1.0");
    assert_eq!(ECHARTS_GL_VERSION, "2.1.0");
    assert!(ECHARTS_JS.len() > 500_000);
    assert!(ECHARTS_GL_JS.len() > 200_000);
    assert!(ECHARTS_JS.contains("echarts"));
}

#[test]
fn html_single_chart_inlines_echarts_and_valid_json() {
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.title = Some("Quarterly Sales".into());
    spec.encodings.x = Some(Encoding::new("category"));
    spec.encodings.y = Some(Encoding::new("sales"));
    let html = render_html(&spec, &sample_xy_table());

    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains(ECHARTS_JS));
    assert!(!html.contains(ECHARTS_GL_JS));
    assert!(html.contains("prefers-color-scheme: dark"));

    let embedded = extract_embedded_option(&html);
    assert_eq!(embedded["title"]["text"], "Quarterly Sales");
    assert_eq!(embedded["series"][0]["type"], "bar");
}

#[test]
fn html_scatter3d_inlines_echarts_gl() {
    let mut spec = ChartSpec::new(Mark::Scatter3d);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.z = Some(Encoding::new("z"));
    let table = DataTable::new(
        vec!["x".into(), "y".into(), "z".into()],
        vec![vec![json!(1), json!(2), json!(3)]],
    );
    let html = render_html(&spec, &table);
    assert!(html.contains(ECHARTS_JS));
    assert!(html.contains(ECHARTS_GL_JS));
    let embedded = extract_embedded_option(&html);
    assert_eq!(embedded["series"][0]["type"], "scatter3D");
}

#[test]
fn html_theme_modes() {
    let mut light = ChartSpec::new(Mark::Bar);
    light.theme = Theme::Light;
    let html_l = render_html(&light, &sample_xy_table());
    assert!(html_l.contains("data-theme=\"light\""));
    assert!(!html_l.contains("@media (prefers-color-scheme: dark)"));

    let mut dark = ChartSpec::new(Mark::Bar);
    dark.theme = Theme::Dark;
    let html_d = render_html(&dark, &sample_xy_table());
    assert!(html_d.contains("data-theme=\"dark\""));
    assert!(html_d.contains("--bg: #0b1120;"));
}

#[test]
fn html_prevents_script_injection_in_data_and_title() {
    let payload = "</script><script>alert('xss')</script><!-- & \u{2028}\u{2029}";
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.title = Some(payload.into());
    spec.encodings.x = Some(Encoding::new("cat"));
    spec.encodings.y = Some(Encoding::new("val"));
    let table = DataTable::new(
        vec!["cat".into(), "val".into()],
        vec![vec![json!(payload), json!(42)]],
    );

    let html = render_html(&spec, &table);
    // Exactly 2 <script> blocks: ECharts bundle + init block; payload must NOT add </script>
    assert_eq!(html.matches("</script>").count(), 2);
    assert!(!html.contains("<script>alert('xss')</script>"));
    assert!(html.contains("\\u003c/script\\u003e"));
    assert!(html.contains("&lt;/script&gt;"));

    // Embedded JSON must still parse back to the exact original payload string!
    let embedded = extract_embedded_option(&html);
    assert_eq!(embedded["title"]["text"], payload);
    assert_eq!(embedded["xAxis"]["data"][0], payload);
}

#[test]
fn safe_script_json_and_escape_html_unit() {
    let s = to_safe_script_json(&json!("</script>&>\u{2028}\u{2029}"));
    assert!(!s.contains('<'));
    assert!(!s.contains('>'));
    assert!(!s.contains('&'));
    assert!(!s.contains('\u{2028}'));
    assert!(!s.contains('\u{2029}'));
    let parsed: String = serde_json::from_str(&s).unwrap();
    assert_eq!(parsed, "</script>&>\u{2028}\u{2029}");

    assert_eq!(
        escape_html("<a href=\"x\">'&'</a>"),
        "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
    );
}

#[test]
fn html_dashboard_renders_multiple_charts_and_escapes_title() {
    let mut c1 = ChartSpec::new(Mark::Bar);
    c1.title = Some("Chart 1".into());
    c1.encodings.x = Some(Encoding::new("category"));
    c1.encodings.y = Some(Encoding::new("sales"));

    let mut c2 = ChartSpec::new(Mark::Scatter3d);
    c2.title = Some("Chart 2 3D".into());
    c2.encodings.x = Some(Encoding::new("x"));
    c2.encodings.y = Some(Encoding::new("y"));
    c2.encodings.z = Some(Encoding::new("z"));
    let t2 = DataTable::new(
        vec!["x".into(), "y".into(), "z".into()],
        vec![vec![json!(1), json!(2), json!(3)]],
    );

    let html = render_dashboard_html(
        "Ops <Dashboard> & KPIs",
        &[(c1, sample_xy_table()), (c2, t2)],
    );
    assert!(html.contains("Ops &lt;Dashboard&gt; &amp; KPIs"));
    assert!(html.contains("id=\"kalq-chart-0\""));
    assert!(html.contains("id=\"kalq-chart-1\""));
    assert!(html.contains(ECHARTS_JS));
    assert!(html.contains(ECHARTS_GL_JS));
    // 3 script tags: echarts, echarts-gl, dashboard init
    assert_eq!(html.matches("</script>").count(), 3);
}
