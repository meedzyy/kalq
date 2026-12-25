use kalq_viz::*;
#[test]
fn world_map() {
    let mut s:ChartSpec=serde_json::from_value(serde_json::json!({"mark":"choropleth","encoding":{"geo":{"field":"iso"},"color":{"field":"v"}}})).unwrap();
    let d = DataTable::new(
        vec!["iso".into(), "v".into()],
        vec![vec!["AUS".into(), 3.into()]],
    );
    let o = to_echarts_option(&s, &d);
    assert_eq!(o["series"][0]["map"], "world");
    assert_eq!(o["series"][0]["data"][0]["name"], "AUS");
    assert!(render_html(&s, &d).contains("echarts.registerMap('world'"));
    s.mark = serde_json::from_str("\"geo_scatter\"").unwrap();
    assert_eq!(
        to_echarts_option(&s, &d)["series"][0]["coordinateSystem"],
        "geo"
    );
}
#[test]
fn studio_bundle_registers_world_and_geo_scatter_encodes_size_color() {
    assert!(ECHARTS_JS.contains("echarts.registerMap('world'"));
    let geo: serde_json::Value = serde_json::from_str(kalq_viz::html::WORLD_GEOJSON).unwrap();
    assert!(kalq_viz::html::WORLD_GEOJSON.len() < 400000);
    assert!(geo["features"].as_array().unwrap().len() > 170);
    let spec:ChartSpec=serde_json::from_value(serde_json::json!({"mark":"geo_scatter","encoding":{"longitude":{"field":"lon"},"latitude":{"field":"lat"},"size":{"field":"n"},"color":{"field":"v"}}})).unwrap();
    let d = DataTable::new(
        vec!["lon".into(), "lat".into(), "n".into(), "v".into()],
        vec![vec![150.into(), (-33).into(), 25.into(), 7.into()]],
    );
    let o = to_echarts_option(&spec, &d);
    assert_eq!(o["series"][0]["data"][0]["symbolSize"], 25.0);
    assert_eq!(o["visualMap"]["dimension"], 3);
}
#[test]
fn map_required_channels_and_time() {
    let mut spec = ChartSpec::new(serde_json::from_str("\"choropleth\"").unwrap());
    assert!(spec.validate().is_err());
    spec.encodings.geo = Some(Encoding::new("iso"));
    spec.encodings.color = Some(Encoding::new("v"));
    assert!(spec.validate().is_ok());
    spec.encodings.time = Some(Encoding::new("year"));
    let d = DataTable::new(
        vec!["iso".into(), "v".into(), "year".into()],
        vec![
            vec!["AUS".into(), 1.into(), 2023.into()],
            vec!["AUS".into(), 2.into(), 2024.into()],
        ],
    );
    let o = to_echarts_option(&spec, &d);
    assert_eq!(o["options"].as_array().unwrap().len(), 2);
    assert_eq!(o["options"][1]["series"][0]["data"][0]["value"], 2);
}
#[test]
fn registers_world_once_per_html() {
    let s = ChartSpec::new(Mark::Bar);
    let d = DataTable::default();
    assert_eq!(
        render_html(&s, &d)
            .matches("echarts.registerMap('world'")
            .count(),
        1
    );
    assert_eq!(
        render_dashboard_html("Maps", &[(s, d)])
            .matches("echarts.registerMap('world'")
            .count(),
        1
    );
}
#[test]
fn quantile_choropleth_has_equal_count_pieces() {
    let s: ChartSpec = serde_json::from_value(serde_json::json!({"mark":"choropleth",
        "encoding":{"geo":{"field":"iso"},"color":{"field":"v"}},
        "color_scale":{"type":"quantile","steps":7}}))
    .unwrap();
    // 70 economies with values 1..=70: seven groups of ten.
    let rows = (1..=70)
        .map(|i| vec![format!("C{i:02}").into(), (i as f64).into()])
        .collect();
    let o = to_echarts_option(&s, &DataTable::new(vec!["iso".into(), "v".into()], rows));
    let vm = &o["visualMap"];
    assert_eq!(vm["type"], "piecewise", "{vm}");
    let pieces = vm["pieces"].as_array().unwrap();
    assert_eq!(pieces.len(), 7);
    assert!(pieces[0]["gte"].is_null() && pieces[0]["lt"] == 11.0);
    assert_eq!(pieces[3]["gte"], 31.0);
    assert_eq!(pieces[3]["lt"], 41.0);
    assert!(pieces[6]["lt"].is_null() && pieces[6]["gte"] == 61.0);
    let colors: std::collections::BTreeSet<_> = pieces
        .iter()
        .map(|p| p["color"].as_str().unwrap())
        .collect();
    assert_eq!(colors.len(), 7);
    assert_eq!(pieces[0]["color"], "#DFE9FF");
    assert_eq!(pieces[6]["color"], "#1D339F");
    // every value falls in exactly one piece; each piece holds ten values
    for p in pieces {
        let n = (1..=70)
            .filter(|&i| {
                let x = i as f64;
                p["gte"].as_f64().is_none_or(|g| x >= g) && p["lt"].as_f64().is_none_or(|l| x < l)
            })
            .count();
        assert_eq!(n, 10, "{p}");
    }
    // heavy ties collapse instead of producing overlapping or empty groups
    let ties = (0..20)
        .map(|i| {
            vec![
                format!("T{i}").into(),
                (if i < 15 { 0.0 } else { i as f64 }).into(),
            ]
        })
        .collect();
    let o = to_echarts_option(&s, &DataTable::new(vec!["iso".into(), "v".into()], ties));
    let pieces = o["visualMap"]["pieces"].as_array().unwrap();
    assert!(pieces.len() < 7 && pieces.len() >= 2, "{pieces:?}");
    assert_eq!(pieces.last().unwrap()["color"], "#1D339F");
}
