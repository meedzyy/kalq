//! Reproduction tests for two chart-ordering defects found in review.
//! Each test asserts the EXPECTED behaviour from the review's example.
use kalq_viz::echarts::to_echarts_option;
use kalq_viz::{ChartSpec, DataTable, Encoding, Mark, SortOrder};
use serde_json::{json, Value};

fn table(columns: &[&str], rows: Value) -> DataTable {
    DataTable::new(
        columns.iter().map(|c| c.to_string()).collect(),
        serde_json::from_value(rows).unwrap(),
    )
}

// ---------------------------------------------------------------- P2-1
fn timeline_spec(mark: Mark) -> ChartSpec {
    let mut s = ChartSpec::new(mark);
    s.encodings.time = Some(Encoding::new("t"));
    s.encodings.color = Some(Encoding::new("group"));
    s
}

fn frame_series_names(opt: &Value, frame: usize) -> Vec<String> {
    opt["options"][frame]["series"]
        .as_array()
        .unwrap_or(&vec![])
        .iter()
        .filter_map(|s| s["name"].as_str().map(String::from))
        .collect()
}

#[test]
fn p2_1_mixed_categorical_color_is_pinned_across_frames() {
    let mut spec = timeline_spec(Mark::Scatter);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    let data = table(
        &["x", "y", "group", "t"],
        json!([[1, 10, 7, "2020"], [2, 20, "Other", "2021"]]),
    );
    let opt = to_echarts_option(&spec, &data);
    // Expected: frame 2020 is categorical (named series "7"), not a continuous visualMap.
    assert_eq!(
        frame_series_names(&opt, 0),
        vec!["7".to_string()],
        "frame 2020 should compile group=7 as a named categorical series; option={opt}"
    );
    assert!(
        opt["visualMap"].is_null() || opt["baseOption"]["visualMap"].is_null(),
        "no continuous visualMap expected for a mixed categorical column; option={opt}"
    );
}

#[test]
fn p2_1_sparse_groups_keep_distinct_palette_slots_across_frames() {
    let mut spec = timeline_spec(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    let data = table(
        &["x", "y", "group", "t"],
        json!([[1, 10, "Alpha", "2020"], [1, 20, "Beta", "2021"]]),
    );
    let opt = to_echarts_option(&spec, &data);
    // Effective colour = explicit itemStyle.color, else palette[series index].
    let palette = opt["baseOption"]["color"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let color = |frame: usize| {
        let s = &opt["options"][frame]["series"][0];
        s["itemStyle"]["color"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| palette[0].as_str().unwrap().to_string())
    };
    assert_ne!(
        color(0),
        color(1),
        "Alpha (2020) and Beta (2021) must not share a palette colour; series0={} series1={}",
        opt["options"][0]["series"][0],
        opt["options"][1]["series"][0]
    );
}

// Tests removed: triage showed the reviewed chart cannot be built
// (a Bar always renders x as the category axis, so an aggregated x is not a
// horizontal bar).

// ---------------------------------------------------------------- P2-3
fn heatmap_axes(x_sort: Option<SortOrder>, y_sort: Option<SortOrder>) -> (Value, Value) {
    let mut spec = ChartSpec::new(Mark::Heatmap);
    let mut x = Encoding::new("x");
    x.sort = x_sort;
    let mut y = Encoding::new("y");
    y.sort = y_sort;
    spec.encodings.x = Some(x);
    spec.encodings.y = Some(y);
    spec.encodings.color = Some(Encoding::new("v"));
    let data = table(
        &["x", "y", "v"],
        json!([["A", "Y2", 1], ["B", "Y1", 2], ["B", "Y2", 3]]),
    );
    let opt = to_echarts_option(&spec, &data);
    (opt["xAxis"]["data"].clone(), opt["yAxis"]["data"].clone())
}

#[test]
fn p2_3_sparse_heatmap_honours_explicit_y_sort_asc() {
    let (xs, ys) = heatmap_axes(Some(SortOrder::Asc), Some(SortOrder::Asc));
    assert_eq!(xs, json!(["A", "B"]));
    assert_eq!(ys, json!(["Y1", "Y2"]), "yAxis.data must honour y.sort=Asc");
}

#[test]
fn p2_3_sparse_heatmap_honours_explicit_y_sort_desc() {
    let mut spec = ChartSpec::new(Mark::Heatmap);
    spec.encodings.x = Some(Encoding::new("x").with_sort(SortOrder::Asc));
    spec.encodings.y = Some(Encoding::new("y").with_sort(SortOrder::Desc));
    spec.encodings.color = Some(Encoding::new("v"));
    let data = table(
        &["x", "y", "v"],
        json!([["A", "Y1", 1], ["B", "Y2", 2], ["B", "Y1", 3]]),
    );
    let opt = to_echarts_option(&spec, &data);
    assert_eq!(
        opt["yAxis"]["data"],
        json!(["Y2", "Y1"]),
        "y.sort=Desc; {opt}"
    );
}
