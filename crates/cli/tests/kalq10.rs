//! Review findings. Synthetic data only, in temp folders.
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/database.rs"]
mod database;
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/sqlite.rs"]
mod sqlite;

use kalq_cli::ops::{self, ImportArgs};
use kalq_cli::Ctx;
#[cfg(feature = "db-connect")]
use kalq_engine::Engine;
#[cfg(feature = "db-connect")]
use kalq_engine::LocalExtension;
use kalq_engine::{quote_lit, EngineConfig};
#[cfg(feature = "db-connect")]
use serde_json::json;
use std::path::{Path, PathBuf};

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
    std::fs::write(root.join("root-secret.csv"), "s\nroot\n").unwrap();
    std::fs::create_dir_all(dir.path().join("outside")).unwrap();
    std::fs::write(dir.path().join("outside/secret.csv"), "s\noutside\n").unwrap();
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

/// A DuckDB file with base table `t` and view `leak`, which reads `secret`.
#[cfg(feature = "db-connect")]
fn leaky_database(db: &Path, secret: &Path) {
    let e = Engine::open_memory().unwrap();
    e.exec(&format!(
        "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 7 AS v; \
         CREATE VIEW c.leak AS SELECT * FROM read_csv({}); DETACH c",
        lit(db),
        lit(secret)
    ))
    .unwrap();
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

// ------------------------------------------------------------ P1

/// The URL inspection engine keeps network access but cannot touch the local file system. It is
/// not reachable from outside kalq-engine any more, so that check lives in the engine
/// (`network_engine_cannot_read_local_files`, crates/engine/src/network_tests.rs). What an
/// importer can still see from here is that a local file never goes through it: the import of a
/// URL table with a local path in `url` is refused before any engine is opened.
#[test]
fn import_refuses_a_local_path_posing_as_a_url() {
    let (_dir, root, mut ctx) = fixture();
    let before = ctx.project.tables.len();
    for bad in ["file:///etc/passwd", "ftp://example.com/a.csv"] {
        let r = ops::import(
            &mut ctx,
            &ImportArgs {
                path: bad.into(),
                name: Some("Bad".into()),
                ..Default::default()
            },
        );
        assert!(r.is_err(), "{bad}");
    }
    assert_eq!(ctx.project.tables.len(), before);
    assert!(root.join("project.yaml").exists());
}

// ------------------------------------------------------------ P2 reopen keeps plugins

fn finance_plugin(base: &Path) -> PathBuf {
    let dir = base.join("finance-src");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.toml"),
        include_str!("../../plugins/examples/finance-udf/plugin.toml"),
    )
    .unwrap();
    std::fs::write(
        dir.join("plugin.wasm"),
        wat::parse_str(include_str!(
            "../../plugins/examples/finance-udf/plugin.wat"
        ))
        .unwrap(),
    )
    .unwrap();
    dir
}

/// A link import that rebuilds the catalog keeps the loaded plugins and their SQL functions.
#[test]
fn reopen_after_link_import_keeps_plugins_and_functions() {
    let (dir, root, mut ctx) = fixture();
    ops::plugin_install(&mut ctx, &finance_plugin(dir.path())).unwrap();
    let before: Vec<String> = ctx.udfs.iter().map(|u| u.name.clone()).collect();
    assert!(!before.is_empty());
    let call = "SELECT round(discount(100.0::DOUBLE, 0.05::DOUBLE, 1), 6) AS pv";
    let expected = ctx.engine.query(call).unwrap().rows;
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    import_link(&mut ctx, &root.join("linked.csv"), "L", None).unwrap();
    assert_eq!(ctx.engine.query("SELECT y FROM L").unwrap().row_count(), 1);
    let after: Vec<String> = ctx.udfs.iter().map(|u| u.name.clone()).collect();
    assert_eq!(after, before);
    assert!(ctx.plugins.is_some());
    assert_eq!(ctx.engine.query(call).unwrap().rows, expected);
}

// ------------------------------------------------------------ P2 register_imported

/// A linked in-project file that registers on the import engine but fails on the rebuilt
/// catalog is rolled back like an in-`data/` failure: error returned, project unchanged.
#[test]
#[cfg(feature = "db-connect")]
fn failed_registration_after_reopen_rolls_back() {
    let (dir, root, mut ctx) = fixture();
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
    let yaml = std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap();
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    // The namespace collides with the attached catalog alias only in the project catalog.
    let r = import_link(&mut ctx, &root.join("linked.csv"), "L", Some("__kalq_db0"));
    let err = r
        .map(|o| o.table)
        .expect_err("registration on the catalog failed");
    assert_eq!(err.code, "engine", "{err}");
    assert!(ctx.project.table("L").is_none());
    assert_eq!(
        std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap(),
        yaml
    );
    assert_eq!(
        ctx.engine
            .query("SELECT v FROM plain.t")
            .unwrap()
            .row_count(),
        1
    );
    assert!(
        !ctx.warnings.iter().any(|w| w.contains("'L'")),
        "{:?}",
        ctx.warnings
    );
}

// ------------------------------------------------------------ P2 SQLite sidecars

/// A WAL-mode SQLite database whose newest rows are still only in `-wal`, copied while a
/// writer holds it open. `None` when the sqlite3 CLI is unavailable.
#[cfg(feature = "db-connect")]
fn wal_sqlite(dir: &Path) -> Option<PathBuf> {
    use std::io::Write;
    let live = dir.join("live");
    std::fs::create_dir_all(&live).unwrap();
    let db = live.join("w.sqlite");
    let mut child = std::process::Command::new("sqlite3")
        .arg(&db)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE t(v INTEGER); \
         INSERT INTO t VALUES (1),(2),(3); SELECT 'ready';"
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut seen = String::new();
    let mut buf = [0u8; 256];
    while !seen.contains("ready") {
        let n = std::io::Read::read(&mut out, &mut buf).unwrap();
        assert!(n > 0, "sqlite3 exited early: {seen}");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    let copy = dir.join("src");
    std::fs::create_dir_all(&copy).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{suffix}", db.display()));
        if from.exists() {
            std::fs::copy(&from, copy.join(format!("w.sqlite{suffix}"))).unwrap();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        copy.join("w.sqlite-wal").exists(),
        "fixture has no WAL file"
    );
    Some(copy.join("w.sqlite"))
}

/// SQLite sidecars (`-wal`, `-shm`, `-journal`) are readable for the chosen SQLite file, so a
/// WAL-mode database shows its newest rows.
#[test]
#[cfg(feature = "db-connect")]
fn sqlite_wal_sidecars_are_allowed_for_sqlite_sources() {
    let dir = tempfile::tempdir().unwrap();
    let scanner = sqlite::Fixture::current();
    let db = if scanner.pinned {
        wal_sqlite(dir.path()).expect("sqlite3 CLI is required for the WAL fixture")
    } else {
        let path = dir.path().join("wal.sqlite");
        database::write_minimal_sqlite(&path);
        path
    };
    let e = Engine::open_inspection_with(
        &[db.as_path()],
        &[LocalExtension::Sqlite],
        &scanner.config(),
    )
    .unwrap();
    if scanner.pinned {
        e.exec(&format!(
            "ATTACH {} AS s (TYPE sqlite, READ_ONLY)",
            lit(&db)
        ))
        .unwrap();
        assert_eq!(
            e.query("SELECT count(*) FROM s.t").unwrap().rows,
            vec![vec![json!(3)]]
        );
    } else {
        scanner.assert_unavailable(e.database_tables(&db, true).unwrap_err());
    }
    // The scanner opens its sidecars itself, so the count above passes either way; the
    // allow-list is what `sidecars()` adds.
    let allowed = e
        .query("SELECT current_setting('allowed_paths')::VARCHAR")
        .unwrap()
        .rows[0][0]
        .as_str()
        .unwrap()
        .to_string();
    let canon = kalq_core::paths::canonical(&db).unwrap();
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = format!("{}{suffix}", canon.display());
        assert!(allowed.contains(&side), "{side} not in {allowed}");
    }
}

/// The project catalog allows a SQLite table's `-wal`, `-shm` and `-journal` files.
#[test]
#[cfg(feature = "db-connect")]
fn project_catalog_allows_sqlite_sidecars() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    let db = root.join("w.sqlite");
    for suffix in ["", "-wal", "-shm", "-journal"] {
        std::fs::write(format!("{}{suffix}", db.display()), b"").unwrap();
    }
    let mut p = kalq_core::Project::load(&root).unwrap();
    let mut options = std::collections::BTreeMap::new();
    options.insert("table".into(), "t".into());
    p.add_table(kalq_core::TableDef {
        name: "W".into(),
        source: kalq_core::Source {
            db: Some("w.sqlite".into()),
            ..Default::default()
        },
        format: kalq_core::Format::Sqlite,
        options,
        schema: None,
    })
    .unwrap();
    let (engine, _errors) = Engine::open_locked_lenient(&p, &EngineConfig::default()).unwrap();
    assert!(engine.allows_path(&db));
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = PathBuf::from(format!("{}{suffix}", db.display()));
        assert!(engine.allows_path(&side), "{}", side.display());
    }
    assert!(!engine.allows_path(&root.join("a.csv")));
}

// ------------------------------------------------------------ P2 dangling data link

/// A `data` symlink whose target does not exist is warned about and not allowed, like a live
/// link outside the project.
#[cfg(unix)]
#[test]
fn dangling_data_symlink_is_rejected_and_warned() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    let data = root.join("data");
    std::fs::rename(&data, dir.path().join("old-data")).unwrap();
    let target = dir.path().join("outside/later");
    std::os::unix::fs::symlink(&target, &data).unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(
        ctx.warnings.iter().any(|w| w.contains("data folder")),
        "{:?}",
        ctx.warnings
    );
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("s.csv"), "s\nlater\n").unwrap();
    assert!(!ctx.engine.allows_path(&data.join("s.csv")));
    assert!(ctx
        .engine
        .query(&format!(
            "SELECT * FROM read_csv({})",
            lit(&data.join("s.csv"))
        ))
        .is_err());
}

// ------------------------------------------------------------ tests that exercise the view

/// Selecting the stored view of a chosen database runs it on the inspection engine, which
/// refuses the outside file. The source is linked from outside the project, so the project
/// catalog never registers it and the inspection engine is the only guard: a general engine
/// would have read the file and the import would succeed.
#[test]
#[cfg(feature = "db-connect")]
fn importing_a_database_view_that_reads_outside_is_refused() {
    let (dir, root, mut ctx) = fixture();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let db = src.join("chosen.duckdb");
    leaky_database(&db, &dir.path().join("outside/secret.csv"));
    let yaml = std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap();
    let r = ops::import_with_table(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            namespace: Some("chosen".into()),
            link: true,
            ..Default::default()
        },
        Some("leak"),
    );
    let err = r
        .map(|o| o.table)
        .expect_err("the view must not be readable");
    assert_eq!(err.code, "engine", "{err}");
    assert!(err.message.contains("Permission Error"), "{err}");
    assert_eq!(
        std::fs::read_to_string(root.join(kalq_core::PROJECT_FILE)).unwrap(),
        yaml
    );
    // Importing everything still brings in only the base table.
    let out = ops::import(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            namespace: Some("all".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(out.row_count, 1);
    assert!(ctx.engine.query("SELECT * FROM \"all\".leak").is_err());
}

// ------------------------------------------------------------ follow-up: bundles

/// Bundling reads each project table on an engine confined to that table's source, so a
/// project database whose view reads an outside file cannot leak it into the bundle.
#[test]
#[cfg(feature = "db-connect")]
fn bundle_does_not_read_outside_files_through_project_tables() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    let db = root.join("data/leaky.duckdb");
    leaky_database(&db, &dir.path().join("outside/secret.csv"));
    let mut p = kalq_core::Project::load(&root).unwrap();
    let mut options = std::collections::BTreeMap::new();
    options.insert("table".into(), "leak".into());
    options.insert("remote_schema".into(), "main".into());
    options.insert("database_type".into(), "duckdb".into());
    p.add_table(kalq_core::TableDef {
        name: "Leak".into(),
        source: kalq_core::Source {
            path: Some("data/leaky.duckdb".into()),
            ..Default::default()
        },
        format: kalq_core::Format::Sqlite,
        options,
        schema: None,
    })
    .unwrap();
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(
        ctx.warnings.iter().any(|w| w.contains("Leak")),
        "{:?}",
        ctx.warnings
    );
    let out = dir.path().join("b.zip");
    let err = ops::bundle(&ctx, &out)
        .map(|b| b.files)
        .expect_err("bundle read the view");
    assert!(err.message.contains("Permission Error"), "{err}");
    assert!(!out.exists());
    // A project of ordinary tables still bundles.
    let mut p = kalq_core::Project::load(&root).unwrap();
    p.tables.retain(|t| t.name != "Leak");
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(ops::bundle(&ctx, &out).unwrap().files > 0);
}
