//! Checked execution. `Engine::query_checked` (and `check_single_read_on` for a raw
//! connection) run SQL only when DuckDB parses it as exactly one read statement, independently of
//! any validation done before. A multi-statement or writing string that somehow got past
//! validation is refused at execution and changes nothing.
use kalq_engine::Engine;

fn engine() -> Engine {
    let e = Engine::open_memory().unwrap();
    e.exec("CREATE TABLE T AS SELECT 1 AS x UNION ALL SELECT 2")
        .unwrap();
    e
}

fn untouched(e: &Engine, sql: &str) {
    let n = e.query("SELECT count(*) FROM T").unwrap().rows[0][0].clone();
    assert_eq!(n, serde_json::json!(2), "T changed by: {sql}");
    let p = e
        .query("SELECT count(*) FROM information_schema.tables WHERE table_name = 'pwned'")
        .unwrap()
        .rows[0][0]
        .clone();
    assert_eq!(p, serde_json::json!(0), "table created by: {sql}");
}

const REFUSED: &[&str] = &[
    "SELECT 1; CREATE TABLE pwned AS SELECT 1",
    "SELECT 1; DELETE FROM T",
    "/* /* */ EXPLAIN SELECT 1 -- */ SELECT 1; CREATE TABLE pwned AS SELECT 1",
    "DESCRIBE /* /* */ SELECT 1 -- */ T; DELETE FROM T",
    "SELECT 1 -- x\r; DELETE FROM T",
    "CREATE TABLE pwned AS SELECT 1",
    "DELETE FROM T",
    "WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b",
    "SELECT * FROM (WITH b AS (UPDATE T SET x = 9 RETURNING *) SELECT * FROM b)",
    "EXPLAIN ANALYZE DELETE FROM T",
    "EXPLAIN SELECT 1",
    "SET threads = 1",
    "",
    "-- only a comment",
];

const ALLOWED: &[&str] = &[
    "SELECT 1",
    "SELECT * FROM T;",
    "/* a /* b */ c */ SELECT 1 -- ; DELETE FROM T",
    "SELECT 'a; DELETE FROM T' AS s",
    "WITH a AS (SELECT * FROM T) SELECT * FROM a",
    "DESCRIBE T",
    "SUMMARIZE T",
    "SHOW TABLES",
    "SELECT 1 UNION ALL SELECT 2",
];

/// Called directly, as if validation had been skipped or fooled.
#[test]
fn query_checked_refuses_anything_but_one_read_statement() {
    let e = engine();
    for sql in REFUSED {
        assert!(e.query_checked(sql).is_err(), "ran: {sql}");
        untouched(&e, sql);
        assert!(e.check_single_read(sql).is_err(), "check passed: {sql}");
    }
    for sql in ALLOWED {
        e.query_checked(sql)
            .unwrap_or_else(|err| panic!("refused: {sql}: {err}"));
        untouched(&e, sql);
    }
}

/// The LIMIT wrapper is checked as the string that actually runs.
#[test]
fn query_limit_checked_refuses_multi_statement_input() {
    let e = engine();
    for sql in REFUSED {
        assert!(e.query_limit_checked(sql, 5).is_err(), "ran: {sql}");
        untouched(&e, sql);
    }
    // A string that turns into several statements only once wrapped is refused too.
    let sneaky = "SELECT 1) AS q; CREATE TABLE pwned AS SELECT 1; SELECT * FROM (SELECT 1";
    assert!(e.query_limit_checked(sneaky, 5).is_err());
    untouched(&e, sneaky);
    assert_eq!(
        e.query_limit_checked("SELECT * FROM T", 1)
            .unwrap()
            .rows
            .len(),
        1
    );
}

/// The raw-connection form, for code that runs on its own read connection.
#[test]
fn check_single_read_on_a_connection() {
    let e = engine();
    e.with_connection(|c| {
        for sql in REFUSED {
            assert!(kalq_engine::check_single_read_on(c, sql).is_err(), "{sql}");
        }
        for sql in ALLOWED {
            kalq_engine::check_single_read_on(c, sql)
                .unwrap_or_else(|err| panic!("refused: {sql}: {err}"));
        }
    });
    untouched(&e, "check_single_read_on");
}
