//! Tests for pre-aggregated `measure_sql` support in `kalq-viz`.

use kalq_viz::aggregation_sql;
use kalq_viz::spec::{Aggregate, ChartSpec, Encoding, Mark, SortOrder, TopN};
use kalq_viz::sql::{aggregation_sql_with_meta, chart_meta};

#[test]
fn grouped_bar_with_measure_sql_emits_raw_expr_once_without_double_wrapping() {
    let measure = r#"COALESCE(sum("Profit"), 0) / NULLIF(COALESCE(sum("Amount"), 0), 0)"#;
    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("Region"));
    spec.encodings.y = Some(Encoding::new("Margin").with_measure_sql(measure));

    let y = spec.encodings.y.as_ref().unwrap();
    assert!(y.is_aggregated());
    assert!(!spec.encodings.x.as_ref().unwrap().is_aggregated());

    let sql = aggregation_sql(&spec, "Sales", 1000);
    assert_eq!(
        sql,
        format!(
            r#"SELECT "Region", ({measure}) AS "Margin" FROM "Sales" GROUP BY "Region" ORDER BY "Region" ASC LIMIT 1000"#
        )
    );
    assert!(
        !sql.contains("SUM(("),
        "must not double-wrap measure_sql: {sql}"
    );
    assert_eq!(
        sql.matches(measure).count(),
        1,
        "measure_sql should appear exactly once: {sql}"
    );
}

#[test]
fn grouped_line_with_measure_sql_orders_x_and_groups_by_dimensions() {
    let measure = r#"COALESCE(sum("Amount") FILTER (WHERE (lower("Category") = 'yes')), 0)"#;
    let mut spec = ChartSpec::new(Mark::Line);
    spec.encodings.x = Some(Encoding::new("Month"));
    spec.encodings.color = Some(Encoding::new("Region"));
    spec.encodings.y = Some(
        Encoding::new("Yes Revenue")
            .with_measure_sql(measure)
            .with_sort(SortOrder::Desc),
    );

    let (sql, meta) = aggregation_sql_with_meta(&spec, "Sales", 500);
    assert!(meta.aggregated);
    assert_eq!(
        sql,
        format!(
            r#"SELECT "Month", "Region", ({measure}) AS "Yes Revenue" FROM "Sales" GROUP BY "Month", "Region" ORDER BY "Month" ASC, "Yes Revenue" DESC, "Region" ASC LIMIT 500"#
        )
    );
}

#[test]
fn measure_sql_works_with_top_n_and_calendar_without_forcing_sum() {
    let measure = r#"COALESCE(sum("Profit"), 0) / NULLIF(COALESCE(sum("Amount"), 0), 0)"#;

    // Top-N should rank by the measure expression directly
    let mut top = ChartSpec::new(Mark::Bar);
    top.encodings.x = Some(Encoding::new("Region"));
    top.encodings.y = Some(Encoding::new("Margin").with_measure_sql(measure));
    top.top_n = Some(TopN {
        channel: "x".into(),
        n: 5,
        other_label: "Other".into(),
    });
    let top_sql = aggregation_sql(&top, "Sales", 100);
    assert!(
        top_sql.contains(&format!("ORDER BY ({measure}) DESC")),
        "{top_sql}"
    );
    assert!(!top_sql.contains("SUM(\"Margin\")"), "{top_sql}");

    // Calendar should keep measure_sql rather than forcing Aggregate::Sum
    let mut cal = ChartSpec::new(Mark::Calendar);
    cal.encodings.x = Some(Encoding::new("Date"));
    cal.encodings.color = Some(Encoding::new("Margin").with_measure_sql(measure));
    let cal_sql = aggregation_sql(&cal, "Sales", 0);
    assert!(
        cal_sql.contains(&format!("({measure}) AS \"Margin\"")),
        "{cal_sql}"
    );
    assert!(!cal_sql.contains("SUM(\"Margin\")"), "{cal_sql}");
}

#[test]
fn encoding_measure_sql_serde_and_meta() {
    let plain = Encoding::new("Amount");
    assert!(!plain.is_aggregated());
    let json = serde_json::to_string(&plain).unwrap();
    assert!(
        !json.contains("measure_sql"),
        "None measure_sql should be omitted: {json}"
    );

    let blank = Encoding::new("Amount").with_measure_sql("   ");
    assert!(!blank.is_aggregated());

    let with_m =
        Encoding::new("Margin").with_measure_sql(r#"SUM("Profit") / NULLIF(SUM("Amount"), 0)"#);
    assert!(with_m.is_aggregated());
    assert_eq!(with_m.aggregate, Aggregate::None);
    let roundtrip: Encoding =
        serde_json::from_str(&serde_json::to_string(&with_m).unwrap()).unwrap();
    assert_eq!(roundtrip, with_m);

    let mut spec = ChartSpec::new(Mark::Bar);
    spec.encodings.x = Some(Encoding::new("Region"));
    spec.encodings.y = Some(with_m);
    assert!(chart_meta(&spec, Some(100), 3).aggregated);
}
