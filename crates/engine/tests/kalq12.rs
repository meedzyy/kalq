//! File-handling findings left open by earlier reviews, and the
//! registration failure naming. Synthetic data in temp folders only.
use kalq_core::{Error, Format, Project, Source, TableDef};
use kalq_engine::{Engine, EngineConfig, RegistrationFailure};

fn table(
    project: &mut Project,
    name: &str,
    path: &str,
    format: Format,
    options: serde_json::Value,
) {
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
            format,
            options,
            schema: None,
        })
        .unwrap();
}

fn open(project: &Project) -> Engine {
    let (engine, errors) = Engine::open_locked_lenient(project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    engine
}

fn write_parquet(path: &std::path::Path, sql: &str) {
    let e = Engine::open_memory().unwrap();
    e.exec(&format!(
        "COPY ({sql}) TO {} (FORMAT parquet)",
        kalq_engine::quote_lit(path.to_str().unwrap())
    ))
    .unwrap();
}

/// N2: a CSV read without a snapshot (`snapshot: false`) is the literal `r[1].csv`, not the
/// `r1.csv` that the same text matches as a glob.
#[test]
fn csv_without_snapshot_reads_the_literal_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/r[1].csv"), "x\n1\n2\n").unwrap();
    std::fs::write(project.dir.join("data/r1.csv"), "x\n9\n").unwrap();
    table(
        &mut project,
        "r",
        "data/r[1].csv",
        Format::Csv,
        serde_json::json!({"snapshot": false}),
    );
    let engine = open(&project);
    assert_eq!(
        engine.query("SELECT sum(x) FROM r").unwrap().rows[0][0],
        serde_json::json!(3)
    );
}

/// N2: Parquet (never snapshotted) reads the literal `p[1].parquet`.
#[test]
fn parquet_reads_the_literal_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    write_parquet(
        &project.dir.join("data/p[1].parquet"),
        "SELECT * FROM range(5) t(x)",
    );
    write_parquet(&project.dir.join("data/p1.parquet"), "SELECT 42 AS x");
    table(
        &mut project,
        "p",
        "data/p[1].parquet",
        Format::Parquet,
        serde_json::json!({}),
    );
    let engine = open(&project);
    assert_eq!(engine.query("SELECT x FROM p").unwrap().row_count(), 5);
}

/// N2: NDJSON without a snapshot reads the literal `j[1].ndjson`.
#[test]
fn json_without_snapshot_reads_the_literal_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(
        project.dir.join("data/j[1].ndjson"),
        "{\"x\":1}\n{\"x\":2}\n",
    )
    .unwrap();
    std::fs::write(project.dir.join("data/j1.ndjson"), "{\"x\":9}\n").unwrap();
    table(
        &mut project,
        "j",
        "data/j[1].ndjson",
        Format::Ndjson,
        serde_json::json!({"snapshot": false}),
    );
    let engine = open(&project);
    assert_eq!(engine.query("SELECT x FROM j").unwrap().row_count(), 2);
}

/// N2: the snapshot of `r[1].csv` fingerprints `r[1].csv` itself, even when a file named like
/// its escaped reader pattern (`r[[]1].csv`) exists: an edit to `r[1].csv` is picked up.
#[test]
fn snapshot_fingerprints_the_literal_file_not_its_escaped_twin() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    std::fs::write(project.dir.join("data/r[1].csv"), "x\n1\n2\n").unwrap();
    std::fs::write(project.dir.join("data/r[[]1].csv"), "x\n7\n").unwrap();
    table(
        &mut project,
        "r",
        "data/r[1].csv",
        Format::Csv,
        serde_json::json!({}),
    );
    let engine = open(&project);
    assert_eq!(engine.query("SELECT x FROM r").unwrap().row_count(), 2);
    drop(engine);
    std::fs::write(project.dir.join("data/r[1].csv"), "x\n1\n2\n3\n4\n").unwrap();
    let engine = open(&project);
    assert_eq!(engine.query("SELECT x FROM r").unwrap().row_count(), 4);
}

/// namespaces compare with ASCII case folding, like table names.
#[test]
fn registration_failure_namespace_folds_ascii_case_only() {
    let f = RegistrationFailure {
        schema: Some("Straße".into()),
        name: "T".into(),
        error: Error::Invalid("x".into()),
    };
    assert!(f.is_for(Some("STRAßE"), "t"));
    // Unicode-only case pairs are distinct, as for table names.
    let g = RegistrationFailure {
        schema: Some("Ä".into()),
        name: "Ä".into(),
        error: Error::Invalid("x".into()),
    };
    assert_eq!(g.is_for(Some("ä"), "Ä"), "Ä".eq_ignore_ascii_case("ä"));
    assert!(!g.is_for(Some("ä"), "Ä"));
}

/// the strict open names the failing table with its namespace.
#[test]
fn strict_open_error_names_the_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    project
        .add_table(TableDef {
            name: "T".into(),
            source: Source {
                path: Some("data/missing.csv".into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: Some("ns".into()),
        })
        .unwrap();
    let err = match Engine::open_with(&project, &EngineConfig::default()) {
        Ok(_) => panic!("a missing table file must fail the strict open"),
        Err(e) => e.to_string(),
    };
    assert!(err.contains("table 'ns.T'"), "{err}");
}
