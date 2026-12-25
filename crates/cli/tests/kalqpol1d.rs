//!
//! - `range` / `generate_series` / `unnest` are exempt from the function and table-function
//!   checks only as DuckDB's own built-ins: a schema-qualified call or a project/user macro of
//!   the same name goes through the normal checks (its body is inspected).
//! - `ops::query_checked` never writes a file: `out` is refused there, before anything runs.
//!
//! Synthetic data in temp folders only.
use kalq_cli::ops::{self, ImportArgs, QueryArgs};
use kalq_cli::Ctx;
use kalq_engine::EngineConfig;

fn project(read_only: bool) -> (tempfile::TempDir, std::path::PathBuf, Ctx) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(root.join("sales.csv"), "Region,Amount\nEast,10\nWest,20\n").unwrap();
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: root.join("sales.csv").display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    drop(ctx);
    let ctx = Ctx::open(&root, &EngineConfig::default(), read_only).unwrap();
    (d, root, ctx)
}

/// Macros named like the exempt built-ins whose bodies read a system table function are refused,
/// whether called unqualified (shadowing) or schema-qualified, as scalars or as table macros.
#[test]
fn macros_named_like_exempt_builtins_are_checked() {
    let (_d, _root, ctx) = project(true);
    ctx.engine
        .exec(
            "CREATE SCHEMA s; \
             CREATE MACRO s.range(x) AS (SELECT string_agg(sql, ';') FROM duckdb_views()); \
             CREATE MACRO s.unnest(x) AS (SELECT string_agg(sql, ';') FROM duckdb_views()); \
             CREATE MACRO s.generate_series(x) AS TABLE SELECT sql FROM duckdb_views(); \
             CREATE MACRO main.unnest(x) AS (SELECT string_agg(sql, ';') FROM duckdb_views()); \
             CREATE MACRO main.range(x) AS TABLE SELECT sql FROM duckdb_views()",
        )
        .unwrap();
    for sql in [
        "SELECT s.range(1)",
        "SELECT s.unnest([1])",
        "SELECT unnest([1])",
        "SELECT main.unnest([1])",
        "SELECT * FROM s.generate_series(1)",
        "SELECT * FROM range(3)",
        "SELECT * FROM main.range(3)",
    ] {
        let err = ops::validate_read_only_sql(&ctx.engine, sql).unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
    }
}

/// Without any shadowing macro the built-ins keep working, qualified or not.
#[test]
fn builtin_range_generate_series_unnest_still_pass() {
    let (_d, _root, ctx) = project(true);
    for sql in [
        "SELECT * FROM range(3)",
        "SELECT * FROM generate_series(1, 3)",
        "SELECT unnest([1, 2]) AS u",
        "SELECT range(3), generate_series(1, 3)",
        "SELECT * FROM range(3) t(i) WHERE i IN (SELECT unnest([1, 2]))",
    ] {
        ops::validate_read_only_sql(&ctx.engine, sql)
            .unwrap_or_else(|e| panic!("refused: {sql}: {e:?}"));
    }
}

/// `query_checked` refuses `out` before anything runs: no file, no write, even on a writable
/// project and even for a plain SELECT.
#[test]
fn query_checked_refuses_out() {
    let (_d, root, ctx) = project(false);
    for sql in [
        "CREATE TABLE pwned AS SELECT 1",
        "SELECT * FROM Sales",
        "SELECT * FROM read_csv('/etc/passwd')",
    ] {
        let out = root.join("data/out.csv");
        let err = ops::query_checked(
            &ctx,
            &QueryArgs {
                sql: sql.into(),
                limit: None,
                out: Some(out.clone()),
            },
        )
        .unwrap_err();
        assert!(
            matches!(err.code.as_str(), "read_only" | "usage"),
            "{sql}: {err:?}"
        );
        assert!(!out.exists(), "file written for: {sql}");
        let pwned = ctx
            .engine
            .query("SELECT count(*) FROM information_schema.tables WHERE table_name = 'pwned'")
            .unwrap()
            .rows[0][0]
            .clone();
        assert_eq!(pwned, serde_json::json!(0), "{sql}");
    }
}
