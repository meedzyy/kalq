//! outside files are copied into the project on
//! request, never bundled in place. Synthetic data in temp folders only.
use kalq_cli::ops::{self, ImportArgs};
use kalq_cli::Ctx;
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::{quote_lit, Engine, EngineConfig};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `<tmp>/proj` with table `A(x)` in `data/`, and an `outside/` folder with a secret CSV.
fn fixture() -> (tempfile::TempDir, PathBuf, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(root.join("a.csv"), "x\n1\n2\n").unwrap();
    std::fs::create_dir_all(dir.path().join("outside")).unwrap();
    std::fs::write(dir.path().join("outside/secret.csv"), "s\noutside-secret\n").unwrap();
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: root.join("a.csv").display().to_string(),
            name: Some("A".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (dir, root, ctx)
}

/// Append `t` to the saved project.yaml (bypassing the import checks, like a hand edit).
fn add_raw_table(root: &Path, t: TableDef) {
    let mut p = Project::load(root).unwrap();
    p.add_table(t).unwrap();
    p.save().unwrap();
}

fn csv_table(name: &str, path: &str, schema: Option<&str>) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: BTreeMap::new(),
        schema: schema.map(Into::into),
    }
}

/// `outside_sources` lists the tables a bundle would have to read outside the project.
#[test]
fn outside_sources_lists_tables_reading_outside_files() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv", None));
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let outside = ops::outside_sources(&ctx);
    assert_eq!(outside.len(), 1, "{outside:?}");
    assert_eq!(outside[0].table, "Ext");
}

/// Accepting the offer copies the outside files into `data/`, points the tables at the
/// copies, makes them available to project SQL, and the bundle then succeeds.
#[test]
fn copy_outside_sources_copies_into_data_then_bundles() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv", None));
    if cfg!(feature = "db-connect") {
        let db = dir.path().join("outside/x.duckdb");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 'db-row' AS s; DETACH c",
            quote_lit(db.to_str().unwrap())
        ))
        .unwrap();
        drop(e);
        let mut options = BTreeMap::new();
        options.insert("table".into(), "t".into());
        options.insert("remote_schema".into(), "main".into());
        options.insert("database_type".into(), "duckdb".into());
        add_raw_table(
            &root,
            TableDef {
                name: "ExtDb".into(),
                source: Source {
                    db: Some("../outside/x.duckdb".into()),
                    ..Default::default()
                },
                format: Format::Sqlite,
                options,
                schema: None,
            },
        );
    }
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let secret = std::fs::read(dir.path().join("outside/secret.csv")).unwrap();
    let copied = ops::copy_outside_sources(&mut ctx).unwrap();
    assert_eq!(
        copied.len(),
        if cfg!(feature = "db-connect") { 2 } else { 1 },
        "{copied:?}"
    );
    for c in &copied {
        assert!(c.to.starts_with("data/"), "{c:?}");
        let f = root.join(&c.to);
        assert!(f.symlink_metadata().unwrap().file_type().is_file());
    }
    let ext = ctx.project.table("Ext").unwrap();
    let to = ext.source.path.clone().unwrap();
    assert!(to.starts_with("data/"), "{to}");
    assert_eq!(std::fs::read(root.join(&to)).unwrap(), secret);
    if cfg!(feature = "db-connect") {
        assert!(ctx
            .project
            .table("ExtDb")
            .unwrap()
            .source
            .db
            .as_deref()
            .is_some_and(|d| d.starts_with("data/")));
    }
    // Saved, and the outside originals are untouched.
    let saved = Project::load(&root).unwrap();
    assert_eq!(
        saved.table("Ext").unwrap().source.path.as_deref(),
        Some(&*to)
    );
    assert_eq!(
        std::fs::read(dir.path().join("outside/secret.csv")).unwrap(),
        secret
    );
    assert_eq!(
        ctx.engine.query("SELECT s FROM Ext").unwrap().row_count(),
        1
    );
    if cfg!(feature = "db-connect") {
        assert_eq!(
            ctx.engine.query("SELECT s FROM ExtDb").unwrap().row_count(),
            1
        );
    }
    assert!(ops::outside_sources(&ctx).is_empty());
    let out = dir.path().join("b.zip");
    let b = ops::bundle(&ctx, &out).unwrap();
    assert!(b.files > 0 && out.exists());
}

/// A `data/` entry that links outside the project is copied as a new plain file; the link
/// itself is left alone.
#[cfg(unix)]
#[test]
fn copy_outside_sources_replaces_a_data_link_with_a_copy() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    std::os::unix::fs::symlink(
        dir.path().join("outside/secret.csv"),
        root.join("data/evil.csv"),
    )
    .unwrap();
    add_raw_table(&root, csv_table("Evil", "data/evil.csv", None));
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let copied = ops::copy_outside_sources(&mut ctx).unwrap();
    assert_eq!(copied.len(), 1);
    let to = ctx
        .project
        .table("Evil")
        .unwrap()
        .source
        .path
        .clone()
        .unwrap();
    assert_ne!(to, "data/evil.csv");
    assert!(root
        .join(&to)
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_file());
    assert!(root
        .join("data/evil.csv")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    let out = dir.path().join("b.zip");
    assert!(ops::bundle(&ctx, &out).is_ok());
}

/// The copy changes the project, so a read-only session refuses it.
#[test]
fn copy_outside_sources_is_refused_read_only() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv", None));
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), true).unwrap();
    let err = ops::copy_outside_sources(&mut ctx).unwrap_err();
    assert_eq!(err.code, "read_only", "{err}");
    assert!(ctx
        .project
        .table("Ext")
        .unwrap()
        .source
        .path
        .as_deref()
        .is_some_and(|p| p.starts_with("..")));
}
