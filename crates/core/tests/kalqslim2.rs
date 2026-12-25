#![cfg(not(feature = "db-connect"))]
use kalq_core::{Error, Format, Source, TableDef};
#[test]
fn mixed_database_sources_refuse() {
    for source in [
        Source {
            db: Some("synthetic".into()),
            path: Some("data/a.csv".into()),
            ..Default::default()
        },
        Source {
            db: Some("synthetic".into()),
            url: Some("https://example.invalid/a.csv".into()),
            ..Default::default()
        },
        Source {
            path: Some(" SqLiTe:///missing ".into()),
            ..Default::default()
        },
        Source {
            url: Some("duckdb:///missing".into()),
            ..Default::default()
        },
    ] {
        let table = TableDef {
            name: "t".into(),
            format: Format::Csv,
            source,
            options: Default::default(),
            schema: None,
        };
        assert!(matches!(
            kalq_core::refuse_database(&table),
            Err(Error::DatabaseUnavailable)
        ));
    }
}

#[test]
fn config_aliases_and_env_placeholders_refuse() {
    for format in [
        "postgres",
        "postgresql",
        "mysql",
        "sqlite",
        "sqlite3",
        "duckdb",
        "csv",
    ] {
        for extra in [
            "",
            "      path: data/a.csv\n",
            "      url: https://example.invalid/a.csv\n",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let yaml = format!("name: synthetic\ntables:\n  - name: t\n    format: {format}\n    source:\n      db: '${{KALQ_SYNTHETIC_DB}}'\n{extra}");
            std::fs::write(dir.path().join("project.yaml"), yaml).unwrap();
            assert!(
                matches!(
                    kalq_core::Project::load(dir.path()),
                    Err(Error::DatabaseUnavailable)
                ),
                "{format}: {extra}"
            );
        }
    }
}

#[test]
fn url_suffix_uses_only_the_path() {
    for url in [
        "https://example.com?source=exports/data.db",
        "https://api.example.com#ref/archive.sqlite",
        "http://example.com?x=a/b.db",
        "s3://bucket#x/a.sqlite",
        "data?.csv",
    ] {
        assert!(!kalq_core::database_path(url), "{url}");
    }
    for path in [
        "https://example.com/data.db",
        "https://example.com/x.sqlite?y=1",
        "x.db?y",
    ] {
        assert!(kalq_core::database_path(path), "{path}");
    }
}

#[test]
fn database_formats_with_path_only_refuse() {
    for format in ["sqlite", "postgres", "mysql"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("project.yaml"), format!("name: synthetic\ntables:\n  - name: t\n    format: {format}\n    source:\n      path: data/missing.csv\n")).unwrap();
        assert!(matches!(
            kalq_core::Project::load(dir.path()),
            Err(Error::DatabaseUnavailable)
        ));
    }
}
