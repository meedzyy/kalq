#![cfg(test)]
//! The network engine never leaves kalq-engine, so everything that needs to run SQL on it lives
//! here, in the crate (`Engine::open_network` is `pub(crate)`). Also the network policy
//! ([`RemoteTable::parse`]), the Rust-side file readers that must never run for a URL, and the
//! lifetime of the extension directory.
use super::*;
use crate::remote::RemoteTable;
use kalq_core::Source;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn table(name: &str, format: Format, source: Source) -> TableDef {
    TableDef {
        name: name.into(),
        source,
        format,
        options: BTreeMap::new(),
        schema: None,
    }
}

fn url_table(name: &str, format: Format, url: &str) -> TableDef {
    table(
        name,
        format,
        Source {
            url: Some(url.into()),
            ..Default::default()
        },
    )
}

fn db_table(name: &str, format: Format, db: Option<&str>) -> TableDef {
    table(
        name,
        format,
        Source {
            db: db.map(Into::into),
            ..Default::default()
        },
    )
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

/// What the network policy accepts: a real URL (scheme in any case), or a database server.
#[test]
fn remote_table_parse_accepts_urls_and_database_servers() {
    for (format, url) in [
        (Format::Csv, "https://example.com/a.csv"),
        (Format::Tsv, "http://example.com/a.tsv"),
        (Format::Parquet, "s3://bucket/key.parquet"),
        (Format::Json, "https://example.com/a.json"),
        (Format::Ndjson, "https://example.com/a.ndjson"),
        (Format::HttpJson, "https://example.com/api"),
        (Format::Xlsx, "https://example.com/a.xlsx"),
    ] {
        let t = RemoteTable::parse(&url_table("t", format, url)).unwrap_or_else(|e| {
            panic!("{url} must be accepted: {e}");
        });
        assert_eq!(t.table().source.url.as_deref(), Some(url));
    }
    // The scheme compares case-insensitively and is normalised to lower case for DuckDB.
    for (given, want) in [
        ("HTTPS://Example.com/A.CSV", "https://Example.com/A.CSV"),
        ("Http://example.com/a.csv", "http://example.com/a.csv"),
        ("S3://Bucket/Key.csv", "s3://Bucket/Key.csv"),
    ] {
        let t = RemoteTable::parse(&url_table("t", Format::Csv, given)).unwrap();
        assert_eq!(t.table().source.url.as_deref(), Some(want));
    }
    // A URL held in `source.path` (older project files) is accepted too.
    let legacy = table(
        "t",
        Format::Csv,
        Source {
            path: Some("HTTPS://example.com/a.csv".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        RemoteTable::parse(&legacy)
            .unwrap()
            .table()
            .source
            .path
            .as_deref(),
        Some("https://example.com/a.csv")
    );
    #[cfg(feature = "db-connect")]
    for (format, db) in [
        (Format::Postgres, "postgres://u@db.example/app"),
        (Format::Postgres, "postgresql://db.example/app"),
        (Format::Postgres, "host=db.example dbname=app user=u"),
        (Format::Mysql, "mysql://u@db.example/app"),
        (Format::Mysql, "host=db.example database=app"),
    ] {
        RemoteTable::parse(&db_table("t", format, Some(db)))
            .unwrap_or_else(|e| panic!("{db} must be accepted: {e}"));
    }
    assert!(crate::is_url("HTTPS://x/y") && crate::is_url("s3://b") && crate::is_url("http://h"));
}

/// What the network policy refuses outright (a forged `TableDef` must not
/// reach the network engine).
#[test]
fn remote_table_parse_refuses_everything_else() {
    let local = |p: &str| {
        table(
            "t",
            Format::Csv,
            Source {
                path: Some(p.into()),
                ..Default::default()
            },
        )
    };
    let mut bad: Vec<(&str, TableDef)> = vec![
        (
            "file url",
            url_table("t", Format::Csv, "file:///etc/passwd"),
        ),
        ("empty url", url_table("t", Format::Csv, "")),
        ("bare scheme", url_table("t", Format::Csv, "https://")),
        (
            "ftp url",
            url_table("t", Format::Csv, "ftp://example.com/a.csv"),
        ),
        (
            "arrow local path in url",
            url_table("t", Format::Arrow, "/home/victim/private.arrow"),
        ),
        (
            "arrow from a real url",
            url_table("t", Format::Arrow, "https://example.com/a.arrow"),
        ),
        (
            "xlsx local path in url",
            url_table("t", Format::Xlsx, "/home/victim/private.xlsx"),
        ),
        (
            "sqlite with a url",
            url_table("t", Format::Sqlite, "https://example.com/a.sqlite"),
        ),
        (
            "sqlite with a db",
            db_table("t", Format::Sqlite, Some("postgres://u@h/db")),
        ),
        ("local path", local("data/a.csv")),
        ("absolute local path", local("/etc/passwd")),
        ("no source", table("t", Format::Csv, Source::default())),
        ("postgres without db", db_table("t", Format::Postgres, None)),
        (
            "postgres with a file as db",
            db_table("t", Format::Postgres, Some("/etc/passwd")),
        ),
        (
            "postgres with a mysql dsn",
            db_table("t", Format::Postgres, Some("mysql://u@h/db")),
        ),
        (
            "mysql with a postgres dsn",
            db_table("t", Format::Mysql, Some("postgres://u@h/db")),
        ),
        (
            "postgres with file db",
            db_table("t", Format::Postgres, Some("file:///tmp/x.db")),
        ),
        (
            "postgres with an empty scheme",
            db_table("t", Format::Postgres, Some("postgres://")),
        ),
    ];
    // A database table that also names a local path or a URL.
    let mut with_path = db_table("t", Format::Postgres, Some("postgres://u@h/db"));
    with_path.source.path = Some("data/x.csv".into());
    bad.push(("db table with a path", with_path));
    // `source.url` wins in the reader, so a bad `url` cannot hide behind a good `path`.
    let mut hidden = url_table("t", Format::Csv, "file:///etc/passwd");
    hidden.source.path = Some("https://example.com/a.csv".into());
    bad.push(("bad url, good path", hidden));
    for (why, t) in &bad {
        let e = RemoteTable::parse(t).expect_err(why).to_string();
        if !cfg!(feature = "db-connect")
            && (matches!(t.format, Format::Sqlite | Format::Postgres | Format::Mysql)
                || t.source.db.is_some())
        {
            assert!(e.ends_with(kalq_core::DATABASE_UNAVAILABLE), "{why}: {e}");
        } else {
            assert!(e.contains("network access is refused"), "{why}: {e}");
        }
    }
    assert!(!crate::is_url("file:///x") && !crate::is_url("") && !crate::is_url("https://"));
    assert!(!crate::is_url("data/https://x") && !crate::is_url("xhttps://x"));
}

/// The network engine keeps network access but cannot touch the local file system, and its
/// configuration, extension directory and autoload settings are fixed.
#[test]
fn network_engine_cannot_read_local_files() {
    let dir = tempfile::tempdir().unwrap();
    let secret = dir.path().join("secret.csv");
    std::fs::write(&secret, "s\nsecret\n").unwrap();
    let lit = |p: &Path| quote_lit(p.to_str().unwrap());
    let e = Engine::open_network(&[]).unwrap();
    // External access stays on only on the network engine (DuckDB 2.0.1 reads
    // `disabled_filesystems` back as ''; the refused reads below show it took effect).
    assert_eq!(setting(&e, "enable_external_access"), "true");
    assert_eq!(setting(&e, "lock_configuration"), "true");
    assert_eq!(
        e.query("SELECT 41 + 1 AS v").unwrap().rows,
        vec![vec![json!(42)]]
    );
    for sql in [
        format!("SELECT * FROM read_csv({})", lit(&secret)),
        format!("SELECT * FROM read_text({})", lit(&secret)),
        format!("SELECT * FROM glob({})", lit(&dir.path().join("*"))),
        format!("COPY (SELECT 1) TO {}", lit(&dir.path().join("w.csv"))),
        "SET disabled_filesystems=''".to_string(),
        "SET enable_external_access=false".to_string(),
    ] {
        assert!(e.exec(&sql).is_err(), "{sql}");
    }
    assert!(!dir.path().join("w.csv").exists());
}

/// Autoload and autoinstall off, community and unsigned extensions off, a private empty read-only
/// extension directory that goes away with the engine.
#[test]
fn network_engine_fixes_its_extension_settings() {
    let e = Engine::open_network(&[]).unwrap();
    for s in [
        "autoload_known_extensions",
        "autoinstall_known_extensions",
        "allow_community_extensions",
        "allow_unsigned_extensions",
    ] {
        assert_eq!(setting(&e, s), "false", "{s}");
    }
    let dir = PathBuf::from(setting(&e, "extension_directory"));
    assert_eq!(dir, e.ext_guard.path());
    // Windows keeps the non-canonical temp path on purpose (see ExtGuard::create).
    #[cfg(unix)]
    assert!(dir.starts_with(crate::paths::canonical(&std::env::temp_dir()).unwrap()));
    #[cfg(not(unix))]
    assert!(dir.starts_with(std::env::temp_dir()));
    assert!(dir.is_dir());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o500
        );
    }
    assert!(e.installs_closed.load(std::sync::atomic::Ordering::SeqCst));
    drop(e);
    assert!(!dir.exists(), "the directory is removed with the engine");
}

/// No SQL can repoint or re-enable extension loading on the network engine, and a plain INSTALL
/// has nothing to fetch (the default repository is a dead path inside the read-only directory).
#[test]
fn network_engine_refuses_setting_and_extension_changes() {
    let e = Engine::open_network(&[]).unwrap();
    let dir_before = setting(&e, "extension_directory");
    for sql in [
        "RESET extension_directory",
        "SET extension_directory=''",
        "RESET ALL",
        "SET autoload_known_extensions=true",
        "SET autoinstall_known_extensions=true",
        "SET allow_community_extensions=true",
        "SET allow_unsigned_extensions=true",
        "SET enable_external_access=false",
        "SET lock_configuration=false",
        "LOAD sqlite",
        "LOAD sqlite_scanner",
        "INSTALL sqlite",
        "INSTALL httpfs",
        "LOAD httpfs",
        "SELECT * FROM sqlite_scan('x.db', 'nothing')",
    ] {
        assert!(
            e.exec(sql).is_err(),
            "`{sql}` must fail on the network engine"
        );
    }
    assert_eq!(setting(&e, "extension_directory"), dir_before);
    assert_eq!(setting(&e, "autoload_known_extensions"), "false");
    assert!(std::fs::read_dir(e.ext_guard.path())
        .unwrap()
        .next()
        .is_none());
}

/// Saved project views (`views:` in project.yaml) run only on the locked project catalog. The
/// network engine registers one table definition and never a project view, so view SQL cannot
/// reach an engine that keeps external access.
#[test]
fn project_view_sql_never_runs_on_the_network_engine() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path().join("p")).unwrap();
    project.views.push(kalq_core::ViewDef {
        name: "v".into(),
        sql: "SELECT 1; CREATE TABLE pwned AS SELECT 1; INSTALL httpfs".into(),
    });
    let net = Engine::open_network(&[]).unwrap();
    let t = url_table("t", Format::Parquet, "https://127.0.0.1:9/x.parquet");
    // httpfs is not loaded on this engine, so the registration fails; either way no view of the
    // project exists on it and nothing was created.
    let _ = net.register_table(&project, &t);
    let objects = net
        .query(
            "SELECT count(*) FROM duckdb_views() WHERE NOT internal AND view_name = 'v' \
             UNION ALL SELECT count(*) FROM duckdb_tables() WHERE table_name = 'pwned'",
        )
        .unwrap();
    assert!(objects.rows.iter().all(|r| r[0] == json!(0)), "{objects:?}");
}

/// Hostile URL, database and option text registered on the network engine never becomes SQL
/// (the sentinel `pwned` is never created), and a local source is refused outright.
#[test]
fn network_engine_runs_no_payload() {
    let payloads = [
        "1); CREATE TABLE pwned AS SELECT 1; --",
        "x'); CREATE TABLE pwned AS SELECT 1; --",
        "x\"); CREATE TABLE pwned AS SELECT 1; --",
        "s; CREATE TABLE pwned AS SELECT 1; --",
    ];
    let dir = tempfile::tempdir().unwrap();
    let project = Project::init(dir.path().join("p")).unwrap();
    let net = Engine::open_network(&[]).unwrap();
    let pwned = |e: &Engine| {
        e.query("SELECT count(*) FROM information_schema.tables WHERE table_name = 'pwned'")
            .unwrap()
            .rows[0][0]
            .as_i64()
            .unwrap()
    };
    let mut defs = vec![];
    for (i, p) in payloads.iter().enumerate() {
        for format in [Format::Csv, Format::Parquet, Format::Json, Format::Xlsx] {
            let mut t = url_table(
                &format!("u{i}"),
                format,
                &format!("https://127.0.0.1:9/x.dat{p}"),
            );
            t.options.insert("delimiter".into(), json!(p));
            t.options.insert("types".into(), json!({ (*p): "VARCHAR" }));
            t.schema = Some((*p).to_string());
            defs.push(t);
        }
        let mut pg = db_table(&format!("pg{i}"), Format::Postgres, Some(p));
        pg.options.insert("table".into(), json!(p));
        pg.options.insert("remote_schema".into(), json!(p));
        defs.push(pg);
        let mut sl = db_table(&format!("sl{i}"), Format::Sqlite, Some(p));
        sl.options.insert("table".into(), json!(p));
        defs.push(sl);
    }
    for t in &defs {
        assert!(
            net.register_table(&project, t).is_err(),
            "`{}` must not register on the network engine offline",
            t.name
        );
        assert_eq!(pwned(&net), 0, "payload ran in `{}`", t.name);
    }
    // A local file source never registers on the network engine.
    let csv = dir.path().join("p/data/l.csv");
    std::fs::create_dir_all(csv.parent().unwrap()).unwrap();
    std::fs::write(&csv, "a\n1\n").unwrap();
    for source in [
        Source {
            path: Some("data/l.csv".into()),
            ..Default::default()
        },
        Source {
            url: Some(csv.to_str().unwrap().into()),
            ..Default::default()
        },
        Source {
            url: Some(format!("file://{}", csv.display())),
            ..Default::default()
        },
    ] {
        let err = net
            .register_table(&project, &table("l", Format::Csv, source))
            .expect_err("local source on the network engine")
            .to_string();
        assert!(err.contains("URLs only"), "{err}");
    }
}

/// An Arrow IPC file and the XLSX fallback are opened by Kalq's own code, outside DuckDB's file
/// system and its allowed lists, so neither may run for a URL or on the network engine
/// (`format: arrow` with `url: /home/victim/private.arrow`).
#[test]
fn arrow_and_xlsx_fallback_refuse_the_network_path() {
    use crate::arrow::array::Int64Array;
    use crate::arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int64, false)]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![Arc::new(Int64Array::from(vec![1, 2, 3]))],
    )
    .unwrap();
    let file = dir.path().join("private.arrow");
    let mut w =
        arrow_ipc::writer::FileWriter::try_new(std::fs::File::create(&file).unwrap(), &schema)
            .unwrap();
    w.write(&batch).unwrap();
    w.finish().unwrap();
    let path = file.to_str().unwrap();
    // Twin: the same reader on a local (non-network) engine reads the file.
    let local = Engine::open_memory().unwrap();
    crate::register::load_arrow(&local, "main.a", path, "main", "a").unwrap();
    assert_eq!(
        local.query("SELECT SUM(id) FROM a").unwrap().rows[0][0],
        json!(6)
    );
    // The network engine refuses, and so does any engine for a URL.
    let net = Engine::open_network(&[]).unwrap();
    let err = crate::register::load_arrow(&net, "main.a", path, "main", "a")
        .expect_err("arrow on the network engine")
        .to_string();
    assert!(err.contains("network engine"), "{err}");
    let err =
        crate::register::load_arrow(&local, "main.b", "https://example.com/a.arrow", "main", "b")
            .expect_err("arrow from a URL")
            .to_string();
    assert!(err.contains("URL"), "{err}");
    let t = table("x", Format::Xlsx, Source::default());
    for (engine, p) in [(&net, path), (&local, "https://example.com/a.xlsx")] {
        let err = crate::register::load_xlsx_fallback(engine, "main.x", p, &t)
            .expect_err("xlsx fallback on the network path")
            .to_string();
        assert!(
            err.contains("network engine") && !err.contains("cannot open xlsx"),
            "{err}"
        );
    }
    // Through registration: the project.yaml of the review (arrow, url = a local path) is
    // refused by the policy before any engine exists, and on the network engine itself.
    let project = Project::init(dir.path().join("p")).unwrap();
    let evil = url_table("leak", Format::Arrow, path);
    assert!(RemoteTable::parse(&evil).is_err());
    let err = net
        .register_table(&project, &evil)
        .expect_err("arrow with a local path as url")
        .to_string();
    assert!(err.contains("URLs only"), "{err}");
    let evil = url_table("leak", Format::Xlsx, path);
    assert!(RemoteTable::parse(&evil).is_err());
    assert!(net.register_table(&project, &evil).is_err());
}

/// A connection that outlives its engine keeps the engine's private extension directory (it is
/// not unlocked and deleted under it); the directory goes with the last handle.
#[test]
fn a_connection_keeps_the_extension_directory_alive() {
    let (conn, escaped, dir) = {
        let e = Engine::open_memory().unwrap();
        let dir = e.ext_guard.path().to_path_buf();
        let conn = e.read_conn().unwrap();
        let escaped = e.with_connection(|c| c.try_clone().unwrap());
        (conn, escaped, dir)
    };
    assert!(dir.is_dir(), "directory removed while connections are open");
    let n: i64 = conn.query_row("SELECT 41 + 1", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 42);
    drop(conn);
    assert!(dir.is_dir(), "directory removed while a clone is open");
    let n: i64 = escaped.query_row("SELECT 1", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    // a clone of a clone keeps it too
    let again = escaped.try_clone().unwrap();
    drop(escaped);
    assert!(dir.is_dir());
    drop(again);
    assert!(!dir.exists(), "directory removed with the last handle");
}

// ------------------------------------------------------------------ more connection strings

/// Every connection string of the adversarial review that names a local file, a Unix
/// socket, an option, or nothing at all is refused (`libpq` and `libmysqlclient` read these
/// outside DuckDB's file system), for each format that takes a connection string.
#[test]
#[cfg(feature = "db-connect")]
fn remote_dsn_parser_refuses_local_files_sockets_and_options() {
    let pg_bad = [
        // libpq local-file keys, in key=value and URI form
        "host=attacker.invalid dbname=x servicefile=/etc/passwd",
        "host=attacker.invalid passfile=/home/victim/.pgpass",
        "host=attacker.invalid sslkey=/home/victim/.ssh/id_rsa",
        "host=attacker.invalid sslcert=/etc/ssl/c.pem",
        "host=attacker.invalid sslrootcert=/etc/shadow",
        "host=attacker.invalid sslcrl=/x",
        "host=attacker.invalid service=mine",
        "host=attacker.invalid options=-c%20search_path=x",
        "servicefile=/etc/passwd",
        "host=attacker.invalid passfile=/etc/passwd sslkey=/home/victim/.ssh/id_rsa",
        "postgres://attacker.invalid/db?passfile=/etc/passwd",
        "postgres://attacker.invalid/db?passfile=/etc/passwd&sslrootcert=/etc/shadow",
        "postgres://attacker.invalid/db?sslkey=/x",
        "postgres://attacker.invalid/db?options=-c%20x=y",
        // Unix sockets
        "host=/var/run/postgresql dbname=postgres",
        "host=/var/run/postgresql",
        "postgres:///db?host=/tmp/sock",
        "postgres://%2Fvar%2Frun%2Fpostgresql/db",
        "postgres://attacker.invalid/db?host=/tmp",
        "dbname=x user=u",
        "postgres:///db",
        "postgres://@/db",
        // paths, schemes and other text smuggled in because it contains `=` or `://`
        "file:/etc/passwd?a=1",
        "C:\\Users\\victim\\a=b.db",
        "secrets/a=b.sqlite",
        "./a=b",
        "=",
        "a=b",
        "host=",
        "=x",
        // empty and whitespace-only
        "",
        "   ",
        "postgres://",
        "postgres://   ",
        "  POSTGRES://  ",
        // the wrong scheme for the format, and other schemes
        "mysql://u@h/db",
        "file:///tmp/x.db",
        "https://h/db",
        // control characters and quoting
        "host=h\0 dbname=x",
        "postgres://h/db\0",
        "host=h\ndbname=x",
        "host='h' dbname=x",
        "host=h password='a b'",
        "host=h password=a\\b",
        // duplicates, odd keys and values
        "host=a host=b",
        "host=h HOST=x",
        "host=h port=abc",
        "host=h sslmode=whatever",
        "host=h dbname=x=y",
        "host=h dbname=postgres://other/db",
        "postgres://h:port/db",
        "postgres://h/db%2Fx",
        "postgres://h/db#frag",
        "postgres://h/a/b",
    ];
    for db in pg_bad {
        let t = db_table("t", Format::Postgres, Some(db));
        let e = RemoteTable::parse(&t)
            .expect_err(&format!("postgres must refuse {db:?}"))
            .to_string();
        assert!(e.contains("network access is refused"), "{db:?}: {e}");
    }
    let mysql_bad = [
        "host=h socket=/var/run/mysqld/mysqld.sock",
        "socket=/var/run/mysqld/mysqld.sock",
        "host=h unix_socket=/x",
        "host=h read_default_file=/etc/mysql/my.cnf",
        "host=h read_default_group=client",
        "host=h local_infile=1",
        "host=h ssl_ca=/etc/ssl/ca.pem",
        "host=localhost database=x",
        "mysql://localhost/db",
        "mysql:///db",
        "mysql://h/db?socket=/tmp/s",
        "mysql://h/db?read_default_file=/etc/passwd",
        "host=/tmp/mysql.sock",
        "postgres://u@h/db",
        "mysql://   ",
    ];
    for db in mysql_bad {
        let t = db_table("t", Format::Mysql, Some(db));
        let e = RemoteTable::parse(&t)
            .expect_err(&format!("mysql must refuse {db:?}"))
            .to_string();
        assert!(e.contains("network access is refused"), "{db:?}: {e}");
    }
    // A database table that is not a database format at all never gets a DSN through.
    for format in [Format::Csv, Format::Sqlite, Format::Arrow] {
        let t = db_table("t", format, Some("postgres://u@h/db"));
        assert!(RemoteTable::parse(&t).is_err(), "{format:?}");
    }
    // Twins: the same shapes with the file, socket and option parts removed are accepted, and
    // the accepted text is stored trimmed with the scheme in lower case.
    for (format, given, want) in [
        (
            Format::Postgres,
            "  POSTGRES://u:p%40ss@db.example:5432/app?sslmode=require&connect_timeout=5  ",
            "postgres://u:p%40ss@db.example:5432/app?sslmode=require&connect_timeout=5",
        ),
        (
            Format::Postgres,
            "PostgreSQL://db.example/app",
            "postgresql://db.example/app",
        ),
        (
            Format::Postgres,
            "postgres://[::1]:5432/app",
            "postgres://[::1]:5432/app",
        ),
        (
            Format::Postgres,
            "postgres://a.example,b.example:5433/app",
            "postgres://a.example,b.example:5433/app",
        ),
        (
            Format::Postgres,
            "host=db.example port=5432 dbname=app user=u password=s3cret sslmode=verify-full connect_timeout=10",
            "host=db.example port=5432 dbname=app user=u password=s3cret sslmode=verify-full connect_timeout=10",
        ),
        (
            Format::Postgres,
            "  hostaddr=10.0.0.5   dbname=app ",
            "hostaddr=10.0.0.5   dbname=app",
        ),
        (
            Format::Mysql,
            "MySQL://u@db.example:3306/app",
            "mysql://u@db.example:3306/app",
        ),
        (
            Format::Mysql,
            "host=db.example port=3306 database=app user=u passwd=s",
            "host=db.example port=3306 database=app user=u passwd=s",
        ),
    ] {
        let t = RemoteTable::parse(&db_table("t", format, Some(given)))
            .unwrap_or_else(|e| panic!("{given:?} must be accepted: {e}"));
        assert_eq!(t.table().source.db.as_deref(), Some(want), "{given:?}");
    }
}

/// The URL branch leaves only the field that wins: a co-present local `path` or `db` does not
/// survive in the validated table.
#[test]
fn remote_table_parse_clears_the_losing_source_fields() {
    let mut mixed = url_table("mixed", Format::Xlsx, "HTTPS://example.com/a.xlsx");
    mixed.source.path = Some("/etc/passwd".into());
    mixed.source.db = Some("synthetic-db".into());
    if !cfg!(feature = "db-connect") {
        assert!(matches!(
            RemoteTable::parse(&mixed),
            Err(Error::DatabaseUnavailable)
        ));
        mixed.source.db = None;
    }
    let t = RemoteTable::parse(&mixed).unwrap();
    assert_eq!(
        t.table().source,
        Source {
            url: Some("https://example.com/a.xlsx".into()),
            path: None,
            db: None,
        }
    );
    // A URL held in `path` keeps only the path.
    let mut legacy = table(
        "l",
        Format::Csv,
        Source {
            path: Some("https://example.com/a.csv".into()),
            ..Default::default()
        },
    );
    legacy.source.db = Some("synthetic-db".into());
    if !cfg!(feature = "db-connect") {
        assert!(matches!(
            RemoteTable::parse(&legacy),
            Err(Error::DatabaseUnavailable)
        ));
        legacy.source.db = None;
    }
    let t = RemoteTable::parse(&legacy).unwrap();
    assert_eq!(
        t.table().source,
        Source {
            path: Some("https://example.com/a.csv".into()),
            url: None,
            db: None,
        }
    );
}

/// `is_url` wants a host: not an empty authority, not whitespace, not a control character.
#[test]
fn is_url_wants_a_host_and_no_control_characters() {
    for bad in [
        "https://   ",
        "https://:443",
        "https://[]/x",
        "https://example.com:abc",
        "https://exa mple.com/x",
        "https://example.com\\evil/x",
        "https:///etc/passwd",
        "https://?x=1",
        "https://#f",
        "https:// example.com",
        "https://example.com/a\0b",
        "https://example.com/a\nb",
        "s3://",
        "HTTP://\t",
    ] {
        assert!(!crate::is_url(bad), "{bad:?}");
        assert!(RemoteTable::parse(&url_table("t", Format::Csv, bad)).is_err());
    }
    for good in [
        "https://example.com/a b.csv",
        "s3://bucket/key",
        "http://[::1]:8080/a",
    ] {
        assert!(crate::is_url(good), "{good:?}");
    }
}

/// The network engine's Postgres/MySQL branch accepts a connection string and nothing else:
/// not a path (it used to hit the URL-only check and so could never run), not a file database.
#[test]
#[cfg(feature = "db-connect")]
fn network_engine_attaches_only_a_checked_connection_string() {
    let net = Engine::open_network(&[]).unwrap();
    let project = Project::init(tempfile::tempdir().unwrap().path().join("p")).unwrap();
    for (format, db) in [
        (Format::Postgres, "postgres://u@@abstractsock/db"),
        (Format::Postgres, "/etc/passwd"),
        (Format::Postgres, "host=/var/run/postgresql"),
        (Format::Postgres, "host=h servicefile=/etc/passwd"),
        (Format::Mysql, "host=h socket=/tmp/s"),
        (Format::Sqlite, "host=h dbname=x"),
        (Format::Sqlite, "postgres://u@h/db"),
    ] {
        let err = net
            .register_table(&project, &db_table("t", format, Some(db)))
            .expect_err(db)
            .to_string();
        assert!(
            err.contains("only a Postgres or MySQL connection string"),
            "{db}: {err}"
        );
    }
    // A checked string gets past the policy (the attach itself then needs the live extension).
    let err = net
        .register_table(
            &project,
            &db_table("t", Format::Postgres, Some("postgres://u@h.invalid/db")),
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        !err.contains("only a Postgres or MySQL connection string") && !err.contains("URLs only"),
        "{err}"
    );
}

fn arrow_file(dir: &Path, name: &str) -> PathBuf {
    use crate::arrow::array::Int64Array;
    use crate::arrow::datatypes::{DataType, Field, Schema};
    use std::sync::Arc;
    let schema = Arc::new(Schema::new(vec![Field::new("id", DataType::Int64, false)]));
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![Arc::new(Int64Array::from(vec![1, 2, 3]))],
    )
    .unwrap();
    let file = dir.join(name);
    let mut w =
        arrow_ipc::writer::FileWriter::try_new(std::fs::File::create(&file).unwrap(), &schema)
            .unwrap();
    w.write(&batch).unwrap();
    w.finish().unwrap();
    file
}

/// `allows_path` is an explicit policy per engine: the network engine allows no path, an
/// inspection engine exactly its files, and the Rust-side readers (Arrow IPC, the XLSX
/// fallback) go through it (`open_inspection(&[], &[])` used to allow
/// every path).
#[test]
fn path_policy_confines_inspection_and_network_engines() {
    let dir = tempfile::tempdir().unwrap();
    let allowed = arrow_file(dir.path(), "allowed.arrow");
    let other = arrow_file(dir.path(), "other.arrow");
    let proj_dir = dir.path().join("p");
    let project = Project::init(&proj_dir).unwrap();
    let arrow_def = |f: &Path| {
        table(
            "a",
            Format::Arrow,
            Source {
                path: Some(f.to_str().unwrap().into()),
                ..Default::default()
            },
        )
    };
    // Zero permitted files: nothing is allowed and the reader refuses.
    let none = Engine::open_inspection(&[], &[]).unwrap();
    assert!(!none.allows_path(&allowed));
    assert!(!none.allows_path(Path::new("/etc/passwd")));
    let err = none
        .register_table(&project, &arrow_def(&allowed))
        .expect_err("arrow outside the inspection paths")
        .to_string();
    assert!(err.contains("outside the files"), "{err}");
    assert!(none
        .register_table(&project, &{
            let mut x = arrow_def(&allowed);
            x.format = Format::Xlsx;
            x
        })
        .is_err());
    // One permitted file: that file only (the twin: the same call succeeds for it).
    let one = Engine::open_inspection(&[allowed.as_path()], &[]).unwrap();
    assert!(one.allows_path(&allowed));
    assert!(!one.allows_path(&other));
    assert!(!one.allows_path(Path::new("/etc/passwd")));
    one.register_table(&project, &arrow_def(&allowed)).unwrap();
    assert_eq!(
        one.query("SELECT SUM(id) FROM a").unwrap().rows[0][0],
        json!(6)
    );
    let err = one
        .register_table(&project, &{
            let mut x = arrow_def(&other);
            x.name = "b".into();
            x
        })
        .expect_err("a second arrow file outside the paths")
        .to_string();
    assert!(err.contains("outside the files"), "{err}");
    // The network engine allows no local path at all.
    let net = Engine::open_network(&[]).unwrap();
    assert!(!net.allows_path(&allowed));
    assert!(!net.allows_path(Path::new("/etc/passwd")));
    assert!(!net.allows_path(dir.path()));
    // The unlocked test engine is the only unrestricted one.
    let open = Engine::open_memory().unwrap();
    assert!(open.allows_path(Path::new("/etc/passwd")));
    assert!(open.allows_path(&other));
}

/// Every public local capability maps to its intended scanner, never a network extension.
#[test]
fn local_extension_names_match_the_local_scanners() {
    assert_eq!(LocalExtension::Sqlite.name(), "sqlite");
    assert_eq!(LocalExtension::Excel.name(), "excel");
}

#[test]
#[cfg(feature = "db-connect")]
fn dsn_authority_regressions() {
    use crate::remote::checked_dsn;
    for d in [
        "postgres://u@%2Fvar%2Frun%2Fpostgresql,@db.example.com/mydb",
        "postgres://u@%2Ftmp,@127.0.0.1/db",
        "postgres://u:p@%2Ftmp:5432,@127.0.0.1/db",
        "postgres://u@@secret_sock,@db.example.com/mydb",
        "postgres://u@@abstractsock/db",
        "postgres://u@,@db.example.com/db",
        "postgres://u@,db.example.com/db",
        "postgres://u%2f@db.example.com/db",
        "postgres://db.example.com:0/x",
        "postgres://u%00@db.example.com/db",
        "postgres://u%2F@db.example.com/db",
        "postgres://u%XX@db.example.com/db",
        "postgres://u%@db.example.com/db",
        "postgres://u@db.example.com,%2Ftmp/db",
        "postgres://u@db.example.com,@abstract/db",
    ] {
        assert!(checked_dsn(d, Format::Postgres).is_none(), "{d}");
    }
    for d in [
        "mysql://u@localhost:3306@db.example.com/mydb",
        "mysql://u@localhost:@127.0.0.1/db",
        "mysql://db.example.com,localhost/db",
    ] {
        assert!(checked_dsn(d, Format::Mysql).is_none(), "{d}");
    }
    assert!(checked_dsn(
        "postgres://user:pa%40ss@db.example.com:5432/x",
        Format::Postgres
    )
    .is_some());
}

#[test]
#[cfg(feature = "db-connect")]
fn dsn_ports_and_hostaddr_are_typed() {
    for d in [
        "host=db.example.com port=0",
        "host=db.example.com port=99999",
        "hostaddr=db.example.com",
        "postgres://db.example.com:65536/x",
    ] {
        assert!(
            crate::remote::checked_dsn(d, Format::Postgres).is_none(),
            "{d}"
        );
    }
    assert!(crate::remote::checked_dsn("hostaddr=::1 port=5432", Format::Postgres).is_some());
}

#[test]
#[cfg(feature = "db-connect")]
fn fix11_hosts_ports_query() {
    for (format, scheme) in [(Format::Postgres, "postgres"), (Format::Mysql, "mysql")] {
        let dbkey = if format == Format::Postgres {
            "dbname"
        } else {
            "db"
        };
        for h in [".", "[.]", "..", "[:::]", "[deadbeef]", ".hidden", "---"] {
            for d in [
                format!("{scheme}://{h}/db"),
                format!("host={h} {dbkey}=x"),
                format!("host=db.example.com,{h} {dbkey}=x"),
                format!("{scheme}://db.example.com,{h}/db"),
            ] {
                assert!(crate::remote::checked_dsn(&d, format).is_none(), "{d}");
            }
        }
        for h in [
            "db.example.com",
            "db.example.com.",
            "127.0.0.1",
            "[::1]",
            "[2001:db8::1]",
        ] {
            assert!(crate::remote::checked_dsn(&format!("{scheme}://{h}/db"), format).is_some());
            assert!(crate::remote::checked_dsn(&format!("host={h} {dbkey}=x"), format).is_some());
        }
        for port in ["+5432", "0000005432", "0"] {
            assert!(crate::remote::checked_dsn(
                &format!("{scheme}://db.example.com:{port}/db"),
                format
            )
            .is_none());
            assert!(crate::remote::checked_dsn(
                &format!("host=db.example.com port={port}"),
                format
            )
            .is_none());
        }
        for key in ["user", "password", "passwd"] {
            for value in ["a%2Fb", "%00", "%ZZ", "%27"] {
                assert!(crate::remote::checked_dsn(
                    &format!("{scheme}://db.example.com/db?{key}={value}"),
                    format
                )
                .is_none());
            }
        }
    }
    assert!(RemoteTable::parse(&db_table(
        "t",
        Format::Postgres,
        Some("postgres://u@@abstractsock/db")
    ))
    .is_err());
}

#[cfg(all(test, not(feature = "db-connect")))]
#[test]
fn release_database_extension_refusal() {
    let engine = crate::Engine::open_memory().unwrap();
    for extension in ["sqlite", "postgres", "mysql"] {
        assert_eq!(
            engine.ensure_ext(extension).unwrap_err().to_string(),
            kalq_core::DATABASE_UNAVAILABLE
        );
    }
}

#[cfg(not(feature = "db-connect"))]
#[test]
fn release_partial_core_feature_remote_refuses() {
    for format in [Format::Postgres, Format::Mysql] {
        let table = db_table(
            "synthetic",
            format,
            Some("postgres://synthetic.invalid/test"),
        );
        assert_eq!(
            RemoteTable::parse(&table).unwrap_err().to_string(),
            kalq_core::DATABASE_UNAVAILABLE
        );
    }
}

#[cfg(not(feature = "db-connect"))]
#[test]
fn release_direct_registration_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let project = Project::init(dir.path()).unwrap();
    let engine = Engine::open_memory().unwrap();
    for format in [Format::Sqlite, Format::Postgres, Format::Mysql] {
        let table = db_table("synthetic", format, Some("missing.db"));
        assert_eq!(
            crate::register::register(&engine, &project, &table)
                .unwrap_err()
                .to_string(),
            kalq_core::DATABASE_UNAVAILABLE
        );
    }
}

#[cfg(not(feature = "db-connect"))]
#[test]
fn release_inspection_sqlite_refuses() {
    assert_eq!(
        Engine::open_inspection(&[], &[LocalExtension::Sqlite])
            .err()
            .unwrap()
            .to_string(),
        kalq_core::DATABASE_UNAVAILABLE
    );
}
