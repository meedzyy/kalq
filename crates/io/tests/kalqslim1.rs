#![cfg(not(feature = "db-connect"))]
use kalq_core::{Format, Project, Source, TableDef, DATABASE_UNAVAILABLE};
use kalq_io::{export_bundle, import_file, import_file_with_format, BundleExtras, ImportMode};
#[test]
fn io_refuses_database_import_before_file_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path()).unwrap();
    for path in [
        "missing.sqlite",
        "missing.duckdb",
        "/outside/roots/missing.db",
    ] {
        assert_eq!(
            import_file(&mut project, std::path::Path::new(path), "t")
                .unwrap_err()
                .to_string(),
            DATABASE_UNAVAILABLE
        );
        assert!(project.tables.is_empty());
    }
    for format in [Format::Sqlite, Format::Postgres, Format::Mysql] {
        assert_eq!(
            import_file_with_format(
                &mut project,
                std::path::Path::new("/outside/roots/missing.csv"),
                "t",
                ImportMode::Copy,
                Some(format)
            )
            .unwrap_err()
            .to_string(),
            DATABASE_UNAVAILABLE
        );
        assert!(project.tables.is_empty());
    }
}
#[test]
fn bundle_refuses_database_sources_before_filesystem_setup() {
    let dir = tempfile::tempdir().unwrap();
    for format in [Format::Sqlite, Format::Postgres, Format::Mysql] {
        let mut project = Project::new("synthetic", dir.path());
        project.tables.push(TableDef {
            name: "t".into(),
            schema: None,
            format,
            source: Source {
                db: Some("/outside/roots/missing.db".into()),
                ..Default::default()
            },
            options: Default::default(),
        });
        let out = dir.path().join("not-created/bundle.zip");
        assert_eq!(
            export_bundle(&project, &out, &BundleExtras::default())
                .unwrap_err()
                .to_string(),
            DATABASE_UNAVAILABLE
        );
        assert!(!out.parent().unwrap().exists());
    }
}
