//! Library-level regression tests (persistent Ctx, read-only enforcement).
use kalq_cli::ops::{self, ChartArgs, EvalArgs, ImportArgs, QueryArgs};
use kalq_cli::Ctx;
use kalq_engine::DbConn as _;
use serde_json::json;
use std::path::Path;

fn project(read_only: bool) -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("t")).unwrap();
    std::fs::write(d.path().join("a.csv"), "x\n1\n2\n").unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("a.csv").display().to_string(),
            name: Some("A".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let ctx = if read_only {
        Ctx::open(d.path(), &Default::default(), true).unwrap()
    } else {
        ctx
    };
    (d, ctx)
}

fn eval(ctx: &mut Ctx, formula: &str, table: Option<&str>, syntax: &str, save: &str) {
    ops::eval(
        ctx,
        &EvalArgs {
            formula: formula.into(),
            table: table.map(Into::into),
            syntax: Some(syntax.into()),
            show_sql: false,
            save: Some(save.into()),
            limit: Some(5),
        },
    )
    .unwrap();
}

#[test]
fn replacing_row_formula_with_scalar_drops_calc_view() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "x+1", Some("A"), "sql", "f");
    assert!(ctx.engine.query("SELECT * FROM A__calc").is_ok());
    eval(&mut ctx, "1", None, "sql", "f");
    assert!(ctx.engine.query("SELECT * FROM A__calc").is_err());
}

#[test]
fn refreshing_calculated_columns_preserves_saved_sql_views() {
    let (_d, mut ctx) = project(false);
    ops::view_save(
        &mut ctx,
        &ops::ViewArgs {
            name: "Summary__calc".into(),
            sql: "SELECT COUNT(*) AS total FROM A".into(),
        },
    )
    .unwrap();

    eval(&mut ctx, "x+1", Some("A"), "sql", "f");
    eval(&mut ctx, "1", None, "sql", "f");

    assert!(ctx.engine.query("SELECT * FROM A__calc").is_err());
    let saved = ctx.engine.query("SELECT total FROM Summary__calc").unwrap();
    assert_eq!(saved.rows, vec![vec![json!(2)]]);
}

#[test]
fn moving_formula_to_other_table_drops_old_view() {
    let (d, mut ctx) = project(false);
    std::fs::write(d.path().join("b.csv"), "y\n1\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("b.csv").display().to_string(),
            name: Some("B".into()),
            ..Default::default()
        },
    )
    .unwrap();
    eval(&mut ctx, "x+1", Some("A"), "sql", "f");
    eval(&mut ctx, "y+1", Some("B"), "sql", "f");
    assert!(ctx.engine.query("SELECT * FROM A__calc").is_err());
    assert!(ctx.engine.query("SELECT * FROM B__calc").is_ok());
}

#[test]
fn read_only_query_rejects_non_select() {
    let (d, ctx) = project(true);
    let leak = d.path().join("leak.csv");
    for sql in [
        format!("SELECT 1; COPY (SELECT 42) TO '{}'", leak.display()),
        format!("COPY (SELECT 42) TO '{}'", leak.display()),
        "ATTACH 'x.db'".to_string(),
        "SET threads=1".to_string(),
    ] {
        let r = ops::query(
            &ctx,
            &QueryArgs {
                sql,
                ..Default::default()
            },
        );
        assert!(r.is_err());
    }
    assert!(!leak.exists());
    assert!(ops::query(
        &ctx,
        &QueryArgs {
            sql: "SELECT SUM(x) FROM A".into(),
            ..Default::default()
        }
    )
    .is_ok());
}

#[test]
fn read_only_chart_source_sql_is_validated() {
    let (d, mut ctx) = project(true);
    let leak = d.path().join("leak2.csv");
    let spec = json!({"mark": "bar", "encodings": {"x": {"field": "x"}},
        "source": {"sql": format!("SELECT 1 AS x; COPY (SELECT 42) TO '{}' (FORMAT CSV)", leak.display())}});
    let r = ops::chart(
        &mut ctx,
        &ChartArgs {
            spec: Some(spec),
            inline: true,
            ..Default::default()
        },
    );
    assert!(r.is_err());
    assert!(!leak.exists());
}

#[test]
fn inline_chart_returns_html_and_writes_nothing() {
    let (d, mut ctx) = project(true);
    let before = std::fs::read_dir(d.path()).unwrap().count();
    let r = ops::chart(
        &mut ctx,
        &ChartArgs {
            table: Some("A".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            y: Some("x".into()),
            agg: Some("sum".into()),
            inline: true,
            out: Some(Path::new("should-not-exist.html").into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(r.html.unwrap().contains("<html"));
    assert!(r.out.is_none());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), before);
    assert!(!Path::new("should-not-exist.html").exists());
}

#[test]
fn read_only_chart_returns_html_even_with_a_requested_output() {
    let (d, mut ctx) = project(true);
    let out = d.path().join("chart.html");
    let chart = ops::chart(
        &mut ctx,
        &ChartArgs {
            table: Some("A".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            out: Some(out.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(chart.html.is_some());
    assert!(chart.out.is_none());
    assert!(!out.exists());
}

#[test]
fn invalid_chart_name_writes_nothing() {
    let (d, mut ctx) = project(false);
    let outside = d.path().join("victim.html");
    let r = ops::chart(
        &mut ctx,
        &ChartArgs {
            sql: Some("SELECT 1 AS x".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            save: Some("../victim".into()),
            out: Some(d.path().join("sub/../victim.html")),
            ..Default::default()
        },
    );
    assert!(r.is_err());
    assert!(!outside.exists());
}

#[test]
fn read_only_dashboard_validates_saved_spec_sql() {
    let (d, ctx) = project(false);
    let mut ctx = ctx;
    // a saved chart whose spec file was edited to contain a hostile source
    ops::chart(
        &mut ctx,
        &ChartArgs {
            table: Some("A".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            y: Some("x".into()),
            agg: Some("sum".into()),
            save: Some("c".into()),
            out: Some(d.path().join("c.html")),
            ..Default::default()
        },
    )
    .unwrap();
    let leak = d.path().join("leak3.csv");
    let f = d.path().join("charts/c.yaml");
    let y = std::fs::read_to_string(&f).unwrap();
    let y = y.replace(
        "table: A",
        &format!(
            "sql: \"SELECT 1 AS x; COPY (SELECT 1) TO '{}'\"",
            leak.display()
        ),
    );
    std::fs::write(&f, y).unwrap();
    let ro = Ctx::open(d.path(), &Default::default(), true).unwrap();
    let r = ops::dashboard(
        &ro,
        &ops::DashboardArgs {
            out: d.path().join("dash.html"),
            ..Default::default()
        },
    );
    assert!(r.is_err());
    assert!(!leak.exists());
}

fn sales_project() -> (tempfile::TempDir, Ctx) {
    let d = tempfile::tempdir().unwrap();
    ops::init(d.path(), Some("t")).unwrap();
    std::fs::write(
        d.path().join("sales.csv"),
        "Region,Money Amount\nN,100\nS,700\nE,250\n",
    )
    .unwrap();
    let mut ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("sales.csv").display().to_string(),
            name: Some("sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, ctx)
}

fn col_names(ctx: &Ctx, table: &str) -> Vec<String> {
    let r = ops::rows(
        ctx,
        &ops::RowsArgs {
            table: table.into(),
            limit: Some(5),
            ..Default::default()
        },
    )
    .unwrap();
    r.columns.iter().map(|c| c.name.clone()).collect()
}

#[test]
fn saved_calc_columns_show_on_base_table_and_never_chain() {
    let (_d, mut ctx) = sales_project();
    eval(
        &mut ctx,
        r#"=IF([@[Money Amount]]>500,"Big","Small")"#,
        Some("sales"),
        "excel",
        "Size",
    );
    assert_eq!(col_names(&ctx, "sales"), ["Region", "Money Amount", "Size"]);
    // second save, this time passing the calc view as the current table (as the UI used to)
    eval(
        &mut ctx,
        "=[@[Money Amount]]*(1-0.1)",
        Some("sales__calc"),
        "excel",
        "Net Amount",
    );
    assert_eq!(
        col_names(&ctx, "sales"),
        ["Region", "Money Amount", "Size", "Net Amount"]
    );
    assert!(ctx.engine.query("SELECT * FROM sales__calc__calc").is_err());
    assert!(ctx
        .project
        .formulas
        .iter()
        .all(|f| f.table.as_deref() == Some("sales")));
    let d = ops::describe(&ctx, "sales").unwrap();
    assert_eq!(d.info.columns.len(), 4);
}

#[test]
fn formula_error_hints() {
    let (_d, mut ctx) = sales_project();
    let mut err = |f: &str| {
        ops::eval(
            &mut ctx,
            &EvalArgs {
                formula: f.into(),
                table: Some("sales".into()),
                syntax: None,
                show_sql: false,
                save: None,
                limit: Some(3),
            },
        )
        .unwrap_err()
        .message
    };
    assert!(
        err("=SUMM([Money Amount])").contains("Did you mean SUM"),
        "fn"
    );
    assert!(
        err("=[Money Amout]+1").contains("Did you mean [Money Amount]"),
        "col"
    );
    assert!(err("=SUM(").contains("looks incomplete"), "eof");
    assert!(err("=SUM([Money Amount]);").contains("semicolon"), "semi");
}

#[test]
fn import_rejects_non_tabular_text() {
    let (d, mut ctx) = sales_project();
    let imp = |ctx: &mut Ctx, f: &str| {
        ops::import(
            ctx,
            &ImportArgs {
                path: d.path().join(f).display().to_string(),
                ..Default::default()
            },
        )
    };
    std::fs::write(
        d.path().join("notes.txt"),
        "Just some prose here\nmore prose\n",
    )
    .unwrap();
    let e = imp(&mut ctx, "notes.txt").unwrap_err();
    assert!(
        e.message.contains("does not look like a data table"),
        "{}",
        e.message
    );
    std::fs::write(d.path().join("bin.txt"), b"a,b\n\x00\x01\x02\n").unwrap();
    assert!(imp(&mut ctx, "bin.txt").is_err());
    std::fs::write(d.path().join("ok.txt"), "a,b\n1,2\n").unwrap();
    assert!(imp(&mut ctx, "ok.txt").is_ok());
}

/// A file from an older Windows program is refused in plain words, before it is copied. The
/// character that lies across two pieces of the reading buffer is not mistaken for such a file.
#[test]
fn import_says_when_a_csv_is_not_utf8() {
    let (d, mut ctx) = sales_project();
    let mut imp = |name: &str, bytes: &[u8]| {
        std::fs::write(d.path().join(name), bytes).unwrap();
        ops::import(
            &mut ctx,
            &ImportArgs {
                path: d.path().join(name).display().to_string(),
                ..Default::default()
            },
        )
    };
    let e = imp("old.csv", b"shop,price\nCaf\xe9,\xa33.50\n").unwrap_err();
    assert!(e.message.contains("CSV UTF-8"), "{}", e.message);
    assert!(!d.path().join("data/old.csv").exists());
    let e = imp("old.psv", b"id,amount\n1,\xa312\n").unwrap_err();
    assert!(e.message.contains("CSV UTF-8"), "{}", e.message);
    // printf 'id,amount\n1,10\n' | gzip -n
    let packed = include_bytes!("fixtures/amount.csv.gz");
    assert!(imp("amount.csv.gz", packed).is_ok());
    assert!(imp("cut.csv", b"shop\nCaf\xc3").is_err());
    let mut long = b"shop,n\n".to_vec();
    while long.len() < (1 << 20) - 1 {
        long.push(b'x');
    }
    long.extend("\u{e9},1\n".as_bytes());
    assert!(imp("long.csv", &long).is_ok());
}

/// SUM over amounts that came in as text is 0, as in Excel. Kalq names the column.
#[test]
fn number_functions_name_the_text_columns_they_skip() {
    let (d, mut ctx) = sales_project();
    std::fs::write(
        d.path().join("bank.csv"),
        "who,amount,n\nAda,\"$1,200\",1\nBob,\"$50\",2\n",
    )
    .unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("bank.csv").display().to_string(),
            name: Some("Bank".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let mut warnings = |formula: &str| {
        ops::eval(
            &mut ctx,
            &EvalArgs {
                formula: formula.into(),
                table: None,
                syntax: None,
                show_sql: false,
                save: None,
                limit: None,
            },
        )
        .unwrap()
        .warnings
    };
    for f in [
        "=SUM(Bank[amount])",
        "=1+MAX(Bank[amount])",
        "=SUM(Bank[amount])+COUNT(Bank[amount])",
        "=SUMIFS(Bank[amount],Bank[who],\"Ada\")",
        "=SUM(TRIM(Bank[amount]))",
        "=SUM(TRIM(Bank[n]))",
    ] {
        let w = warnings(f);
        assert!(w.len() == 1 && w[0].contains("column '"), "{f}: {w:?}");
    }
    for f in [
        "=SUM(Bank[n])",
        "=COUNTA(Bank[amount])",
        "=SUMIFS(Bank[n],Bank[who],\"Ada\")",
    ] {
        assert!(warnings(f).is_empty(), "{f}");
    }
}

#[test]
fn column_stats_work_for_saved_calculated_column() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "x*2", Some("A"), "sql", "dbl");
    let v = ops::analyze(
        &ctx,
        &ops::AnalyzeSpec::Describe {
            table: "A".into(),
            column: "dbl".into(),
        },
    )
    .unwrap();
    assert_eq!(v["count"], 2);
    assert_eq!(v["mean"], 3.0);
    // anova / corr path too
    let c = ops::analyze(
        &ctx,
        &ops::AnalyzeSpec::Corr {
            table: "A".into(),
            x: "x".into(),
            y: "dbl".into(),
            method: Default::default(),
        },
    )
    .unwrap();
    assert!((c["r"].as_f64().unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn column_formats_are_persisted_per_table_column_and_suggested_by_name() {
    use kalq_core::{ColumnFormat, FormatKind};
    let (d, mut ctx) = project(false);
    std::fs::write(
        d.path().join("m.csv"),
        "Money Amount,unit_price,Qty,name\n1.5,2,3,x\n",
    )
    .unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("m.csv").display().to_string(),
            name: Some("M".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let out = ops::formats(&ctx, "M").unwrap();
    assert!(out.formats.is_empty());
    assert_eq!(out.suggested["Money Amount"].kind, FormatKind::Currency);
    assert_eq!(out.suggested["unit_price"].kind, FormatKind::Currency);
    assert!(!out.suggested.contains_key("Qty"));
    assert!(!out.suggested.contains_key("name"));

    let fmt = ColumnFormat {
        kind: FormatKind::Percent,
        decimals: Some(1),
        thousands: false,
        currency: None,
    };
    ops::set_format(&mut ctx, "M", "Qty", Some(fmt.clone())).unwrap();
    // data is untouched
    let q = ctx.engine.query("SELECT Qty FROM M").unwrap();
    assert_eq!(q.rows[0][0], serde_json::json!(3));
    // persisted in project.yaml and visible after reopening
    let y = std::fs::read_to_string(d.path().join("project.yaml")).unwrap();
    assert!(y.contains("formats") && y.contains("percent"), "{y}");
    let ctx2 = Ctx::open(d.path(), &Default::default(), false).unwrap();
    assert_eq!(ops::formats(&ctx2, "M").unwrap().formats["Qty"], fmt);
    // clearing removes it
    let mut ctx2 = ctx2;
    ops::set_format(&mut ctx2, "M", "Qty", None).unwrap();
    assert!(ops::formats(&ctx2, "M").unwrap().formats.is_empty());
    // validation
    assert!(ops::set_format(&mut ctx2, "M", "nope", Some(fmt.clone())).is_err());
    assert!(ops::set_format(&mut ctx2, "Ghost", "Qty", Some(fmt)).is_err());
}

#[test]
fn set_format_on_read_only_project_is_rejected() {
    use kalq_core::{ColumnFormat, FormatKind};
    let (_d, mut ctx) = project(true);
    let fmt = ColumnFormat {
        kind: FormatKind::Number,
        decimals: Some(0),
        thousands: true,
        currency: None,
    };
    assert!(ops::set_format(&mut ctx, "A", "x", Some(fmt)).is_err());
}

#[test]
fn backlog_analysis_kinds() {
    let (_d, ctx) = project(false);
    let spec = serde_json::from_value(
        json!({"kind":"integrate","expr":"sin(x)","from":0.,"to":std::f64::consts::PI}),
    )
    .unwrap();
    let result = ops::analyze(&ctx, &spec).unwrap();
    assert!((result["value"].as_f64().unwrap() - 2.).abs() < 1e-10);
    let spec =
        serde_json::from_value(json!({"kind":"pca","table":"A","cols":["x"],"k":1})).unwrap();
    let result = ops::analyze(&ctx, &spec).unwrap();
    assert!((result["explained_variance"][0].as_f64().unwrap() - 0.5).abs() < 1e-10);
}

#[test]
fn pca_scores_persist_and_respect_read_only() {
    let (d, mut ctx) = project(false);
    let scores = json!({"scores":[[1.,2.],[3.,4.]]});
    ops::save_pca_scores(&mut ctx, "components", &scores).unwrap();
    assert_eq!(
        ctx.engine
            .query("SELECT count(*) FROM components")
            .unwrap()
            .rows[0][0],
        2
    );
    let mut ro = Ctx::open(d.path(), &Default::default(), true).unwrap();
    assert!(ops::save_pca_scores(&mut ro, "denied", &scores).is_err());
    assert!(ops::save_pca_scores(&mut ctx, "A", &scores).is_err());
}

#[test]
fn saved_chart_sql_is_validated_in_writable_mode() {
    let (d, mut ctx) = project(false);
    ops::chart(
        &mut ctx,
        &ChartArgs {
            table: Some("A".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            y: Some("x".into()),
            agg: Some("sum".into()),
            save: Some("c".into()),
            out: Some(d.path().join("c.html")),
            ..Default::default()
        },
    )
    .unwrap();
    let leak = d.path().join("leak-rw.csv");
    let f = d.path().join("charts/c.yaml");
    let y = std::fs::read_to_string(&f).unwrap().replace(
        "table: A",
        &format!(
            "sql: \"SELECT 1 AS x; COPY (SELECT 1) TO '{}'\"",
            leak.display()
        ),
    );
    std::fs::write(&f, y).unwrap();
    let r = ops::dashboard(
        &ctx,
        &ops::DashboardArgs {
            out: d.path().join("dash.html"),
            ..Default::default()
        },
    );
    assert!(r.is_err());
    assert!(!leak.exists());
}

#[test]
fn saved_charts_accept_duckdb_select_variants() {
    let (_d, mut ctx) = project(false);
    for (name, sql) in [
        (
            "pivot",
            "PIVOT (SELECT x, 'group' AS category FROM A) ON category IN ('group') USING count(*) GROUP BY x",
        ),
        ("unpivot", "UNPIVOT A ON x INTO NAME field VALUE x"),
        ("table", "tAbLe A"),
        ("set", "(SELECT x FROM A) UNION ALL (SELECT x FROM A)"),
    ] {
        ops::chart_option(
            &mut ctx,
            &ChartArgs {
                sql: Some(sql.into()),
                mark: Some("bar".into()),
                x: Some("x".into()),
                y: Some("x".into()),
                agg: Some("sum".into()),
                save: Some(name.into()),
                ..Default::default()
            },
        )
        .unwrap_or_else(|err| panic!("saving {name}: {err}"));
        let chart = ops::chart_saved_option(&ctx, name)
            .unwrap_or_else(|err| panic!("rendering {name}: {err}"));
        assert_eq!(chart.rows, 2, "{name}");
    }
}

#[test]
fn saved_sql_catalog_has_project_file_access_and_locked_configuration() {
    let (dir, _) = project(false);
    let cfg = kalq_engine::EngineConfig {
        persist: true,
        threads: Some(2),
        ..Default::default()
    };
    let ctx = Ctx::open(dir.path(), &cfg, false).unwrap();
    let sql = "SELECT current_setting('enable_external_access'), \
               current_setting('autoinstall_known_extensions'), \
               current_setting('autoload_known_extensions'), \
               current_setting('lock_configuration')";
    let settings = ctx.engine.query(sql).unwrap();
    assert_eq!(
        settings.rows,
        vec![vec![json!(false), json!(false), json!(false), json!(true)]]
    );
    assert_eq!(
        ctx.engine
            .query("SELECT current_setting('threads')")
            .unwrap()
            .rows,
        vec![vec![json!(2)]]
    );
    assert!(ctx.engine.exec("SET threads=1").is_err());
    assert_eq!(ctx.engine.query("TABLE A").unwrap().row_count(), 2);
    let conn = ctx.engine.read_conn().unwrap();
    let locked: bool = conn
        .query_row("SELECT current_setting('lock_configuration')", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(locked);
    assert!(!dir.path().join(".cache/engine.duckdb").exists());
}

#[test]
fn saved_sql_formula_rejects_configuration_introspection() {
    let (_d, mut ctx) = project(false);
    let result = ops::eval(
        &mut ctx,
        &EvalArgs {
            formula: "x + current_setting('threads')".into(),
            table: Some("A".into()),
            syntax: Some("sql".into()),
            show_sql: false,
            save: Some("Computed".into()),
            limit: Some(5),
        },
    );
    let err = result.expect_err("configuration introspection must be refused");
    assert_eq!(err.code, "read_only", "{err}");
    assert!(err.message.contains("current_setting"), "{err}");
    assert!(ctx.project.formulas.is_empty());
}

#[test]
fn saved_view_exports_to_a_user_selected_path() {
    let (_d, mut ctx) = project(false);
    let destination = tempfile::tempdir().unwrap();
    ops::view_save(
        &mut ctx,
        &ops::ViewArgs {
            name: "Saved".into(),
            sql: "SELECT x + 1 AS y FROM A ORDER BY x".into(),
        },
    )
    .unwrap();
    let out = destination.path().join("saved.csv");
    let result = ops::export(
        &ctx,
        &ops::ExportArgs {
            table: Some("Saved".into()),
            out: out.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.rows, 2);
    assert_eq!(
        std::fs::read_to_string(out)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["y", "2", "3"]
    );
}

#[test]
fn saved_view_reads_quoted_catalog_names_and_nested_queries() {
    let (_d, mut ctx) = project(false);
    ctx.engine
        .exec("CREATE SCHEMA sample; CREATE TABLE sample.\"Weekly\"\"Sales\" AS SELECT 1 AS x")
        .unwrap();
    let view = ops::view_save(
        &mut ctx,
        &ops::ViewArgs {
            name: "Saved".into(),
            sql: "WiTh s AS (SELECT * FROM sample.\"Weekly\"\"Sales\") \
                  SELECT x FROM (SELECT x FROM s) WHERE EXISTS (SELECT 1 FROM s)"
                .into(),
        },
    )
    .unwrap();
    assert_eq!(view.row_count, 1);
}

#[test]
fn saved_cleanse_preview_accepts_table_statements() {
    let (_d, ctx) = project(false);
    let query = json!({"source": "A", "steps": [{"op": "sql", "sql": "TABLE input"}]});
    let result = ops::cleanse::query_preview(&ctx, &query, None, 10, false).unwrap();
    assert_eq!(result["error"], serde_json::Value::Null);
    assert_eq!(result["rows"], json!([[1], [2]]));
}

#[test]
fn view_definitions_from_the_project_file_are_validated_on_open() {
    let (d, mut ctx) = project(false);
    ops::view_save(
        &mut ctx,
        &ops::ViewArgs {
            name: "v".into(),
            sql: "SELECT 1 AS x".into(),
        },
    )
    .unwrap();
    drop(ctx);
    let leak = d.path().join("leak-view.csv");
    let f = d.path().join(kalq_core::PROJECT_FILE);
    let y = std::fs::read_to_string(&f).unwrap();
    assert!(y.contains("SELECT 1 AS x"), "{y}");
    let y = y.replace(
        "SELECT 1 AS x",
        // Forward slashes: a backslash starts an escape inside double quotes in YAML.
        &format!(
            "\"SELECT 1 AS x; COPY (SELECT 1) TO '{}'\"",
            leak.display().to_string().replace('\\', "/")
        ),
    );
    std::fs::write(&f, y).unwrap();
    let ctx = ops::Ctx::open(d.path(), &Default::default(), false).unwrap();
    assert!(!leak.exists());
    assert!(ctx.warnings.iter().any(|w| w.contains("view 'v'")));
}

#[test]
fn saved_division_keeps_error_companion() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Unit Price");
    let r = ctx
        .engine
        .query("SELECT \"Unit Price\", \"Unit Price$err\" FROM A__calc ORDER BY x")
        .unwrap();
    assert!(r.rows[0][0].is_null());
    assert_eq!(r.rows[0][1], json!(2));
    assert_eq!(r.rows[1][0], json!(2.0));
    assert!(r.rows[1][1].is_null());
}

#[test]
fn saved_errors_survive_csv_and_excel_export() {
    let (d, mut ctx) = project(false);
    std::fs::write(
        d.path().join("divzero.csv"),
        "Amount,Units\n12,3\n12,0\n12,\n",
    )
    .unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("divzero.csv").display().to_string(),
            name: Some("divzero".into()),
            ..Default::default()
        },
    )
    .unwrap();
    eval(
        &mut ctx,
        "=[@Amount]/[@Units]",
        Some("divzero"),
        "excel",
        "Price",
    );
    let r = ctx
        .engine
        .query("SELECT count(*) FROM divzero__calc WHERE \"Price$err\"=2")
        .unwrap();
    assert_eq!(r.rows[0][0], json!(2));
    for ext in ["csv", "xlsx"] {
        let path = d.path().join(format!("errors.{ext}"));
        let out = ops::export(
            &ctx,
            &ops::ExportArgs {
                table: Some("divzero__calc".into()),
                sql: None,
                out: path.clone(),
            },
        )
        .unwrap();
        assert_eq!(out.rows, 3);
        assert!(path.metadata().unwrap().len() > 0);
        let name = format!("round_{ext}");
        ops::import(
            &mut ctx,
            &ImportArgs {
                path: path.display().to_string(),
                name: Some(name.clone()),
                ..Default::default()
            },
        )
        .unwrap();
        let check = ctx
            .engine
            .query(&format!(
                "SELECT count(*) FROM {name} WHERE \"Price$err\"=2"
            ))
            .unwrap();
        assert_eq!(check.rows[0][0], json!(2));
        if ext == "csv" {
            assert!(std::fs::read_to_string(&path)
                .unwrap()
                .contains("Price$err"));
        }
    }
}

#[test]
fn chained_saved_columns_propagate_error() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    eval(&mut ctx, "=[@Price]*2", Some("A"), "excel", "Double Price");
    let r = ctx
        .engine
        .query("SELECT \"Double Price$err\" FROM A__calc ORDER BY x")
        .unwrap();
    assert_eq!(r.rows[0][0], json!(2));
}

#[test]
fn saved_formula_without_errors_has_no_warning() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/2", Some("A"), "excel", "Price");
    assert!(ctx
        .calc_error_warnings("SELECT SUM(Price) FROM A__calc")
        .is_empty());
    assert!(ctx.warnings.is_empty());
}

#[test]
fn saved_error_query_renders_literal_and_sum_ignores_failed_rows() {
    let (d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let result = ops::query(
        &ctx,
        &QueryArgs {
            sql: "SELECT * FROM A__calc ORDER BY x".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(result.result.unwrap().rows[0].contains(&json!("#DIV/0!")));
    assert_eq!(
        ctx.calc_error_warnings("SELECT SUM(Price) FROM A__calc")
            .len(),
        1
    );
    assert_eq!(
        ctx.engine
            .query("SELECT SUM(Price) FROM A__calc")
            .unwrap()
            .rows[0][0],
        json!(2.0)
    );
    eval(&mut ctx, "=[@Price]*2", Some("A"), "excel", "Double Price");
    drop(ctx);
    let ctx = Ctx::open(d.path(), &Default::default(), false).unwrap();
    assert_eq!(
        ctx.engine
            .query("SELECT \"Double Price$err\" FROM A__calc ORDER BY x")
            .unwrap()
            .rows[0][0],
        json!(2)
    );
}

#[test]
fn indirect_saved_formula_warnings_match_whole_names() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    ctx.project.views.push(kalq_core::ViewDef {
        name: "Inner View".into(),
        sql: "SELECT Price FROM A__calc".into(),
    });
    ctx.project.views.push(kalq_core::ViewDef {
        name: "Outer View".into(),
        sql: "SELECT * FROM \"Inner View\"".into(),
    });
    assert_eq!(
        ctx.calc_error_warnings("SELECT * FROM \"oUtEr ViEw\"")
            .len(),
        1
    );
    assert!(ctx
        .calc_error_warnings("SELECT * FROM A__calc_extra")
        .is_empty());
}

#[test]
fn shared_query_reports_two_saved_columns_without_companions() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    eval(&mut ctx, "=[@Price]*2", Some("A"), "excel", "Double Price");
    let args = QueryArgs {
        sql: "SELECT Price FROM A__calc".into(),
        ..Default::default()
    };
    assert_eq!(
        ops::query(&ctx, &args)
            .unwrap()
            .result
            .unwrap()
            .warnings
            .len(),
        2
    );
    assert_eq!(
        ops::query_checked(&ctx, &args)
            .unwrap()
            .result
            .unwrap()
            .warnings
            .len(),
        2
    );
}

#[test]
fn saved_chart_and_html_carry_formula_warnings() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let result = ops::chart_option(
        &mut ctx,
        &ChartArgs {
            sql: Some("SELECT x, Price FROM A__calc".into()),
            mark: Some("bar".into()),
            x: Some("x".into()),
            y: Some("Price".into()),
            save: Some("errors".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.warnings.len(), 1);
    assert_eq!(
        ops::chart_saved_option(&ctx, "errors")
            .unwrap()
            .warnings
            .len(),
        1
    );
    let html = ops::chart_saved_html(&ctx, "errors").unwrap();
    assert!(html.contains("role=\"status\""));
    assert!(html.contains("A.Price: 1 row has an error"));
}

#[test]
fn scalar_formula_over_failed_rows_warns() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let total = ops::eval(
        &mut ctx,
        &EvalArgs {
            formula: "=SUM(A__calc[Price])".into(),
            table: None,
            syntax: None,
            show_sql: false,
            save: None,
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(
        total.warnings,
        vec!["A.Price: 1 row has an error and is left out of totals"]
    );
}

#[test]
fn dashboard_tiles_and_offline_page_carry_warnings() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let dash: kalq_core::Dashboard = serde_json::from_value(json!({
        "name": "d", "pages": [{"id": "main", "tiles": [
            {"id": "total", "kind": "kpi", "sql": "SELECT SUM(Price) v FROM A__calc"},
            {"id": "rows", "kind": "table", "sql": "SELECT * FROM A__calc"},
            {"id": "clean", "kind": "table", "sql": "SELECT x FROM A"}
        ]}]
    }))
    .unwrap();
    let want = json!(["A.Price: 1 row has an error and is left out of totals"]);
    let out = ops::dashboards::render(
        &ctx,
        "d",
        &ops::dashboards::RenderRequest {
            dashboard: Some(dash.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(out["tiles"][0]["warnings"], want, "{out}");
    assert_eq!(out["tiles"][1]["warnings"], want);
    assert!(out["tiles"][2].get("warnings").is_none());
    // The offline page carries the same text, with no Studio behind it.
    ops::dashboards::put(&ctx, "d", &dash).unwrap();
    let page = ops::dashboards::export(&ctx, "d").unwrap();
    assert!(page.contains("A.Price: 1 row has an error and is left out of totals"));
}

#[test]
fn each_calculated_view_is_counted_once_per_request() {
    let (_d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let counts = ops::eval::ErrorCounts::default();
    let sql = "SELECT SUM(Price) FROM A__calc";
    assert_eq!(ctx.calc_error_warnings_with(sql, &counts).len(), 1);
    // A second source in the same request gets the stored answer, not a new scan.
    *counts.borrow_mut().get_mut("A__calc").unwrap() = vec!["stored".into()];
    assert_eq!(
        ctx.calc_error_warnings_with("SELECT * FROM A__calc", &counts),
        vec!["stored"]
    );
}

#[test]
fn exports_report_failed_rows() {
    let (d, mut ctx) = project(false);
    eval(&mut ctx, "=[@x]/([@x]-1)", Some("A"), "excel", "Price");
    let r = ops::query(
        &ctx,
        &QueryArgs {
            sql: "SELECT SUM(Price) v FROM A__calc".into(),
            limit: None,
            out: Some(d.path().join("total.csv")),
        },
    )
    .unwrap();
    assert_eq!(
        r.exported.unwrap().warnings,
        vec!["A.Price: 1 row has an error and is left out of totals"]
    );
}

/// The latest and earliest point in time, over a column with times.
#[test]
fn max_and_min_of_a_column_with_times() {
    let (d, mut ctx) = sales_project();
    std::fs::write(
        d.path().join("log.csv"),
        "at\n2026-07-01 08:30:00\n2026-12-25 14:00:00\n",
    )
    .unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: d.path().join("log.csv").display().to_string(),
            name: Some("Log".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let mut value = |formula: &str| {
        ops::eval(
            &mut ctx,
            &EvalArgs {
                formula: formula.into(),
                table: None,
                syntax: None,
                show_sql: false,
                save: None,
                limit: None,
            },
        )
        .unwrap()
        .value
        .unwrap()
        .to_string()
    };
    assert!(value("=MAX(Log[at])").contains("2026-12-25"));
    assert!(value("=MIN(Log[at])").contains("08:30"));
    assert_eq!(value("=COUNT(Log[at])").trim_end_matches(".0"), "2");
    assert!(value("=MAX(Log[at])-MIN(Log[at])").starts_with("177.229"));
}

fn import_text(d: &Path, ctx: &mut Ctx, name: &str, text: &str) -> String {
    let path = d.join(format!("{name}.csv"));
    std::fs::write(&path, text).unwrap();
    let r = ops::import(
        ctx,
        &ImportArgs {
            path: path.display().to_string(),
            name: Some(name.into()),
            ..Default::default()
        },
    )
    .unwrap();
    serde_json::to_string(&r).unwrap()
}

fn found(ctx: &Ctx, table: &str, column: &str, op: &str, value: &str) -> u64 {
    ops::rows(
        ctx,
        &ops::RowsArgs {
            table: table.into(),
            offset: 0,
            limit: None,
            sort_col: None,
            sort_dir: None,
            filters: vec![ops::RowFilter {
                column: column.into(),
                op: op.into(),
                value: Some(value.into()),
            }],
        },
    )
    .unwrap()
    .filtered_rows
}

/// Long numbers (parcels, invoices, meters) keep every digit, stay numbers, and are compared
/// digit for digit by the filters.
#[test]
fn long_numbers_keep_every_digit() {
    let (d, mut ctx) = sales_project();
    import_text(
        d.path(),
        &mut ctx,
        "Long",
        "parcel,meter\n9,9007199254740992\n10000000000000000000,9007199254740993\n10000000000000000001,5\n",
    );
    let check = |ctx: &Ctx| {
        let r = ctx
            .engine
            .query("SELECT MAX(parcel), COUNT(DISTINCT parcel), MAX(parcel) + 9223372036854775807 FROM Long")
            .unwrap();
        assert_eq!(
            r.rows[0],
            vec![
                json!(10000000000000000001_u64),
                json!(3),
                json!("19223372036854775808")
            ]
        );
        for (op, n) in [("eq", 1), ("neq", 2), ("gt", 0), ("lte", 3)] {
            assert_eq!(
                found(ctx, "Long", "meter", op, "9007199254740993"),
                n,
                "{op}"
            );
        }
        assert_eq!(
            found(ctx, "Long", "parcel", "eq", "10000000000000000001"),
            1
        );
        assert_eq!(
            found(ctx, "Long", "parcel", "gt", "10000000000000000000"),
            1
        );
        assert_eq!(found(ctx, "Long", "parcel", "gt", "8"), 3);
    };
    check(&ctx);
    drop(ctx);
    check(&Ctx::open(d.path(), &Default::default(), false).unwrap());
}

/// The exact comparison leaves decimal numbers, very large values and texts as they were.
#[test]
fn exact_filters_leave_other_cells_alone() {
    let (d, mut ctx) = sales_project();
    import_text(d.path(), &mut ctx, "One", "v\n1000000000000001.0\n");
    assert_eq!(found(&ctx, "One", "v", "eq", "1000000000000001"), 1);
    assert_eq!(found(&ctx, "One", "v", "neq", "1000000000000001"), 0);
    assert_eq!(found(&ctx, "One", "v", "gt", "1000000000000001"), 0);
    import_text(d.path(), &mut ctx, "Big", "v\n1e40\n1.0000001\n");
    assert_eq!(found(&ctx, "Big", "v", "gt", "1234567890123456"), 1);
    assert_eq!(found(&ctx, "Big", "v", "gt", "0000000000000001"), 2);
    import_text(d.path(), &mut ctx, "Mixed", "v\nx\n9007199254740993\n");
    assert_eq!(found(&ctx, "Mixed", "v", "neq", "9007199254740993"), 1);
    let nines = "9".repeat(32);
    let next = format!("1{}", "0".repeat(32));
    import_text(
        d.path(),
        &mut ctx,
        "Text",
        &format!("v\nx\n{nines}\n{next}\n"),
    );
    assert_eq!(found(&ctx, "Text", "v", "eq", &nines), 1);
    ctx.engine
        .exec("CREATE OR REPLACE VIEW Scaled AS SELECT unnest([9007199254740992, 9007199254740993])::DECIMAL(38,1) AS v")
        .unwrap();
    ctx.engine
        .exec("CREATE OR REPLACE VIEW Single AS SELECT 9007199254740992::FLOAT AS v")
        .unwrap();
    assert_eq!(found(&ctx, "Single", "v", "eq", "9007199254740992"), 1);
    assert_eq!(found(&ctx, "Single", "v", "eq", "9007199000000000"), 0);
    assert_eq!(found(&ctx, "Single", "v", "eq", "9007199254740993"), 0);
    assert_eq!(found(&ctx, "Single", "v", "lt", "9007199254740993"), 1);
    ctx.engine
        .exec("CREATE OR REPLACE VIEW Large AS SELECT 1152921504606846976::DOUBLE AS v")
        .unwrap();
    assert_eq!(found(&ctx, "Large", "v", "eq", "1152921504606846976"), 1);
    assert_eq!(found(&ctx, "Large", "v", "eq", "1152921504606846977"), 0);
    assert_eq!(found(&ctx, "Large", "v", "lt", "1152921504606846977"), 1);
    assert_eq!(found(&ctx, "Scaled", "v", "eq", "9007199254740993"), 1);
    assert_eq!(found(&ctx, "Scaled", "v", "gt", "9007199254740992"), 1);
}

/// Studio's criteria box compares the same way.
#[test]
fn criteria_compare_long_numbers_exactly() {
    let (d, mut ctx) = sales_project();
    import_text(
        d.path(),
        &mut ctx,
        "Ids",
        "v\n9007199254740992\n9007199254740993\n5\n",
    );
    let n = |text: &str| {
        let w = ops::formulas::criteria_sql("v", text);
        ctx.engine
            .query(&format!("SELECT COUNT(*) FROM Ids WHERE {w}"))
            .unwrap()
            .rows[0][0]
            .clone()
    };
    assert_eq!(n("=9007199254740993"), json!(1));
    assert_eq!(n("9007199254740993"), json!(1));
    assert_eq!(n("<>9007199254740993"), json!(2));
    assert_eq!(n(">9007199254740992"), json!(1));
    assert_eq!(n("9007199254740993..9007199254740999"), json!(1));
    assert_eq!(n("9007199254740993.0"), json!(1));
    assert_eq!(n("<6"), json!(1));
}

/// Where a long number does have to be rounded, the import says so and names the column.
#[test]
fn rounded_long_numbers_are_reported() {
    let (d, mut ctx) = sales_project();
    let said = import_text(
        d.path(),
        &mut ctx,
        "Mix",
        "id,x,y\n9007199254740993,1.5,9007199254740993.0\n0.5,2.5,1\n",
    );
    assert!(said.contains("column 'y'"), "{said}");
    assert!(
        said.contains("column 'id'") && said.contains("rounded"),
        "{said}"
    );
    let path = d.path().join("j.json");
    std::fs::write(&path, r#"[{"id":10000000000000000001},{"id":0.5}]"#).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: path.display().to_string(),
            name: Some("J".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        ctx.warnings
            .iter()
            .any(|w| w.contains("'J', column 'id'") && w.contains("quotes")),
        "{:?}",
        ctx.warnings
    );
    let quiet = import_text(
        d.path(),
        &mut ctx,
        "Fine",
        "x\n1e20\n9007199254740992\n0.5\n",
    );
    assert!(!quiet.contains("rounded"), "{quiet}");
}
