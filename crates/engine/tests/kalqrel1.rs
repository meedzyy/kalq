//! Failing-first regression tests for offline SQLite extension loading and pinning.
//!
//! Covers three things (engine layer):
//! 1. SQLite import outside a project (`project_root: None`) with empty `HOME` and no network
//!    succeeds using the pinned shipped extension under `KALQ_DUCKDB_EXT_DIR`.
//! 2. SQLite import inside a project (`Engine::open_locked`) with empty `HOME` and no network
//!    succeeds; `LOAD`/`INSTALL` of any other external extension still fails after the lock.
//! 3. A shipped extension file with a wrong sha256 is refused with a clear checksum/sha256 error
//!    and is never `LOAD`ed.

#[path = "support/database.rs"]
mod database;
#[path = "support/lock.rs"]
mod lock;
use database::write_minimal_sqlite;
#[path = "support/sqlite.rs"]
mod sqlite;
use sqlite::Fixture;

use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::{quote_ident, Engine, EngineConfig, LocalExtension};
use serde_json::json;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[cfg(feature = "db-connect")]
const EXT_DIR_ENV: &str = "KALQ_DUCKDB_EXT_DIR";
#[cfg(feature = "db-connect")]
const EXT_FILENAME: &str = "sqlite_scanner.duckdb_extension";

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

    fn set(&mut self, key: &'static str, value: &OsStr) {
        self.saved.push((key, std::env::var_os(key)));
        std::env::set_var(key, value);
    }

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

#[cfg(feature = "db-connect")]
fn sqlite_table_def(name: &str, path: &str, remote_table: &str) -> TableDef {
    let mut options = BTreeMap::new();
    options.insert("table".into(), json!(remote_table));
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format: Format::Sqlite,
        options,
        schema: None,
    }
}

#[cfg(feature = "db-connect")]
fn assert_no_cached_sqlite_ext(home: &Path) {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, found);
            } else if p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains("sqlite"))
            {
                found.push(p);
            }
        }
    }
    let mut found = Vec::new();
    walk(&home.join(".duckdb"), &mut found);
    assert!(
        found.is_empty(),
        "expected shipped extension to load by path without populating ~/.duckdb, found: {found:?}"
    );
}

#[cfg(feature = "db-connect")]
fn assert_sqlite_ext_not_loaded(engine: &Engine) {
    let loaded = engine
        .query(
            "SELECT extension_name FROM duckdb_extensions() \
             WHERE extension_name IN ('sqlite', 'sqlite_scanner') AND loaded = true",
        )
        .expect("query duckdb_extensions()");
    assert!(
        loaded.rows.is_empty(),
        "corrupt sqlite extension must never be loaded, but duckdb_extensions() reported: {:?}",
        loaded.rows
    );
}

fn assert_sha256_refusal(context: &str, err: &dyn std::fmt::Display) {
    let raw = err.to_string();
    assert!(
        raw.contains("sha256 mismatch"),
        "{context}: expected a hash mismatch for the corrupt shipped file, got: {raw}"
    );
}

/// SQLite import outside a project (`project_root: None`) succeeds offline
/// with an empty `HOME` (no `~/.duckdb`) using the pinned shipped extension file.
#[test]
#[cfg(feature = "db-connect")]
fn sqlite_import_outside_project_uses_shipped_extension_offline() {
    let mut env = EnvGuard::lock();
    let fixture = Fixture::current();
    let cfg = fixture.config();

    let empty_home = tempfile::tempdir().unwrap();
    env.isolate_home(empty_home.path());

    let work = tempfile::tempdir().unwrap();
    let db = work.path().join("sample.sqlite");
    write_minimal_sqlite(&db);

    // 1. Standalone in-memory engine (`project_root: None`) discovers SQLite tables offline.
    let mem = Engine::open_memory_with(&cfg).unwrap();
    if !fixture.pinned {
        fixture.assert_unavailable(mem.database_tables(&db, true).unwrap_err());
        assert_no_cached_sqlite_ext(empty_home.path());
        return;
    }
    let tables = mem
        .database_tables(&db, true)
        .expect("outside-project SQLite discovery must succeed using shipped extension");
    assert_eq!(tables, vec![("main".to_string(), "items".to_string())]);

    // 2. Unlocked `Engine::open` (`project_root: None`) registers and queries a SQLite table.
    let mut project = Project::init(work.path().join("unlocked-proj")).unwrap();
    let proj_db = project.dir.join("data/sample.sqlite");
    write_minimal_sqlite(&proj_db);
    project
        .add_table(sqlite_table_def("items", "data/sample.sqlite", "items"))
        .unwrap();

    let unlocked = Engine::open_with(&project, &cfg)
        .expect("outside-project Engine::open must register SQLite table using shipped extension");
    assert_eq!(
        unlocked
            .query("SELECT id, name FROM items ORDER BY id")
            .unwrap()
            .rows,
        vec![
            vec![json!(1), json!("alpha")],
            vec![json!(2), json!("beta")]
        ]
    );

    assert_no_cached_sqlite_ext(empty_home.path());
}

/// SQLite import inside a locked project succeeds offline with an
/// empty `HOME`; `LOAD`/`INSTALL` of any other external extension still fails after the lock.
#[test]
#[cfg(feature = "db-connect")]
fn sqlite_import_inside_locked_project_keeps_external_extensions_blocked() {
    let mut env = EnvGuard::lock();
    let fixture = Fixture::current();
    let cfg = fixture.config();

    let empty_home = tempfile::tempdir().unwrap();
    env.isolate_home(empty_home.path());

    let work = tempfile::tempdir().unwrap();
    let mut project = Project::init(work.path().join("proj")).unwrap();
    let db = project.dir.join("data/sample.sqlite");
    write_minimal_sqlite(&db);
    project
        .add_table(sqlite_table_def("items", "data/sample.sqlite", "items"))
        .unwrap();

    let (engine, failures) = Engine::open_locked(&project, &cfg).unwrap();
    if !fixture.pinned {
        assert_eq!(failures.len(), 1);
        fixture.assert_unavailable(&failures[0].error);
        assert_scanner_absent(&engine);
        lock::assert_path_load_blocked(&engine, &work.path().join(EXT_FILENAME));
        return;
    }
    assert!(
        failures.is_empty(),
        "locked project SQLite registration must succeed using shipped extension, got failures: {failures:?}"
    );
    assert_eq!(
        engine
            .query("SELECT id, name FROM items ORDER BY id")
            .unwrap()
            .rows,
        vec![
            vec![json!(1), json!("alpha")],
            vec![json!(2), json!("beta")]
        ]
    );

    let scanner = engine
        .query("SELECT function_name FROM duckdb_functions() WHERE function_name = 'sqlite_scan'")
        .unwrap();
    assert!(
        !scanner.rows.is_empty(),
        "the signed scanner must register sqlite_scan"
    );

    // Security settings must stay locked after early sqlite LOAD.
    for (setting, expected) in [
        ("lock_configuration", json!(true)),
        ("enable_external_access", json!(false)),
        ("autoinstall_known_extensions", json!(false)),
        ("autoload_known_extensions", json!(false)),
        ("allow_community_extensions", json!(false)),
    ] {
        assert_eq!(
            engine
                .query(&format!("SELECT current_setting('{setting}')"))
                .unwrap()
                .rows,
            vec![vec![expected]],
            "setting {setting} must remain locked"
        );
    }

    // LOAD / INSTALL of any other external extension (including by path) must still fail after
    // lock. use an unloaded extension filename (`other_ext.duckdb_extension`)
    // rather than re-LOADing already-loaded `sqlite_scanner` (which DuckDB treats as a no-op).
    let other_ext = work.path().join("other_ext.duckdb_extension");
    std::fs::copy(
        fixture.path(cfg.sqlite_extension_dir.as_deref().unwrap()),
        &other_ext,
    )
    .unwrap();
    lock::assert_path_load_blocked(&engine, &other_ext);
    for stmt in [
        "LOAD httpfs",
        "INSTALL httpfs",
        "LOAD excel",
        "INSTALL excel",
        "LOAD postgres",
        "INSTALL postgres",
    ] {
        lock::assert_extension_blocked(&engine, stmt);
    }

    assert_no_cached_sqlite_ext(empty_home.path());
}

/// A shipped extension file whose sha256 does not match the compiled-in pin is
/// refused with a clear sha256/checksum error and is never `LOAD`ed, both outside and inside a
/// project.
#[test]
#[cfg(feature = "db-connect")]
fn corrupt_shipped_sqlite_extension_is_refused_with_sha256_error_and_never_loaded() {
    let mut env = EnvGuard::lock();
    let fixture = Fixture::current();
    let cfg = fixture.config();

    if !fixture.pinned {
        fixture.assert_unavailable(
            Engine::open_memory_with(&cfg)
                .unwrap()
                .ensure_sqlite()
                .unwrap_err(),
        );
        return;
    }
    let corrupt_dir = tempfile::tempdir().unwrap();
    let corrupt_path = corrupt_dir
        .path()
        .join(&fixture.version)
        .join(&fixture.platform)
        .join(EXT_FILENAME);
    std::fs::create_dir_all(corrupt_path.parent().unwrap()).unwrap();
    let mut bytes =
        std::fs::read(fixture.path(cfg.sqlite_extension_dir.as_deref().unwrap())).unwrap();
    assert!(!bytes.is_empty(), "fixture extension must be non-empty");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(&corrupt_path, &bytes).unwrap();

    let empty_home = tempfile::tempdir().unwrap();
    env.isolate_home(empty_home.path());
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(corrupt_dir.path().into()),
        ..Default::default()
    };

    let work = tempfile::tempdir().unwrap();
    let db = work.path().join("sample.sqlite");
    write_minimal_sqlite(&db);

    // Outside a project: must refuse with a clear sha256/checksum error and never LOAD.
    let mem = Engine::open_memory_with(&cfg).unwrap();
    let err = mem
        .database_tables(&db, true)
        .expect_err("corrupt shipped extension must be refused outside a project");
    assert_sha256_refusal("outside a project", &err);
    assert_sqlite_ext_not_loaded(&mem);

    // Inside a locked project: must refuse with a clear sha256/checksum error and never LOAD.
    let mut project = Project::init(work.path().join("proj")).unwrap();
    let proj_db = project.dir.join("data/sample.sqlite");
    write_minimal_sqlite(&proj_db);
    project
        .add_table(sqlite_table_def("items", "data/sample.sqlite", "items"))
        .unwrap();

    let (locked, failures) = Engine::open_locked(&project, &cfg).unwrap();
    assert_eq!(
        failures.len(),
        1,
        "locked project must refuse SQLite table when shipped extension is corrupt: {failures:?}"
    );
    assert_sha256_refusal("inside a locked project", &failures[0].error);
    assert_scanner_absent(&locked);
}

/// An empty project exercises the pre-lock resolver without any remote sources.
#[test]
#[cfg(feature = "db-connect")]
fn ambient_extension_directory_cannot_select_production_bytes() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let fixture = Fixture::current();
    let decoy = fixture.path(dir.path());
    std::fs::create_dir_all(decoy.parent().unwrap()).unwrap();
    std::fs::write(&decoy, b"synthetic decoy").unwrap();
    env.set(EXT_DIR_ENV, dir.path().as_os_str());
    let project = Project::init(dir.path().join("project")).unwrap();
    let (engine, _) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    if let Err(error) = engine.ensure_sqlite() {
        let error = error.to_string();
        assert!(!error.contains(decoy.to_str().unwrap()), "{error}");
        if fixture.pinned {
            match std::env::current_exe() {
                Ok(exe) => {
                    let shipped = fixture.path(&exe.parent().unwrap().join("duckdb-extensions"));
                    assert!(error.contains(shipped.to_str().unwrap()), "{error}");
                }
                Err(_) => assert!(
                    error.contains("cannot locate running executable"),
                    "{error}"
                ),
            }
        } else {
            fixture.assert_unavailable(error);
        }
    }
}

#[test]
#[cfg(feature = "db-connect")]
fn missing_shipped_file_reports_the_selected_path() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    env.isolate_home(dir.path());
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(dir.path().into()),
        ..Default::default()
    };
    let project = Project::init(dir.path().join("project")).unwrap();
    let (engine, _) = Engine::open_locked(&project, &cfg).unwrap();
    let error = engine.ensure_sqlite().unwrap_err().to_string();
    let fixture = Fixture::current();
    if fixture.pinned {
        let missing = fixture.path(dir.path());
        assert!(
            error.contains("shipped DuckDB extension") && error.contains(missing.to_str().unwrap()),
            "{error}"
        );
    } else {
        fixture.assert_unavailable(error);
    }
}

#[cfg(unix)]
#[test]
#[cfg(feature = "db-connect")]
fn symlinked_extension_is_rejected_before_hashing() {
    let _guard = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let fixture = Fixture::current();
    let link = fixture.path(dir.path());
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    let source = dir.path().join("synthetic");
    std::fs::write(&source, b"synthetic file").unwrap();
    std::os::unix::fs::symlink(source, &link).unwrap();
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(dir.path().into()),
        ..Default::default()
    };
    let project = Project::init(dir.path().join("project")).unwrap();
    let (engine, _) = Engine::open_locked(&project, &cfg).unwrap();
    let error = engine.ensure_sqlite().unwrap_err().to_string();
    assert!(!error.contains("sha256 mismatch"), "{error}");
    if fixture.pinned {
        assert!(
            error.contains("cannot open shipped DuckDB extension")
                && error.contains(link.to_str().unwrap()),
            "{error}"
        );
    } else {
        fixture.assert_unavailable(error);
    }
}

#[test]
fn project_rejects_path_load_before_file_lookup() {
    let _guard = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let project = Project::init(dir.path().join("project")).unwrap();
    let (engine, _) = Engine::open_locked(&project, &EngineConfig::default()).unwrap();
    lock::assert_path_load_blocked(&engine, &dir.path().join("uninstalled.duckdb_extension"));
}

fn assert_scanner_absent(engine: &Engine) {
    let registered = engine
        .query("SELECT function_name FROM duckdb_functions() WHERE function_name = 'sqlite_scan'")
        .unwrap();
    assert!(
        registered.rows.is_empty(),
        "sqlite_scan must be absent: {:?}",
        registered.rows
    );
}

#[test]
fn empty_project_with_no_shipped_scanner_has_no_scanner_function() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    env.isolate_home(dir.path());
    let fixture = Fixture::current();
    let path = fixture.path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"synthetic invalid file").unwrap();
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(dir.path().into()),
        ..Default::default()
    };
    let project = Project::init(dir.path().join("project")).unwrap();
    let (engine, _) = Engine::open_locked(&project, &cfg).unwrap();
    let error = engine.ensure_sqlite().unwrap_err();
    if !cfg!(feature = "db-connect") {
        assert_eq!(error.to_string(), kalq_core::DATABASE_UNAVAILABLE);
    } else if fixture.pinned {
        assert_sha256_refusal("synthetic invalid file", &error);
    } else {
        fixture.assert_unavailable(error);
    }
    assert_scanner_absent(&engine);
}

fn setting(engine: &Engine, name: &str) -> String {
    engine
        .query(&format!("SELECT current_setting('{name}')::VARCHAR"))
        .unwrap()
        .rows[0][0]
        .as_str()
        .unwrap()
        .to_owned()
}

fn tree(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            out.push(p.clone());
            if p.is_dir() {
                walk(&p, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

/// P1 of the gate review: every engine, locked or not, has implicit extension
/// autoload and autoinstall off and its own private extension directory.
#[test]
fn every_engine_constructor_disables_autoload_and_autoinstall() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.isolate_home(home.path());
    let cfg = EngineConfig::default();
    let project = Project::init(home.path().join("project")).unwrap();
    // (name, engine, expected Unix mode of the private extension directory)
    let engines = [
        ("open_memory", Engine::open_memory().unwrap(), 0o700),
        (
            "open_memory_with",
            Engine::open_memory_with(&cfg).unwrap(),
            0o700,
        ),
        (
            "open_with",
            Engine::open_with(&project, &cfg).unwrap(),
            0o700,
        ),
        ("open", Engine::open(&project).unwrap(), 0o700),
        (
            "open_locked",
            Engine::open_locked(&project, &cfg).unwrap().0,
            0o500,
        ),
        (
            "open_inspection_with",
            Engine::open_inspection_with(&[home.path()], &[], &cfg).unwrap(),
            0o500,
        ),
        // The network engine cannot be built here (it never leaves kalq-engine): its settings
        // are checked by `network_engine_*` in crates/engine/src/network_tests.rs.
    ];
    // Same rule as the engine: canonical on Unix, as given elsewhere (no `\\?\` paths).
    #[cfg(unix)]
    let tmp = kalq_engine::paths::canonical(&std::env::temp_dir()).unwrap();
    #[cfg(not(unix))]
    let tmp = std::env::temp_dir();
    let mut dirs = std::collections::BTreeSet::new();
    for (name, engine, mode) in &engines {
        #[cfg(not(unix))]
        let _ = mode;
        for s in ["autoload_known_extensions", "autoinstall_known_extensions"] {
            assert_eq!(setting(engine, s), "false", "{name}: {s}");
        }
        for s in ["allow_community_extensions", "allow_unsigned_extensions"] {
            assert_eq!(setting(engine, s), "false", "{name}: {s}");
        }
        // The extension directory is an engine-owned empty directory, never HOME's cache.
        let dir = PathBuf::from(setting(engine, "extension_directory"));
        assert!(dir.starts_with(&tmp), "{name}: {dir:?} not under {tmp:?}");
        assert!(!dir.starts_with(home.path()), "{name}: {dir:?}");
        assert!(dir.is_dir(), "{name}: guard directory must exist");
        assert!(
            tree(&dir).is_empty(),
            "{name}: guard directory must be empty"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let want = mode;
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, *want, "{name}: guard directory mode");
        }
        assert!(
            dirs.insert(dir),
            "{name}: guard directory shared between engines"
        );
    }
    let removed: Vec<PathBuf> = dirs.iter().cloned().collect();
    drop(engines);
    assert!(
        removed.iter().all(|d| !d.exists()),
        "guard directories removed on drop"
    );
}

/// Every route by which untrusted or saved SQL reaches an engine is a locked or inspection
/// engine. On those, no SQL can repoint or
/// re-enable extension loading, and no path- or name-based LOAD / INSTALL / ATTACH TYPE sqlite
/// succeeds, even with a scanner planted in HOME.
#[test]
fn locked_engines_refuse_extension_loading_and_setting_changes() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.isolate_home(home.path());
    let fixture = Fixture::current();
    let planted = fixture.path(&home.path().join(".duckdb").join("extensions"));
    std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
    let shipped_cfg = fixture.config();
    if fixture.pinned {
        let shipped = fixture.path(shipped_cfg.sqlite_extension_dir.as_ref().unwrap());
        std::fs::copy(shipped, &planted).unwrap();
    } else {
        std::fs::write(&planted, b"planted decoy").unwrap();
    }
    let db = home.path().join("x.sqlite");
    write_minimal_sqlite(&db);
    // A populated local repository (the real scanner where one is pinned, else a decoy), so
    // INSTALL FROM can only fail because of the engine's protections, not for lack of a file.
    let populated_repo = tempfile::tempdir().unwrap();
    {
        let sys = Engine::open_memory().unwrap();
        let q = |sql: &str| {
            sys.query(sql).unwrap().rows[0][0]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let d = populated_repo
            .path()
            .join(q("SELECT library_version FROM pragma_version()"))
            .join(q("SELECT platform FROM pragma_platform()"));
        std::fs::create_dir_all(&d).unwrap();
        if fixture.pinned {
            let shipped = fixture.path(shipped_cfg.sqlite_extension_dir.as_ref().unwrap());
            std::fs::copy(shipped, d.join("sqlite_scanner.duckdb_extension")).unwrap();
        } else {
            std::fs::write(d.join("sqlite_scanner.duckdb_extension"), vec![0u8; 2048]).unwrap();
        }
    }
    // Unpinned config: only HOME could supply a scanner.
    let empty = tempfile::tempdir().unwrap();
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(empty.path().to_owned()),
        ..Default::default()
    };
    let proj_dir = tempfile::tempdir().unwrap();
    let project = Project::init(proj_dir.path().join("project")).unwrap();
    let locked = Engine::open_locked(&project, &cfg).unwrap().0;
    let inspection = Engine::open_inspection_with(&[home.path()], &[], &cfg).unwrap();
    let before = tree(home.path());
    // The network engine is checked in-crate (`network_engine_refuses_*`, network_tests.rs).
    for (name, engine, external) in [
        ("open_locked", &locked, false),
        ("open_inspection_with", &inspection, false),
    ] {
        let dir_before = setting(engine, "extension_directory");
        let mut sql = vec![
            "RESET extension_directory".to_string(),
            "SET extension_directory=''".to_string(),
            "RESET ALL".to_string(),
            "SET autoload_known_extensions=true".to_string(),
            "SET autoinstall_known_extensions=true".to_string(),
            "SET allow_community_extensions=true".to_string(),
            "SET allow_unsigned_extensions=true".to_string(),
            "SET enable_external_access=true".to_string(),
            "SET enable_external_access=false".to_string(),
            "SET lock_configuration=false".to_string(),
            format!("LOAD '{}'", planted.display()),
            "LOAD sqlite".to_string(),
            "LOAD sqlite_scanner".to_string(),
            format!("INSTALL sqlite FROM '{}'", populated_repo.path().display()),
            format!(
                "ATTACH '{}' AS planted (TYPE sqlite, READ_ONLY)",
                db.display()
            ),
            format!("SELECT * FROM sqlite_scan('{}', 'nothing')", db.display()),
        ];
        // Plain INSTALL: refused by external access off, or (network inspection) pointed at a
        // dead local repository, so none of these can reach the network.
        sql.push("INSTALL sqlite".to_string());
        sql.push("INSTALL httpfs".to_string());
        sql.push("LOAD httpfs".to_string());
        assert_eq!(
            setting(engine, "enable_external_access"),
            if external { "true" } else { "false" },
            "{name}"
        );
        let planted_s = planted.to_str().unwrap();
        for sql in &sql {
            let err = engine
                .exec(sql)
                .expect_err(&format!("{name}: `{sql}` must fail"))
                .to_string();
            // The error may name the planted file only for the statement that names it.
            assert!(
                sql.contains(planted_s)
                    || !(err.contains(planted_s)
                        || err.contains(home.path().join(".duckdb").to_str().unwrap())),
                "{name}: `{sql}` probed HOME: {err}"
            );
        }
        assert_eq!(setting(engine, "extension_directory"), dir_before, "{name}");
        assert_eq!(
            setting(engine, "autoload_known_extensions"),
            "false",
            "{name}"
        );
        assert_scanner_absent(engine);
    }
    assert_eq!(tree(home.path()), before, "HOME must not be written");
}

/// An explicit INSTALL on an unlocked engine (documented as allowed there) can only ever
/// write into that engine's own private directory, never `$HOME/.duckdb`. Uses a local
/// repository directory and a decoy file, so it needs no network and runs on every platform.
#[test]
fn explicit_install_on_unlocked_engine_stays_in_the_private_directory() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.isolate_home(home.path());
    let engine = Engine::open_memory().unwrap();
    let scalar = |sql: &str| {
        engine.query(sql).unwrap().rows[0][0]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let version = scalar("SELECT library_version FROM pragma_version()");
    let platform = scalar("SELECT platform FROM pragma_platform()");
    let repo = tempfile::tempdir().unwrap();
    let dir = repo.path().join(&version).join(&platform);
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = Fixture::current();
    let name = "sqlite_scanner.duckdb_extension";
    if fixture.pinned {
        let shipped = fixture.path(fixture.config().sqlite_extension_dir.as_ref().unwrap());
        std::fs::copy(shipped, dir.join(name)).unwrap();
    } else {
        // No signed file exists for this platform: a decoy is read from the repository and
        // rejected as not a DuckDB extension, which still shows the repository was consulted.
        std::fs::write(dir.join(name), vec![0u8; 2048]).unwrap();
    }
    let guard = PathBuf::from(setting(&engine, "extension_directory"));
    let before = tree(home.path());
    let result = engine.exec(&format!("INSTALL sqlite FROM '{}'", repo.path().display()));
    assert_eq!(
        tree(home.path()),
        before,
        "HOME must not be written: {result:?}"
    );
    if fixture.pinned {
        result.expect("local repository INSTALL");
        let installed = tree(&guard);
        assert!(
            installed
                .iter()
                .any(|p| p.file_name().is_some_and(|n| n == name)),
            "INSTALL must land in the private directory, found {installed:?}"
        );
    } else {
        let err = result
            .expect_err("decoy is not a DuckDB extension")
            .to_string();
        assert!(
            err.contains("not a DuckDB extension") || err.contains("too small"),
            "{err}"
        );
        // DuckDB can create version/platform folders before validating the extension.
        // A rejected decoy must leave no installed file in those folders.
        let remaining = tree(&guard);
        assert!(
            remaining
                .iter()
                .all(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir())),
            "no file installed from a decoy: {remaining:?}"
        );
    }
    // Locked-down engines end with a read-only directory (the recursive lock-down itself is
    // tested in the unit test `ext_guard_read_only_covers_installed_subdirectories`).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro = Engine::open_inspection(&[home.path()], &[]).unwrap();
        let ro_dir = PathBuf::from(setting(&ro, "extension_directory"));
        let mode = std::fs::metadata(&ro_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o500);
    }
}

/// P1: a sqlite_scanner planted in `$HOME/.duckdb` must not be loaded implicitly by a raw
/// ATTACH on an unlocked or standalone engine, and nothing may be written to HOME. An
/// explicit `ensure_sqlite()` still works from the pinned shipped file.
#[test]
#[cfg(feature = "db-connect")]
fn home_planted_scanner_is_not_autoloaded_on_unlocked_engines() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.isolate_home(home.path());
    let fixture = Fixture::current();
    let pinned_cfg = fixture.config();
    let planted = fixture.path(&home.path().join(".duckdb").join("extensions"));
    std::fs::create_dir_all(planted.parent().unwrap()).unwrap();
    if fixture.pinned {
        let shipped = fixture.path(pinned_cfg.sqlite_extension_dir.as_ref().unwrap());
        std::fs::copy(shipped, &planted).unwrap();
    } else {
        std::fs::write(&planted, b"planted decoy").unwrap();
    }
    let db = home.path().join("x.sqlite");
    write_minimal_sqlite(&db);
    let attach = format!(
        "ATTACH '{}' AS planted (TYPE sqlite, READ_ONLY)",
        db.display()
    );
    let before = tree(home.path());

    // Empty shipped root: the pin cannot be satisfied, so only HOME could supply the scanner.
    let empty = tempfile::tempdir().unwrap();
    let cfg = EngineConfig {
        sqlite_extension_dir: Some(empty.path().to_owned()),
        ..Default::default()
    };
    let proj_dir = tempfile::tempdir().unwrap();
    let project = Project::init(proj_dir.path().join("project")).unwrap();
    let standalone = Engine::open_memory_with(&cfg).unwrap();
    let unlocked = Engine::open_with(&project, &cfg).unwrap();
    for (name, engine) in [("open_memory_with", &standalone), ("open_with", &unlocked)] {
        let err = engine
            .exec(&attach)
            .expect_err(&format!("{name}: ATTACH must not autoload from HOME"))
            .to_string();
        // The failure must come from "no extension available", not from DuckDB opening the
        // planted file (which would mention the HOME path or a corrupt/invalid extension).
        let home_s = home.path().to_str().unwrap();
        assert!(!err.contains(home_s), "{name}: HOME was probed: {err}");
        assert!(
            !err.contains("signature") && !err.contains("Invalid") && !err.contains("corrupt"),
            "{name}: planted file was opened: {err}"
        );
        assert_sqlite_ext_not_loaded(engine);
        assert_scanner_absent(engine);
    }
    assert_eq!(tree(home.path()), before, "HOME must not be written");

    // Explicit loading through the pin is still the one way in.
    let ok = Engine::open_memory_with(&pinned_cfg).unwrap();
    if fixture.pinned {
        ok.ensure_sqlite().expect("pinned shipped scanner");
        ok.exec(&attach).expect("ATTACH after explicit ensure");
    } else {
        fixture.assert_unavailable(ok.ensure_sqlite().unwrap_err());
        ok.exec(&attach).expect_err("still no implicit load");
    }
    assert!(
        !tree(home.path())
            .iter()
            .any(|p| p.starts_with(home.path().join(".duckdb"))
                && p != &planted
                && !before.contains(p)),
        "nothing new under ~/.duckdb"
    );
}

/// The earlier lexer, kept verbatim so the lexer cases below can prove they would have caught it
/// (`round5_lexer_fails_the_lexer_cases`). It is not used by the route guard.
#[allow(dead_code)]
fn production_text_round5(src: &str) -> String {
    // 1. Blank out comments and string/char literal contents so braces inside them are inert,
    //    but keep string contents for the scan itself (a call in a string is not a call).
    let b: Vec<char> = src.chars().collect();
    let mut code = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if b[i] == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if b[i] == '"' {
            code.push('"');
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            code.push('"');
            i += 1;
        } else {
            code.push(b[i]);
            i += 1;
        }
    }
    // 2. Cut each `#[cfg(test)]` item: from the attribute to the end of its brace block, or
    //    to the `;` of a brace-less item.
    let mut out = String::new();
    let mut rest = code.as_str();
    while let Some(at) = rest.find("#[cfg(test)]") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "#[cfg(test)]".len()..];
        let open = after.find('{');
        let semi = after.find(';');
        match (open, semi) {
            (Some(o), s) if s.is_none_or(|s| o < s) => {
                let mut depth = 0;
                let mut end = after.len();
                for (k, c) in after[o..].char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = o + k + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                rest = &after[end..];
            }
            (_, Some(s)) => rest = &after[s + 1..],
            _ => rest = "",
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------------------------
// Route-table guard: Rust source reader.
//
// The guard must see exactly the production code of each file. A hand-written scanner got char
// literals (`'"'`, `'{'`), raw strings and nested block comments wrong in an earlier version, which let one
// odd quote or brace blank out later production code. The real Rust lexer (`proc_macro2`, a
// dev-dependency only, already in Cargo.lock) tokenises the file instead: comments never become
// tokens, string/char/byte/raw literals are single tokens, lifetimes are not literals, and
// braces are real delimiters of token groups.
// ---------------------------------------------------------------------------------------------

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Remove whitespace except between two word characters, so `open_x ( a , b )` and
/// `open_x(a,b)` compare equal. Applied to rendered code and to every pattern.
fn squash(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, ch) in c.iter().enumerate() {
        if ch.is_whitespace() {
            let before = out.chars().last();
            let after = c[i..].iter().find(|x| !x.is_whitespace());
            if before.is_some_and(is_word)
                && after.is_some_and(|a| is_word(*a))
                && !out.ends_with(' ')
            {
                out.push(' ');
            }
        } else {
            out.push(*ch);
        }
    }
    out
}

fn push_word(out: &mut String, w: &str) {
    if out.chars().last().is_some_and(is_word) {
        out.push(' ');
    }
    out.push_str(w);
}

fn is_cfg_test_attr(g: &Group) -> bool {
    g.delimiter() == Delimiter::Bracket && squash(&g.stream().to_string()) == "cfg(test)"
}

/// Keywords that start an item or a `let` statement. A `#[cfg(test)]` is cut only in front of
/// one of these.
const ITEM_KEYWORDS: &[&str] = &[
    "mod",
    "fn",
    "struct",
    "enum",
    "union",
    "trait",
    "impl",
    "type",
    "const",
    "static",
    "use",
    "extern",
    "unsafe",
    "async",
    "macro_rules",
    "let",
];

/// If `toks[i]` starts a `#[cfg(test)]` item or statement (or is a file/module-level
/// `#![cfg(test)]`), the index just past it. Returns `None` ("do not erase") for anything else:
/// a `#[cfg(test)]` on a match arm, call argument, tuple or array element, struct-literal field,
/// expression, or anything this reader is unsure about, stays visible, so it can never swallow
/// production code that follows it (found in review).
///
/// A brace-less item ends at its `;`; `use`, `static`, `type`, `const` and `let` end only at a
/// `;` (their initialiser or use-tree may contain braces). Any other item ends at its first
/// `;` or `{...}` group. If no end is found the attribute is left alone.
fn cfg_test_item_end(toks: &[TokenTree], i: usize) -> Option<usize> {
    let TokenTree::Punct(p) = &toks[i] else {
        return None;
    };
    if p.as_char() != '#' {
        return None;
    }
    let mut j = i + 1;
    if matches!(toks.get(j), Some(TokenTree::Punct(b)) if b.as_char() == '!') {
        // `#![cfg(test)]` as the first token of a file or module body: all of it is test code.
        return match toks.get(j + 1) {
            Some(TokenTree::Group(g)) if i == 0 && is_cfg_test_attr(g) => Some(toks.len()),
            _ => None,
        };
    }
    match toks.get(j) {
        Some(TokenTree::Group(g)) if is_cfg_test_attr(g) => {}
        _ => return None,
    }
    j += 1;
    // further attributes on the same item
    while matches!(toks.get(j), Some(TokenTree::Punct(h)) if h.as_char() == '#')
        && matches!(toks.get(j + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket)
    {
        j += 2;
    }
    // the item keyword, after `pub` / `pub(...)`
    let mut k = j;
    while let Some(TokenTree::Ident(id)) = toks.get(k) {
        if id == "pub" {
            k += 1;
            if matches!(toks.get(k), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
            {
                k += 1;
            }
        } else {
            break;
        }
    }
    let Some(TokenTree::Ident(kw)) = toks.get(k) else {
        return None;
    };
    let kw = kw.to_string();
    if !ITEM_KEYWORDS.contains(&kw.as_str()) {
        return None;
    }
    // Words that are keywords only in item position (`union`, `macro_rules`) or that also start an
    // expression (`const { .. }`, `unsafe { .. }`, `async { .. }`) are cut only when the next
    // token proves an item follows; any doubt keeps the code visible (`const
    // { () }`, `union => 1`, `macro_rules => 1` swallowed the production code after them).
    let next = toks.get(k + 1);
    let is_ident = |t: Option<&TokenTree>, names: &[&str]| matches!(t, Some(TokenTree::Ident(n)) if names.contains(&n.to_string().as_str()));
    let proven = match kw.as_str() {
        // `union U {`, `union U<T>`, `union U<..> where`: the name is followed by one of these
        // (`union if ..` and `union as T` are not items).
        "union" => {
            matches!(next, Some(TokenTree::Ident(n)) if !["if", "as", "in", "where", "match", "for", "while", "loop", "return", "else", "move", "ref", "mut", "true", "false", "fn", "struct", "enum", "impl", "trait", "use", "let", "const", "static", "type", "pub", "mod", "extern", "unsafe", "async", "await", "break", "continue", "self", "Self", "super", "crate", "dyn", "abstract", "become", "box", "do", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield"].contains(&n.to_string().as_str()))
                && match toks.get(k + 2) {
                    Some(TokenTree::Group(g)) => g.delimiter() == Delimiter::Brace,
                    Some(TokenTree::Punct(a)) => a.as_char() == '<',
                    Some(TokenTree::Ident(w)) => w == "where",
                    _ => false,
                }
        }
        // `macro_rules! name`: a lone `!` (not the `!` of `!=`, which is Joint) and a name.
        "macro_rules" => {
            matches!(next, Some(TokenTree::Punct(b))
                if b.as_char() == '!' && b.spacing() == proc_macro2::Spacing::Alone)
                && matches!(toks.get(k + 2), Some(TokenTree::Ident(_)))
        }
        "const" => !matches!(next, Some(TokenTree::Group(_))),
        "unsafe" => is_ident(next, &["fn", "impl", "trait", "extern"]),
        "async" => is_ident(next, &["fn", "unsafe"]),
        _ => true,
    };
    if !proven {
        return None;
    }
    let semi_only = match kw.as_str() {
        "use" | "static" | "type" | "let" => true,
        "const" => !is_ident(next, &["fn", "unsafe", "async", "extern"]),
        _ => false,
    };
    let mut m = j;
    while m < toks.len() {
        match &toks[m] {
            TokenTree::Punct(s) if s.as_char() == ';' => return Some(m + 1),
            TokenTree::Group(g) if !semi_only && g.delimiter() == Delimiter::Brace => {
                return Some(m + 1)
            }
            _ => m += 1,
        }
    }
    None
}

/// `items`: items and attributes can stand here (the top level and the inside of `{ }`). Inside
/// `( )` and `[ ]` only expressions, patterns and macro arguments can, so a `#[cfg(test)]` there
/// is never cut (`f!(#[cfg(test)] struct, { Engine::open_memory() })`).
fn render(ts: TokenStream, out: &mut String, items: bool) {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut i = 0;
    while i < toks.len() {
        if items {
            if let Some(end) = cfg_test_item_end(&toks, i) {
                i = end;
                continue;
            }
        }
        match &toks[i] {
            TokenTree::Group(g) => {
                let (o, c) = match g.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                out.push_str(o);
                // A brace group is a block or a body (items may stand in it); `( )` and `[ ]` are
                // not; an invisible group keeps the setting of the place it stands in.
                let inner = match g.delimiter() {
                    Delimiter::Brace => {
                        items
                            && !matches!(i.checked_sub(1).and_then(|j| toks.get(j)), Some(TokenTree::Punct(p)) if p.as_char() == '!')
                            && !(i >= 3
                                && matches!(&toks[i-3], TokenTree::Ident(n) if n == "macro_rules")
                                && matches!(&toks[i-2], TokenTree::Punct(p) if p.as_char() == '!'))
                    }
                    Delimiter::Parenthesis | Delimiter::Bracket => false,
                    Delimiter::None => items,
                };
                render(g.stream(), out, inner);
                out.push_str(c);
            }
            // A raw identifier `r#open` is the identifier `open`.
            TokenTree::Ident(id) => {
                let s = id.to_string();
                push_word(out, s.strip_prefix("r#").unwrap_or(&s));
            }
            TokenTree::Punct(p) => out.push(p.as_char()),
            TokenTree::Literal(l) => {
                let s = l.to_string();
                // Numbers stay; every string/char/byte literal becomes `""` (a call named in a
                // string is not a call).
                if s.starts_with(|c: char| c.is_ascii_digit()) {
                    push_word(out, &s);
                } else {
                    out.push_str("\"\"");
                }
            }
        }
        i += 1;
    }
}

/// Production text of a Rust source in squashed form: comments gone, literals blanked, raw
/// identifiers plain, and every `#[cfg(test)]` item cut out by its real token-tree extent, so
/// later production code is still scanned. A file or module that starts with `#![cfg(test)]`
/// is test-only and renders empty. Panics (failing the guard) if the source does not lex.
fn production_text(src: &str) -> String {
    let ts: TokenStream = src.parse().expect("route guard: source must lex as Rust");
    let mut out = String::new();
    render(ts, &mut out, true);
    out
}

type Route = (&'static str, &'static [&'static str]);

/// Every engine constructor and raw connection open, with the files allowed to name it in
/// production code. The distinctive constructor names are matched as bare identifiers (word
/// boundary on both sides, no `(` and no path prefix needed), so a call, a function value
/// (`.map(Engine::open_memory)`), a parenthesised callee, a turbofish, an alias, a `<T>::` path,
/// a `r#` spelling and an identifier passed to a macro are all the same hit. Only a `fn name`
/// definition is skipped. The generic `open` cannot be matched bare; it is matched after the
/// path heads that can name a constructor.
const ROUTES: &[Route] = &[
    (
        "open_network",
        &["crates/engine/src/remote.rs", "crates/engine/src/lib.rs"],
    ),
    ("open_network_inspection", &[]),
    (
        "open_inspection",
        &["crates/io/src/bundle.rs", "crates/engine/src/lib.rs"],
    ),
    (
        "open_inspection_with",
        &[
            "crates/cli/src/ops/mod.rs",
            "crates/cli/src/ops/import.rs",
            "crates/engine/src/lib.rs",
        ],
    ),
    ("inspection", &["crates/engine/src/lib.rs"]),
    (
        "open_locked",
        &["crates/cli/src/ops/mod.rs", "crates/engine/src/lib.rs"],
    ),
    ("open_locked_lenient", &["crates/engine/src/lib.rs"]),
    ("open_memory", &[]),
    ("open_memory_with", &["crates/engine/src/lib.rs"]),
    ("open_with", &["crates/engine/src/lib.rs"]),
    ("open_lenient", &["crates/engine/src/lib.rs"]),
    ("open_in_memory", &["crates/engine/src/lib.rs"]),
    ("open_with_flags", &[]),
    ("open_in_memory_with_flags", &[]),
    ("open_from_raw", &[]),
    ("duckdb_open", &[]),
    ("duckdb_open_ext", &[]),
    ("Engine::open", &[]),
    ("Self::open", &[]),
    ("Connection::open", &["crates/engine/src/lib.rs"]),
    (">::open", &[]),
];

/// Byte offsets of `pat` in squashed production text. A match must sit on a word boundary at
/// each end that is a word character, and must not be a definition (`fn pat`).
fn call_sites(prod: &str, pat: &str) -> Vec<usize> {
    let pat = squash(pat);
    let starts_word = pat.chars().next().is_some_and(is_word);
    let ends_word = pat.chars().last().is_some_and(is_word);
    prod.match_indices(&pat)
        .map(|(i, _)| i)
        .filter(|&i| {
            let before = &prod[..i];
            let after = &prod[i + pat.len()..];
            !(starts_word && before.chars().last().is_some_and(is_word))
                && !(ends_word && after.chars().next().is_some_and(is_word))
                && !before.ends_with("fn ")
        })
        .collect()
}

/// The offset of the `;` that ends the item at the start of `text`: the first `;` outside any
/// `( )`, `[ ]` or `{ }` (so the `;` of an array length `[u8; 0]` does not end a `type` item).
fn item_end(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (k, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => return Some(k),
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => return Some(k),
            _ => {}
        }
    }
    None
}

/// Whether `text` has `$ident as` (a macro argument renamed by `use $t as $a;`).
fn dollar_as(text: &str) -> bool {
    call_sites(text, "as").into_iter().any(|at| {
        let before = text[..at].trim_end();
        let word_start = before.trim_end_matches(is_word).len();
        word_start < before.len() && before[..word_start].ends_with('$')
    })
}

/// The text of every `macro_rules! name { ... }` body in squashed production text.
fn macro_bodies(prod: &str) -> Vec<&str> {
    let mut bodies = vec![];
    let mut from = 0;
    while let Some(at) = prod[from..].find("macro_rules!") {
        let start = from + at + "macro_rules!".len();
        let bytes = prod.as_bytes();
        let Some(open) = (start..prod.len()).find(|&k| matches!(bytes[k], b'{' | b'(' | b'['))
        else {
            break;
        };
        let (o, c) = match bytes[open] {
            b'{' => (b'{', b'}'),
            b'(' => (b'(', b')'),
            _ => (b'[', b']'),
        };
        let mut depth = 0usize;
        let mut end = prod.len();
        for (k, b) in bytes.iter().enumerate().skip(open) {
            if *b == o {
                depth += 1;
            } else if *b == c {
                depth -= 1;
                if depth == 0 {
                    end = k + 1;
                    break;
                }
            }
        }
        bodies.push(&prod[open..end]);
        from = end;
    }
    bodies
}

/// Route-table violations in one file's source, and the routes seen (for the staleness check).
fn route_violations(
    name: &str,
    src: &str,
    routes: &[Route],
    seen: &mut BTreeMap<String, std::collections::BTreeSet<String>>,
) -> Vec<String> {
    let prod = production_text(src);
    let mut bad = vec![];
    for (pat, ok) in routes {
        for at in call_sites(&prod, pat) {
            if ok.contains(&name) {
                seen.entry((*pat).to_owned())
                    .or_default()
                    .insert(name.to_owned());
            } else {
                let end = (at + pat.len() + 30).min(prod.len());
                let end = (end..=prod.len())
                    .find(|e| prod.is_char_boundary(*e))
                    .unwrap();
                bad.push(format!(
                    "{name}: new production use of `{pat}` near `{}`: review the route table",
                    &prod[at..end]
                ));
            }
        }
    }
    // Constructs the scan cannot read through, forbidden in production code: `include!` (the
    // included text is not in this file) and any macro that mentions a constructor name even in a
    // file the route table allows (a macro can pass the name on to other call sites).
    if !call_sites(&prod, "include!").is_empty() {
        bad.push(format!("{name}: `include!` in production code"));
    }
    // No production macro needs arbitrary token/path/identifier captures outside these
    // reviewed files. These macros dispatch typed columns, UDFs and HTTP responses.
    // Empty allowlist for risky captures: use typed expr/ty captures instead.
    const METAVARIABLE_PATH_ALLOWLIST: &[&str] = &[];
    for body in macro_bodies(&prod) {
        // Conservative structural rule: these captures can supply path syntax or callees.
        if !METAVARIABLE_PATH_ALLOWLIST.contains(&name)
            && [":tt", ":path", ":ident"]
                .iter()
                .any(|kind| body.contains(kind))
            && body.contains("=>")
        {
            bad.push(format!(
                "{name}: macro_rules! structural metavariable path risk"
            ));
        }
        // A macro can also assemble the call from a type it is given (`$t::open(..)`) or declare
        // an alias for it (`type $a = $t;`, `.. as $a`), which no route pattern sees.
        for (what, found) in [
            ("a call to `open`", !call_sites(body, "open").is_empty()),
            ("a `type` item", !call_sites(body, "type").is_empty()),
            ("an `as` alias of a macro argument", dollar_as(body)),
            ("a substituted path", body.contains("::$")),
            ("a use item", !call_sites(body, "use").is_empty()),
        ] {
            if found {
                bad.push(format!(
                    "{name}: `macro_rules!` body holds {what}: a macro can hide a constructor call"
                ));
            }
        }
        for (pat, _) in routes {
            if !call_sites(body, pat).is_empty() {
                bad.push(format!(
                    "{name}: `macro_rules!` body mentions `{pat}`: a macro can hide a constructor call"
                ));
            }
        }
    }
    // An alias of the engine or connection type hides `Engine::open`, `<E>::open`, `C::open` and
    // similar. Both the `use .. as ..` form and a `type` item that names either type (also by a
    // path such as `kalq_engine::Engine` or `duckdb::Connection`) are refused in every file.
    for ty in ["Engine", "Connection"] {
        if !call_sites(&prod, &format!("{ty} as")).is_empty() {
            bad.push(format!("{name}: `{ty} as` aliases the {ty} type"));
        }
    }
    if name.starts_with("crates/engine/src/")
        && name != "crates/engine/src/lib.rs"
        && !call_sites(&prod, "Self::open").is_empty()
    {
        bad.push(format!(
            "{name}: Self::open can hide a raw connection constructor"
        ));
    }
    let mut from = 0;
    while let Some(at) = prod[from..].find("type ") {
        let start = from + at;
        let word_start = !prod[..start].chars().last().is_some_and(is_word);
        if !word_start {
            from = start + 5;
            continue;
        }
        let end = item_end(&prod[start..]).map_or(prod.len(), |e| start + e);
        let item = &prod[start..end];
        for ty in ["Engine", "Connection"] {
            if !call_sites(item, ty).is_empty() {
                bad.push(format!("{name}: a `type` item names `{ty}`: `{item}`"));
            }
        }
        from = end.max(start + 5);
    }
    bad
}

/// Every production `.rs` file of the workspace (crates and the desktop app) with its path
/// relative to the repository root. Skipped: build output, `node_modules`, and the `tests/`,
/// `examples/` and `benches/` folders that sit directly in a crate folder (a `src/tests/` module
/// folder is production-adjacent and is scanned). A file whose first token is `#![cfg(test)]`
/// is test-only and renders empty.
fn production_files() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("route guard: cannot read {}: {e}", dir.display()));
        let crate_root = dir.join("Cargo.toml").exists();
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                let n = p.file_name().unwrap().to_string_lossy().into_owned();
                let skip = n == "target"
                    || n == "node_modules"
                    || (crate_root && matches!(n.as_str(), "tests" | "examples" | "benches"));
                if !skip {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    walk(&root.join("crates"), &mut files);
    walk(&root.join("app"), &mut files);
    files
        .iter()
        .map(|f| {
            let rel = f
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, std::fs::read_to_string(f).unwrap())
        })
        .collect()
}

/// Route table: SQL that did not come from the engine's own caller reaches only locked
/// engines. Every engine constructor and raw connection open in non-test code is listed in
/// `ROUTES` with the files that may name it; a new use fails this test and must be reviewed
///. This is the
/// backstop: the structural guarantee is the crate boundary (`only_kalq_engine_depends_on_duckdb`)
/// and the sealed `NetworkAccess` capability.
#[test]
fn untrusted_sql_routes_reach_only_locked_engines() {
    let mut seen: BTreeMap<String, std::collections::BTreeSet<String>> = Default::default();
    let mut bad = vec![];
    for (name, src) in production_files() {
        bad.extend(route_violations(&name, &src, ROUTES, &mut seen));
    }
    assert!(
        bad.is_empty(),
        "route table violations:\n{}",
        bad.join("\n")
    );
    // The routes named in the audit really exist (the table is not stale).
    for (pat, files) in [
        ("open_network", &["crates/engine/src/remote.rs"][..]),
        ("open_inspection", &["crates/io/src/bundle.rs"][..]),
        (
            "open_inspection_with",
            &["crates/cli/src/ops/mod.rs", "crates/cli/src/ops/import.rs"][..],
        ),
    ] {
        for f in files {
            assert!(
                seen.get(pat).is_some_and(|s| s.contains(*f)),
                "{pat} in {f}"
            );
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // The one general entry point opens the locked catalog.
    let ops =
        production_text(&std::fs::read_to_string(root.join("crates/cli/src/ops/mod.rs")).unwrap());
    assert!(ops.contains(&squash("Engine::open_locked(&project, cfg)")));
    // Only `open_network` grants network access: `inspection(` is called exactly
    // twice in engine/src/lib.rs (one network-free, one network).
    let lib =
        production_text(&std::fs::read_to_string(root.join("crates/engine/src/lib.rs")).unwrap());
    assert_eq!(call_sites(&lib, "inspection").len(), 2);
    assert!(lib.contains(&squash("Self::inspection(paths, &names, false, cfg)")));
    assert!(lib.contains(&squash("Self::inspection(&[], extensions, true,")));
}

/// One lexer case: `src` goes through the lexer; every `visible` fragment must survive in the
/// production text and no `hidden` fragment may.
struct LexCase {
    name: &'static str,
    src: &'static str,
    visible: &'static [&'static str],
    hidden: &'static [&'static str],
}

const LEX_CASES: &[LexCase] = &[
    LexCase {
        name: "char literal double quote then call",
        src: r#"fn a() { let c = '"'; } fn b() { Engine::open_memory(); }"#,
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "byte char double quote then call",
        src: r#"fn a() { let c = b'"'; } fn b() { Engine::open_memory(); }"#,
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "escaped quote char literal then call",
        src: r#"fn a() { let c = '\''; let d = '\\'; } fn b() { open_x(); }"#,
        visible: &["open_x("],
        hidden: &[],
    },
    LexCase {
        name: "brace char literals",
        src: r#"fn a() { let o = '{'; let c = '}'; } fn b() { open_x(); }"#,
        visible: &["open_x("],
        hidden: &[],
    },
    LexCase {
        name: "lifetimes are not char literals",
        src: r#"fn a<'a>(x: &'a str) -> &'static str { open_a(); x } fn b<'b>() { open_b(); }"#,
        visible: &["open_a(", "open_b("],
        hidden: &[],
    },
    LexCase {
        name: "raw strings hide contents and braces",
        src: "fn a() { let s = r\"} open_in_raw( {\"; let t = r#\"a\" } open_in_raw2( {\"#; \
              let u = br##\"x\"# } open_in_raw3( {\"##; } fn b() { open_x(); }",
        visible: &["open_x("],
        hidden: &["open_in_raw(", "open_in_raw2(", "open_in_raw3("],
    },
    LexCase {
        name: "raw string ending in backslash",
        src: r#"fn a() { let p = r"C:\"; } fn b() { open_x(); }"#,
        visible: &["open_x("],
        hidden: &[],
    },
    LexCase {
        name: "normal and byte strings with escapes",
        src: r#"fn a() { let s = "a\"b open_in_str( {"; let t = b"\"} open_in_bytes("; } fn b() { open_x(); }"#,
        visible: &["open_x("],
        hidden: &["open_in_str(", "open_in_bytes("],
    },
    LexCase {
        name: "line comments hide code",
        src: "fn a() { // open_in_comment( {\n open_x(); }\n",
        visible: &["open_x("],
        hidden: &["open_in_comment("],
    },
    LexCase {
        name: "nested block comments",
        src: "fn a() { /* outer /* inner open_in_inner( */ open_in_outer( */ open_x(); }",
        visible: &["open_x("],
        hidden: &["open_in_inner(", "open_in_outer("],
    },
    LexCase {
        name: "cfg(test) item containing an open-brace char literal",
        src: "fn a() { open_before(); }\n#[cfg(test)]\nmod tests { fn t() { let o = '{'; hidden_t(); } }\n\
              fn b() { open_after(); }",
        visible: &["open_before(", "open_after("],
        hidden: &["hidden_t("],
    },
    LexCase {
        name: "cfg(test) item containing a close-brace char literal",
        src: "#[cfg(test)]\nmod tests { fn t() { let c = '}'; } fn u() { hidden_u(); } }\n\
              fn b() { open_after(); }",
        visible: &["open_after("],
        hidden: &["hidden_u("],
    },
    LexCase {
        name: "cfg(test) fn, impl, use and const items",
        src: "#[cfg(test)] fn f() { hidden_f(); }\n#[cfg(test)] impl X { fn g() { hidden_g(); } }\n\
              #[cfg(test)] use a::{b, c};\n#[cfg(test)] const K: S = S { a: 1 };\nfn p() { open_after(); }",
        visible: &["open_after("],
        hidden: &["hidden_f(", "hidden_g("],
    },
    LexCase {
        name: "cfg(not(test)) stays production",
        src: "#[cfg(not(test))] fn f() { open_prod(); }",
        visible: &["open_prod("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) match arm ending in a comma",
        src: "fn f(x: bool) { let _ = match x { #[cfg(test)] true => 1, false => Engine::open_memory(), }; }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) match arm before a braced production arm",
        src: "fn f(x: bool) { match x { #[cfg(test)] true => 1, false => { let _ = Engine::open_memory(); } } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) tuple element",
        src: "fn f() { let _ = (#[cfg(test)] 1, Engine::open_network_inspection(&[\"httpfs\"])); }",
        visible: &["Engine::open_network_inspection("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) struct literal field",
        src: "fn f() -> S { S { #[cfg(test)] debug: true, engine: Engine::open_memory().unwrap(), } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) call argument and array element",
        src: "fn f() { g(#[cfg(test)] 1, Engine::open_memory()); let _ = [#[cfg(test)] 1, open_x()]; }",
        visible: &["Engine::open_memory(", "open_x("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) attribute with no item after it",
        src: "fn f() { #[cfg(test)] } fn g() { open_x(); }",
        visible: &["open_x("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) let statement ends at its semicolon",
        src: "fn f() { #[cfg(test)] let t = S { a: 1 }; open_x(); }",
        visible: &["open_x("],
        hidden: &["S{a:1}"],
    },
    LexCase {
        name: "inner cfg(test) not at the start of a body erases nothing",
        src: "fn f() { open_a(); #![cfg(test)] open_b(); }",
        visible: &["open_a(", "open_b("],
        hidden: &[],
    },
    LexCase {
        name: "file-level inner cfg(test) makes the whole file test-only",
        src: "#![cfg(test)]\nfn t() { hidden_t(); }\nfn u() { hidden_u(); }",
        visible: &[],
        hidden: &["hidden_t(", "hidden_u("],
    },
    LexCase {
        name: "cfg(test) inline const block statement keeps the code after it",
        src: "fn f() { #[cfg(test)] const { () } let _ = Engine::open_memory(); }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `union` match arm keeps the production arm",
        src: "fn f(x: i32) { match x { #[cfg(test)] union => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `macro_rules` match arm keeps the production arm",
        src: "fn f(x: i32) { match x { #[cfg(test)] macro_rules => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `union` struct-literal field keeps the engine field",
        src: "fn f() -> S { S { #[cfg(test)] union: true, engine: { Engine::open_memory().unwrap() } } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) unsafe block statement is kept (it is not an item)",
        src: "fn f() { #[cfg(test)] unsafe { x(); } Engine::open_memory(); }",
        visible: &["x(", "Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) async block statement is kept (it is not an item)",
        src: "fn f() { #[cfg(test)] async { x(); } Engine::open_memory(); }",
        visible: &["x(", "Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `union if` match arm keeps the production arm",
        src: "fn f(x: i32) { match x { #[cfg(test)] union if union > 0 => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `union as` cast in a tuple keeps the next element",
        src: "fn f(union: u8) { let _ = (#[cfg(test)] union as u16, { let _ = Engine::open_memory(); }); }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) on a `macro_rules != 0` comparison keeps the next element",
        src: "fn f(macro_rules: i32) { let _ = (#[cfg(test)] macro_rules != 0, { let _ = Engine::open_memory(); }); }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) item keywords inside call arguments are never cut",
        src: "fn f() { pick!(#[cfg(test)] struct, { Engine::open_memory() }); drop_attr!(#![cfg(test)] Engine::open_inspection(&[], &[])); }",
        visible: &["Engine::open_memory(", "Engine::open_inspection("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) item keywords inside an array are never cut",
        src: "fn f() { let _ = [#[cfg(test)] fn, { Engine::open_memory() }]; }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) async expression without a block keeps the next element",
        src: "fn f() { let _ = (#[cfg(test)] async || 1, { Engine::open_memory() }); }",
        visible: &["Engine::open_memory("],
        hidden: &[],
    },
    LexCase {
        name: "cfg(test) union with generics and a where clause is still cut",
        src: "#[cfg(test)] union U<T> where T: Copy { a: T }\n#[cfg(test)] union V { b: u8 }\nfn p() { open_after(); }",
        visible: &["open_after("],
        hidden: &["a:T", "b:u8"],
    },
    LexCase {
        name: "cfg(test) union and macro_rules items are still cut",
        src: "#[cfg(test)] union U { a: u8 }\n#[cfg(test)] macro_rules! m { () => { hidden_m(); }; }\n\
              #[cfg(test)] unsafe fn t() { hidden_u(); }\nfn p() { open_after(); }",
        visible: &["open_after("],
        hidden: &["a:u8", "hidden_m(", "hidden_u("],
    },
    LexCase {
        name: "raw identifiers are plain identifiers",
        src: "fn f() { Engine::r#open_memory(); }",
        visible: &["Engine::open_memory("],
        hidden: &["r#"],
    },
    LexCase {
        name: "call in a string is not a call",
        src: r#"fn a() { let s = "Engine::open_memory("; }"#,
        visible: &[],
        hidden: &["Engine::open_memory("],
    },
];

/// The failing fragments of `case` under `lex`, empty when the lexer handles it.
fn lex_case_failures(lex: &dyn Fn(&str) -> String, case: &LexCase) -> Vec<String> {
    let out = lex(case.src);
    let out = squash(&out);
    let mut f = vec![];
    for v in case.visible {
        if !out.contains(&squash(v)) {
            f.push(format!("`{v}` was erased"));
        }
    }
    for h in case.hidden {
        if out.contains(&squash(h)) {
            f.push(format!("`{h}` leaked"));
        }
    }
    f
}

#[test]
fn production_text_handles_every_lexer_case() {
    let mut failures = vec![];
    for case in LEX_CASES {
        for f in lex_case_failures(&production_text, case) {
            failures.push(format!("{}: {f}", case.name));
        }
    }
    assert!(
        failures.is_empty(),
        "lexer failures:\n{}",
        failures.join("\n")
    );
}

/// The cases discriminate: the earlier lexer fails the char-literal, raw-string and
/// nested-comment cases the reviewers described.
#[test]
fn round5_lexer_fails_the_lexer_cases() {
    let failing: Vec<&str> = LEX_CASES
        .iter()
        .filter(|c| !lex_case_failures(&production_text_round5, c).is_empty())
        .map(|c| c.name)
        .collect();
    for must in [
        "char literal double quote then call",
        "byte char double quote then call",
        "raw strings hide contents and braces",
        "raw string ending in backslash",
        "nested block comments",
        "cfg(test) item containing an open-brace char literal",
        "cfg(test) item containing a close-brace char literal",
    ] {
        assert!(
            failing.contains(&must),
            "the earlier lexer should fail `{must}`: {failing:?}"
        );
    }
}

/// A production file with `'"'` followed by a forbidden call is still caught by the guard, and
/// a `#[cfg(test)]` item with `'{'` does not hide later production calls.
#[test]
fn route_guard_catches_calls_after_char_literals() {
    let mut seen = Default::default();
    for src in [
        r#"fn q(s: &str) -> String { s.replace('"', "\"\"") } fn g() { Engine::open_memory().unwrap(); }"#,
        r#"fn q() { let c = b'"'; } fn g() { Self::open_memory_with(&cfg); }"#,
        "#[cfg(test)]\nmod t { fn x() { let c = '{'; } }\nfn g() { let e = Engine::open_memory(); }",
        "fn g() { let e = kalq_engine::Engine::open_network_inspection(&net(), &[]); }",
        "fn g() { let e = Engine :: open_memory\n( ); }",
    ] {
        let bad = route_violations("crates/x/src/lib.rs", src, ROUTES, &mut seen);
        assert!(!bad.is_empty(), "guard missed a forbidden call in: {src}");
    }
    // Adversarial inputs: function values, parenthesised callee, combinators, aliases,
    // `<T>::` paths, raw identifiers, turbofish, macros, include!.
    for src in [
        "fn g1() { let f = Engine::open_network_inspection; let _ = f(&[]); }",
        "fn g2() { let _ = (Engine::open_memory)(); }",
        "fn g3() { let _ = Some(&[][..]).map(Engine::open_network_inspection); }",
        "use kalq_engine::Engine as E;\nfn g4(p: &Project) { let _ = E::open(p); }",
        "use duckdb::Connection as C;\nfn g5() { let _ = C::open_in_memory(); }",
        "use duckdb::Connection as C;\nfn g5() { let _ = C::open_with_flags(\"x.db\", cfg); }",
        "fn g6(p: &Project) { let _ = <Engine>::open(p); }",
        "fn g6b() { let _ = <Connection>::open_in_memory(); }",
        "fn g7(p: &Project) { let _ = Engine::r#open(p); let _ = Connection::r#open_in_memory(); }",
        "fn g7b() { let _ = Engine::r#open_memory(); }",
        "fn g8() { let _ = Connection::open::<&str>(\"x.db\"); }",
        "fn g8b(p: &Path) { let _ = Engine::open::<&Path>(p); }",
        "macro_rules! mk { ($f:ident) => { Engine::$f() }; }\nfn g9() { mk!(open_memory); }",
        "macro_rules! mk { () => { Engine::open_inspection(&[], &[]) }; }",
        "fn g10() { include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\")); }",
        "fn g11() { let _ = duckdb_open_ext(a, b, c, d); }",
        "fn g12() { let _ = Connection::open_from_raw(raw); }",
        // each earlier cfg(test) bypass, as a whole file
        "fn f(x: bool) { let _ = match x { #[cfg(test)] true => 1, false => Engine::open_memory(), }; }",
        "fn f() { let _ = (#[cfg(test)] 1, Engine::open_memory()); }",
        "fn f(x: bool) { match x { #[cfg(test)] true => 1, false => { let _ = Engine::open_memory(); } } }",
        "fn f() -> S { S { #[cfg(test)] debug: true, engine: Engine::open_memory().unwrap(), } }",
        // `const { () }`, `union` and `macro_rules` used as ordinary words
        "fn f() {\n#[cfg(test)]\nconst { () }\nlet _ = Engine::open_memory();\n}",
        "fn f(x: i32) { match x { #[cfg(test)] union => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        "fn f(x: i32) { match x { #[cfg(test)] macro_rules => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        "fn f() -> S { S { #[cfg(test)] union: true, engine: { Engine::open_memory().unwrap() } } }",
        // path-qualified type aliases of the engine
        "type E = kalq_engine::Engine;\nfn g(p: &Project) { let _ = E::open(p); }",
        "type E = Engine;\nfn g(p: &Project) { let _ = E::open(p); }",
        "type C = duckdb::Connection;\nfn g() { let _ = C::open(\"x.db\"); }",
        "use duckdb::Connection as C;\nfn g() { let _ = C::open(\"x.db\"); }",
        "use kalq_engine::{Conn, Engine as E};\nfn g(p: &Project) { let _ = E::open(p); }",
        // the network constructor, in any file but the engine's own
        "fn g() { let _ = Engine::open_network(&[\"httpfs\"]); }",
        // `union if`, `union as`, `macro_rules !=` and groups keep the code
        "fn f(x: i32) { match x { #[cfg(test)] union if union > 0 => 1, _ => { let _ = Engine::open_memory(); 2 } } }",
        "fn f(union: u8) { let _ = (#[cfg(test)] union as u16, { let _ = Engine::open_memory(); }); }",
        "fn f(macro_rules: i32) { let _ = (#[cfg(test)] macro_rules != 0, { let _ = Engine::open_memory(); }); }",
        "fn f() { pick_second!(#[cfg(test)] struct, { Engine::open_memory() }); }",
        "fn f() { drop_attr!(#![cfg(test)] Engine::open_memory()); }",
    ] {
        let bad = route_violations("crates/x/src/lib.rs", src, ROUTES, &mut seen);
        assert!(!bad.is_empty(), "guard missed: {src}");
    }
    // The same aliases inside kalq-engine, in a module that is not `lib.rs` (an earlier case that
    // was dropped later): `kalq-engine` itself depends on `duckdb`, so the manifest test cannot see
    // them, and the allowlist for `Connection::open` names `lib.rs` only.
    for src in [
        "use duckdb::Connection as C;\nfn sneak() { let _ = C::open(\"x.db\"); }",
        "type C = duckdb::Connection;\nfn sneak() { let _ = C::open(\"x.db\"); }",
        "use duckdb::Connection as C;\nfn g5() { let _ = C::open_in_memory(); }",
        "use duckdb::Connection as C;\nfn g5() { let _ = C::open_with_flags(\"x.db\", cfg); }",
    ] {
        let bad = route_violations("crates/engine/src/register.rs", src, ROUTES, &mut seen);
        assert!(!bad.is_empty(), "guard missed in the engine: {src}");
    }
    // a `;` inside an array length does not end a `type` item, and a macro
    // can assemble `$t::open(..)` or a `type` / `as` alias from what it is given.
    for src in [
        "trait Id { type Out; }\nimpl<T> Id for ([u8; 0], T) { type Out = T; }\ntype C = <([u8; 0], duckdb::Connection) as Id>::Out;\nfn sneak() { let _ = C::open(\"x.db\"); }",
        "use duckdb::Connection;\nmacro_rules! call_open { ($t:ident, $p:expr) => { $t::open($p) }; }\nfn sneak() { let _ = call_open!(Connection, \"x.db\"); }",
        "use duckdb::Connection;\nmacro_rules! mk_alias { ($a:ident, $t:ident) => { type $a = $t; }; }\nmk_alias!(C, Connection);\nfn sneak() { let _ = C::open(\"x.db\"); }",
        "use duckdb::Connection;\nmacro_rules! mk_use { ($a:ident, $t:ident) => { use $t as $a; }; }\nmk_use!(C, Connection);\nfn sneak() { let _ = C::open(\"x.db\"); }",
    ] {
        for file in ["crates/engine/src/register.rs", "crates/x/src/lib.rs"] {
            let bad = route_violations(file, src, ROUTES, &mut seen);
            assert!(!bad.is_empty(), "guard missed in {file}: {src}");
        }
    }
    for src in [
        r#"fn f(dtype: u8) -> u16 { dtype as u16 } type C = duckdb::Connection; fn sneak() { C::open("x.db"); }"#,
        r#"fn f() { for dtype in [0] { type C = duckdb::Connection; C::open("x.db"); } }"#,
        r#"fn f(x: i32) { match x { #[cfg(test)] union if <bool as Default>::default() => 1, _ => { Engine::open_memory(); 2 } } }"#,
        r#"macro_rules! pick { { #[cfg(test)] struct, $e:expr } => { $e }; } fn sneak() { pick! { #[cfg(test)] struct, { Engine::open_memory() } }; }"#,
        r#"macro_rules! drop_attr { { #![cfg(test)] $e:expr } => { $e }; } fn sneak() { drop_attr! { #![cfg(test)] Engine::open_memory() }; }"#,
        r#"use duckdb::Connection; macro_rules! invoke { ($t:ident, $m:ident, $p:expr) => { $t::$m($p) }; } fn sneak() { invoke!(Connection, open, "x.db"); }"#,
        r#"macro_rules! mk_use { ($a:ident, $t:path, $kw:tt) => { use $t $kw $a; }; } mk_use!(C, duckdb::Connection, as); fn sneak() { C::open("x.db"); }"#,
        r#"fn f(macro_rules: i32) { let _ = { #[cfg(test)] macro_rules != 0 || { Engine::open_memory(); true } }; }"#,
        r#"fn f(union: u8) { let _ = { #[cfg(test)] union as u16 + { Engine::open_memory(); 1 } }; }"#,
    ] {
        assert!(
            !route_violations("crates/engine/src/register.rs", src, ROUTES, &mut seen).is_empty(),
            "missed {src}"
        );
    }
    assert_eq!(item_end("type X } rest;"), Some(7));
    // A word ending in `type` is not a type alias, even when its expression names Connection.
    let ordinary = "struct Connection; impl Connection { fn iter() -> [u8; 0] { [] } } fn f() { for dtype in Connection::iter() { let _ = dtype; } }";
    assert!(
        route_violations("crates/engine/src/register.rs", ordinary, ROUTES, &mut seen).is_empty()
    );
    // The terminating `;` of a `type` item is the first one outside any bracket.
    assert_eq!(item_end("type C = [u8; 0];x"), Some(16));
    assert_eq!(item_end("type C = (a; b)"), None);
    // `macro_bodies` is the only rule that fires in a file the route table allows (`no_macro`
    // mutation): a macro in the engine's own lib.rs that hides an allowed constructor name.
    let bad = route_violations(
        "crates/engine/src/lib.rs",
        "macro_rules! mk { () => { Engine::open_inspection(&[], &[]) }; }",
        ROUTES,
        &mut seen,
    );
    assert!(
        bad.iter().any(|b| b.contains("macro_rules!")),
        "macro body not rejected in an allowed file: {bad:?}"
    );
    // A file is production unless its first token is `#![cfg(test)]`: a `tests.rs` without it is
    // scanned even if some other file declares `#[cfg(test)] mod tests;`.
    let t = "fn t() { Engine::open_memory(); }";
    assert!(!route_violations("crates/x/src/tests.rs", t, ROUTES, &mut seen).is_empty());
    let t = format!("#![cfg(test)]\n{t}");
    assert!(route_violations("crates/x/src/tests.rs", &t, ROUTES, &mut seen).is_empty());
    // The same calls inside a test item, a comment or a string are not production calls.
    for src in [
        "#[cfg(test)]\nmod t { fn x() { Engine::open_memory(); } }",
        "// Engine::open_memory()\nfn g() {}",
        r#"fn g() { let s = "Engine::open_memory()"; }"#,
        "fn open_memory() {}",
        "type Row = (String, u32);\nfn g(e: &Engine) {}",
        "use kalq_engine::{Engine, Conn};\nfn g(e: &Engine) {}",
    ] {
        let bad = route_violations("crates/x/src/lib.rs", src, ROUTES, &mut seen);
        assert!(bad.is_empty(), "false positive {bad:?} for: {src}");
    }
}

#[test]
fn production_text_cuts_test_items_but_keeps_later_code() {
    let src = "fn a() { open_x(); }\n#[cfg(test)]\nmod tests { fn t() { \"}\"; hidden(); } }\nfn b() { later(); } // open_y(\n";
    let p = production_text(src);
    assert!(p.contains("open_x(") && p.contains("later("));
    assert!(!p.contains("hidden(") && !p.contains("open_y("));
}

/// Saved project views (`views:` in project.yaml) run only on the locked project catalog. The
/// network inspection engine registers one table definition and never a project view, so view
/// SQL cannot reach an engine that keeps external access.
#[test]
fn project_view_sql_never_runs_on_network_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    project.views.push(kalq_core::ViewDef {
        name: "v".into(),
        sql: "SELECT 1; CREATE TABLE pwned AS SELECT 1; INSTALL httpfs".into(),
    });
    // The network engine is out of reach from here; the in-crate test
    // `project_view_sql_never_runs_on_the_network_engine` (network_tests.rs) registers a URL
    // table on it and checks that no project view or sentinel object exists.
    // A local table on a local inspection engine registers, and still no project view exists
    // on it (registration here succeeds, so the check is not vacuous).
    let csv = dir.path().join("p/data/l.csv");
    std::fs::create_dir_all(csv.parent().unwrap()).unwrap();
    std::fs::write(&csv, "a,b\n1,2\n").unwrap();
    let local_def = TableDef {
        name: "l".into(),
        source: Source {
            path: Some("data/l.csv".into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: BTreeMap::new(),
        schema: None,
    };
    let local = Engine::open_inspection(&[csv.as_path()], &[]).unwrap();
    local.register_table(&project, &local_def).unwrap();
    assert_eq!(
        local.query("SELECT count(*) FROM l").unwrap().rows[0][0],
        json!(1)
    );
    let views = local
        .query("SELECT count(*) FROM duckdb_views() WHERE NOT internal AND view_name = 'v'")
        .unwrap();
    assert_eq!(views.rows[0][0], json!(0), "{views:?}");
    // Source guards, over every production file of the workspace: view registration is named
    // only in `crates/cli/src/ops/mod.rs`, once, in the same function as the locked open; and
    // the import, bundle and engine code never read `project.views` at all.
    let prods: Vec<(String, String)> = production_files()
        .into_iter()
        .map(|(n, src)| {
            let t = production_text(&src);
            (n, t)
        })
        .collect();
    for (name, text) in &prods {
        let n = call_sites(text, "register_views").len();
        if name == "crates/cli/src/ops/mod.rs" {
            assert_eq!(n, 1, "{name}");
        } else {
            assert_eq!(n, 0, "{name} names register_views");
        }
        if name == "crates/cli/src/ops/import.rs"
            || name == "crates/io/src/bundle.rs"
            || name.starts_with("crates/engine/src/")
        {
            assert!(!text.contains(".views"), "{name} reads project views");
            assert!(call_sites(text, "views").is_empty(), "{name} names views");
        }
    }
    let ops = &prods
        .iter()
        .find(|(n, _)| n == "crates/cli/src/ops/mod.rs")
        .unwrap()
        .1;
    let open = ops
        .find(&squash("Engine::open_locked(&project, cfg)"))
        .unwrap();
    let reg = ops.find("register_views").unwrap();
    assert!(open < reg);
    assert!(
        !ops[open..reg].contains("fn "),
        "register_views must follow the locked open in the same function"
    );
    let chart = &prods
        .iter()
        .find(|(n, _)| n == "crates/cli/src/ops/chart.rs")
        .unwrap()
        .1;
    // Only the body of `register_views` (its braces), not the rest of the file.
    let from = chart.find("fn register_views(").unwrap();
    let open = from + chart[from..].find('{').unwrap();
    let mut depth = 0usize;
    let close = chart[open..]
        .char_indices()
        .find_map(|(k, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + k + 1)
        })
        .unwrap();
    let body = &chart[open..close];
    assert!(body.contains("ctx.engine.exec(") && !body.contains("open_network"));
}

/// `open_inspection` / `open_inspection_with` take a closed list of local scanners
/// (`LocalExtension`): no variant names a network extension and no function accepts text, so no
/// production crate can obtain `httpfs`, `postgres` or `mysql` (in any letter case) from a public
/// engine. The earlier string denylist (`extensions.contains(&"httpfs")`) is gone.
#[test]
fn open_inspection_extensions_are_a_closed_local_list() {
    let lib =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs")).unwrap();
    // The enum has exactly the two local variants.
    let at = lib
        .find("pub enum LocalExtension {")
        .expect("LocalExtension enum");
    let body = &lib[at..at + lib[at..].find("\n}").unwrap()];
    let variants: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//") && l.ends_with(',') && !l.contains(' '))
        .map(|l| l.trim_end_matches(','))
        .collect();
    assert_eq!(variants, ["Sqlite", "Excel"], "{body}");
    // Both public openers take the enum, never text, and no denylist remains.
    let prod = &lib;
    assert!(prod.contains("pub fn open_inspection(paths: &[&Path], extensions: &[LocalExtension])"));
    assert!(prod.contains("extensions: &[LocalExtension],\n        cfg: &EngineConfig,"));
    assert!(
        !prod.contains("contains(&\"httpfs\")"),
        "string denylist is back"
    );
    // Opened with every variant, the engine has no network extension loaded and refuses a URL.
    let dir = tempfile::tempdir().unwrap();
    let extensions = if cfg!(feature = "db-connect") {
        vec![LocalExtension::Sqlite, LocalExtension::Excel]
    } else {
        assert_eq!(
            Engine::open_inspection(&[dir.path()], &[LocalExtension::Sqlite])
                .err()
                .unwrap()
                .to_string(),
            kalq_core::DATABASE_UNAVAILABLE
        );
        vec![LocalExtension::Excel]
    };
    let e = Engine::open_inspection(&[dir.path()], &extensions).unwrap();
    // No scanner function of a network extension exists on the engine.
    let n = e
        .query(
            "SELECT count(*) FROM duckdb_functions() WHERE function_name IN \
             ('postgres_scan', 'postgres_attach', 'postgres_query', 'mysql_scan', 'mysql_attach', \
              'mysql_query')",
        )
        .unwrap();
    assert_eq!(n.rows[0][0], json!(0));
    assert!(e
        .query("SELECT * FROM read_csv('https://example.invalid/a.csv')")
        .is_err());
}

/// Payloads that break out of each quoting context and then try to create the sentinel object
/// `pwned`: raw (no quote, for an unquoted splice), single-quote, double-quote, and a bare
/// `;` form for identifiers.
const PAYLOADS: [&str; 4] = [
    "1); CREATE TABLE pwned AS SELECT 1; --",
    "x'); CREATE TABLE pwned AS SELECT 1; --",
    "x\"); CREATE TABLE pwned AS SELECT 1; --",
    "s; CREATE TABLE pwned AS SELECT 1; --",
];

/// Hostile user-influenced values (table and schema names, file names, CSV headers and cells,
/// reader options of every format, URL text) must stay data: none may become an extra SQL
/// statement or smuggle in an extension load. A sentinel object `pwned` is what every payload
/// tries to create. Each payload breaks out of a different quoting context (see `PAYLOADS`), so
/// deleting `quote_lit` or `quote_ident` from any position (value, object key, schema, table
/// name, path) lets one of them create `pwned`. Every case also states whether the hostile text
/// is valid data for that option (registration must then succeed and read it as data) or not
/// (registration must fail), so a payload that is silently dropped is a failure too.
#[test]
fn hostile_values_never_become_sql_or_extension_loads() {
    let mut env = EnvGuard::lock();
    let home = tempfile::tempdir().unwrap();
    env.isolate_home(home.path());
    let proj_dir = tempfile::tempdir().unwrap();
    let project = Project::init(proj_dir.path().join("p")).unwrap();
    let data = project.dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    // Windows rejects `"`, `;`-free reserved characters and newlines in file names; the hostile
    // file name is a Unix-only case.
    #[cfg(unix)]
    let fname = format!("a{}\n{}.csv", PAYLOADS[1], PAYLOADS[2]);
    #[cfg(not(unix))]
    let fname = "a.csv".to_string();
    let file = data.join(&fname);
    let header_a = format!("x{}", PAYLOADS[2]);
    let header_b = format!("y{}", PAYLOADS[1]);
    std::fs::write(
        &file,
        format!(
            "\"{}\",\"{}\"\n{},INSTALL httpfs;LOAD httpfs\n1,2\n",
            header_a.replace('"', "\"\""),
            header_b.replace('"', "\"\""),
            PAYLOADS[1].replace(',', ";")
        ),
    )
    .unwrap();
    let json_file = data.join("h.json");
    std::fs::write(&json_file, r#"[{"a":1,"b":"INSTALL httpfs"}]"#).unwrap();
    let rel = |p: &Path| format!("data/{}", p.file_name().unwrap().to_string_lossy());
    let def = |name: &str,
               schema: Option<&str>,
               format: Format,
               path: &Path,
               opts: &[(&str, serde_json::Value)]| TableDef {
        name: name.into(),
        source: Source {
            path: Some(rel(path)),
            ..Default::default()
        },
        format,
        options: opts
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        schema: schema.map(Into::into),
    };
    // (case, Some(true) = hostile text is valid data and must register, Some(false) = must be
    // refused, None = either, only the sentinel is checked)
    let obj = |kv: &[(&str, &str)]| -> serde_json::Value {
        serde_json::Value::Object(kv.iter().map(|(k, v)| (k.to_string(), json!(v))).collect())
    };
    let mut cases: Vec<(TableDef, Option<bool>)> = vec![
        (def("plain", None, Format::Csv, &file, &[]), Some(true)),
        // Object keys are quoted: a `types` object keyed by the file's real hostile headers (they
        // hold `"`, `'`, `)` and `;`) must register and read as data. If the key were spliced
        // unquoted the statement would not parse, so registration fails (this case
        // kills the `key` mutation of `lit()`).
        (
            def(
                "types_hdr",
                None,
                Format::Csv,
                &file,
                &[(
                    "types",
                    obj(&[
                        (header_a.as_str(), "VARCHAR"),
                        (header_b.as_str(), "VARCHAR"),
                    ]),
                )],
            ),
            Some(true),
        ),
        (
            def("hdr", None, Format::Csv, &file, &[("header", json!(true))]),
            Some(true),
        ),
    ];
    for (i, p) in PAYLOADS.iter().enumerate() {
        let p: &str = p;
        let csv = |n: String, s: Option<&str>, o: &[(&str, serde_json::Value)]| {
            def(&n, s, Format::Csv, &file, o)
        };
        // names and schemas
        cases.push((csv(format!("t{i}{p}"), None, &[]), Some(true)));
        cases.push((csv(format!("n{i}"), Some(p), &[]), Some(true)));
        // option values: a one-character delimiter/quote is the only valid text there
        cases.push((
            csv(format!("o1_{i}"), None, &[("delimiter", json!(p))]),
            Some(false),
        ));
        cases.push((
            csv(format!("o6_{i}"), None, &[("quote", json!(p))]),
            Some(false),
        ));
        // `types` object: key is a column name, value a type name
        cases.push((
            csv(
                format!("o2k_{i}"),
                None,
                &[(
                    "types",
                    obj(&[(header_a.as_str(), "VARCHAR"), (p, "VARCHAR")]),
                )],
            ),
            None,
        ));
        cases.push((
            csv(
                format!("o2v_{i}"),
                None,
                &[("types", obj(&[("x", &format!("INT{p}"))]))],
            ),
            Some(false),
        ));
        // names list and nested array/object values
        cases.push((
            csv(
                format!("o3_{i}"),
                None,
                &[("names", json!([p, header_b.clone()]))],
            ),
            None,
        ));
        cases.push((
            csv(
                format!("o3n_{i}"),
                None,
                &[("names", json!([[p], {"k": p}]))],
            ),
            None,
        ));
        cases.push((
            csv(
                format!("o4_{i}"),
                None,
                &[("sheet", json!(p)), ("skip", json!(p))],
            ),
            None,
        ));
        cases.push((
            csv(format!("o5_{i}"), None, &[(&format!("a b{p}"), json!(1))]),
            Some(false),
        ));
        // other formats
        cases.push((
            def(
                &format!("j{i}"),
                None,
                Format::Json,
                &json_file,
                &[("columns", obj(&[(p, "INTEGER")]))],
            ),
            None,
        ));
        // object-key breakout: a key that closes the struct and the call, then a second statement
        let breakout = format!("a': 'VARCHAR'}}); CREATE TABLE pwned AS SELECT 1; --{p}");
        cases.push((
            def(
                &format!("jk{i}"),
                None,
                Format::Json,
                &json_file,
                &[("columns", obj(&[(breakout.as_str(), "INTEGER")]))],
            ),
            None,
        ));
        cases.push((
            def(
                &format!("jd{i}"),
                None,
                Format::Json,
                &json_file,
                &[("dateformat", json!(p))],
            ),
            None,
        ));
        cases.push((
            def(
                &format!("nd{i}"),
                None,
                Format::Ndjson,
                &json_file,
                &[("format", json!(p))],
            ),
            None,
        ));
        cases.push((
            def(
                &format!("pq{i}"),
                Some(p),
                Format::Parquet,
                &file,
                &[("hive_types", obj(&[(p, "INT")]))],
            ),
            None,
        ));
        cases.push((
            def(
                &format!("xl{i}"),
                None,
                Format::Xlsx,
                &file,
                &[("sheet", json!(p)), ("range", json!(p))],
            ),
            None,
        ));
    }
    // The hostile URL text is only a string: on a ready inspection engine it can neither load
    // httpfs nor install anything, and it never reaches the network.
    let mut url_defs = vec![];
    for (i, p) in PAYLOADS.iter().enumerate() {
        let p: &str = p;
        let mut u = def(
            &format!("u{i}"),
            None,
            Format::Csv,
            &file,
            &[("delimiter", json!(p))],
        );
        u.source.path = Some(format!("https://127.0.0.1:9/x.csv{p}"));
        url_defs.push(u.clone());
        // the same text in `source.url`, the field the network policy reads
        u.source.path = None;
        u.source.url = Some(format!("https://127.0.0.1:9/x.csv{p}"));
        u.name = format!("uu{i}");
        url_defs.push(u);
    }
    // SQLite-style database sources with hostile db path, remote table and remote schema.
    let mut db_defs = vec![];
    for (i, p) in PAYLOADS.iter().enumerate() {
        let p: &str = p;
        let mut d = def(
            &format!("db{i}"),
            None,
            Format::Sqlite,
            &file,
            &[("table", json!(p)), ("remote_schema", json!(p))],
        );
        d.source.path = None;
        d.source.db = Some(format!("data/{p}.sqlite"));
        db_defs.push(d);
    }
    let pwned = |e: &Engine| {
        let n = |sql: &str| e.query(sql).unwrap().rows[0][0].as_i64().unwrap();
        n("SELECT count(*) FROM information_schema.tables WHERE table_name = 'pwned'")
            + n("SELECT count(*) FROM information_schema.schemata WHERE schema_name = 'pwned'")
    };
    let cfg = EngineConfig::default();
    let inspection =
        Engine::open_inspection_with(&[file.as_path(), json_file.as_path()], &[], &cfg).unwrap();
    let unlocked = Engine::open_memory_with(&cfg).unwrap();
    let locked = Engine::open_locked(&project, &cfg).unwrap().0;
    // The network engine is not reachable from here (it never leaves kalq-engine); the same
    // hostile URL and database definitions are registered on it by
    // `network_engine_runs_no_payload` (crates/engine/src/network_tests.rs).
    let mut registered = 0;
    for (label, e, local) in [
        ("inspection", &inspection, true),
        ("unlocked", &unlocked, true),
        ("locked", &locked, true),
    ] {
        let dir = setting(e, "extension_directory");
        for (t, want) in cases.iter() {
            let r = e.register_table(&project, t);
            if local && label != "locked" {
                if let Some(valid) = want {
                    let name = &t.name;
                    if *valid {
                        r.as_ref()
                            .unwrap_or_else(|er| panic!("{label}: `{name}` must register: {er}"));
                        registered += 1;
                    } else {
                        assert!(r.is_err(), "{label}: `{name}` hostile value was accepted");
                    }
                }
            }
            if local && label != "locked" && t.options.keys().any(|k| k.contains(' ')) {
                let err = r.expect_err("bad option name").to_string();
                assert!(err.contains("bad option name"), "{label}: {err}");
            }
            assert_eq!(pwned(e), 0, "{label}: payload ran in `{}`", t.name);
        }
        for t in &url_defs {
            let r = e.register_table(&project, t);
            assert!(r.is_err(), "{label}: hostile URL must not register offline");
            assert_eq!(pwned(e), 0, "{label}: payload ran in `{}`", t.name);
        }
        for t in &db_defs {
            // Registration may fail (no scanner, no such file); a payload must never run.
            let _ = e.register_table(&project, t);
            assert_eq!(pwned(e), 0, "{label}: payload ran in `{}`", t.name);
        }
        assert_eq!(setting(e, "extension_directory"), dir, "{label}");
    }
    assert_eq!(registered, 2 * 11, "the valid cases really registered");
    // A hostile table name is one object with exactly that name, read as data.
    let names = inspection
        .query("SELECT table_name FROM information_schema.tables WHERE table_name LIKE 't%pwned%'")
        .unwrap();
    assert_eq!(names.rows.len(), PAYLOADS.len());
    // A hostile column header is read as data too: one column with exactly that name.
    let cols = inspection
        .query(&format!("DESCRIBE {}", quote_ident("hdr")))
        .unwrap();
    assert_eq!(cols.rows[0][0], json!(header_a));
    assert_eq!(cols.rows[1][0], json!(header_b));
    // The ready inspection engine never installs: the smuggled URL source finds no httpfs.
    let err = inspection
        .register_table(&project, &url_defs[0])
        .expect_err("no httpfs on a ready inspection engine")
        .to_string();
    assert!(err.contains("httpfs"), "{err}");
    // Sanity: nothing was written to HOME and no extension file exists in the guard directory.
    assert!(tree(&PathBuf::from(setting(&inspection, "extension_directory"))).is_empty());
    assert!(tree(home.path()).is_empty());
}

// ---------------------------------------------------------------------------------------------
// Crate boundary. The network-engine guarantee is structural: only `kalq-engine` may
// depend on the `duckdb` crate, so no other crate can open a raw connection in any spelling
// (path, alias, `<T>::`, `r#`, function value, macro). The text route scan above is a backstop.
// ---------------------------------------------------------------------------------------------

/// Crates that own DuckDB, and the dev-dependency edges allowed to name it (tests that inspect a
/// database file or build fixtures). Production and build edges are never allowed.
const DUCKDB_PACKAGES: &[&str] = &["duckdb", "libduckdb-sys"];
const DEV_ALLOWLIST: &[(&str, &str)] = &[
    ("kalq-cli", "duckdb"),     // tests/e2e.rs opens a database file the CLI wrote
    ("kalq-formula", "duckdb"), // formula tests evaluate generated SQL on a scratch connection
];

/// One dependency edge of a package in `cargo metadata`.
struct Edge {
    package: String,
    kind: String,
    dep: String,
    features: Vec<String>,
}

/// `cargo metadata` of `manifest`. With `deps` the whole resolved graph is listed: every package
/// the build can reach (a non-member path crate or a third-party wrapper that depends on duckdb),
/// not only the members. The desktop app cannot be resolved offline (its UI
/// toolkit is not vendored), so it is read with `deps = false`: its own direct edges only.
fn metadata(manifest: &Path, deps: bool) -> serde_json::Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut args = vec!["metadata", "--offline", "--format-version", "1"];
    if !deps {
        args.push("--no-deps");
    }
    let out = std::process::Command::new(cargo)
        .args(args)
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Every dependency edge of every package in the graph of the manifest at `manifest`, from
/// `cargo metadata` (so renamed dependencies and target-specific tables count).
fn dependency_edges(manifest: &Path, deps: bool) -> Vec<Edge> {
    let v = metadata(manifest, deps);
    let mut edges = vec![];
    for p in v["packages"].as_array().unwrap() {
        for d in p["dependencies"].as_array().unwrap() {
            edges.push(Edge {
                package: p["name"].as_str().unwrap().to_owned(),
                kind: d["kind"].as_str().unwrap_or("normal").to_owned(),
                dep: d["name"].as_str().unwrap().to_owned(),
                features: d["features"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f.as_str().unwrap().to_owned())
                    .collect(),
            });
        }
    }
    edges
}

/// Violations of the duckdb boundary among `edges`.
fn duckdb_boundary_violations(edges: &[(String, String, String)]) -> Vec<String> {
    edges
        .iter()
        .filter(|(pkg, kind, dep)| {
            DUCKDB_PACKAGES.contains(&dep.as_str())
                && pkg != "kalq-engine"
                // the duckdb crate's own dependency on its sys crate
                && !(pkg == "duckdb" && dep == "libduckdb-sys")
                && !(kind == "dev" && DEV_ALLOWLIST.contains(&(pkg.as_str(), dep.as_str())))
        })
        .map(|(pkg, kind, dep)| format!("{pkg} has a {kind} dependency on {dep}"))
        .collect()
}

fn triples(edges: &[Edge]) -> Vec<(String, String, String)> {
    edges
        .iter()
        .map(|e| (e.package.clone(), e.kind.clone(), e.dep.clone()))
        .collect()
}

/// Every `Cargo.toml` under `crates/` and `app/` (not `target` or `node_modules`).
fn manifests(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries =
            std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()));
        for e in entries.flatten() {
            let p = e.path();
            let n = p.file_name().unwrap().to_string_lossy().into_owned();
            if p.is_dir() {
                if n != "target" && n != "node_modules" {
                    walk(&p, out);
                }
            } else if n == "Cargo.toml" {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    walk(&root.join("crates"), &mut out);
    walk(&root.join("app"), &mut out);
    out
}

#[test]
fn only_kalq_engine_depends_on_duckdb() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut edges = dependency_edges(&root.join("Cargo.toml"), true);
    // The desktop app is not a workspace member; it must not name duckdb either, and its
    // manifest must exist (a moved manifest must fail this test, not skip it).
    let app = root.join("app/desktop/src-tauri/Cargo.toml");
    assert!(app.exists(), "desktop app manifest moved: update this test");
    edges.extend(dependency_edges(&app, false));
    let bad = duckdb_boundary_violations(&triples(&edges));
    assert!(bad.is_empty(), "duckdb boundary: {bad:?}");
    // Every manifest under crates/ and app/ is either a workspace member or the app: a stray
    // crate that is neither would escape both graphs above.
    let ws = metadata(&root.join("Cargo.toml"), true);
    let members: Vec<PathBuf> = ws["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| {
            ws["workspace_members"]
                .as_array()
                .unwrap()
                .contains(&p["id"])
        })
        .map(|p| PathBuf::from(p["manifest_path"].as_str().unwrap()))
        .collect();
    for m in manifests(&root) {
        let m = m.canonicalize().unwrap();
        assert!(
            members.iter().any(|x| x.canonicalize().unwrap() == m)
                || m == app.canonicalize().unwrap(),
            "{} is neither a workspace member nor the desktop app",
            m.display()
        );
    }
    // The check is not vacuous: kalq-engine does depend on duckdb, and the allowlisted dev
    // edges are real (a stale allowlist entry would hide a future edge).
    assert!(edges
        .iter()
        .any(|e| e.package == "kalq-engine" && e.kind == "normal" && e.dep == "duckdb"));
    for (pkg, dep) in DEV_ALLOWLIST {
        assert!(
            edges
                .iter()
                .any(|e| e.package == *pkg && e.kind == "dev" && e.dep == *dep),
            "stale allowlist entry {pkg} -> {dep}"
        );
    }
}

/// The unlocked `Engine::open*` constructors (trusted SQL, installs allowed, external access on)
/// exist only for tests: gated by `cfg(any(test, feature = "unlocked-engines"))`, and that
/// feature is enabled by dev-dependency edges alone, never by a normal or build edge or by a
/// default feature.
#[test]
fn unlocked_constructors_exist_only_for_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // (1) The gate is on every unlocked constructor, and on nothing else is `pub fn open*`
    // allowed ungated.
    const GATE: &str = r#"#[cfg(any(test, feature = "unlocked-engines"))]"#;
    const UNLOCKED: &[&str] = &[
        "open",
        "open_with",
        "open_lenient",
        "open_memory",
        "open_memory_with",
    ];
    const OPEN_LOCAL: &[&str] = &[
        "open_locked",
        "open_locked_lenient",
        "open_inspection",
        "open_inspection_with",
    ];
    let mut gated_seen = vec![];
    for (name, src) in production_files() {
        if !name.starts_with("crates/engine/src/") {
            continue;
        }
        let lines: Vec<&str> = src.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim_start();
            let Some(rest) = t
                .strip_prefix("pub fn ")
                .or_else(|| t.strip_prefix("pub(crate) fn "))
            else {
                continue;
            };
            let fname: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !fname.starts_with("open") {
                continue;
            }
            // attributes and docs directly above
            let mut j = i;
            let mut gated = false;
            while j > 0 {
                let above = lines[j - 1].trim();
                if above.starts_with("///") || above.starts_with("#[") || above.is_empty() {
                    gated |= above == GATE;
                    if above.is_empty() {
                        break;
                    }
                    j -= 1;
                } else {
                    break;
                }
            }
            if UNLOCKED.contains(&fname.as_str()) {
                assert!(gated, "{name}:{}: `{fname}` must carry {GATE}", i + 1);
                gated_seen.push(fname);
            } else if t.starts_with("pub fn ") {
                assert!(
                    OPEN_LOCAL.contains(&fname.as_str()),
                    "{name}:{}: new public constructor `{fname}`: gate it or add it to the reviewed list",
                    i + 1
                );
            }
        }
    }
    gated_seen.sort();
    assert_eq!(
        gated_seen,
        [
            "open",
            "open_lenient",
            "open_memory",
            "open_memory_with",
            "open_with"
        ],
        "an unlocked constructor lost its definition or its gate"
    );
    // (2) The feature is enabled by dev edges only.
    let edges = dependency_edges(&root.join("Cargo.toml"), true);
    let mut dev_enablers = 0;
    for e in edges.iter().filter(|e| e.dep == "kalq-engine") {
        if e.features.iter().any(|f| f == "unlocked-engines") {
            assert_eq!(
                e.kind, "dev",
                "{} enables `unlocked-engines` through a {} dependency",
                e.package, e.kind
            );
            dev_enablers += 1;
        }
    }
    assert!(
        dev_enablers >= 3,
        "the dev edges that enable the feature went missing"
    );
    let ws = metadata(&root.join("Cargo.toml"), true);
    let engine = ws["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "kalq-engine")
        .unwrap();
    // No `[features]` entry of kalq-engine itself (other than the feature's own) enables it, and
    // none of any other package does either: `default = ["kalq-engine/unlocked-engines"]` or
    // `x = ["kalq-engine?/unlocked-engines"]` in another manifest would switch the constructors
    // on in a production build while the dependency edges above still looked clean.
    // `cargo metadata` lists such entries under the package's `features`, not under its
    // dependency edges.
    assert!(forwarded_unlocked(engine, "kalq-engine").is_empty());
    let app_meta = metadata(&root.join("app/desktop/src-tauri/Cargo.toml"), false);
    let mut packages = 0;
    for meta in [&ws, &app_meta] {
        let members = meta["workspace_members"].as_array().unwrap();
        for p in meta["packages"].as_array().unwrap() {
            if !members.contains(&p["id"]) {
                continue;
            }
            packages += 1;
            let bad = forwarded_unlocked(p, p["name"].as_str().unwrap());
            assert!(
                bad.is_empty(),
                "{} forwards `unlocked-engines` through its features: {bad:?}",
                p["name"]
            );
        }
    }
    assert!(packages >= 12, "only {packages} packages were checked");
    // The check itself: each way of forwarding the feature is found, and the feature's own
    // definition is not.
    for (name, features) in [
        (
            "default",
            json!({"default": ["kalq-engine/unlocked-engines"]}),
        ),
        ("optional", json!({"x": ["kalq-engine?/unlocked-engines"]})),
        (
            "renamed",
            json!({"x": ["dep:other", "eng/unlocked-engines"]}),
        ),
    ] {
        assert_eq!(
            forwarded_unlocked(&json!({ "features": features }), "kalq-cli").len(),
            1,
            "missed: {name}"
        );
    }
    assert!(forwarded_unlocked(
        &json!({"features": {"unlocked-engines": [], "default": ["bundled"]}}),
        "kalq-engine"
    )
    .is_empty());
    // The app manifest depends on kalq-engine and must not enable it either.
    let app = dependency_edges(&root.join("app/desktop/src-tauri/Cargo.toml"), false);
    assert!(app
        .iter()
        .filter(|e| e.dep == "kalq-engine")
        .all(|e| !e.features.iter().any(|f| f == "unlocked-engines")));
}

/// The features of package `p` (a `cargo metadata` package) that enable `unlocked-engines`
/// anywhere: all of them, except the feature of that name in `kalq-engine` itself.
fn forwarded_unlocked(p: &serde_json::Value, package: &str) -> Vec<String> {
    p["features"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(feature, _)| !(package == "kalq-engine" && *feature == "unlocked-engines"))
        .filter(|(_, enables)| {
            enables
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("unlocked-engines"))
        })
        .map(|(feature, _)| feature.clone())
        .collect()
}

/// Source path of the crate root of every compiled target (library kinds, binaries and build
/// scripts) of every package of the manifest's workspace outside `kalq-engine`, from `cargo
/// metadata` (so `[lib] path`, `[[bin]] path`, `build = ".."` and `src/bin/<name>/main.rs` count).
fn crate_roots(manifest: &Path) -> Vec<PathBuf> {
    let meta = metadata(manifest, false);
    let members = meta["workspace_members"].as_array().unwrap();
    let mut roots = vec![];
    for p in meta["packages"].as_array().unwrap() {
        if !members.contains(&p["id"]) || p["name"] == "kalq-engine" {
            continue;
        }
        for t in p["targets"].as_array().unwrap() {
            let compiled = t["kind"].as_array().unwrap().iter().any(|k| {
                matches!(
                    k.as_str().unwrap(),
                    "lib"
                        | "rlib"
                        | "dylib"
                        | "cdylib"
                        | "staticlib"
                        | "proc-macro"
                        | "bin"
                        | "custom-build"
                )
            });
            if compiled {
                roots.push(PathBuf::from(t["src_path"].as_str().unwrap()));
            }
        }
    }
    roots
}

/// Whether Rust source `src` starts with `#![forbid(unsafe_code)]` among its leading inner
/// attributes.
fn forbids_unsafe(src: &str) -> bool {
    let ts: TokenStream = src.parse().expect("crate root lexes");
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut found = false;
    let mut i = 0;
    while i + 2 < toks.len() {
        match (&toks[i], &toks[i + 1], &toks[i + 2]) {
            (TokenTree::Punct(h), TokenTree::Punct(b), TokenTree::Group(g))
                if h.as_char() == '#'
                    && b.as_char() == '!'
                    && g.delimiter() == Delimiter::Bracket =>
            {
                found |= squash(&g.stream().to_string()) == "forbid(unsafe_code)";
                i += 3;
            }
            _ => break,
        }
    }
    found
}

/// Every crate root outside `kalq-engine` forbids `unsafe` code: without it a crate could call the
/// statically linked `duckdb_open` through an `extern "C"` block, or forge a capability with
/// `mem::zeroed`, without any `duckdb` dependency.
#[test]
fn every_non_engine_crate_root_forbids_unsafe_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // The crate roots come from `cargo metadata` targets, not from standard file names, so a
    // custom `[lib]`/`[[bin]]`/`build` path or a `src/bin/<name>/main.rs` cannot escape.
    // The desktop app is read with `--no-deps`, which works offline.
    let mut files = crate_roots(&root.join("Cargo.toml"));
    files.extend(crate_roots(&root.join("app/desktop/src-tauri/Cargo.toml")));
    files.sort();
    files.dedup();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        assert!(
            forbids_unsafe(&src),
            "{} must start with #![forbid(unsafe_code)] (an inner attribute before any item)",
            f.display()
        );
    }
    // Not blind: at least the 19 roots that existed when this was written, and every
    // standard-name root that a directory walk finds is among the metadata roots.
    assert!(
        files.len() >= 19,
        "only {} crate roots found: the scan went blind",
        files.len()
    );
    for m in manifests(&root) {
        let dir = m.parent().unwrap().to_owned();
        if dir.ends_with("crates/engine") {
            continue;
        }
        for name in ["src/lib.rs", "src/main.rs", "build.rs"] {
            let f = dir.join(name);
            if f.exists() {
                assert!(
                    files
                        .iter()
                        .any(|x| x.canonicalize().unwrap() == f.canonicalize().unwrap()),
                    "{} is a crate root that the metadata scan did not list",
                    f.display()
                );
            }
        }
    }
    // The check itself.
    assert!(forbids_unsafe("#![forbid(unsafe_code)]\nfn main() {}"));
    assert!(forbids_unsafe(
        "//! doc\n#![warn(missing_docs)]\n#![forbid(unsafe_code)]\nfn main() {}"
    ));
    assert!(!forbids_unsafe("fn main() {}\n#![forbid(unsafe_code)]"));
    assert!(!forbids_unsafe("#![deny(unsafe_code)]\nfn main() {}"));
}

/// No public function of `remote.rs` names `Engine`, `Conn` or `ConnRef` in its signature, and
/// the network constructor is crate-private: nothing outside kalq-engine can obtain or borrow a
/// network engine.
#[test]
fn no_public_function_returns_or_lends_a_network_engine() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let remote = production_text(
        &std::fs::read_to_string(root.join("crates/engine/src/remote.rs")).unwrap(),
    );
    let mut sigs = 0;
    let mut from = 0;
    while let Some(at) = remote[from..].find("pub fn ") {
        let start = from + at;
        let end = remote[start..]
            .find('{')
            .map_or(remote.len(), |e| start + e);
        let sig = &remote[start..end];
        for bad in ["Engine", "Conn", "ConnRef", "Connection", "DbConn"] {
            assert!(
                call_sites(sig, bad).is_empty(),
                "remote.rs: `{sig}` names {bad}"
            );
        }
        sigs += 1;
        from = end;
    }
    assert!(
        sigs >= 5,
        "the scan found {sigs} public functions in remote.rs"
    );
    // In lib.rs the one network constructor is `pub(crate)`, and no `pub fn` there mentions it.
    let lib =
        production_text(&std::fs::read_to_string(root.join("crates/engine/src/lib.rs")).unwrap());
    assert!(lib.contains(&squash("pub(crate) fn open_network(")));
    assert!(!lib.contains(&squash("pub fn open_network")));
    assert!(!lib.contains("NetworkAccess") && !lib.contains("open_network_inspection"));
}

/// Mutation check: the rule fails on each way a crate could re-acquire DuckDB.
#[test]
fn duckdb_boundary_rule_rejects_each_kind_of_edge() {
    let e = |p: &str, k: &str, d: &str| (p.to_owned(), k.to_owned(), d.to_owned());
    for (name, edge) in [
        ("normal", e("kalq-io", "normal", "duckdb")),
        ("build", e("kalq-cli", "build", "duckdb")),
        ("sys crate", e("kalq-viz", "normal", "libduckdb-sys")),
        ("dev, not allowlisted", e("kalq-io", "dev", "duckdb")),
        ("dev, sys crate", e("kalq-cli", "dev", "libduckdb-sys")),
        (
            "normal, allowlisted crate",
            e("kalq-cli", "normal", "duckdb"),
        ),
    ] {
        assert_eq!(
            duckdb_boundary_violations(&[edge]).len(),
            1,
            "rule missed: {name}"
        );
    }
    for ok in [
        e("kalq-engine", "normal", "duckdb"),
        e("kalq-cli", "dev", "duckdb"),
        e("kalq-io", "normal", "serde"),
    ] {
        assert!(duckdb_boundary_violations(&[ok]).is_empty());
    }
}

#[test]
fn fix11_nested_macro_braces() {
    for src in [
        "fn f(){m!({#![cfg(test)] Engine::open_network()});}",
        "fn f(){m![{#![cfg(test)] Engine::open_network()}];}",
        "fn f(){m!{{#![cfg(test)] Engine::open_network()}};}",
        "macro_rules! m { () => {{#![cfg(test)] Engine::open_network()}}; }",
    ] {
        assert!(
            production_text(src).contains("Engine::open_network"),
            "{src}"
        );
    }
}
#[test]
fn fix11_structural_macros() {
    for src in [
        "macro_rules! run { ($t:ident $sep:tt fn $f:ident ($($a:tt)*)) => { $t $sep $f($($a)*) }; }",
        "macro_rules! invoke { ($t:ident, $sep:tt, $m:ident, $p:expr) => { $t $sep $m($p) }; }",
        "macro_rules! mk_use { ($u:tt, $t:path, $kw:tt, $a:ident) => { $u $t $kw $a; }; }",
    ] {
        assert!(route_violations("crates/engine/src/register.rs", src, ROUTES, &mut BTreeMap::new()).iter().any(|b| b.contains("structural")));
    }
}

#[test]
fn fix11_self_open() {
    let src = "trait RawOpen: Sized { fn connect(path: &str) -> duckdb::Result<Self>; } impl RawOpen for duckdb::Connection { fn connect(path: &str) -> duckdb::Result<Self> { Self::open(path) } }";
    assert!(!route_violations(
        "crates/engine/src/register.rs",
        src,
        ROUTES,
        &mut BTreeMap::new()
    )
    .is_empty());
}
