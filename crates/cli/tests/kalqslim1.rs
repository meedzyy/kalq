#![cfg(not(feature = "db-connect"))]
use assert_cmd::Command;
#[test]
fn cli_refuses_database_import_before_source_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let mut init = Command::new(env!("CARGO_BIN_EXE_kalq"));
    init.current_dir(dir.path()).arg("init").assert().success();
    for source in [
        "missing.sqlite",
        " PoStGrEs://synthetic.invalid/test ",
        "x.db?y",
        "/outside/app#1.sqlite",
        "missing.s3db",
        "missing.ddb",
        "missing.db3",
        "missing.sl3",
        "missing.sqlite-bak",
        "missing.sqlite3",
        "sqlite3:///outside/missing",
        "postgresql://synthetic.invalid/test",
        "sqlite:///outside/missing",
        "duckdb:///outside/missing",
        "missing.duckdb",
        "/outside/roots/missing.db",
        "postgres://synthetic.invalid/test",
        "mysql://synthetic.invalid/test",
        "POSTGRES://synthetic.invalid/test",
        "MYSQL://synthetic.invalid/test",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .args(["--json", "import", source])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8_lossy(&output.stdout);
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["error"]["message"], kalq_core::DATABASE_UNAVAILABLE);
        assert!(!text.contains(source), "{text}");
    }
}

#[test]
fn cli_csv_database_suffix_has_explicit_format_override() {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .arg("init")
        .assert()
        .success();
    std::fs::write(dir.path().join("synthetic.db"), "n\n1\n").unwrap();
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .args(["--json", "import", "synthetic.db", "--format", "csv"])
        .assert()
        .success();
}

#[test]
fn aliases_and_table_refuse_before_lookup() {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .arg("init")
        .assert()
        .success();
    for args in [
        vec!["import", "missing.csv", "--format", "postgresql"],
        vec!["import", "missing.csv", "--format", "sqlite3"],
        vec!["import", "missing.csv", "--format", "sqlite"],
        vec!["import", "missing.csv", "--format", "duckdb"],
        vec!["import", "missing.csv", "--format", "postgres"],
        vec!["import", "missing.csv", "--format", "mysql"],
        vec![
            "import",
            "missing.db",
            "--format",
            "csv",
            "--table",
            "orders",
        ],
        vec!["import", "missing.csv", "--table", "orders"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(kalq_core::DATABASE_UNAVAILABLE));
        assert!(!stderr.contains("missing."));
    }
}
/// Not on Windows: a file name cannot hold a colon there.
#[cfg(not(windows))]
#[test]
fn colon_csv_imports() {
    for prefix in [
        "postgres",
        "postgresql",
        "mysql",
        "sqlite",
        "sqlite3",
        "duckdb",
    ] {
        let dir = tempfile::tempdir().unwrap();
        Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .arg("init")
            .assert()
            .success();
        let name = format!("{prefix}:sales.csv");
        std::fs::write(dir.path().join(&name), "n\n1\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .args(["import", &name, "--name", "sales"])
            .assert()
            .success();
    }
}

#[test]
fn local_punctuation_csv_imports() {
    for name in ["data?.csv", "a#b.csv", "sales.db#2026.csv"] {
        // A file name cannot hold `?` on Windows.
        if cfg!(windows) && name.contains('?') {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .arg("init")
            .assert()
            .success();
        std::fs::write(dir.path().join(name), "n\n1\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .args(["import", name, "--name", "sales"])
            .assert()
            .success();
        let output = Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(dir.path())
            .args(["--json", "query", "SELECT n FROM sales"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains('1'));
    }
}

#[test]
fn extensionless_database_refuses() {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .arg("init")
        .assert()
        .success();
    std::fs::write(dir.path().join("History"), b"SQLite format 3\0synthetic").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .args(["import", "History"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains(kalq_core::DATABASE_UNAVAILABLE));
}

#[test]
#[ignore = "needs loopback bind"]
fn loopback_url_csv_import_with_database_query_suffix() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 4096];
            let count = stream.read(&mut request).unwrap();
            let head = request[..count].starts_with(b"HEAD ");
            let body = if head { "" } else { "n\n1\n" };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/csv\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{body}").unwrap();
        }
    });
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .arg("init")
        .assert()
        .success();
    let url = format!("http://{address}/sales.csv?source=export.db#extra.db");
    Command::new(env!("CARGO_BIN_EXE_kalq"))
        .current_dir(dir.path())
        .args(["import", &url, "--name", "sales"])
        .assert()
        .success();
}
