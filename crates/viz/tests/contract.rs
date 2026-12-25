use kalq_viz::spec::*;
use kalq_viz::{aggregation_sql, to_echarts_option, ChartSpec, DataTable};
use serde_json::{json, Value};
fn spec(value: Value) -> ChartSpec {
    serde_json::from_value(value).unwrap()
}
fn table() -> DataTable {
    DataTable::new(
        [
            "x", "y", "z", "color", "shape", "date", "row", "col", "count",
        ]
        .map(str::to_string)
        .to_vec(),
        vec![
            vec![
                json!(1),
                json!(110.00000000000001_f64),
                json!(3),
                json!(10),
                json!("circle"),
                json!("2026-01-01"),
                json!("a"),
                json!("east"),
                json!(2),
            ],
            vec![
                json!(2),
                json!(20),
                json!(4),
                json!(30),
                json!("square"),
                json!("2026-02-01"),
                json!("b"),
                json!("west"),
                json!(5),
            ],
        ],
    )
}
#[test]
fn old_yaml_defaults() {
    let s:ChartSpec=serde_yaml::from_str("mark: bar\nencoding:\n  x: {field: year}\n  y: {field: revenue, aggregate: sum}\ntitle: Revenue\n").unwrap();
    assert!(s.facet_opts.shared_x);
    assert!(s.facet_opts.shared_y);
    assert_eq!(s.style, Style::default());
    assert_eq!(s.encodings.x.unwrap().scale, Scale::default());
}
#[test]
fn marks_and_raw_options() {
    for (mark, kind) in [
        ("polar_bar", "bar"),
        ("polar_line", "line"),
        ("calendar", "heatmap"),
        ("ridgeline", "line"),
        ("parallel", "parallel"),
        ("scatter_matrix", "scatter"),
        ("bar3d", "bar3D"),
    ] {
        let s = spec(
            json!({"mark":mark,"encodings":{"x":{"field":if mark=="calendar"{"date"}else{"x"}},"y":{"field":"y"},"z":{"field":"z"},"color":{"field":"color"},"tooltip":[{"field":"x"},{"field":"y"}]}}),
        );
        let o = to_echarts_option(&s, &table());
        assert_eq!(o["series"][0]["type"], kind, "{mark}");
        if mark.starts_with("polar") {
            assert_eq!(o["series"][0]["coordinateSystem"], "polar");
        }
        if mark == "parallel" {
            assert_eq!(o["parallelAxis"].as_array().unwrap().len(), 3);
        }
        if mark == "scatter_matrix" {
            assert_eq!(o["grid"].as_array().unwrap().len(), 4);
        }
        assert!(to_echarts_option(&s, &DataTable::default()).is_object());
    }
    let s = spec(json!({"mark":"custom","raw_option":{"series":[{"type":"bar"}]}}));
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["dataset"]["source"][0][0], "x");
    assert_eq!(o["series"][0]["type"], "bar");
}
#[test]
fn style_annotations_camera_and_merge() {
    let s = spec(
        json!({"mark":"bar3d","subtitle":"Sub","source_note":"Source","encodings":{"x":{"field":"x","scale":{"type":"log","reverse":true,"zero":false}},"y":{"field":"y"},"z":{"field":"z","scale":{"reverse":true}}},"style":{"point_size":12,"opacity":0.4,"line_width":3,"smooth":true,"stack":true,"show_labels":true},"view3d":{"alpha":30,"beta":50,"distance":100,"auto_rotate":true},"annotations":[{"kind":"point","x":1,"y":2,"label":"P"},{"kind":"xline","x":1},{"kind":"yline","y":2},{"kind":"band","x":1,"x2":2},{"kind":"text","label":"Note"}],"raw_option":{"tooltip":{"padding":20}}}),
    );
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["title"]["subtext"], "Sub");
    assert_eq!(o["xAxis3D"]["type"], "log");
    assert_eq!(o["zAxis3D"]["inverse"], true);
    assert_eq!(o["grid3D"]["viewControl"]["alpha"], 30.0);
    let series = &o["series"][0];
    assert_eq!(series["symbolSize"], 12.0);
    assert_eq!(series["lineStyle"]["width"], 3.0);
    assert_eq!(series["itemStyle"]["opacity"], 0.4);
    assert_eq!(series["smooth"], true);
    assert_eq!(series["stack"], "total");
    assert_eq!(series["label"]["show"], true);
    assert_eq!(series["markLine"]["data"].as_array().unwrap().len(), 2);
    assert!(series["markPoint"].is_object());
    assert!(series["markArea"].is_object());
    assert_eq!(o["graphic"].as_array().unwrap().len(), 2);
    assert_eq!(o["tooltip"]["padding"], 20);
    assert_eq!(o["tooltip"]["textStyle"]["fontSize"], 12);
    assert!(!o.to_string().contains("110.00000000000001"));
}
#[test]
fn color_size_and_shape() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"x"},"y":{"field":"y"},"color":{"field":"color"},"size":{"field":"z"},"shape":{"field":"shape"}},"color_scale":{"type":"diverging","mid":20,"scheme":"blue_red"}}),
    );
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["visualMap"][0]["show"], true);
    assert_eq!(
        o["visualMap"][1]["inRange"]["color"]
            .as_array()
            .unwrap()
            .len(),
        kalq_viz::echarts::DIVERGING_LIGHT.len()
    );
    assert_ne!(o["series"][0]["symbol"], o["series"][1]["symbol"]);
}
#[test]
fn timeunits_and_scale_free_sql() {
    for unit in [
        "year",
        "quarter",
        "month",
        "week",
        "day",
        "hour",
        "dayofweek",
        "monthofyear",
    ] {
        let s = spec(
            json!({"mark":"bar","encodings":{"x":{"field":"date","timeunit":unit,"scale":{"type":"log"}},"y":{"field":"y","aggregate":"sum"}}}),
        );
        let sql = aggregation_sql(&s, "source", 0);
        assert!(sql.contains("TRY_CAST(\"date\" AS TIMESTAMP)"));
        assert!(!sql.contains("LOG("));
        assert!(sql.contains("GROUP BY"));
        assert!(
            sql.contains(if unit == "dayofweek" || unit == "monthofyear" {
                "EXTRACT("
            } else {
                "DATE_TRUNC("
            })
        );
    }
}
#[test]
fn sampling_calendar_ridge_top_and_meta() {
    for mark in ["parallel", "scatter_matrix"] {
        let s = spec(json!({"mark":mark,"max_marks":7,"encodings":{"tooltip":[{"field":"x"}]}}));
        let sql = aggregation_sql(&s, "source", 10);
        assert!(sql.contains("ROW_NUMBER() OVER (PARTITION BY"));
        assert!(sql.ends_with("LIMIT 7"));
        let meta = kalq_viz::sql::chart_meta(&s, Some(100), 7);
        assert!(meta.sampled);
        assert_eq!(meta.rows_plotted, 7);
    }
    let s = spec(
        json!({"mark":"calendar","encodings":{"x":{"field":"date"},"color":{"field":"y","aggregate":"sum"}}}),
    );
    assert!(aggregation_sql(&s, "source", 0).contains("DATE_TRUNC('day'"));
    let s = spec(json!({"mark":"ridgeline","encodings":{"x":{"field":"x"},"y":{"field":"shape"}}}));
    let sql = aggregation_sql(&s, "source", 0);
    assert!(sql.contains("COUNT(*)"));
    assert!(sql.contains("\"shape\""));
    assert!(kalq_viz::sql::chart_meta(&s, None, 2).aggregated);
    let s = spec(
        json!({"mark":"bar","top_n":{"channel":"color","n":1,"other_label":"Other's"},"encodings":{"x":{"field":"x"},"y":{"field":"y","aggregate":"sum"},"color":{"field":"shape"}}}),
    );
    let sql = aggregation_sql(&s, "source", 0);
    assert!(sql.contains("ROW_NUMBER() OVER"));
    assert!(sql.contains("Other''s"));
    assert!(sql.contains("SUM(\"y\")"));
}
#[test]
fn facets_wrap_and_shared_domains() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"x"},"y":{"field":"y"},"facet_col":{"field":"col"}},"facet_opts":{"columns":1,"shared_x":true,"shared_y":false}}),
    );
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["grid"][0]["left"], o["grid"][1]["left"]);
    assert_ne!(o["grid"][0]["top"], o["grid"][1]["top"]);
    assert_eq!(o["xAxis"][0]["min"], 1.0);
    assert_eq!(o["xAxis"][1]["max"], 2.0);
    assert_eq!(o["yAxis"][0]["min"], 110.0);
}

// Runs against DuckDB when its Python binding is available, without adding a second
// native DuckDB build to the small viz crate. CI can set PYTHONPATH to its binding.
#[test]
fn execute_sql_in_duckdb_when_available() {
    use std::process::Command;
    if !Command::new("python3")
        .args(["-c", "import duckdb"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("DuckDB Python binding unavailable; SQL shape assertions still run");
        return;
    }
    let cases = [
        (
            json!({"mark":"bar","top_n":{"channel":"x","n":1},"encodings":{"x":{"field":"date","timeunit":"month"},"y":{"field":"y","aggregate":"sum"}}}),
            2,
        ),
        (
            json!({"mark":"bar","encodings":{"x":{"field":"date","timeunit":"month"},"y":{"field":"y","aggregate":"sum"},"facet_row":{"field":"row"},"facet_col":{"field":"col"}}}),
            4,
        ),
        (
            json!({"mark":"calendar","encodings":{"x":{"field":"date"},"color":{"field":"y"}}}),
            3,
        ),
        (
            json!({"mark":"ridgeline","encodings":{"x":{"field":"x","bin":2},"y":{"field":"row"}}}),
            4,
        ),
        (
            json!({"mark":"parallel","max_marks":2,"encodings":{"x":{"field":"x"},"tooltip":[{"field":"y"}]}}),
            2,
        ),
        (
            json!({"mark":"bar","top_n":{"channel":"color","n":1},"encodings":{"x":{"field":"col"},"y":{"field":"y","aggregate":"mean"},"color":{"field":"row"}}}),
            3,
        ),
    ];
    for (value, count) in cases {
        let s = spec(value);
        let sql = aggregation_sql(&s, "source", 0);
        let script = r#"import duckdb,json,sys
c=duckdb.connect()
c.execute('CREATE TABLE source(x DOUBLE,y DOUBLE,date VARCHAR,"row" VARCHAR,col VARCHAR)')
c.execute("INSERT INTO source VALUES (1,10,'2026-01-01','a','e'),(2,20,'2026-01-01','a','w'),(3,30,'2026-02-02','b','e'),(3,50,'2026-02-03','c','e')")
rows=c.execute(sys.argv[1]).fetchall()
assert len(rows)==int(sys.argv[2]), (rows,sys.argv[1])
if 'AVG(' in sys.argv[1]:
    assert any('Other' in r and 20.0 in r for r in rows), rows
"#;
        let output = Command::new("python3")
            .args(["-c", script, &sql, &count.to_string()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\nSQL: {}",
            String::from_utf8_lossy(&output.stderr),
            sql
        );
    }
}

#[test]
fn sql_snapshot_and_scale_options() {
    let s = spec(
        json!({"mark":"line","encodings":{"x":{"field":"date","timeunit":"year"},"y":{"field":"y","aggregate":"sum"}}}),
    );
    assert_eq!(aggregation_sql(&s,"source",0),"WITH __bucketed AS (SELECT * REPLACE (DATE_TRUNC('year', TRY_CAST(\"date\" AS TIMESTAMP)) AS \"date\") FROM \"source\") SELECT * FROM (SELECT \"date\", SUM(\"y\") AS \"y\" FROM \"__bucketed\" GROUP BY \"date\" ORDER BY \"date\" ASC) AS __result");
    let s = spec(
        json!({"mark":"scatter","theme":"dark","color_scale":{"type":"sequential","scheme":"viridis"},"encodings":{"x":{"field":"x","scale":{"type":"sqrt","zero":false}},"y":{"field":"y"},"color":{"field":"color"}}}),
    );
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["visualMap"][0]["inRange"]["color"][0], "#440154");
    assert_eq!(o["tooltip"]["backgroundColor"], "#18202d");
    assert_eq!(o["textStyle"]["fontSize"], 12);
    assert_eq!(o["xAxis"]["scale"], true);
    let s = spec(
        json!({"mark":"bar","color_scale":{"type":"categorical"},"encodings":{"x":{"field":"x"},"y":{"field":"y"},"color":{"field":"color"}}}),
    );
    assert_eq!(
        to_echarts_option(&s, &table())["series"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn bar_continuous_color_and_faceted_legends() {
    let s = spec(
        json!({"mark":"bar","encodings":{"x":{"field":"x"},"y":{"field":"y"},"color":{"field":"color"}}}),
    );
    let o = to_echarts_option(&s, &table());
    assert!(o["visualMap"]["inRange"]["color"].is_array());
    assert_eq!(o["series"].as_array().unwrap().len(), 1);
    assert_eq!(o["series"][0]["data"][0][2], 10);
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"x"},"y":{"field":"y"},"color":{"field":"color"},"facet_col":{"field":"col"}}}),
    );
    let o = to_echarts_option(&s, &table());
    assert_eq!(o["visualMap"][0]["min"], 10.0);
    assert_eq!(o["visualMap"][0]["max"], 30.0);
    assert_eq!(o["visualMap"][1]["seriesIndex"], json!([1]));
}
#[test]
fn html_formats_numbers_and_loads_bar3d_gl() {
    let s = spec(
        json!({"mark":"bar3d","source_note":"Source","encodings":{"x":{"field":"x"},"y":{"field":"y"},"z":{"field":"z"}}}),
    );
    let html = kalq_viz::render_html(&s, &table());
    assert!(html.contains(kalq_viz::ECHARTS_GL_JS));
    assert!(html.contains("toPrecision(12)"));
    assert!(html.contains("prepareOption(opt, isDark())"));
    assert!(!html.contains("110.00000000000001"));
}
#[test]
fn sqrt_axis_transforms_positions_and_preserves_tooltips() {
    let s = spec(
        json!({"mark":"scatter","encodings":{"x":{"field":"x"},"y":{"field":"y","scale":{"type":"sqrt"}}}}),
    );
    let o = to_echarts_option(&s, &table());
    assert!(o["yAxis"]["kalqSqrt"].as_bool().unwrap());
    assert_eq!(o["yAxis"]["axisLabel"]["formatter"], "{value}²");
    assert!(o["series"][0]["data"][0]["value"][1].as_f64().unwrap() < 11.0);
    assert!(o["series"][0]["data"][0]["tooltip"]["formatter"]
        .as_str()
        .unwrap()
        .contains("110"));
}
#[test]
fn metadata_hints_default_raw_budget_without_changing_legacy_limit() {
    let s = ChartSpec::new(Mark::Scatter);
    let (sql, meta) = kalq_viz::sql::aggregation_sql_with_meta(&s, "source", 0);
    assert!(sql.ends_with("LIMIT 50000"));
    assert!(!meta.sampled);
    assert!(!meta.notes.is_empty());
    assert_eq!(aggregation_sql(&s, "source", 0), "SELECT * FROM \"source\"");
    let (_, meta) = kalq_viz::echarts::to_echarts_option_with_meta(&s, &table(), Some(100));
    assert!(meta.sampled);
    assert_eq!(meta.rows_plotted, 2);
}
