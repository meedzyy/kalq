#![cfg(not(feature = "db-connect"))]
use kalq_core::{Format, Project, Source, TableDef, DATABASE_UNAVAILABLE};
#[tokio::test]
async fn studio_refuses_database_projects_before_binding() {
    for (format, duckdb, source) in [
        (Format::Sqlite, false, "/outside/roots/missing.sqlite"),
        (Format::Sqlite, true, "missing.duckdb"),
        (Format::Postgres, false, "postgres://synthetic.invalid/test"),
        (Format::Mysql, false, "mysql://synthetic.invalid/test"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::init(dir.path()).unwrap();
        project.tables.push(TableDef {
            name: "t".into(),
            schema: None,
            format,
            source: Source {
                db: Some(source.into()),
                ..Default::default()
            },
            options: if duckdb {
                [("database_type".into(), serde_json::json!("duckdb"))].into()
            } else {
                Default::default()
            },
        });
        std::fs::write(
            dir.path().join(kalq_core::PROJECT_FILE),
            serde_yaml::to_string(&project).unwrap(),
        )
        .unwrap();
        assert_eq!(
            kalq_server::start(dir.path(), 0)
                .await
                .err()
                .unwrap()
                .to_string(),
            DATABASE_UNAVAILABLE
        );
    }
}
