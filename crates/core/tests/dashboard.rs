#[test]
fn v2_roundtrip_and_legacy() {
    let d = kalq_core::Dashboard::from_yaml("name: demo\nversion: 2\npages:\n- id: main\n  tiles:\n  - id: total\n    kind: kpi\n    sql: SELECT 1 v\n").unwrap();
    assert_eq!(d.pages[0].tiles[0].kind, "kpi");
    assert_eq!(
        kalq_core::Dashboard::from_yaml(&d.to_yaml().unwrap()).unwrap(),
        d
    );
    let old = kalq_core::Dashboard::from_yaml("- sales\n- profit\n").unwrap();
    assert_eq!(old.pages[0].tiles.len(), 2);
    assert_eq!(old.pages[0].tiles[1].chart.as_deref(), Some("profit"));
}
#[test]
fn legacy_metadata_and_duplicate_ids() {
    let d = kalq_core::Dashboard::from_yaml(
        "name: old\ntitle: Old title\nversion: 1\ncharts: [sales, sales]\n",
    )
    .unwrap();
    assert_eq!(d.name, "old");
    assert_eq!(d.title, "Old title");
    assert_ne!(d.pages[0].tiles[0].id, d.pages[0].tiles[1].id);
    assert!(kalq_core::Dashboard::from_yaml("version: 2\npages:\n- id: main\n  tiles:\n  - {id: a, kind: text}\n  - {id: a, kind: text}\n").is_err());
}
