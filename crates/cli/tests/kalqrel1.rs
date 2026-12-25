//! Failing-first CLI integration tests.
//!
//! Covers the full `ops::import` inside a locked project and (WAL-mode SQLite
//! sidecars offline with empty `HOME` and `KALQ_DUCKDB_EXT_DIR`, with no silent skip).

#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/database.rs"]
mod database;
#[path = "../../engine/tests/support/lock.rs"]
mod lock;
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/sqlite.rs"]
mod sqlite;
#[cfg(feature = "db-connect")]
use sqlite::Fixture;

use kalq_cli::ops;
#[cfg(feature = "db-connect")]
use kalq_cli::ops::ImportArgs;
use kalq_cli::Ctx;
use kalq_engine::EngineConfig;
#[cfg(feature = "db-connect")]
use kalq_engine::{quote_lit, Engine, LocalExtension};
#[cfg(feature = "db-connect")]
use serde_json::json;
#[cfg(feature = "db-connect")]
use std::ffi::OsStr;
use std::ffi::OsString;
#[cfg(feature = "db-connect")]
use std::io::{Read, Write};
#[cfg(feature = "db-connect")]
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(&'static str, Option<OsString>)>,
    _lock: MutexGuard<'static, ()>,
}

impl EnvGuard {
    fn lock() -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        Self {
            saved: Vec::new(),
            _lock: lock,
        }
    }

    #[cfg(feature = "db-connect")]
    fn set(&mut self, key: &'static str, value: &OsStr) {
        self.saved.push((key, std::env::var_os(key)));
        std::env::set_var(key, value);
    }

    #[cfg(feature = "db-connect")]
    fn isolate_home(&mut self, home: &Path) {
        self.set("HOME", home.as_os_str());
        #[cfg(windows)]
        self.set("USERPROFILE", home.as_os_str());
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.saved.iter().rev() {
            match prev {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

/// Build a WAL-mode SQLite database whose newest rows live only in `-wal`.
/// Fails clearly (never skips) if the `sqlite3` CLI is unavailable.
#[cfg(feature = "db-connect")]
fn require_wal_sqlite(dir: &Path) -> PathBuf {
    let live = dir.join("live");
    std::fs::create_dir_all(&live).unwrap();
    let db = live.join("w.sqlite");
    let mut child = std::process::Command::new("sqlite3")
        .arg(&db)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("sqlite3 CLI must be available to create the WAL fixture (never skip silently)");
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
        let n = out.read(&mut buf).unwrap();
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
    copy.join("w.sqlite")
}

/// `ops::import` of a SQLite file inside a project succeeds offline with
/// an empty `HOME`, and the locked project engine still refuses `LOAD`/`INSTALL` of any other
/// external extension.
#[test]
#[cfg(feature = "db-connect")]
fn cli_sqlite_import_inside_project_offline_keeps_lock_enforced() {
    let mut env = EnvGuard::lock();
    let fixture = Fixture::current();
    let cfg = fixture.config();

    let empty_home = tempfile::tempdir().unwrap();
    env.isolate_home(empty_home.path());

    let work = tempfile::tempdir().unwrap();
    let proj_dir = work.path().join("proj");
    ops::init(&proj_dir, Some("kalqrel1")).unwrap();

    let db = work.path().join("incoming.sqlite");
    database::write_minimal_sqlite(&db);

    let mut ctx = Ctx::open(&proj_dir, &cfg, false).unwrap();
    let imported = ops::import(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            ..Default::default()
        },
    );
    if !fixture.pinned {
        fixture.assert_unavailable(imported.err().unwrap());
        lock::assert_path_load_blocked(&ctx.engine, &work.path().join("absent.duckdb_extension"));
        return;
    }
    let imported = imported
        .expect("CLI SQLite import inside a project must succeed offline using shipped extension");
    assert_eq!(imported.row_count, 2);

    assert_eq!(
        ctx.engine
            .query("SELECT id, name FROM \"incoming.sqlite\".items ORDER BY id")
            .unwrap()
            .rows,
        vec![
            vec![json!(1), json!("alpha")],
            vec![json!(2), json!("beta")]
        ]
    );

    assert_eq!(
        ctx.engine.query("SELECT current_setting('lock_configuration'), current_setting('enable_external_access'), current_setting('autoload_known_extensions'), current_setting('autoinstall_known_extensions')").unwrap().rows,
        vec![vec![json!(true), json!(false), json!(false), json!(false)]]
    );

    // Probe an unloaded extension path (`other_ext.duckdb_extension`) rather
    // than re-LOADing already-loaded `sqlite_scanner` (which DuckDB treats as a no-op).
    let other_ext = work.path().join("other_ext.duckdb_extension");
    let ext_path = fixture.path(cfg.sqlite_extension_dir.as_deref().unwrap());
    std::fs::copy(&ext_path, &other_ext).unwrap();
    lock::assert_path_load_blocked(&ctx.engine, &other_ext);
    for stmt in [
        "LOAD httpfs",
        "INSTALL httpfs",
        "LOAD excel",
        "INSTALL excel",
    ] {
        lock::assert_extension_blocked(&ctx.engine, stmt);
    }
}

/// the `kalq10` WAL-mode SQLite sidecars flow passes offline with an empty
/// `HOME` using the pinned shipped extension, with NO silent skip.
#[test]
#[cfg(feature = "db-connect")]
fn sqlite_wal_sidecars_pass_offline_without_skip() {
    let mut env = EnvGuard::lock();
    let fixture = Fixture::current();
    let cfg = fixture.config();

    let empty_home = tempfile::tempdir().unwrap();
    env.isolate_home(empty_home.path());

    let dir = tempfile::tempdir().unwrap();
    if !fixture.pinned {
        let db = dir.path().join("input.sqlite");
        database::write_minimal_sqlite(&db);
        let engine = Engine::open_inspection_with(&[&db], &[LocalExtension::Sqlite], &cfg).unwrap();
        fixture.assert_unavailable(engine.database_tables(&db, true).unwrap_err());
        return;
    }
    let db = require_wal_sqlite(dir.path());

    let e = Engine::open_inspection_with(&[db.as_path()], &[LocalExtension::Sqlite], &cfg).unwrap();
    e.exec(&format!(
        "ATTACH {} AS s (TYPE sqlite, READ_ONLY)",
        quote_lit(&db.to_string_lossy())
    ))
    .expect("inspection engine must attach WAL SQLite database using shipped extension");
    assert_eq!(
        e.query("SELECT count(*) FROM s.t").unwrap().rows,
        vec![vec![json!(3)]]
    );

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

#[test]
fn project_rejects_path_load_before_file_lookup() {
    let _guard = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    ops::init(dir.path(), Some("locks")).unwrap();
    let ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
    lock::assert_path_load_blocked(
        &ctx.engine,
        &dir.path().join("uninstalled.duckdb_extension"),
    );
}
