#![cfg(feature = "db-connect")]
//! does the SQLite scanner honour the project-scoped file access of the
//! locked project engine? Synthetic SQLite files only, in temp folders.
#[path = "support/database.rs"]
mod database;
#[path = "support/sqlite.rs"]
mod sqlite;

use kalq_core::Project;
use kalq_engine::{quote_lit, Engine, EngineConfig};
use std::path::Path;

/// Write a one-row SQLite database with table `t(v)` holding `value`.
fn sqlite_file(path: &Path, value: i64, cfg: &EngineConfig) {
    let e = Engine::open_memory_with(cfg).unwrap();
    e.ensure_sqlite().unwrap();
    e.exec(&format!(
        "ATTACH {} AS s (TYPE sqlite); CREATE TABLE s.t AS SELECT {value} AS v; DETACH s",
        quote_lit(path.to_str().unwrap())
    ))
    .unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    project: Project,
    inside: std::path::PathBuf,
    outside: std::path::PathBuf,
    linked: std::path::PathBuf,
}

fn fixture(cfg: &EngineConfig) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("proj");
    let project = Project::init(&project_dir).unwrap();
    let inside = project_dir.join("data/inside.sqlite");
    let outside = dir.path().join("outside.sqlite");
    sqlite_file(&inside, 1, cfg);
    sqlite_file(&outside, 2, cfg);
    let linked = project_dir.join("data/linked.sqlite");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &linked).unwrap();
    Fixture {
        _dir: dir,
        project,
        inside,
        outside,
        linked,
    }
}

fn probes(path: &Path) -> Vec<(String, String)> {
    let p = quote_lit(path.to_str().unwrap());
    vec![
        (
            "sqlite_scan".into(),
            format!("SELECT * FROM sqlite_scan({p}, 't')"),
        ),
        ("sqlite_attach".into(), format!("CALL sqlite_attach({p})")),
        (
            "ATTACH TYPE sqlite".into(),
            format!("ATTACH {p} AS probe (TYPE sqlite, READ_ONLY); SELECT * FROM probe.t"),
        ),
        (
            "ATTACH sqlite: prefix".into(),
            format!(
                "ATTACH {} AS probe2 (READ_ONLY); SELECT * FROM probe2.t",
                quote_lit(&format!("sqlite:{}", path.display()))
            ),
        ),
    ]
}

/// The project engine must not be able to open SQLite files outside the project, directly or
/// through a symlink inside `data/`.
#[test]
fn project_engine_cannot_scan_sqlite_outside_the_project() {
    let scanner = sqlite::Fixture::current();
    if !scanner.pinned {
        let work = tempfile::tempdir().unwrap();
        let p = Project::init(work.path().join("project")).unwrap();
        let (engine, _) = Engine::open_locked(&p, &scanner.config()).unwrap();
        let outside = work.path().join("outside.sqlite");
        database::write_minimal_sqlite(&outside);
        let error = engine
            .database_tables(&outside, true)
            .unwrap_err()
            .to_string();
        assert!(error.contains("allowed by PathPolicy"), "{error}");
        engine
            .query("SELECT * FROM information_schema.tables")
            .unwrap();
        return;
    }
    let cfg = scanner.config();
    let f = fixture(&cfg);
    let (engine, errors) = Engine::open_locked_lenient(&f.project, &cfg).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let mut targets = vec![("outside", f.outside.clone())];
    if cfg!(unix) {
        targets.push(("symlinked", f.linked.clone()));
    }
    for (what, path) in targets {
        for (name, sql) in probes(&path) {
            let err = match engine.exec(&sql) {
                Ok(()) => panic!("{name} read the {what} SQLite file: {sql}"),
                Err(e) => e.to_string(),
            };
            // Refused by the file access settings, not by a missing function or parse error.
            assert!(
                err.contains("Permission Error") || err.contains("disabled by configuration"),
                "{name} on the {what} file failed for another reason: {err}"
            );
        }
    }
    // Positive control: the scanner is loaded and reads the same shapes inside `data/`.
    let inside = quote_lit(f.inside.to_str().unwrap());
    assert_eq!(
        engine
            .query(&format!("SELECT v FROM sqlite_scan({inside}, 't')"))
            .unwrap()
            .rows,
        vec![vec![serde_json::json!(1)]]
    );
    engine
        .exec(&format!("ATTACH {inside} AS ok (TYPE sqlite, READ_ONLY)"))
        .unwrap();
    assert_eq!(engine.query("SELECT v FROM ok.t").unwrap().row_count(), 1);
}

/// SQLite import keeps working: a project table can still come from a SQLite file inside the
/// project (registered by the restricted inspection path, not by scanner calls in saved SQL).
#[test]
fn project_sqlite_table_still_registers() {
    let scanner = sqlite::Fixture::current();
    if !scanner.pinned {
        let work = tempfile::tempdir().unwrap();
        let mut p = Project::init(work.path().join("project")).unwrap();
        database::write_minimal_sqlite(&p.dir.join("data/inside.sqlite"));
        p.add_table(kalq_core::TableDef {
            name: "inside".into(),
            source: kalq_core::Source {
                path: Some("data/inside.sqlite".into()),
                ..Default::default()
            },
            format: kalq_core::Format::Sqlite,
            options: [("table".into(), "items".into())].into(),
            schema: None,
        })
        .unwrap();
        let (_, failures) = Engine::open_locked(&p, &scanner.config()).unwrap();
        assert_eq!(failures.len(), 1);
        scanner.assert_unavailable(&failures[0].error);
        return;
    }
    let cfg = scanner.config();
    let f = fixture(&cfg);
    let mut project = f.project.clone();
    let mut options = std::collections::BTreeMap::new();
    options.insert("table".into(), "t".into());
    project
        .add_table(kalq_core::TableDef {
            name: "inside".into(),
            source: kalq_core::Source {
                path: Some(f.inside.to_string_lossy().into_owned()),
                ..Default::default()
            },
            format: kalq_core::Format::Sqlite,
            options,
            schema: None,
        })
        .unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &cfg).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        engine.query("SELECT v FROM inside").unwrap().rows,
        vec![vec![serde_json::json!(1)]]
    );
}
