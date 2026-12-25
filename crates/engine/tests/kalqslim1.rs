#![cfg(not(feature = "db-connect"))]
//! Default-release refusal contract, using synthetic sources only.
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::Engine;
const MESSAGE: &str =
    "Database connections are not available in Kalq 0.1; they arrive in a later version.";
fn refusal(format: Format, duckdb: bool) {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::init(dir.path()).unwrap();
    let engine = Engine::open_memory().unwrap();
    let before = engine
        .query("SELECT * FROM duckdb_databases() ORDER BY database_name")
        .unwrap()
        .rows;
    for source in [
        "data/missing.db",
        "/outside/roots/missing.db",
        "postgres://synthetic.invalid/test",
        "mysql://synthetic.invalid/test",
    ] {
        let table = TableDef {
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
        };
        assert!(engine
            .register_table(&project, &table)
            .unwrap_err()
            .to_string()
            .eq(MESSAGE));
        assert!(kalq_engine::remote::RemoteTable::parse(&table)
            .unwrap_err()
            .to_string()
            .eq(MESSAGE));
        assert_eq!(
            engine
                .inspect_import(&project, &table)
                .unwrap_err()
                .to_string(),
            MESSAGE
        );
        assert_eq!(
            engine
                .validate_csv_types(&project, &table)
                .unwrap_err()
                .to_string(),
            MESSAGE
        );
        assert!(engine.tables().is_empty());
        assert_eq!(
            before,
            engine
                .query("SELECT * FROM duckdb_databases() ORDER BY database_name")
                .unwrap()
                .rows
        );
        let mut saved = project.clone();
        saved.tables.push(table);
        assert!(Engine::open_locked(&saved, &Default::default())
            .err()
            .unwrap()
            .to_string()
            .eq(MESSAGE));
        assert_eq!(Engine::open(&saved).err().unwrap().to_string(), MESSAGE);
        assert_eq!(
            Engine::open_locked_lenient(&saved, &Default::default())
                .err()
                .unwrap()
                .to_string(),
            MESSAGE
        );
        let cfg = kalq_engine::EngineConfig {
            persist: true,
            ..Default::default()
        };
        assert_eq!(
            Engine::open_with(&saved, &cfg).err().unwrap().to_string(),
            MESSAGE
        );
        let text = serde_json::to_string(&saved).unwrap();
        std::fs::write(dir.path().join("project.yaml"), text).unwrap();
        if kalq_core::refuse_database_connections().is_ok() {
            continue; // Core-only feature selection permits loading; engine still refuses above.
        }
        assert!(Project::load(dir.path().join("project.yaml"))
            .unwrap_err()
            .to_string()
            .eq(MESSAGE));
    }
}
#[test]
fn refuses_sqlite() {
    refusal(Format::Sqlite, false);
}
#[test]
fn refuses_duckdb() {
    refusal(Format::Sqlite, true);
}
#[test]
fn refuses_postgres() {
    refusal(Format::Postgres, false);
}
#[test]
fn refuses_mysql() {
    refusal(Format::Mysql, false);
}
#[test]
fn refuses_discovery() {
    let engine = Engine::open_memory().unwrap();
    let before = engine
        .query("SELECT * FROM duckdb_databases() ORDER BY database_name")
        .unwrap()
        .rows;
    for sqlite in [true, false] {
        for path in ["missing.db", "/outside/roots/missing.db"] {
            assert!(engine
                .database_relations(std::path::Path::new(path), sqlite)
                .unwrap_err()
                .to_string()
                .eq(MESSAGE));
            assert_eq!(
                engine
                    .database_tables(std::path::Path::new(path), sqlite)
                    .unwrap_err()
                    .to_string(),
                MESSAGE
            );
            assert_eq!(
                before,
                engine
                    .query("SELECT * FROM duckdb_databases() ORDER BY database_name")
                    .unwrap()
                    .rows
            );
        }
    }
}

#[test]
fn release_database_extensions_are_unavailable() {
    let engine = Engine::open_memory().unwrap();
    assert!(engine.ensure_sqlite().unwrap_err().to_string().eq(MESSAGE));
}

#[test]
fn default_build_disables_database_dispatch() {
    const { assert!(!cfg!(feature = "db-connect")) };
    assert_eq!(
        Engine::open_memory()
            .unwrap()
            .ensure_sqlite()
            .unwrap_err()
            .to_string(),
        MESSAGE
    );
}
