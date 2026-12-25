//! Country-name mapping, echarts-gl marks (surface3d / line3d / globe) and custom visual types.

use kalq_viz::geo::{country_iso3, unmatched_geo};
use kalq_viz::visual::visual_sql;
use kalq_viz::*;
use serde_json::{json, Value};

fn spec(v: Value) -> ChartSpec {
    serde_json::from_value(v).unwrap()
}

#[test]
fn country_names_and_aliases_map_to_iso3() {
    for (name, iso) in [
        ("USA", "USA"),
        ("usa", "USA"),
        ("United States", "USA"),
        ("  united  states of america ", "USA"),
        ("UK", "GBR"),
        ("United Kingdom", "GBR"),
        ("Russia", "RUS"),
        ("South Korea", "KOR"),
        ("Czechia", "CZE"),
        ("Czech Republic", "CZE"),
        ("Côte d'Ivoire", "CIV"),
        ("Cote d’Ivoire", "CIV"),
        ("Ivory Coast", "CIV"),
        ("GERMANY", "DEU"),
        ("fra", "FRA"),
    ] {
        assert_eq!(country_iso3(name), Some(iso), "{name}");
    }
    assert_eq!(country_iso3("Narnia"), None);
    assert_eq!(country_iso3(""), None);
}

#[test]
fn choropleth_maps_names_in_sql_and_option_and_counts_unmatched() {
    let s = spec(
        json!({"mark":"choropleth","encodings":{"geo":{"field":"country"},"color":{"field":"v"}}}),
    );
    let sql = aggregation_sql(&s, "src", 0);
    assert!(sql.contains("__kalq_geo_keys"), "{sql}");
    assert!(sql.contains("SUM(\"v\")"), "default sum: {sql}");
    assert!(sql.contains("GROUP BY \"country\""), "{sql}");
    let d = DataTable::new(
        vec!["country".into(), "v".into()],
        vec![
            vec!["United States".into(), 3.into()],
            vec!["DEU".into(), 2.into()],
            vec!["Narnia".into(), 1.into()],
            vec!["Atlantis".into(), 1.into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    assert_eq!(
        o["series"][0]["data"],
        json!([
            {"name": "Atlantis", "value": 1},
            {"name": "DEU", "value": 2},
            {"name": "Narnia", "value": 1},
            {"name": "USA", "value": 3}
        ])
    );
    assert_eq!(unmatched_geo(&s, &d), Some(2));
    let (_, meta) = echarts::to_echarts_option_with_meta(&s, &d, Some(4));
    assert_eq!(meta.unmatched_geo, Some(2));
    assert!(meta.aggregated);
    // Other marks never report the field.
    let bar = spec(json!({"mark":"bar","encodings":{"x":{"field":"country"}}}));
    assert_eq!(unmatched_geo(&bar, &d), None);
    assert!(serde_json::to_value(chart_meta_of(&bar))
        .unwrap()
        .get("unmatched_geo")
        .is_none());
}

fn chart_meta_of(s: &ChartSpec) -> kalq_viz::spec::ChartMeta {
    kalq_viz::sql::chart_meta(s, None, 0)
}

#[test]
fn surface3d_compiles_to_grid_surface_with_avg_z() {
    let s = spec(
        json!({"mark":"surface3d","encodings":{"x":{"field":"x"},"y":{"field":"y"},"z":{"field":"z"}}}),
    );
    assert!(s.mark.requires_gl());
    let sql = aggregation_sql(&s, "src", 0);
    assert!(sql.contains("AVG(\"z\")"), "{sql}");
    assert!(sql.contains("ORDER BY \"y\" ASC, \"x\" ASC"), "{sql}");
    let d = DataTable::new(
        vec!["x".into(), "y".into(), "z".into()],
        vec![
            vec![0.into(), 0.into(), 1.into()],
            vec![1.into(), 0.into(), 2.into()],
            vec![0.into(), 1.into(), 3.into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    assert_eq!(o["series"][0]["type"], "surface");
    assert_eq!(o["series"][0]["dataShape"], json!([2, 2]));
    assert_eq!(o["series"][0]["data"].as_array().unwrap().len(), 4);
    assert!(
        o["series"][0]["data"][3][2].is_null(),
        "missing cell stays empty"
    );
    assert!(o["grid3D"]["viewControl"].is_object());
    assert!(ChartSpec::new(Mark::Surface3d).validate().is_err());
}

#[test]
fn line3d_orders_by_time_and_splits_by_color() {
    let s = spec(
        json!({"mark":"line3d","encodings":{"x":{"field":"x"},"y":{"field":"y"},"z":{"field":"z"},"color":{"field":"g"},"time":{"field":"t"}}}),
    );
    assert!(s.mark.is_scatter_like());
    let d = DataTable::new(
        vec!["x".into(), "y".into(), "z".into(), "g".into(), "t".into()],
        vec![
            vec![5.into(), 1.into(), 1.into(), "a".into(), 2.into()],
            vec![1.into(), 2.into(), 2.into(), "a".into(), 1.into()],
            vec![3.into(), 3.into(), 3.into(), "b".into(), 1.into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    assert!(o.get("timeline").is_none() && o.get("baseOption").is_none());
    let series = o["series"].as_array().unwrap();
    assert_eq!(series.len(), 2);
    assert_eq!(series[0]["type"], "line3D");
    assert_eq!(series[0]["data"][0], json!([1, 2, 2]), "ordered by time");
    let sql = aggregation_sql(&s, "src", 100);
    assert!(sql.ends_with("ORDER BY \"t\" ASC"), "{sql}");
    assert!(ChartSpec::new(Mark::Line3d).validate().is_err());
}

#[test]
fn globe_is_scatter3d_on_plain_shaded_globe() {
    let mut s = spec(
        json!({"mark":"globe","theme":"dark","view3d":{"auto_rotate":false},"encodings":{"latitude":{"field":"lat"},"longitude":{"field":"lon"},"size":{"field":"n"},"color":{"field":"v"}}}),
    );
    let d = DataTable::new(
        vec!["lat".into(), "lon".into(), "n".into(), "v".into()],
        vec![
            vec![(-33.9).into(), 151.2.into(), 10.into(), 1.into()],
            vec![51.5.into(), (-0.1).into(), 40.into(), 5.into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    assert_eq!(o["series"][0]["type"], "scatter3D");
    assert_eq!(o["series"][0]["coordinateSystem"], "globe");
    assert_eq!(o["series"][0]["data"][0]["value"][0], 151.2);
    assert_eq!(o["globe"]["shading"], "lambert");
    assert!(o["globe"].get("baseTexture").is_none());
    assert_eq!(o["globe"]["viewControl"]["autoRotate"], false);
    assert!(o.get("grid3D").is_none());
    assert_eq!(o["visualMap"]["dimension"], 3);
    let dark_base = o["globe"]["baseColor"].clone();
    s.theme = Theme::Light;
    assert_ne!(to_echarts_option(&s, &d)["globe"]["baseColor"], dark_base);
    assert!(render_html(&s, &d).contains("echarts-gl") || s.mark.requires_gl());
    assert!(ChartSpec::new(Mark::Globe).validate().is_err());
}

fn waterfall_spec() -> ChartSpec {
    let mut s = spec(
        json!({"mark":"custom","visual":"waterfall","encodings":{"slots":{"category":{"field":"region","title":"Region"},"value":{"field":"sales"}}}}),
    );
    s.visual_def = builtin_visual("waterfall").map(Box::new);
    s
}

#[test]
fn builtin_visuals_are_valid_and_render_in_both_themes() {
    let all = builtin_visuals();
    let names: Vec<_> = all.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["waterfall", "dumbbell", "lollipop", "slope"]);
    for def in &all {
        assert!(def.builtin);
        def.validate(Some(&def.name)).unwrap();
        let mut s = ChartSpec::new(Mark::Custom);
        s.visual = Some(def.name.clone());
        for slot in &def.slots {
            s.encodings
                .slots
                .insert(slot.id.clone(), Encoding::new(slot.id.clone()));
        }
        s.visual_def = Some(Box::new(def.clone()));
        s.validate().unwrap();
        let d = DataTable::new(
            def.slots.iter().map(|x| x.id.clone()).collect(),
            vec![
                def.slots
                    .iter()
                    .map(|x| {
                        if x.id == "category" {
                            json!("A")
                        } else {
                            json!(4)
                        }
                    })
                    .collect(),
                def.slots
                    .iter()
                    .map(|x| {
                        if x.id == "category" {
                            json!("B")
                        } else {
                            json!(-1)
                        }
                    })
                    .collect(),
            ],
        );
        for theme in [Theme::Light, Theme::Dark] {
            s.theme = theme;
            let o = to_echarts_option(&s, &d);
            let text = serde_json::to_string(&o).unwrap();
            assert!(
                !text.contains("{{"),
                "{}: unreplaced placeholder in {text}",
                def.name
            );
            assert!(!text.contains("kalqRepeat"));
            assert!(o["dataset"]["source"].is_array());
        }
    }
}

#[test]
fn visual_sql_groups_by_dimensions_and_orders_by_category() {
    let s = waterfall_spec();
    let def = s.visual_def.as_deref().unwrap();
    let sql = visual_sql(&s, def, "src", 5000);
    assert_eq!(
        sql,
        "SELECT \"region\" AS \"category\", SUM(\"sales\") AS \"value\" FROM \"src\" GROUP BY 1 ORDER BY \"category\" ASC LIMIT 5000"
    );
    // aggregation_sql routes custom visuals and applies the default 5000 cap.
    let (sql2, _) = kalq_viz::sql::aggregation_sql_with_meta(&s, "src", 0);
    assert_eq!(sql2, sql);
    // No aggregate anywhere -> no GROUP BY.
    let mut raw = s.clone();
    let mut def2 = def.clone();
    def2.slots[1].aggregate = None;
    raw.visual_def = Some(Box::new(def2.clone()));
    assert!(!visual_sql(&raw, &def2, "src", 10).contains("GROUP BY"));
}

#[test]
fn visual_template_fills_dataset_placeholders_and_derives_waterfall() {
    let s = waterfall_spec();
    let d = DataTable::new(
        vec!["category".into(), "value".into()],
        vec![
            vec!["North".into(), 10.into()],
            vec!["South".into(), (-4).into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    assert_eq!(o["xAxis"]["name"], "Region", "slot title placeholder");
    assert_eq!(o["yAxis"]["name"], "sales", "falls back to field");
    let src = o["dataset"]["source"].as_array().unwrap();
    assert_eq!(
        src[0],
        json!(["category", "value", "wf_base", "wf_up", "wf_down", "wf_total"])
    );
    assert_eq!(src[2], json!(["South", -4, 6.0, null, 4.0, null]));
    assert_eq!(src[3], json!(["Total", 6.0, 0, null, null, 6.0]));
    assert_eq!(o["series"][1]["encode"]["y"], "wf_up");
}

#[test]
fn row_repeat_and_required_slots() {
    let mut s = spec(
        json!({"mark":"custom","visual":"slope","encodings":{"slots":{"category":{"field":"c"},"before":{"field":"b"}}}}),
    );
    s.visual_def = builtin_visual("slope").map(Box::new);
    assert_eq!(s.validate().unwrap_err(), "Fill the After slot");
    s.encodings.slots.insert("after".into(), Encoding::new("a"));
    s.validate().unwrap();
    let d = DataTable::new(
        vec!["category".into(), "before".into(), "after".into()],
        vec![
            vec!["x<b>".into(), 1.into(), 2.into()],
            vec!["y".into(), 3.into(), 1.into()],
        ],
    );
    let o = to_echarts_option(&s, &d);
    let series = o["series"].as_array().unwrap();
    assert_eq!(series.len(), 2);
    assert_eq!(
        series[0]["name"], "x<b>",
        "whole placeholder keeps the raw value"
    );
    assert_eq!(series[0]["data"][0]["value"], 1);
    assert_eq!(o["xAxis"]["data"], json!(["b", "a"]));
    // Unresolved visual -> friendly error.
    let mut u = ChartSpec::new(Mark::Custom);
    u.visual = Some("nope".into());
    assert!(u.validate().unwrap_err().contains("unknown visual"));
    // Serialization keeps `visual` + `slots`, never the resolved definition.
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["visual"], "slope");
    assert!(v["encodings"]["slots"]["after"].is_object());
    assert!(v.get("visual_def").is_none());
}

#[test]
fn visual_definition_validation() {
    let ok = json!({"name":"my-viz","label":"Mine","slots":[{"id":"a","label":"A","kind":"number"}],"option":{"series":[]}});
    let def: VisualDef = serde_json::from_value(ok.clone()).unwrap();
    def.validate(Some("my-viz")).unwrap();
    assert_eq!(def.group, "Custom");
    assert!(def.validate(Some("other")).is_err());
    let bad = |patch: Value| {
        let mut v = ok.clone();
        for (k, val) in patch.as_object().unwrap() {
            v[k] = val.clone();
        }
        serde_json::from_value::<VisualDef>(v)
            .map_err(|e| e.to_string())
            .and_then(|d| d.validate(None))
            .is_err()
    };
    assert!(bad(json!({"name":"Bad Name"})));
    assert!(bad(json!({"slots":[]})));
    assert!(bad(
        json!({"slots":[{"id":"a","kind":"number"},{"id":"a","kind":"number"}]})
    ));
    assert!(bad(json!({"slots":[{"id":"a","kind":"colour"}]})));
    assert!(bad(json!({"slots":[{"id":"A-1","kind":"number"}]})));
    assert!(bad(json!({"option":[1]})));
    assert!(bad(
        json!({"option":{"tooltip":{"formatter":"<script>alert(1)</script>"}}})
    ));
    assert!(bad(
        json!({"option":{"title":{"link":"JavaScript:alert(1)"}}})
    ));
    assert!(bad(
        json!({"option":{"tooltip":{"formatter":"<img src=x onerror=alert(1)>"}}})
    ));
    assert!(bad(json!({"icon":"<svg onload=alert(1)></svg>"})));
    assert!(!bad(
        json!({"icon":"<svg viewBox=\"0 0 24 24\"><path d=\"M0 0h24\"/></svg>"})
    ));
}
