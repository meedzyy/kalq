//! Scalar and aggregate functions in checked SQL are allowed only when DuckDB's own
//! function catalog lists them as a built-in scalar / aggregate / window function (or an
//! app-registered scalar UDF), with a short list of side-effecting or private built-ins refused by
//! name, and every macro (built-in `pg_catalog` macros included) expanded and checked like the
//! query itself. Unknown functions are refused.
//!
//! Synthetic data in temp folders only.
use kalq_cli::ops::{self, ImportArgs, QueryArgs};
use kalq_cli::Ctx;
use kalq_engine::EngineConfig;

fn read_only_project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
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
    (d, ctx)
}

/// Every function the review names, plus the other private or side-effecting built-ins
/// found in DuckDB 2.0.1's catalog, is refused with `read_only`.
#[test]
fn named_private_or_side_effecting_functions_are_refused() {
    let (_d, ctx) = read_only_project();
    for sql in [
        // From a review.
        "SELECT which_secret('s3://bucket/x', 's3')",
        "SELECT pg_get_viewdef(1)",
        "SELECT pg_catalog.pg_get_viewdef(1)",
        "SELECT i, pg_get_viewdef(i) FROM range(1, 10000) t(i) WHERE pg_get_viewdef(i) IS NOT NULL",
        "SELECT pg_get_constraintdef(1)",
        "SELECT pg_get_expr('x', 1)",
        "SELECT getenv('HOME')",
        "SELECT current_query()",
        "SELECT pg_catalog.current_query()",
        // Others found in the catalog.
        "SELECT write_log('x')",
        "SELECT get_block_size('memory')",
        "SELECT current_setting('home_directory')",
        "SELECT getvariable('k')",
        "SELECT nextval('s')",
        "SELECT currval('s')",
        "SELECT setseed(0.5)",
        // Unknown names are refused, not passed to DuckDB to resolve.
        "SELECT no_such_function(1)",
        "SELECT Amount, some_extension_fn(Amount) FROM Sales",
        // Inside a CTE, a subquery, a lambda and an aggregate.
        "WITH a AS (SELECT current_query() AS q) SELECT * FROM a",
        "SELECT (SELECT pg_get_viewdef(1))",
        "SELECT list_transform([1], lambda x: current_setting('threads'))",
        "SELECT string_agg(current_query(), ',') FROM Sales",
    ] {
        let err = ops::validate_read_only_sql(&ctx.engine, sql).unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
        let r = ops::query(
            &ctx,
            &QueryArgs {
                sql: sql.into(),
                limit: None,
                out: None,
            },
        );
        assert!(r.is_err(), "ran: {sql}");
    }
}

/// A catalog macro is checked by its definition: one that reads a system table function is
/// refused; a pure one is allowed.
#[test]
fn catalog_macros_are_checked_by_their_definition() {
    let (_d, ctx) = read_only_project();
    ctx.engine
        .exec(
            "CREATE MACRO leak() AS (SELECT string_agg(sql, ';') FROM duckdb_views()); \
             CREATE MACRO leak2(x) AS leak() || x; \
             CREATE MACRO plus1(x) AS x + 1",
        )
        .unwrap();
    for sql in ["SELECT leak()", "SELECT leak2('a')", "SELECT plus1(leak())"] {
        let err = ops::validate_read_only_sql(&ctx.engine, sql).unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
    }
    ops::validate_read_only_sql(&ctx.engine, "SELECT plus1(Amount) FROM Sales").unwrap();
}

/// Ordinary built-ins (scalar, aggregate, window, operators, built-in pure macros such as
/// `nullif`, `if`, `split_part`, `weighted_avg`, `list_sum`) still work.
#[test]
fn ordinary_functions_still_pass() {
    let (_d, ctx) = read_only_project();
    for sql in [
        "SELECT upper(Region), lower(Product), length(Product), Amount + 1, Amount * 2 FROM Sales",
        "SELECT round(Amount / 3, 2), abs(-Amount), greatest(Amount, 5), coalesce(NULL, Amount) FROM Sales",
        "SELECT Region, sum(Amount), avg(Amount), count(*), median(Amount), string_agg(Product, ',') \
         FROM Sales GROUP BY Region",
        "SELECT Amount, row_number() OVER (ORDER BY Amount), lag(Amount) OVER () FROM Sales",
        "SELECT nullif(Amount, 10), if(Amount > 10, 'big', 'small'), split_part('a-b', '-', 1) FROM Sales",
        "SELECT weighted_avg(Amount, 1), list_sum([1, 2]), list_transform([1, 2], lambda x: x + 1) FROM Sales",
        "SELECT date_trunc('month', DATE '2024-05-03'), strftime(DATE '2024-05-03', '%Y'), \
         regexp_replace(Product, 'W', 'w'), Product LIKE 'W%', concat_ws('-', Region, Product) FROM Sales",
        "SELECT CAST(Amount AS VARCHAR), Amount::DOUBLE, CASE WHEN Amount > 1 THEN 1 END FROM Sales",
        "SELECT quantile_cont(Amount, 0.5), stddev(Amount), corr(Amount, Amount) FROM Sales",
        "SELECT pg_typeof(1), current_date, version()",
        "SELECT * FROM range(3) t(i) WHERE i IN (1, 2)",
        "SELECT json_extract('{\"a\": 1}', '$.a'), [1, 2][1], {'k': 1}.k",
    ] {
        ops::validate_read_only_sql(&ctx.engine, sql)
            .unwrap_or_else(|e| panic!("refused: {sql}: {e:?}"));
        ops::query(
            &ctx,
            &QueryArgs {
                sql: sql.into(),
                limit: None,
                out: None,
            },
        )
        .unwrap_or_else(|e| panic!("did not run: {sql}: {e:?}"));
    }
}
