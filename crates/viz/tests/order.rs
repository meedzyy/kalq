use kalq_viz::{to_echarts_option, ChartSpec, DataTable, Encoding, Mark, SortOrder};
use serde_json::{json, Value};

fn chart(mark: Mark) -> ChartSpec {
    let mut spec = ChartSpec::new(mark);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    spec.encodings.color = Some(Encoding::new("group"));
    spec
}

fn table(columns: &[&str], rows: Value) -> DataTable {
    DataTable::new(
        columns.iter().map(|s| (*s).into()).collect(),
        serde_json::from_value(rows).unwrap(),
    )
}

fn same_options(spec: &ChartSpec, data: &DataTable, permutation: &[usize]) -> Value {
    let permuted = DataTable::new(
        data.columns.clone(),
        permutation.iter().map(|&i| data.rows[i].clone()).collect(),
    );
    let original = to_echarts_option(spec, data);
    let alternative = to_echarts_option(spec, &permuted);
    assert!(
        serde_json::to_vec(&original).unwrap() == serde_json::to_vec(&alternative).unwrap(),
        "{:?}: options differ. Legends: {} vs {}",
        spec.mark,
        original["legend"],
        alternative["legend"]
    );
    original
}

fn tied_rows() -> DataTable {
    table(
        &["x", "y", "group", "facet", "shape"],
        json!([
            [2020, 5, "West", "Urban", "square"],
            [2020, 7, "East", "Rural", "round"],
            [2021, 3, "East", "Urban", "square"],
            [2021, 1, "West", "Rural", "round"],
            [2021, 9, "Central", "Urban", "round"]
        ]),
    )
}

#[test]
fn line_starts_sparse_series_at_their_first_year() {
    let option = same_options(&chart(Mark::Line), &tied_rows(), &[1, 0, 4, 3, 2]);
    assert_eq!(option["legend"]["data"], json!(["East", "West", "Central"]));
    assert_eq!(option["series"][0]["data"], json!([7, 3]));
    assert_eq!(option["series"][2]["data"], json!([null, 9]));
}

#[test]
fn scatter_keeps_colour_shape_and_points_together() {
    let mut spec = chart(Mark::Scatter);
    spec.encodings.shape = Some(Encoding::new("shape"));
    same_options(&spec, &tied_rows(), &[1, 0, 4, 3, 2]);
}

#[test]
fn stacked_bars_keep_values_with_their_series() {
    let mut spec = chart(Mark::Bar);
    spec.style.stack = Some(true);
    let option = same_options(&spec, &tied_rows(), &[1, 0, 4, 3, 2]);
    assert_eq!(option["legend"]["data"], json!(["East", "West", "Central"]));
    assert_eq!(option["series"][1]["data"], json!([5, 1]));
}

#[test]
fn categorical_x_breaks_ties_within_categories() {
    let mut data = tied_rows();
    for row in &mut data.rows {
        row[0] = if row[0] == 2020 {
            json!("b")
        } else {
            json!("a")
        };
    }
    let option = same_options(&chart(Mark::Bar), &data, &[1, 0, 4, 3, 2]);
    assert_eq!(option["xAxis"]["data"], json!(["b", "a"]));
    assert_eq!(option["legend"]["data"], json!(["East", "West", "Central"]));
}

#[test]
fn faceted_bars_break_ties_before_splitting() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.facet_col = Some(Encoding::new("facet"));
    same_options(&spec, &tied_rows(), &[1, 0, 4, 3, 2]);
}

#[test]
fn heatmap_orders_categories_before_cell_values() {
    let data = table(
        &["x", "y", "group"],
        json!([[1, "b", 1], [1, "a", 8], [2, "a", 2], [2, "b", 7]]),
    );
    let option = same_options(&chart(Mark::Heatmap), &data, &[1, 0, 3, 2]);
    assert_eq!(option["yAxis"]["data"], json!(["a", "b"]));
    assert_eq!(
        option["series"][0]["data"],
        json!([[0, 0, 8], [0, 1, 1], [1, 0, 2], [1, 1, 7]])
    );
}

#[test]
fn choropleth_breaks_ties_by_geography() {
    let mut spec = chart(Mark::Choropleth);
    spec.encodings.geo = Some(Encoding::new("country"));
    let data = table(
        &["country", "group"],
        json!([["Germany", 2], ["France", 2]]),
    );
    same_options(&spec, &data, &[1, 0]);
}

#[test]
fn explicit_colour_sort_infers_text_and_puts_null_last() {
    let mut spec = chart(Mark::Scatter);
    spec.encodings.color = Some(Encoding::new("group").with_sort(SortOrder::Asc));
    let data = table(
        &["x", "y", "group"],
        json!([
            [1, 2, "inf"],
            [1, 3, "NaN"],
            [1, 4, "2"],
            [1, 5, null],
            [1, 6, "10"]
        ]),
    );
    let option = same_options(&spec, &data, &[4, 3, 2, 1, 0]);
    assert_eq!(
        option["legend"]["data"],
        json!(["10", "2", "NaN", "inf", "null"])
    );
}

#[test]
fn explicit_axis_and_colour_sorts_apply_independently() {
    let mut spec = chart(Mark::Line);
    spec.encodings.x = Some(Encoding::new("x").with_sort(SortOrder::Desc));
    spec.encodings.color = Some(Encoding::new("group").with_sort(SortOrder::Asc));
    let option = same_options(&spec, &tied_rows(), &[1, 0, 4, 3, 2]);
    assert_eq!(option["legend"]["data"], json!(["Central", "East", "West"]));
    assert_eq!(option["xAxis"]["data"], json!(["2021", "2020"]));
}

#[test]
fn colour_data_sort_retains_incoming_group_order() {
    let spec = serde_json::from_value(json!({
        "mark": "scatter",
        "encodings": {
            "x": {"field": "x"}, "y": {"field": "y"},
            "color": {"field": "group", "sort": "data"}
        }
    }))
    .unwrap();
    let option = same_options(&spec, &tied_rows(), &[0, 1, 4, 3, 2]);
    assert_eq!(option["legend"]["data"], json!(["West", "East", "Central"]));
}

#[test]
fn saved_gdp_ranking_preserves_distinct_ranks_and_breaks_equal_ranks() {
    let spec = parse_saved_ranking();
    let mut data = table(
        &["country", "gdp_tn", "region"],
        json!([
            ["Zinnia", 9, "West"],
            ["Maple", 7, "West"],
            ["Birch", 7, "East"],
            ["Ash", 3, "South"],
            ["Elm", 1, "East"]
        ]),
    );
    let option = same_options(&spec, &data, &[0, 2, 1, 3, 4]);
    assert_ranking(
        &option,
        &["Zinnia", "Birch", "Maple", "Ash", "Elm"],
        &[
            (9, "West"),
            (7, "East"),
            (7, "West"),
            (3, "South"),
            (1, "East"),
        ],
    );

    data.rows[2][1] = json!(6);
    let option = to_echarts_option(&spec, &data);
    assert_ranking(
        &option,
        &["Zinnia", "Maple", "Birch", "Ash", "Elm"],
        &[
            (9, "West"),
            (7, "West"),
            (6, "East"),
            (3, "South"),
            (1, "East"),
        ],
    );

    for row in &mut data.rows {
        row[1] = json!(0);
    }
    let option = same_options(&spec, &data, &[4, 3, 2, 1, 0]);
    assert_ranking(
        &option,
        &["Ash", "Birch", "Elm", "Maple", "Zinnia"],
        &[
            (0, "South"),
            (0, "East"),
            (0, "East"),
            (0, "West"),
            (0, "West"),
        ],
    );
}

fn parse_saved_ranking() -> ChartSpec {
    serde_json::from_str(include_str!(
        "../../../example-projects/world-economy/kalq-project/charts/gdp_ranking.yaml"
    ))
    .unwrap()
}

fn assert_ranking(option: &Value, countries: &[&str], expected: &[(i64, &str)]) {
    assert_eq!(option["xAxis"]["data"], json!(countries));
    let series = option["series"].as_array().unwrap();
    for (i, &(value, region)) in expected.iter().enumerate() {
        let present: Vec<_> = series
            .iter()
            .filter(|s| !s["data"][i].is_null())
            .map(|s| (s["data"][i].as_i64().unwrap(), s["name"].as_str().unwrap()))
            .collect();
        assert_eq!(present, [(value, region)], "{}", countries[i]);
    }
}

#[test]
fn forced_categorical_colour_sorts_numbers_without_losing_precision() {
    let mut spec = chart(Mark::Scatter);
    spec.color_scale.kind = kalq_viz::spec::ColorScaleType::Categorical;
    spec.encodings.color = Some(Encoding::new("group").with_sort(SortOrder::Desc));
    let data = table(
        &["x", "y", "group"],
        json!([
            [1, 2, 2],
            [1, 3, 10],
            [1, 4, 9007199254740992_u64],
            [1, 5, 9007199254740993_u64],
            [1, 6, null]
        ]),
    );
    let option = same_options(&spec, &data, &[4, 3, 2, 1, 0]);
    assert_eq!(
        option["legend"]["data"],
        json!(["9007199254740993", "9007199254740992", "10", "2", "null"])
    );
}

#[test]
fn remaining_grouped_marks_use_the_same_tie_order() {
    let mut data = tied_rows();
    data.columns.extend(["z".into(), "time".into()]);
    for row in &mut data.rows {
        row.extend([json!(10), json!(2022)]);
    }
    for mark in [
        Mark::Radar,
        Mark::Scatter3d,
        Mark::Bar3d,
        Mark::Parallel,
        Mark::ScatterMatrix,
        Mark::Ridgeline,
        Mark::Globe,
        Mark::Line3d,
    ] {
        let mut spec = chart(mark);
        spec.encodings.z = Some(Encoding::new("z"));
        if mark == Mark::Line3d {
            spec.encodings.time = Some(Encoding::new("time"));
        }
        if mark == Mark::Radar {
            spec.encodings.tooltip = vec![Encoding::new("z")];
        }
        same_options(&spec, &data, &[1, 0, 4, 3, 2]);
    }
}

#[test]
fn timeline_bar_race_breaks_equal_scores_within_each_frame() {
    let spec = serde_json::from_value(json!({
        "mark": "bar_race",
        "encodings": {
            "x": {"field":"value"}, "y": {"field":"country"}, "color": {"field":"group"},
            "time": {"field":"year", "sort":"desc"}
        }
    }))
    .unwrap();
    let data = table(
        &["year", "country", "value", "group"],
        json!([
            [2022, "B", 6, "East"],
            [2022, "A", 6, "West"],
            [2023, "B", 8, "East"],
            [2023, "A", 8, "West"]
        ]),
    );
    let option = same_options(&spec, &data, &[1, 0, 3, 2]);
    assert_eq!(
        option["baseOption"]["timeline"]["data"],
        json!(["2023", "2022"])
    );
    assert_eq!(option["options"][0]["yAxis"]["data"], json!(["A", "B"]));
}

#[test]
fn first_x_that_contains_each_group_preserves_separated_first_appearances() {
    let data = table(
        &["x", "y", "group"],
        json!([[2020, 1, "West"], [2021, 2, "East"], [2021, 3, "West"]]),
    );
    let option = same_options(&chart(Mark::Line), &data, &[0, 2, 1]);
    assert_eq!(option["legend"]["data"], json!(["West", "East"]));
}

#[test]
fn unordered_treemap_leaf_rows_have_no_axis_rank() {
    let mut spec = chart(Mark::Treemap);
    spec.encodings.color = None;
    let data = table(&["x", "y"], json!([["Z", 9], ["A", 6], ["M", 1]]));
    let option = same_options(&spec, &data, &[2, 1, 0]);
    assert_eq!(option["series"][0]["data"].as_array().unwrap().len(), 3);
}

#[test]
fn line_and_area_dates_are_positions_but_named_categories_keep_their_runs() {
    let dates = table(
        &["x", "y", "group"],
        json!([
            ["2025-12-04T02:30:00", 9, "West"],
            ["2024-10-02T02:30:00", 5, "West"],
            ["2025-01-15T02:30:00", 1, "West"]
        ]),
    );
    let named = table(
        &["x", "y", "group"],
        json!([["Late", 9, "West"], ["Early", 1, "West"]]),
    );
    for mark in [Mark::Line, Mark::Area] {
        let spec = chart(mark);
        let option = same_options(&spec, &dates, &[2, 0, 1]);
        assert_eq!(option["series"][0]["data"], json!([5, 1, 9]));
        assert_eq!(
            to_echarts_option(&spec, &named)["xAxis"]["data"],
            json!(["Late", "Early"])
        );
    }
}

#[test]
fn leading_nulls_preserve_rank_and_break_both_kinds_of_ties() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.color = None;
    let data = table(
        &["x", "y"],
        json!([
            ["Shade", null],
            ["Ghost", null],
            ["Zinnia", 9],
            ["Birch", 7],
            ["Maple", 7]
        ]),
    );
    let o = same_options(&spec, &data, &[1, 0, 2, 4, 3]);
    assert_eq!(
        o["xAxis"]["data"],
        json!(["Ghost", "Shade", "Zinnia", "Birch", "Maple"])
    );
    assert_eq!(o["series"][0]["data"], json!([null, null, 9, 7, 7]));
}

#[test]
fn timeline_data_order_survives_a_sorted_measure() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.color = None;
    spec.encodings.time = Some(Encoding::new("phase").with_sort(SortOrder::Data));
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Desc);
    let data = table(
        &["x", "y", "phase"],
        json!([["A", 1, "Init"], ["A", 10, "Done"]]),
    );
    let o = to_echarts_option(&spec, &data);
    assert_eq!(o["baseOption"]["timeline"]["data"], json!(["Init", "Done"]));
    assert_eq!(o["options"][0]["series"][0]["data"], json!([1]));
}

#[test]
fn ridge_group_data_order_survives_sorted_positions() {
    let mut spec = chart(Mark::Ridgeline);
    spec.encodings.color = None;
    spec.encodings.x.as_mut().unwrap().sort = Some(SortOrder::Asc);
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Data);
    let data = table(
        &["x", "y", "count"],
        json!([[2, "West", 2], [1, "East", 1], [3, "West", 3]]),
    );
    let o = to_echarts_option(&spec, &data);
    assert_eq!(o["series"][0]["name"], "West");
    assert_eq!(o["series"][1]["name"], "East");
}

#[test]
fn calendar_period_positions_sort_only_for_uniform_period_labels() {
    for mark in [Mark::Line, Mark::Area] {
        let mut spec = chart(mark);
        spec.encodings.color = None;
        for labels in [
            ["2024-03", "2024-01", "2024-02"],
            ["2024-Q3", "2024-Q1", "2024-Q2"],
            ["2025", "2023", "2024"],
        ] {
            let data = table(
                &["x", "y"],
                json!([[labels[0], 3], [labels[1], 1], [labels[2], 2]]),
            );
            let o = same_options(&spec, &data, &[1, 2, 0]);
            assert_eq!(o["series"][0]["data"], json!([1, 2, 3]));
            let mut author = spec.clone();
            author.encodings.x.as_mut().unwrap().sort = Some(SortOrder::Data);
            assert_eq!(
                to_echarts_option(&author, &data)["xAxis"]["data"],
                json!(labels)
            );
        }
        for label in ["2024-13", "2024-Q5", "2024-01", "2025"] {
            let mixed = table(&["x", "y"], json!([[label, 1], ["2023-Q1", 2]]));
            assert_eq!(
                to_echarts_option(&spec, &mixed)["xAxis"]["data"],
                json!([label, "2023-Q1"])
            );
        }
    }
}

#[test]
fn categorical_line3d_axes_are_independent_of_path_order() {
    let mut spec = chart(Mark::Line3d);
    spec.encodings.color = None;
    spec.encodings.z = Some(Encoding::new("z"));
    let data = table(&["x", "y", "z"], json!([["B", "Q1", 2], ["A", "Q2", 1]]));
    let o = same_options(&spec, &data, &[1, 0]);
    assert_eq!(o["yAxis3D"]["data"], json!(["Q1", "Q2"]));
    assert_eq!(
        o["series"][0]["data"],
        json!([["A", "Q2", 1], ["B", "Q1", 2]])
    );
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Data);
    assert_eq!(
        to_echarts_option(&spec, &data)["yAxis3D"]["data"],
        json!(["Q1", "Q2"])
    );
    spec.encodings.y.as_mut().unwrap().sort = Some(SortOrder::Desc);
    assert_eq!(
        to_echarts_option(&spec, &data)["yAxis3D"]["data"],
        json!(["Q2", "Q1"])
    );
}

#[test]
fn numeric_surface_grid_is_independent_of_input_sequence() {
    let mut spec = chart(Mark::Surface3d);
    spec.encodings.color = None;
    spec.encodings.z = Some(Encoding::new("z"));
    let data = table(
        &["x", "y", "z"],
        json!([[1, 2, 3], [0, 1, 7], [0, 2, 5], [1, 1, 8]]),
    );
    let o = same_options(&spec, &data, &[3, 2, 1, 0]);
    assert_eq!(o["yAxis3D"]["type"], "value");
    assert_eq!(o["series"][0]["dataShape"], json!([2, 2]));
}

#[test]
fn scatter_retains_duplicates_and_honours_unicode_shape_sort() {
    let mut spec = chart(Mark::Scatter);
    spec.encodings.color = None;
    spec.encodings.shape = Some(Encoding::new("shape").with_sort(SortOrder::Desc));
    let data = table(
        &["x", "y", "shape"],
        json!([[1, 2, "Å"], [1, 2, "Å"], [1, 3, "A"], [1, 4, "星"]]),
    );
    let o = same_options(&spec, &data, &[3, 1, 2, 0]);
    assert_eq!(o["legend"]["data"], json!(["星", "Å", "A"]));
    let points = o["series"][1]["data"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0], points[1]);
    let mut tiny = data;
    tiny.rows.truncate(1);
    assert_eq!(
        to_echarts_option(&spec, &tiny)["series"][0]["data"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    tiny.rows.clear();
    assert_eq!(to_echarts_option(&spec, &tiny)["series"], json!([]));
}

#[test]
fn uncoloured_facets_keep_correct_panel_values() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.color = None;
    spec.encodings.facet_col = Some(Encoding::new("facet"));
    let data = table(
        &["x", "y", "facet"],
        json!([
            [1, 4, "West"],
            [1, 7, "East"],
            [2, 6, "West"],
            [2, 8, "East"]
        ]),
    );
    let o = same_options(&spec, &data, &[1, 0, 3, 2]);
    assert_eq!(o["series"][0]["data"], json!([7, 8]));
    assert_eq!(o["series"][1]["data"], json!([4, 6]));
}

#[test]
fn negative_integer_group_keys_retain_low_bits() {
    let mut spec = chart(Mark::Scatter);
    spec.color_scale.kind = kalq_viz::spec::ColorScaleType::Categorical;
    spec.encodings.color.as_mut().unwrap().sort = Some(SortOrder::Asc);
    let data = table(
        &["x", "y", "group"],
        json!([[1, 1, -9007199254740992_i64], [1, 2, -9007199254740993_i64]]),
    );
    let o = same_options(&spec, &data, &[1, 0]);
    assert_eq!(
        o["legend"]["data"],
        json!(["-9007199254740993", "-9007199254740992"])
    );
}

#[test]
fn sparse_3d_category_axes_sort_each_dimension_independently() {
    let data = table(&["x", "y", "z"], json!([["A", "Q2", 1], ["B", "Q1", 2]]));
    for mark in [Mark::Bar3d, Mark::Scatter3d] {
        let mut spec = chart(mark);
        spec.encodings.color = None;
        spec.encodings.z = Some(Encoding::new("z"));
        let o = same_options(&spec, &data, &[1, 0]);
        assert_eq!(o["xAxis3D"]["data"], json!(["A", "B"]));
        assert_eq!(o["yAxis3D"]["data"], json!(["Q1", "Q2"]));
        assert_eq!(o["zAxis3D"]["type"], "value");
        assert_eq!(
            o["series"][0]["data"],
            json!([["A", "Q2", 1], ["B", "Q1", 2]])
        );
    }
}

#[test]
fn surface_duplicate_coordinates_have_repeatable_means() {
    let mut spec = chart(Mark::Surface3d);
    spec.encodings.color = None;
    spec.encodings.z = Some(Encoding::new("z"));
    let data = table(
        &["x", "y", "z"],
        json!([[1, 1, 1e16], [1, 1, -1e16], [1, 1, 1.0], [1, 2, 2.0]]),
    );
    let o = same_options(&spec, &data, &[2, 0, 1, 3]);
    // round_numbers emits twelve decimal places at this magnitude.
    assert_eq!(o["series"][0]["data"][0][2], json!(0.333_333_333_333));
}

#[test]
fn faceted_continuous_colour_keeps_the_global_shape_legend() {
    let mut spec = chart(Mark::Scatter);
    spec.encodings.shape = Some(Encoding::new("tier").with_sort(SortOrder::Desc));
    spec.encodings.facet_col = Some(Encoding::new("panel"));
    let data = table(
        &["x", "y", "group", "tier", "panel"],
        json!([[1, 2, 10, "B", 1], [1, 3, 20, "A", 2], [1, 4, 30, "C", 2]]),
    );
    let o = same_options(&spec, &data, &[2, 1, 0]);
    assert_eq!(o["legend"]["data"], json!(["C", "B", "A"]));
    let series = o["series"].as_array().unwrap();
    assert_eq!(series.len(), 3);
    for (tier, symbol, colour) in [
        ("C", "circle", 30),
        ("B", "rect", 10),
        ("A", "triangle", 20),
    ] {
        let group = series.iter().find(|s| s["name"] == tier).unwrap();
        assert_eq!(group["symbol"], symbol);
        assert_eq!(group["data"][0]["symbol"], symbol);
        assert_eq!(group["data"][0]["value"][2], colour);
        assert!(group["itemStyle"]["color"].is_null());
    }
}

#[test]
fn numeric_bar_positions_require_data_sort_to_keep_input_rank() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.color = None;
    let data = table(&["x", "y"], json!([[105, 9], [102, 7], [101, 3]]));
    let natural = to_echarts_option(&spec, &data);
    assert_eq!(natural["xAxis"]["data"], json!(["101", "102", "105"]));
    spec.encodings.x.as_mut().unwrap().sort = Some(SortOrder::Data);
    let ranked = to_echarts_option(&spec, &data);
    assert_eq!(ranked["xAxis"]["data"], json!(["105", "102", "101"]));
    assert_eq!(ranked["series"][0]["data"], json!([9, 7, 3]));
}

#[test]
fn unlimited_slices_and_links_resolve_ties_without_moving_the_winner() {
    let data = table(
        &["x", "y", "target"],
        json!([["Z", 9, "T"], ["B", 7, "T"], ["A", 7, "T"]]),
    );
    for mark in [Mark::Pie, Mark::Donut, Mark::Funnel, Mark::Sankey] {
        let mut spec = ChartSpec::new(mark);
        spec.max_marks = Some(0);
        spec.encodings.x = Some(Encoding::new("x"));
        let mut sales = Encoding::new("y");
        sales.sort = Some(SortOrder::Desc);
        if mark == Mark::Sankey {
            spec.encodings.y = Some(Encoding::new("target"));
            spec.encodings.size = Some(sales);
        } else {
            spec.encodings.y = Some(sales);
        }
        let option = same_options(&spec, &data, &[0, 2, 1]);
        let series = &option["series"][0];
        if mark == Mark::Sankey {
            assert_eq!(
                series["links"],
                json!([
                    {"source":"Z","target":"T","value":9},
                    {"source":"A","target":"T","value":7},
                    {"source":"B","target":"T","value":7}
                ])
            );
        } else {
            assert_eq!(
                series["data"],
                json!([
                    {"name":"Z","value":9},{"name":"A","value":7},{"name":"B","value":7}
                ])
            );
        }
    }
}

#[test]
fn direct_pie_without_sort_canonicalizes_labels_and_respects_data_order() {
    let data = table(&["x", "y"], json!([["B", 1], ["A", 2]]));
    let mut spec = ChartSpec::new(Mark::Pie);
    spec.encodings.x = Some(Encoding::new("x"));
    spec.encodings.y = Some(Encoding::new("y"));
    assert_eq!(
        same_options(&spec, &data, &[1, 0])["series"][0]["data"][0]["name"],
        "A"
    );
    spec.encodings.x.as_mut().unwrap().sort = Some(SortOrder::Data);
    assert_eq!(
        to_echarts_option(&spec, &data)["series"][0]["data"][0]["name"],
        "B"
    );
}

#[test]
fn faceted_colour_groups_use_one_shape_key_for_all_panels() {
    let data = table(
        &["x", "y", "group", "tier", "panel"],
        json!([
            [1, 1, "West", "A", "I"],
            [2, 2, "West", "B", "I"],
            [3, 3, "West", "B", "II"]
        ]),
    );
    for mark in [Mark::Scatter, Mark::Bubble] {
        let mut spec = chart(mark);
        spec.encodings.shape = Some(Encoding::new("tier"));
        spec.encodings.facet_col = Some(Encoding::new("panel"));
        let option = same_options(&spec, &data, &[2, 1, 0]);
        let points = &option["series"][0]["data"];
        assert_eq!(points[0]["symbol"], "circle");
        assert_eq!(points[1]["symbol"], "rect");
        assert_eq!(option["series"][1]["data"][0]["symbol"], "rect");
    }
}

#[test]
fn integer_position_sort_still_resolves_ties_and_mixed_numbers() {
    let data = table(
        &["x", "y", "group"],
        json!([
            [9007199254740993_i64, 7, "B"],
            [1, 4, "B"],
            [1, 3, "A"],
            [9007199254740992_i64, 5, "B"],
            [1, 2, "B"]
        ]),
    );
    let spec = chart(Mark::Scatter);
    let option = same_options(&spec, &data, &[3, 2, 1, 4, 0]);
    assert_eq!(option["legend"]["data"], json!(["A", "B"]));
    assert_eq!(
        option["series"][1]["data"],
        json!([
            [1, 2],
            [1, 4],
            [9007199254740992_i64, 5],
            [9007199254740993_i64, 7]
        ])
    );
    let mixed = table(
        &["x", "y", "group"],
        json!([[4, 2, "A"], [1.5, 3, "A"], [1, 4, "A"]]),
    );
    let option = same_options(&spec, &mixed, &[2, 1, 0]);
    assert_eq!(
        option["series"][0]["data"],
        json!([[1, 4], [1.5, 3], [4, 2]])
    );
}

#[test]
fn singleton_facets_keep_all_colour_groups_and_their_palette_slots() {
    let data = table(
        &["x", "y", "group", "panel"],
        json!([[1, 10, "Alpha", "P1"], [2, 20, "Beta", "P2"]]),
    );
    for mark in [
        Mark::Scatter,
        Mark::Bubble,
        Mark::Bar,
        Mark::Line,
        Mark::Area,
    ] {
        let mut spec = chart(mark);
        spec.encodings.facet_col = Some(Encoding::new("panel"));
        let option = same_options(&spec, &data, &[1, 0]);
        assert_eq!(
            option["legend"]["data"],
            json!(["Alpha", "Beta"]),
            "{mark:?}"
        );
        for (i, series) in option["series"].as_array().unwrap().iter().enumerate() {
            assert_eq!(series["name"], option["legend"]["data"][i]);
            assert_eq!(series["itemStyle"]["color"], option["color"][i]);
        }
    }
}

#[test]
fn sparse_colour_legend_uses_global_sort_even_when_one_panel_has_a_legend() {
    let data = table(
        &["x", "y", "group", "panel"],
        json!([
            [1, 10, "Alpha", "P1"],
            [2, 20, "Beta", "P1"],
            [3, 30, "Gamma", "P2"]
        ]),
    );
    for mark in [Mark::Scatter, Mark::Bubble] {
        let mut spec = chart(mark);
        spec.encodings.facet_row = Some(Encoding::new("panel"));
        let option = same_options(&spec, &data, &[2, 1, 0]);
        assert_eq!(option["legend"]["data"], json!(["Alpha", "Beta", "Gamma"]));
        spec.encodings.color = Some(Encoding::new("group").with_sort(SortOrder::Desc));
        let desc = same_options(&spec, &data, &[1, 2, 0]);
        assert_eq!(desc["legend"]["data"], json!(["Gamma", "Beta", "Alpha"]));
        let gamma = &desc["series"][2];
        assert_eq!(gamma["name"], "Gamma");
        assert_eq!(gamma["itemStyle"]["color"], desc["color"][0]);
    }
}

#[test]
fn sparse_colour_series_symbols_do_not_depend_on_neighbouring_groups() {
    let data = table(
        &["x", "y", "group", "tier", "panel"],
        json!([
            [1, 10, "Beta", "B", "P1"],
            [2, 20, "Alpha", "A", "P2"],
            [3, 30, "Beta", "B", "P2"]
        ]),
    );
    for mark in [Mark::Scatter, Mark::Bubble] {
        let mut spec = chart(mark);
        spec.encodings.facet_col = Some(Encoding::new("panel"));
        spec.encodings.shape = Some(Encoding::new("tier").with_sort(SortOrder::Asc));
        let option = same_options(&spec, &data, &[2, 1, 0]);
        let beta: Vec<_> = option["series"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["name"] == "Beta")
            .collect();
        assert_eq!(beta.len(), 2);
        assert_eq!(beta[0]["symbol"], beta[1]["symbol"]);
        for series in beta {
            assert_eq!(series["data"][0]["symbol"], "rect");
        }
    }
}

#[test]
fn numeric_subset_of_a_categorical_facet_still_emits_named_series() {
    let data = table(
        &["x", "y", "group", "panel"],
        json!([[1, 10, 7, "P1"], [2, 20, "Other", "P2"]]),
    );
    for mark in [Mark::Scatter, Mark::Bar] {
        let mut spec = chart(mark);
        spec.encodings.facet_col = Some(Encoding::new("panel"));
        let option = same_options(&spec, &data, &[1, 0]);
        assert_eq!(option["series"][0]["name"], "7");
        assert_eq!(option["legend"]["data"], json!(["7", "Other"]));
        assert_eq!(option["visualMap"], json!([]));
    }
}

#[test]
fn facets_without_grouped_series_do_not_invent_a_legend() {
    let data = table(
        &["x", "y", "group", "panel"],
        json!([[1, 10, "Alpha", "P1"], [2, 20, "Beta", "P2"]]),
    );
    let mut spec = chart(Mark::Histogram);
    spec.encodings.facet_col = Some(Encoding::new("panel"));
    assert_eq!(to_echarts_option(&spec, &data)["legend"]["data"], json!([]));
    spec.mark = Mark::Scatter;
    spec.encodings.color = Some(Encoding::new("y"));
    assert_eq!(to_echarts_option(&spec, &data)["legend"]["data"], json!([]));
    spec.encodings.color = Some(Encoding::new("group"));
    let one = table(
        &["x", "y", "group", "panel"],
        json!([[1, 10, "A", "P1"], [2, 20, "A", "P2"]]),
    );
    assert_eq!(to_echarts_option(&spec, &one)["legend"]["data"], json!([]));
}

#[test]
fn heatmap_y_data_sort_keeps_incoming_order_after_x_sort() {
    let mut spec = ChartSpec::new(Mark::Heatmap);
    spec.encodings.x = Some(Encoding::new("x").with_sort(SortOrder::Asc));
    spec.encodings.y = Some(Encoding::new("y").with_sort(SortOrder::Data));
    spec.encodings.color = Some(Encoding::new("v"));
    // Incoming y order is Y2, Y1. Sorting rows by x would surface Y1 first.
    let data = table(
        &["x", "y", "v"],
        json!([["B", "Y2", 1], ["A", "Y1", 2], ["B", "Y1", 3]]),
    );
    let opt = to_echarts_option(&spec, &data);
    assert_eq!(opt["xAxis"]["data"], json!(["A", "B"]));
    assert_eq!(opt["yAxis"]["data"], json!(["Y2", "Y1"]));
}

#[test]
fn timeline_legend_lists_groups_from_every_frame() {
    let mut spec = chart(Mark::Bar);
    spec.encodings.time = Some(Encoding::new("t"));
    let data = table(
        &["x", "y", "group", "t"],
        json!([
            [1, 10, "Alpha", "2020"],
            [1, 20, "Beta", "2021"],
            [2, 5, "Gamma", "2021"]
        ]),
    );
    let opt = to_echarts_option(&spec, &data);
    assert_eq!(
        opt["baseOption"]["legend"]["data"],
        json!(["Alpha", "Beta", "Gamma"])
    );
    let palette = opt["baseOption"]["color"].as_array().unwrap();
    assert_eq!(
        opt["options"][1]["series"][1]["itemStyle"]["color"], palette[2],
        "Gamma keeps its global palette slot in the 2021 frame"
    );
}
