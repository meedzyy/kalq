//! The remaining findings of two earlier reviews.
//! - Write intent in saved SQL is decided from statement structure, not from any occurrence of
//!   a word: a dynamic PIVOT or a syntax error that names a column `comment`, `transaction`,
//!   `update`, ... stays 400 `invalid_sql`; real writes stay 403 `read_only`.
//! - The copy-outside consent text shows where a linked project file really points.
//!
//! Synthetic data in temp folders only.
use kalq_cli::ops::{self, ChartArgs, ImportArgs};
use kalq_cli::Ctx;
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::EngineConfig;
use std::collections::BTreeMap;

fn project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("t")).unwrap();
    std::fs::write(
        d.path().join("sales.csv"),
        "Region,Product,Amount\nEast,Widget,10\nWest,Widget,20\nEast,Gadget,5\n",
    )
    .unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("sales.csv").display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, ctx)
}

fn save(ctx: &mut Ctx, sql: &str) -> kalq_cli::Result<ops::ChartOptionOut> {
    ops::chart_option(
        ctx,
        &ChartArgs {
            sql: Some(sql.into()),
            mark: Some("bar".into()),
            x: Some("Product".into()),
            y: Some("East".into()),
            save: Some("c".into()),
            ..Default::default()
        },
    )
}

/// Saved dynamic PIVOTs and syntax errors whose unquoted names look like write keywords are
/// `invalid_sql` (400), not `read_only` (403).
#[test]
fn reads_naming_write_words_stay_invalid_sql() {
    let (d, mut ctx) = project();
    // Dynamic PIVOTs: the IN (...) hint.
    for sql in [
        "PIVOT transaction ON Region USING sum(Amount)",
        "PIVOT Sales ON Region USING count(comment) GROUP BY Product",
        "PIVOT Sales ON Region USING sum(Amount) GROUP BY Product, load, copy, export, call",
        "WITH s AS (SELECT Product, Region, Amount AS update FROM Sales) \
         PIVOT s ON Region USING sum(update) GROUP BY Product",
        "SELECT * FROM (PIVOT reset ON Region USING sum(Amount)) AS use",
    ] {
        let err = save(&mut ctx, sql).unwrap_err();
        assert_eq!(err.code, "invalid_sql", "{sql}: {err:?}");
        assert!(err.message.contains("IN ("), "{sql}: {}", err.message);
    }
    // Syntax errors: DuckDB's own message.
    for sql in [
        "SELECT comment, transaction FORM Sales",
        "SELECT update, set, delete FORM Sales",
        "SELECT load, copy, export, import, call, use, reset, insert FORM Sales",
        "WITH x AS (SELECT 1 AS delete) SELEC * FROM x",
    ] {
        let err = save(&mut ctx, sql).unwrap_err();
        assert_eq!(err.code, "invalid_sql", "{sql}: {err:?}");
        assert!(
            err.message.contains("syntax error"),
            "{sql}: {}",
            err.message
        );
    }
    assert!(!d.path().join("charts/c.yaml").exists());
}

/// Every statement that writes (or changes the session) keeps `read_only`, whether DuckDB parses
/// it or not, including after a `WITH` list, inside a CTE body and behind `EXPLAIN ANALYZE`.
#[test]
fn writes_stay_read_only() {
    let (d, mut ctx) = project();
    for sql in [
        "DELETE FROM Sales",
        "DELETE FORM Sales",
        "delete from Sales where Region = 'pivot'",
        "(DELETE FROM Sales)",
        "COMMENT ON TABLE Sales IS 'pivot'",
        "SET threads = 1",
        "RESET threads",
        "START TRANSACTION",
        "FORCE CHECKPOINT",
        "USE memory",
        "LOAD json",
        "CALL pragma_version()",
        "COPY Sales TO 'x.csv'",
        "EXPLAIN ANALYZE DELETE FROM Sales",
        "WITH s AS (SELECT 1) DELETE FROM Sales",
        "WITH RECURSIVE r(n) AS (SELECT 1) UPDATE Sales SET Amount = 1",
        "WITH s AS MATERIALIZED (SELECT 1), t AS NOT MATERIALIZED (SELECT 2) \
         INSERT INTO Sales SELECT * FROM Sales",
        "WITH a AS (SELECT 1), b AS (DELETE FROM Sales RETURNING *) SELECT * FROM b",
        "WITH a AS (WITH b AS (SELECT 1) DELETE FROM Sales) PIVOT a ON x USING count(*)",
        "WITH s AS (SELECT 1) (DELETE FROM Sales)",
        "PIVOT Sales ON Region USING sum(Amount); DELETE FROM Sales",
        "WITH s AS (SELECT 1 DELETE FROM Sales",
    ] {
        let err = save(&mut ctx, sql).unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
    }
    assert!(!d.path().join("charts/c.yaml").exists());
    assert_eq!(
        ctx.engine.query("SELECT count(*) FROM Sales").unwrap().rows[0][0],
        serde_json::json!(3)
    );
}

/// a project file that is a link leaving the project is listed with the file
/// it resolves to, so the copy is consented to with the real target in view.
#[cfg(unix)]
#[test]
fn consent_text_shows_where_a_linked_file_points() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::create_dir_all(dir.path().join("outside")).unwrap();
    let target = dir.path().join("outside/secret.csv");
    std::fs::write(&target, "s\noutside-secret\n").unwrap();
    std::fs::write(root.join("../plain.csv"), "s\nplain\n").unwrap();
    std::os::unix::fs::symlink(&target, root.join("data/evil.csv")).unwrap();
    let mut p = Project::load(&root).unwrap();
    for (name, path) in [("Evil", "data/evil.csv"), ("Plain", "../plain.csv")] {
        p.add_table(TableDef {
            name: name.into(),
            source: Source {
                path: Some(path.into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: BTreeMap::new(),
            schema: None,
        })
        .unwrap();
    }
    p.save().unwrap();
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let outside = ops::outside_sources(&ctx);
    let evil = outside.iter().find(|o| o.table == "Evil").unwrap();
    assert_eq!(
        std::path::Path::new(&evil.resolved),
        kalq_core::paths::canonical(&target).unwrap()
    );
    let err = ops::bundle(&ctx, &dir.path().join("b.zip")).unwrap_err();
    assert_eq!(err.code, "outside_sources", "{err}");
    let shown = std::path::Path::new("..")
        .join("outside")
        .join("secret.csv");
    assert!(
        err.message
            .contains(&format!("'Evil' (data/evil.csv -> {})", shown.display())),
        "{}",
        err.message
    );
    // A plain path out of the project already says where it is: no arrow.
    assert!(
        err.message.contains("'Plain' (../plain.csv)"),
        "{}",
        err.message
    );
    assert!(!dir.path().join("b.zip").exists());
}

/// Found while closing P2-1: DuckDB 2.x parses a data-changing CTE as one SELECT, so the saved-SQL
/// check passed it and DuckDB ran the change (every row of a base table deleted while "checking"
/// a chart). Any such query is now `read_only` and changes nothing, wherever the CTE sits.
#[test]
fn data_changing_ctes_are_read_only_and_change_nothing() {
    let (d, mut ctx) = project();
    ctx.engine
        .query("CREATE TABLE T AS SELECT 'x' AS Product, 1 AS East")
        .unwrap();
    for sql in [
        "WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b",
        "WITH \"b\" AS (DELETE FROM T RETURNING *) SELECT * FROM \"b\"",
        "SELECT * FROM (WITH b AS (DELETE FROM T RETURNING *) SELECT * FROM b)",
        "SELECT * FROM T WHERE East IN (WITH b AS (DELETE FROM T RETURNING East) FROM b)",
        "WITH b AS (UPDATE T SET East = 2 RETURNING *) SELECT * FROM b",
        "WITH b AS (INSERT INTO T VALUES ('y', 3) RETURNING *) SELECT * FROM b",
        "SELECT 1 AS Product, 2 AS East UNION ALL \
         (WITH b AS (DELETE FROM T RETURNING *) SELECT Product, East FROM b)",
    ] {
        let err = save(&mut ctx, sql).unwrap_err();
        assert_eq!(err.code, "read_only", "{sql}: {err:?}");
        let r = ctx.engine.query("SELECT Product, East FROM T").unwrap();
        assert_eq!(
            r.rows,
            vec![vec![serde_json::json!("x"), serde_json::json!(1)]],
            "{sql}"
        );
    }
    assert!(!d.path().join("charts/c.yaml").exists());
    // Plain reads of the same table still save.
    save(&mut ctx, "WITH b AS (SELECT * FROM T) SELECT * FROM b").unwrap();
}
