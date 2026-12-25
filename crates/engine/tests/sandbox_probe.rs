//! Does DuckDB's own access lock hold for saved SQL?
use kalq_core::Project;
use kalq_engine::{quote_lit, Engine, EngineConfig};

#[test]
fn locked_connection_reads_only_the_allowed_directory() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.csv"), "x\n1\n").unwrap();
    let e = Engine::open_memory().unwrap();
    let dir = kalq_engine::paths::canonical(d.path()).unwrap();
    e.exec(&format!("SET allowed_directories=['{}']", dir.display()))
        .unwrap();
    e.exec("SET enable_external_access=false").unwrap();
    let inside = format!("SELECT * FROM read_csv('{}/a.csv')", dir.display());
    assert_eq!(e.query(&inside).unwrap().rows.len(), 1);
    for bad in [
        "SELECT * FROM read_text('/etc/hostname')".to_string(),
        format!(
            "SELECT * FROM read_csv('{}/../../etc/hostname')",
            dir.display()
        ),
        "SELECT * FROM glob('/home/*')".to_string(),
        "SET enable_external_access=true".to_string(),
        "SET allowed_directories=['/']".to_string(),
        "INSTALL httpfs".to_string(),
    ] {
        assert!(e.query(&bad).is_err(), "{bad}");
    }
}

#[test]
fn project_connection_confines_reads_to_its_canonical_directory() {
    let fixture = tempfile::tempdir().unwrap();
    let project_dir = fixture.path().join("team's project");
    let project = Project::init(&project_dir).unwrap();
    let inside = project_dir.join("data/local.csv");
    let outside = fixture.path().join("peer.csv");
    std::fs::write(&inside, "x\n1\n").unwrap();
    std::fs::write(&outside, "x\n2\n").unwrap();

    let (engine, errors) = Engine::open_locked_lenient(&project, &EngineConfig::default()).unwrap();
    assert!(errors.is_empty());
    assert_eq!(
        engine
            .query("SELECT current_setting('enable_external_access')")
            .unwrap()
            .rows,
        vec![vec![serde_json::json!(false)]]
    );
    let read = |path: &std::path::Path| {
        engine.query(&format!(
            "SELECT * FROM read_csv({})",
            quote_lit(path.to_str().unwrap())
        ))
    };
    assert_eq!(read(&inside).unwrap().row_count(), 1);
    assert!(read(&outside).is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let local_link = project_dir.join("local-link.csv");
        symlink(&inside, &local_link).unwrap();
        assert_eq!(read(&local_link).unwrap().row_count(), 1);
        let external_link = project_dir.join("data/external-link.csv");
        symlink(&outside, &external_link).unwrap();
        assert!(read(&external_link).is_err());
        let external_dir_link = project_dir.join("linked-data");
        symlink(fixture.path(), &external_dir_link).unwrap();
        assert!(read(&external_dir_link.join("peer.csv")).is_err());
    }
}
