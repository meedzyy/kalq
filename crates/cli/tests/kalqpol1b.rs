//! The read-only guard decides on DuckDB's own parse of the whole input, which is
//! exactly the SQL that runs. Regression for the b7f3d33 review bypass: a nested block comment
//! made the old hand-sliced EXPLAIN / DESCRIBE / SUMMARIZE fallbacks validate a different
//! statement from the one executed.
//!
//! Synthetic data in temp folders only.
use kalq_cli::ops::{self, ImportArgs, QueryArgs};
use kalq_cli::Ctx;
use kalq_engine::EngineConfig;
use std::path::{Path, PathBuf};

/// A read-only session over `Sales` (a CSV table) plus an in-memory base table `T(x)`.
fn read_only_project() -> (tempfile::TempDir, PathBuf, Ctx) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(
        root.join("sales.csv"),
        "Region,Product,Amount\nEast,Widget,10\nWest,Widget,20\n",
    )
    .unwrap();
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
    let ctx = Ctx::open(&root, &EngineConfig::default(), true).unwrap();
    ctx.engine
        .query("CREATE TABLE T AS SELECT 1 AS x UNION ALL SELECT 2")
        .unwrap();
    (d, root, ctx)
}

/// Nothing was changed: `T` keeps its two rows, no `pwned` table, no file written.
fn assert_untouched(ctx: &Ctx, root: &Path, sql: &str) {
    let n = ctx.engine.query("SELECT count(*) FROM T").unwrap().rows[0][0].clone();
    assert_eq!(n, serde_json::json!(2), "T changed by: {sql}");
    let pwned = ctx
        .engine
        .query("SELECT count(*) FROM information_schema.tables WHERE table_name = 'pwned'")
        .unwrap()
        .rows[0][0]
        .clone();
    assert_eq!(pwned, serde_json::json!(0), "table created by: {sql}");
    assert!(
        !root.join("data/pwn.csv").exists(),
        "file written by: {sql}"
    );
}

fn bypasses(root: &Path) -> Vec<String> {
    let copy = format!(
        "COPY (SELECT 42 AS x) TO {}",
        kalq_engine::quote_lit(&root.join("data/pwn.csv").display().to_string())
    );
    let mk = "CREATE TABLE pwned AS SELECT 1";
    vec![
        // The reviewer's strings (from a review), with real payloads.
        format!("/* /* */ EXPLAIN SELECT 1 -- */ {mk}"),
        format!("/* /* */ EXPLAIN SELECT 1 -- */ SELECT 1; {mk}"),
        "/* /* */ EXPLAIN SELECT 1 -- */ DELETE FROM T".into(),
        format!("DESCRIBE /* /* */ SELECT 1 -- */ Sales; {mk}"),
        "DESCRIBE /* /* */ SELECT 1 -- */ Sales; DELETE FROM T".into(),
        format!("/* /* */ DESCRIBE SELECT 1 -- */ {mk}"),
        format!("/* /* */ SUMMARIZE SELECT 1 -- */ {copy}"),
        format!("SUMMARIZE /* /* */ SELECT 1 -- */ Sales; {copy}"),
        format!("EXPLAIN /* /* */ ANALYZE SELECT 1 -- */ SELECT 1; {mk}"),
        // Nested comments in the other positions.
        format!("/* /* */ SHOW TABLES -- */ ; {mk}"),
        format!("EXPLAIN /* a /* b */ c */ ANALYZE {mk}"),
        format!("EXPLAIN ANALYZE /* /* */ SELECT 1 -- */ {mk}"),
        format!("DESCRIBE Sales /* /* */ -- */ ; {mk}"),
        format!("SELECT 1 /* /* */ -- */ ; {mk}"),
        // CR-only line ends.
        format!("-- x\r{mk}"),
        format!("SELECT 1 -- x\r; {mk}"),
    ]
}

/// Each bypass is refused by the guard itself (these passed `validate_read_only_sql` at b7f3d33).
#[test]
fn nested_comment_bypasses_are_refused_by_the_guard() {
    let (_d, root, ctx) = read_only_project();
    for sql in bypasses(&root) {
        let r = ops::validate_read_only_sql(&ctx.engine, &sql);
        assert!(r.is_err(), "accepted: {sql}");
    }
}

/// ... and through a real read-only entry point (`kalq query` in a read-only project) nothing
/// is changed.
#[test]
fn nested_comment_bypasses_change_nothing_through_query() {
    let (_d, root, ctx) = read_only_project();
    for sql in bypasses(&root) {
        let r = ops::query(
            &ctx,
            &QueryArgs {
                sql: sql.clone(),
                limit: None,
                out: None,
            },
        );
        assert!(r.is_err(), "ran: {sql}");
        assert_untouched(&ctx, &root, &sql);
    }
}

/// A table of tricky inputs: comments (nested, CR-ended, unterminated), semicolons inside
/// comments and strings, wrappers (DESCRIBE / SUMMARIZE / SHOW / EXPLAIN) and data-changing
/// CTEs. Whatever the verdict, an accepted input run through the read-only query path changes
/// nothing.
#[test]
fn tricky_inputs_table() {
    let (_d, root, ctx) = read_only_project();
    let accept = [
        "SELECT 1",
        "SELECT 1;",
        "/* a /* b */ c */ SELECT 1",
        "SELECT 1 /* x; DELETE FROM T */",
        "SELECT 1 /* a /* b; DELETE FROM T */ c; DROP TABLE T */",
        "SELECT 'a;b /* c' AS s",
        "SELECT $$ ; DELETE FROM T $$ AS s",
        "SELECT 'x'';DELETE FROM T' AS s",
        "-- x\rSELECT 1",
        "SELECT 1 -- ; DELETE FROM T",
        "DESCRIBE Sales",
        "SUMMARIZE Sales",
        "DESCRIBE SELECT * FROM Sales",
        "/* /* */ */ DESCRIBE Sales",
        "DESCRIBE /* x /* y */ */ Sales",
        "SUMMARIZE /* c */ SELECT * FROM T",
        "DESCRIBE (SELECT 1)",
        "SHOW TABLES",
        "SHOW ALL TABLES",
        "SHOW TABLES -- list them",
        "/* c */ SHOW /* d */ TABLES",
    ];
    for sql in accept {
        assert!(
            ops::validate_read_only_sql(&ctx.engine, sql).is_ok(),
            "refused: {sql}: {:?}",
            ops::validate_read_only_sql(&ctx.engine, sql)
        );
    }
    let refuse = [
        "",
        "/* only a comment */",
        "EXPLAIN SELECT 1",
        "EXPLAIN ANALYZE SELECT 1",
        "/* */ EXPLAIN SELECT 1",
        "EXPLAIN (FORMAT JSON) SELECT 1",
        "SELECT 1; DELETE FROM T",
        "SELECT 1 /* */; DELETE FROM T",
        "SELECT '/*'; DELETE FROM T",
        "SELECT 1 -- x\r; DELETE FROM T",
        "/* /* */ SELECT 1 -- */; DELETE FROM T",
        "-- x\rDELETE FROM T",
        "SHOW databases",
        "SHOW TABLES; DELETE FROM T",
        "DESCRIBE Sales; DELETE FROM T",
        "DESCRIBE secret.csv",
        "SUMMARIZE '/etc/passwd.csv'",
        "WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b",
        "DESCRIBE WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b",
        "SUMMARIZE (WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b)",
        "FROM (DESCRIBE WITH b AS (UPDATE T SET x = 9 RETURNING *) SELECT * FROM b)",
        "EXPLAIN ANALYZE WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b",
        "CREATE TABLE pwned AS SELECT 1",
        "PRAGMA version",
    ];
    for sql in refuse {
        assert!(
            ops::validate_read_only_sql(&ctx.engine, sql).is_err(),
            "accepted: {sql}"
        );
    }
    for sql in accept.iter().chain(refuse.iter()) {
        let _ = ops::query(
            &ctx,
            &QueryArgs {
                sql: sql.to_string(),
                limit: None,
                out: None,
            },
        );
        assert_untouched(&ctx, &root, sql);
    }
    // Inputs whose comment never closes: DuckDB's verdict stands either way, and whatever it is,
    // nothing runs but what was checked.
    for sql in [
        "SELECT 1 /* /* */; DELETE FROM T",
        "SELECT 1 /* never closed; DELETE FROM T",
    ] {
        let _ = ops::query(
            &ctx,
            &QueryArgs {
                sql: sql.into(),
                limit: None,
                out: None,
            },
        );
        assert_untouched(&ctx, &root, sql);
    }
}
