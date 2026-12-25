//! Columnar snapshots (Air side) on the locked project catalog (HEAD side).
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::{Engine, EngineConfig};

fn csv_project(dir: &std::path::Path) -> Project {
    let mut project = Project::init(dir.join("p")).unwrap();
    std::fs::write(project.dir.join("data/a.csv"), "x,y\n1,a\n2,b\n").unwrap();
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
    project
}

/// A CSV table on the locked catalog is served from a snapshot inside `.cache/snapshots`.
#[test]
fn locked_catalog_reads_csv_through_a_project_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM a").unwrap().row_count(), 2);
    let snaps: Vec<_> = std::fs::read_dir(project.dir.join(".cache/snapshots"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".parquet"))
        .collect();
    assert_eq!(snaps.len(), 1, "{snaps:?}");
}

/// A `.cache/snapshots` link that leaves the project is refused: the table does not
/// register and nothing is written at the link target.
#[cfg(unix)]
#[test]
fn locked_catalog_refuses_snapshot_dir_linked_outside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(project.dir.join(".cache")).unwrap();
    std::os::unix::fs::symlink(&outside, project.dir.join(".cache/snapshots")).unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].1.to_string().contains("snapshot directory"),
        "{errors:?}"
    );
    assert!(engine.query("SELECT x FROM a").is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

// ---------------------------------------------------------------- upload staging

fn table(project: &mut Project, name: &str, path: &str, options: serde_json::Value) {
    let options = options
        .as_object()
        .map(|o| o.clone().into_iter().collect())
        .unwrap_or_default();
    project
        .add_table(TableDef {
            name: name.into(),
            source: Source {
                path: Some(path.into()),
                ..Default::default()
            },
            format: Format::Csv,
            options,
            schema: None,
        })
        .unwrap();
}

fn snapshot_files(project: &Project, ext: &str) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(project.dir.join(".cache/snapshots"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(ext))
        .collect();
    v.sort();
    v
}

/// A2: `.cache` linked to the project's `data/` (an allowed folder inside the project) is
/// refused, and no `snapshots` folder is created in `data/`.
#[cfg(unix)]
#[test]
fn snapshot_dir_refuses_cache_linked_into_data() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    let _ = std::fs::remove_dir_all(project.dir.join(".cache"));
    std::os::unix::fs::symlink(project.dir.join("data"), project.dir.join(".cache")).unwrap();
    let (_engine, errors) =
        Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].1.to_string().contains("snapshot directory"),
        "{errors:?}"
    );
    assert!(!project.dir.join("data/snapshots").exists());
}

/// A2: `.cache` linked outside the project: the catalog refuses to open (HEAD's spill check)
/// and nothing is created at the link target.
#[cfg(unix)]
#[test]
fn snapshot_dir_refuses_cache_linked_outside() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let _ = std::fs::remove_dir_all(project.dir.join(".cache"));
    std::os::unix::fs::symlink(&outside, project.dir.join(".cache")).unwrap();
    let opened = Engine::open_locked_lenient(&project, &EngineConfig::default());
    let refused = match &opened {
        Err(_) => true,
        Ok((_, errors)) => !errors.is_empty(),
    };
    assert!(refused);
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

/// A1: tampered snapshot metadata cannot inject SQL through `casts`; the snapshot is rebuilt.
#[test]
fn tampered_snapshot_meta_cannot_inject_sql() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/b.csv"), "x\ntrue\nfalse\n").unwrap();
    table(&mut project, "b", "data/b.csv", serde_json::json!({}));
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    drop(engine);
    let metas = snapshot_files(&project, ".json");
    assert_eq!(metas.len(), 1, "{metas:?}");
    let pq = snapshot_files(&project, ".parquet")[0].clone();
    let pwn = project.dir.join("data/pwn.csv");
    let p = pq.display();
    let ty = format!(
        "BOOLEAN) AS \"x\") FROM read_parquet('{p}'); COPY (SELECT 1 AS a) TO '{}'; \
         SELECT * REPLACE (CAST(trim(\"x\") AS BOOLEAN",
        pwn.display()
    );
    let meta = serde_json::json!({"demoted": {}, "casts": {"x": ty}, "warnings": []});
    std::fs::write(&metas[0], meta.to_string()).unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!pwn.exists(), "snapshot metadata ran SQL");
    assert_eq!(
        engine.query("SELECT x FROM b WHERE x").unwrap().row_count(),
        1
    );
}

/// A1: a snapshot file replaced by a symbolic link is not read through the link.
#[cfg(unix)]
#[test]
fn symlinked_snapshot_parquet_is_rebuilt_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    drop(Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap());
    let pq = snapshot_files(&project, ".parquet")[0].clone();
    // Another parquet file inside an allowed folder with different rows.
    let other = project.dir.join("data/other.parquet");
    let e = Engine::open_memory().unwrap();
    e.exec(&format!(
        "COPY (SELECT 'z' AS x, 'z' AS y) TO '{}' (FORMAT parquet)",
        other.display()
    ))
    .unwrap();
    std::fs::remove_file(&pq).unwrap();
    std::os::unix::fs::symlink(&other, &pq).unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM a").unwrap().row_count(), 2);
    assert!(!pq.symlink_metadata().unwrap().file_type().is_symlink());
}

/// A3: garbage collection never writes through a dangling `.superseded` link.
#[cfg(unix)]
#[test]
fn gc_does_not_follow_dangling_superseded_link() {
    let dir = tempfile::tempdir().unwrap();
    let project = csv_project(dir.path());
    drop(Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap());
    let old = snapshot_files(&project, ".parquet")[0].clone();
    let outside = dir.path().join("outside-marker");
    std::os::unix::fs::symlink(&outside, format!("{}.superseded", old.display())).unwrap();
    // A new source fingerprint retires the old snapshot.
    std::fs::write(project.dir.join("data/a.csv"), "x,y\n1,a\n2,b\n3,c\n").unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM a").unwrap().row_count(), 3);
    assert!(
        std::fs::symlink_metadata(&outside).is_err(),
        "gc wrote through the link"
    );
}

/// A4: a BOOLEAN-typed snapshot column holding '' (kept as text by `nullstr`) reads as NULL.
#[test]
fn boolean_snapshot_column_with_empty_strings_reads_as_null() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    // The empty cell sits past the sniffer's sample, so the column is sniffed BOOLEAN.
    let mut csv = String::from("a,b\n");
    for i in 0..30_000 {
        csv.push_str(&format!(
            "{i},{}\n",
            if i % 2 == 0 { "true" } else { "false" }
        ));
    }
    csv.push_str("30000,\n");
    std::fs::write(project.dir.join("data/f.csv"), csv).unwrap();
    table(
        &mut project,
        "f",
        "data/f.csv",
        serde_json::json!({"nullstr": "NA"}),
    );
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let r = engine
        .query("SELECT count(*) FILTER (WHERE b), count(*) FILTER (WHERE b IS NULL) FROM f")
        .unwrap();
    assert_eq!(
        r.rows[0],
        vec![serde_json::json!(15_000), serde_json::json!(1)]
    );
}

/// A6: a literal file name with glob characters is read as that file.
#[test]
fn literal_file_name_with_glob_characters_registers() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/report[2025].csv"), "x\n1\n2\n").unwrap();
    table(
        &mut project,
        "r",
        "data/report[2025].csv",
        serde_json::json!({}),
    );
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM r").unwrap().row_count(), 2);
}

/// A6: the snapshot key of a literal `r[1].csv` does not fingerprint the unrelated `r1.csv`
/// that the same text matches as a glob (a change there must not rebuild the snapshot).
#[test]
fn literal_glob_characters_fingerprint_only_that_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/r[1].csv"), "x\n1\n2\n").unwrap();
    std::fs::write(project.dir.join("data/r1.csv"), "x\n9\n").unwrap();
    table(&mut project, "r", "data/r[1].csv", serde_json::json!({}));
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM r").unwrap().row_count(), 2);
    drop(engine);
    std::fs::write(project.dir.join("data/r1.csv"), "x\n9\n8\n7\n").unwrap();
    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(engine.query("SELECT x FROM r").unwrap().row_count(), 2);
    assert_eq!(snapshot_files(&project, ".parquet").len(), 1);
}
