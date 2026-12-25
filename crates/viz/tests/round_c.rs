use kalq_viz::{to_echarts_option, ChartSpec, DataTable};
use serde_json::json;
#[test]
fn round_c_layout() {
    let s: ChartSpec=serde_json::from_value(json!({"mark":"bar","title":"Title","subtitle":"Subtitle","encodings":{"x":{"field":"geo"},"y":{"field":"e0"},"color":{"field":"geo"}}})).unwrap();
    let o = to_echarts_option(
        &s,
        &DataTable::new(
            vec!["geo".into(), "e0".into()],
            vec![vec![json!("A"), json!(72)], vec![json!("B"), json!(80)]],
        ),
    );
    let html = kalq_viz::render_html(
        &s,
        &DataTable::new(
            vec!["geo".into(), "e0".into()],
            vec![vec![json!("A"), json!(72)]],
        ),
    );
    assert!(html.contains("\"nameLocation\":\"middle\""));
    assert_eq!(o["xAxis"]["nameLocation"], "middle");
    assert!(o["xAxis"]["nameGap"].as_u64().unwrap() >= 34);
    assert_eq!(o["grid"]["containLabel"], true);
    assert!(o["grid"]["right"].as_u64().unwrap() >= 32);
    assert!(o["legend"]["top"].as_u64().unwrap() >= 58);
    assert!(o["grid"]["top"].as_u64().unwrap() > o["legend"]["top"].as_u64().unwrap() + 28);
}
#[test]
fn round_c_race_frames_descending() {
    for value in ["e0", "count"] {
        let s:ChartSpec=serde_json::from_value(json!({"mark":"bar_race","encodings":{"x":{"field":value},"y":{"field":"geo"},"time":{"field":"year"}}})).unwrap();
        let d = DataTable::new(
            vec!["geo".into(), "year".into(), value.into()],
            vec![
                vec![json!("A"), json!(2000), json!(12)],
                vec![json!("B"), json!(2000), json!(80)],
                vec![json!("A"), json!(2001), json!(15)],
                vec![json!("B"), json!(2001), json!(90)],
            ],
        );
        let o = to_echarts_option(&s, &d);
        assert_eq!(o["baseOption"]["title"]["subtext"], "2000");
        assert!(o["baseOption"]["grid"]["top"].as_u64().unwrap() >= 62);
        assert!(!o["baseOption"]["series"][0]["data"]
            .as_array()
            .unwrap()
            .is_empty());
        for frame in o["options"].as_array().unwrap() {
            let values = frame["series"][0]["data"].as_array().unwrap();
            assert!(!values.is_empty());
            assert!(values
                .windows(2)
                .all(|w| w[0].as_f64().unwrap() >= w[1].as_f64().unwrap()));
        }
    }
}
