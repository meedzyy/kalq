//! Review findings. Synthetic data only, in temp folders.
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/database.rs"]
mod database;
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/sqlite.rs"]
mod sqlite;

use kalq_cli::ops::{self, ImportArgs};
use kalq_cli::Ctx;
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::EngineConfig;
#[cfg(feature = "db-connect")]
use kalq_engine::{quote_lit, Engine};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(feature = "db-connect")]
fn lit(p: &Path) -> String {
    quote_lit(p.to_str().unwrap())
}

/// `<tmp>/proj` with table `A(x)` in `data/`, a CSV in the project root, and an `outside/`
/// folder with a secret CSV.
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

fn import_link(
    ctx: &mut Ctx,
    path: &Path,
    name: &str,
    namespace: Option<&str>,
) -> kalq_cli::Result<ops::ImportOut> {
    ops::import(
        ctx,
        &ImportArgs {
            path: path.display().to_string(),
            name: Some(name.into()),
            namespace: namespace.map(Into::into),
            link: true,
            ..Default::default()
        },
    )
}

/// Append `t` to the saved project.yaml (bypassing the import checks, like a hand edit).
fn add_raw_table(root: &Path, t: TableDef) {
    let mut p = Project::load(root).unwrap();
    p.add_table(t).unwrap();
    p.save().unwrap();
}

fn csv_table(name: &str, path: &str) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: BTreeMap::new(),
        schema: None,
    }
}

/// Bundle must be refused, write nothing, and the secret must not be in any output.
fn assert_bundle_refused(root: &Path, out: &Path) -> String {
    let ctx = Ctx::open(root, &EngineConfig::default(), false).unwrap();
    let r = ops::bundle(&ctx, out);
    let err = match r {
        Ok(b) => {
            let bytes = std::fs::read(out).unwrap_or_default();
            panic!(
                "bundle succeeded with {} files ({} bytes); it read an outside source",
                b.files,
                bytes.len()
            );
        }
        Err(e) => e,
    };
    assert!(!out.exists(), "a refused bundle left {}", out.display());
    err.message
}

// ------------------------------------------------------------ P1 bundle containment

/// A project table whose `source.path` leaves the project is not read into a bundle.
#[test]
fn bundle_refuses_a_table_with_an_external_source_path() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv"));
    let msg = assert_bundle_refused(&root, &dir.path().join("b.zip"));
    assert!(msg.contains("outside the project"), "{msg}");
}

/// A project table whose database (`source.db`) leaves the project is not read into a bundle.
#[test]
#[cfg(feature = "db-connect")]
fn bundle_refuses_a_table_with_an_external_db() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    let db = dir.path().join("outside/x.duckdb");
    let e = Engine::open_memory().unwrap();
    e.exec(&format!(
        "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 'db-secret' AS s; DETACH c",
        lit(&db)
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
    let msg = assert_bundle_refused(&root, &dir.path().join("b.zip"));
    assert!(msg.contains("outside the project"), "{msg}");
}

/// A file in `data/` that is a symlink to a file outside the project is not bundled.
#[cfg(unix)]
#[test]
fn bundle_refuses_a_data_symlink_that_leaves_the_project() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    std::os::unix::fs::symlink(
        dir.path().join("outside/secret.csv"),
        root.join("data/evil.csv"),
    )
    .unwrap();
    add_raw_table(&root, csv_table("Evil", "data/evil.csv"));
    let msg = assert_bundle_refused(&root, &dir.path().join("b.zip"));
    assert!(msg.contains("outside the project"), "{msg}");
}

/// A SQLite table that also names a URL would be read on the network engine, where the
/// SQLite scanner's own file access is not covered by the disabled local file system.
/// Bundling refuses it before any engine opens the database.
#[test]
#[cfg(feature = "db-connect")]
fn bundle_refuses_a_sqlite_table_on_the_network_engine() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    let db = dir.path().join("outside/s.sqlite");
    // The fixture is made with DuckDB's own sqlite extension (no sqlite3 CLI), and
    // the test fails rather than skips when it cannot be made.
    let sqlite = sqlite::Fixture::current();
    let e = Engine::open_memory_with(&sqlite.config()).unwrap();
    let table = if sqlite.pinned {
        e.ensure_sqlite()
            .expect("SQLite extension via pinned shipped file");
        e.exec(&format!(
            "ATTACH {} AS s (TYPE sqlite); CREATE TABLE s.t(s TEXT); \
             INSERT INTO s.t VALUES ('sqlite-secret'); DETACH s",
            lit(&db)
        ))
        .expect("SQLite fixture via DuckDB's sqlite extension");
        "t"
    } else {
        sqlite.assert_unavailable(e.ensure_sqlite().unwrap_err());
        // The bundle must still reject the mixed source on platforms without the scanner.
        database::write_minimal_sqlite(&db);
        "items"
    };
    drop(e);
    let mut options = BTreeMap::new();
    options.insert("table".into(), table.into());
    add_raw_table(
        &root,
        TableDef {
            name: "Net".into(),
            source: Source {
                url: Some("https://example.invalid/s.sqlite".into()),
                db: Some(db.display().to_string()),
                ..Default::default()
            },
            format: Format::Sqlite,
            options,
            schema: None,
        },
    );
    let msg = assert_bundle_refused(&root, &dir.path().join("b.zip"));
    assert!(msg.contains("SQLite") && msg.contains("URL"), "{msg}");
}

/// Ordinary project tables (in `data/` and linked in the project root) still bundle.
#[test]
fn bundle_still_packs_project_tables() {
    let (dir, root, mut ctx) = fixture();
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    import_link(&mut ctx, &root.join("linked.csv"), "L", None).unwrap();
    let out = dir.path().join("b.zip");
    let b = ops::bundle(&ctx, &out).unwrap();
    assert!(b.files > 0);
    assert!(out.exists());
}

// ------------------------------------------------------------ P2 reopen_and_verify

/// Point `.cache` outside the project so the next catalog rebuild fails.
#[cfg(unix)]
fn break_reopen(dir: &Path, root: &Path) {
    let cache = root.join(".cache");
    if cache.symlink_metadata().is_ok() {
        std::fs::rename(&cache, dir.join("old-cache")).unwrap();
    }
    std::fs::create_dir_all(dir.join("outside/cache")).unwrap();
    std::os::unix::fs::symlink(dir.join("outside/cache"), &cache).unwrap();
}

/// When the catalog rebuild itself fails, project.yaml and `ctx.project` are restored and
/// the session's warnings are kept.
#[cfg(unix)]
#[test]
fn failed_reopen_rolls_back_the_project() {
    let (dir, root, mut ctx) = fixture();
    ctx.warnings.push("earlier warning".into());
    let warnings = ctx.warnings.clone();
    let yaml = std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap();
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    break_reopen(dir.path(), &root);
    let err = import_link(&mut ctx, &root.join("linked.csv"), "L", None)
        .map(|o| o.table)
        .expect_err("the catalog rebuild must fail");
    assert!(err.message.contains("spill directory"), "{err}");
    assert!(ctx.project.table("L").is_none());
    assert_eq!(
        std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap(),
        yaml
    );
    assert_eq!(ctx.warnings, warnings);
    // With `.cache` put back, the session still works on the previous catalog.
    std::fs::remove_file(root.join(".cache")).unwrap();
    std::fs::rename(dir.path().join("old-cache"), root.join(".cache")).unwrap();
    assert_eq!(ctx.engine.query("SELECT x FROM A").unwrap().row_count(), 2);
}

/// A broken table with the same name in another namespace does not make a good import fail.
#[test]
fn registration_failure_is_matched_on_namespace_and_name() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    let mut broken = csv_table("L", "data/missing.csv");
    broken.schema = Some("old".into());
    add_raw_table(&root, broken);
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(
        // The warning names the namespace too.
        ctx.warnings.iter().any(|w| w.contains("'old.L'")),
        "{:?}",
        ctx.warnings
    );
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    let out = import_link(&mut ctx, &root.join("linked.csv"), "L", Some("new"));
    assert!(out.is_ok(), "{:?}", out.map(|o| o.table).unwrap_err());
    assert_eq!(
        ctx.engine
            .query("SELECT y FROM \"new\".\"L\"")
            .unwrap()
            .row_count(),
        1
    );
}

/// A rollback leaves the warnings exactly as they were before the import (no duplicates of
/// earlier warnings, and an earlier warning for another table is kept).
#[test]
#[cfg(feature = "db-connect")]
fn rollback_restores_warnings_without_duplicates() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    // A pre-existing broken table: its warning appears on every catalog open.
    add_raw_table(&root, csv_table("Broken", "data/missing.csv"));
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    // A native DuckDB table makes the catalog attach `__kalq_db0`.
    let db = dir.path().join("plain.duckdb");
    let e = Engine::open_memory().unwrap();
    e.exec(&format!(
        "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 1 AS v; DETACH c",
        lit(&db)
    ))
    .unwrap();
    drop(e);
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            namespace: Some("plain".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let before = ctx.warnings.clone();
    assert_eq!(
        before.iter().filter(|w| w.contains("'Broken'")).count(),
        1,
        "{before:?}"
    );
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    let err = import_link(&mut ctx, &root.join("linked.csv"), "L", Some("__kalq_db0"))
        .map(|o| o.table)
        .expect_err("registration on the catalog fails");
    assert_eq!(err.code, "engine", "{err}");
    assert_eq!(ctx.warnings, before);
}
