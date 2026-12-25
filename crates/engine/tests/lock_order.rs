//! The project catalog locks its configuration before any project table registers.
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::{quote_lit, Engine, EngineConfig};

/// Every table registers, and registration refuses an unlocked project catalog. Moving
/// `SET lock_configuration=true` after `register_project_tables` turns each table into a
/// registration error here.
#[test]
fn project_tables_register_on_a_locked_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    let data = project.dir.join("data");
    std::fs::write(data.join("a.csv"), "x\n1\n").unwrap();
    if cfg!(feature = "db-connect") {
        let db = data.join("n.duckdb");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 2 AS v; DETACH c",
            quote_lit(db.to_str().unwrap())
        ))
        .unwrap();
        drop(e);
    }
    project
        .add_table(TableDef {
            name: "a".into(),
            source: Source {
                path: Some("data/a.csv".into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: None,
        })
        .unwrap();
    if cfg!(feature = "db-connect") {
        let mut options = std::collections::BTreeMap::new();
        options.insert("table".into(), "t".into());
        options.insert("database_type".into(), "duckdb".into());
        project
            .add_table(TableDef {
                name: "n".into(),
                source: Source {
                    path: Some("data/n.duckdb".into()),
                    ..Default::default()
                },
                format: Format::Sqlite,
                options,
                schema: None,
            })
            .unwrap();
    }
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM a").unwrap().row_count(), 1);
    if cfg!(feature = "db-connect") {
        assert_eq!(engine.query("SELECT v FROM n").unwrap().row_count(), 1);
    }
    assert_eq!(
        engine
            .query("SELECT current_setting('lock_configuration')")
            .unwrap()
            .rows,
        vec![vec![serde_json::json!(true)]]
    );
}
