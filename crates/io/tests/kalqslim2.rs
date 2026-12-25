#![cfg(not(feature = "db-connect"))]
use kalq_core::{Error, Project};
#[test]
fn database_headers_refuse_before_copy() {
    for bytes in [
        b"SQLite format 3\0synthetic".as_slice(),
        b"12345678DUCKsynthetic".as_slice(),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut project = Project::init(dir.path().join("project")).unwrap();
        let source = dir.path().join("History");
        std::fs::write(&source, bytes).unwrap();
        assert!(matches!(
            kalq_io::import_file(&mut project, &source, ""),
            Err(Error::DatabaseUnavailable)
        ));
        assert!(project.tables.is_empty());
        assert!(!project.dir.join("data/History").exists());
    }
}

#[test]
fn database_uri_refuses_before_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("project")).unwrap();
    for source in [" PoStGrEs://synthetic.invalid/test ", "sqlite:///missing"] {
        assert!(matches!(
            kalq_io::import_file(&mut project, std::path::Path::new(source), "t"),
            Err(Error::DatabaseUnavailable)
        ));
    }
}
