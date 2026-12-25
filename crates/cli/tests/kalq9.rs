//! Every saved-SQL path runs on the same project-scoped catalog. Synthetic data only.
use kalq_cli::ops::{self, ChartArgs, EvalArgs, ImportArgs};
use kalq_cli::Ctx;
use kalq_engine::{quote_lit, EngineConfig};
use serde_json::json;
use std::path::{Path, PathBuf};

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Fixture {
    fn outside(&self) -> PathBuf {
        self.dir.path().join("outside")
    }
}

/// A project at `<tmp>/proj` with table `A(x)` copied into `data/`, a CSV in the project root,
/// and an `outside/` sibling folder holding a CSV and a DuckDB file.
fn fixture() -> (Fixture, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(root.join("a.csv"), "x\n1\n2\n").unwrap();
    std::fs::write(root.join("root-secret.csv"), "s\nroot\n").unwrap();
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.csv"), "s\noutside\n").unwrap();
    let e = kalq_engine::Engine::open_memory().unwrap();
    e.exec(&format!(
        "ATTACH {} AS o; CREATE TABLE o.t AS SELECT 'outside' AS s; DETACH o",
        quote_lit(outside.join("other.duckdb").to_str().unwrap())
    ))
    .unwrap();
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: root.join("a.csv").display().to_string(),
            name: Some("A".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (Fixture { dir, root }, ctx)
}

fn lit(p: &Path) -> String {
    quote_lit(p.to_str().unwrap())
}

fn code(r: Result<impl std::fmt::Debug, kalq_cli::OpError>) -> String {
    match r {
        Ok(v) => panic!("expected an error, got {v:?}"),
        Err(e) => e.code,
    }
}

fn save_view(ctx: &mut Ctx, name: &str, sql: &str) -> Result<ops::ViewOut, kalq_cli::OpError> {
    ops::view_save(
        ctx,
        &ops::ViewArgs {
            name: name.into(),
            sql: sql.into(),
        },
    )
}

fn save_chart(ctx: &mut Ctx, name: &str, sql: &str) -> Result<(), kalq_cli::OpError> {
    ops::chart_option(
        ctx,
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
    .map(|_| ())
}

fn render_dashboard(ctx: &Ctx, sql: &str) -> serde_json::Value {
    let mut d =
        kalq_core::Dashboard::from_yaml("name: d\npages:\n- id: main\n  tiles: []\n").unwrap();
    d.pages[0].tiles.push(kalq_core::DashboardTile {
        id: "t".into(),
        kind: "table".into(),
        sql: Some(sql.into()),
        ..Default::default()
    });
    ops::dashboards::put(ctx, "d", &d).unwrap();
    ops::dashboards::render(ctx, "d", &Default::default()).unwrap()
}

fn save_formula(ctx: &mut Ctx, formula: &str) -> Result<(), kalq_cli::OpError> {
    ops::eval(
        ctx,
        &EvalArgs {
            formula: formula.into(),
            table: Some("A".into()),
            syntax: Some("sql".into()),
            show_sql: false,
            save: Some("F".into()),
            limit: Some(5),
        },
    )
    .map(|_| ())
}

// ------------------------------------------------------------ item 3: narrowed file access

/// The project catalog reads `data/` but not other files in the project root.
#[test]
fn project_catalog_cannot_read_project_root_files() {
    let (f, ctx) = fixture();
    let data_read = format!(
        "SELECT * FROM read_csv({})",
        lit(&f.root.join("data/a.csv"))
    );
    assert_eq!(ctx.engine.query(&data_read).unwrap().row_count(), 2);
    for sql in [
        format!(
            "SELECT * FROM read_csv({})",
            lit(&f.root.join("root-secret.csv"))
        ),
        format!(
            "SELECT * FROM read_text({})",
            lit(&f.root.join("project.yaml"))
        ),
        format!(
            "SELECT * FROM read_csv({})",
            lit(&f.root.join("data/../root-secret.csv"))
        ),
    ] {
        assert!(ctx.engine.query(&sql).is_err(), "{sql}");
    }
}

/// Own-read-shaped saved SQL naming a file outside `data/` or calling `current_setting` is
/// refused with `read_only` for views, charts and dashboards.
#[test]
fn own_read_shaped_queries_outside_data_are_refused() {
    let (f, mut ctx) = fixture();
    let root_csv = f.root.join("root-secret.csv");
    let shaped = |p: &Path| format!("SELECT * FROM read_csv_auto({}, header=true)", lit(p));
    let cases = [
        shaped(&root_csv),
        shaped(&f.root.join("data/../root-secret.csv")),
        shaped(&f.outside().join("secret.csv")),
        format!(
            "SELECT * FROM read_csv_auto({}, header=true) WHERE current_setting('threads') > 0",
            lit(&f.root.join("data/a.csv"))
        ),
        format!(
            "SELECT current_setting('temp_directory') AS x FROM read_csv_auto({}, header=true)",
            lit(&f.root.join("data/a.csv"))
        ),
    ];
    for (i, sql) in cases.iter().enumerate() {
        assert_eq!(
            code(save_view(&mut ctx, &format!("v{i}"), sql)),
            "read_only",
            "{sql}"
        );
        assert_eq!(
            code(save_chart(&mut ctx, &format!("c{i}"), sql)),
            "read_only",
            "{sql}"
        );
        let r = render_dashboard(&ctx, sql);
        assert!(r["tiles"][0]["error"].is_string(), "{sql}: {r}");
    }
    // The exact own-read form on a pasted file inside data/ still works.
    let ok = save_view(&mut ctx, "own", &shaped(&f.root.join("data/a.csv"))).unwrap();
    assert_eq!(ok.row_count, 2);
}

// ------------------------------------------------------------ item 5: export validates

/// `ops::export` validates its SQL itself, so no caller can skip it.
#[test]
fn export_validates_sql_itself() {
    let (f, ctx) = fixture();
    let out = f.root.join("out.csv");
    for sql in [
        "SELECT current_setting('temp_directory') AS t".to_string(),
        format!(
            "SELECT * FROM read_csv({})",
            lit(&f.root.join("data/a.csv"))
        ),
        "SELECT 1 AS x; COPY (SELECT 1) TO 'x.csv'".to_string(),
    ] {
        let r = ops::export(
            &ctx,
            &ops::ExportArgs {
                table: None,
                sql: Some(sql.clone()),
                out: out.clone(),
            },
        );
        assert_eq!(code(r), "read_only", "{sql}");
    }
    assert!(!out.exists());
    let ok = ops::export(
        &ctx,
        &ops::ExportArgs {
            table: None,
            sql: Some("SELECT x FROM A".into()),
            out: out.clone(),
        },
    )
    .unwrap();
    assert_eq!(ok.rows, 2);
}

// ------------------------------------------------------------ item 4: timezone

/// A project time zone that is not a plain IANA-style name is refused with `invalid`.
#[test]
fn project_timezone_is_validated_strictly() {
    let (f, ctx) = fixture();
    drop(ctx);
    let file = f.root.join(kalq_core::PROJECT_FILE);
    let original = std::fs::read_to_string(&file).unwrap();
    for tz in [
        "../../etc/localtime",
        "UTC' ; SET threads=1; --",
        "Mars/Olympus_Mons",
        "",
    ] {
        let mut p = kalq_core::Project::load(&f.root).unwrap();
        p.timezone = Some(tz.into());
        p.save().unwrap();
        let r = Ctx::open(&f.root, &EngineConfig::default(), false);
        assert_eq!(code(r.map(|_| ())), "invalid", "{tz:?}");
    }
    std::fs::write(&file, original).unwrap();
    let mut p = kalq_core::Project::load(&f.root).unwrap();
    p.timezone = Some("Asia/Tokyo".into());
    p.save().unwrap();
    let ctx = Ctx::open(&f.root, &EngineConfig::default(), false).unwrap();
    assert_eq!(
        ctx.engine
            .query("SELECT current_setting('TimeZone')")
            .unwrap()
            .rows,
        vec![vec![json!("Asia/Tokyo")]]
    );
}

// ------------------------------------------------------------ coverage

/// Table names with doubled quotes work end to end on the saved-SQL path.
#[test]
fn quoted_table_names_work_on_the_saved_sql_path() {
    let (f, mut ctx) = fixture();
    std::fs::write(f.root.join("q.csv"), "x\n5\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: f.root.join("q.csv").display().to_string(),
            name: Some("We\"ird".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let sql = "SELECT x FROM \"We\"\"ird\"";
    assert_eq!(save_view(&mut ctx, "QV", sql).unwrap().row_count, 1);
    save_chart(&mut ctx, "QC", sql).unwrap();
    assert_eq!(ops::chart_saved_option(&ctx, "QC").unwrap().rows, 1);
    let r = render_dashboard(&ctx, sql);
    assert!(r["tiles"][0]["error"].is_null(), "{r}");
    // An escaped quote cannot close the identifier early.
    let escaped = "SELECT x FROM \"We\"\"ird\"\" FROM read_text('/etc/hostname') --\"";
    assert!(save_view(&mut ctx, "QE", escaped).is_err());
    drop(ctx);
    let ctx = Ctx::open(&f.root, &EngineConfig::default(), false).unwrap();
    assert!(ctx.warnings.is_empty(), "{:?}", ctx.warnings);
    assert_eq!(ctx.engine.query("TABLE QV").unwrap().row_count(), 1);
}

/// ATTACH of a database outside the project is refused for views, charts, formulas and
/// dashboards, and directly on the project catalog.
#[test]
fn attach_outside_the_project_is_refused_everywhere() {
    let (f, mut ctx) = fixture();
    let db = f.outside().join("other.duckdb");
    let attach = format!("ATTACH {} AS o", lit(&db));
    assert!(ctx.engine.exec(&attach).is_err());
    assert!(ctx
        .engine
        .exec(&format!("ATTACH {} AS o (READ_ONLY)", lit(&db)))
        .is_err());
    for sql in [
        attach.clone(),
        format!("SELECT 1 AS x; {attach}"),
        format!("SELECT * FROM {}", lit(&db)),
        "SELECT * FROM o.t".to_string(),
    ] {
        assert!(save_view(&mut ctx, "AV", &sql).is_err(), "{sql}");
        assert!(save_chart(&mut ctx, "AC", &sql).is_err(), "{sql}");
        let r = render_dashboard(&ctx, &sql);
        assert!(r["tiles"][0]["error"].is_string(), "{sql}: {r}");
    }
    for formula in [
        format!("x; {attach}"),
        format!("(SELECT count(*) FROM {})", lit(&db)),
    ] {
        assert!(save_formula(&mut ctx, &formula).is_err(), "{formula}");
    }
    assert!(ctx.project.formulas.is_empty());
    assert!(ctx
        .engine
        .query("SELECT database_name FROM duckdb_databases() WHERE database_name = 'o'")
        .unwrap()
        .rows
        .is_empty());
}

/// Configuration and extension statements and COPY to an outside path fail on the project
/// catalog.
#[test]
fn locked_catalog_refuses_reset_pragma_install_load_and_outside_copy() {
    let (f, ctx) = fixture();
    let leak = f.outside().join("leak.csv");
    for sql in [
        "RESET enable_external_access".to_string(),
        "RESET allowed_directories".to_string(),
        "RESET lock_configuration".to_string(),
        "PRAGMA enable_profiling".to_string(),
        "PRAGMA threads=1".to_string(),
        "PRAGMA memory_limit='1GB'".to_string(),
        "INSTALL httpfs".to_string(),
        "LOAD httpfs".to_string(),
        "LOAD excel".to_string(),
        "FORCE INSTALL sqlite".to_string(),
        format!("COPY (SELECT 1) TO {}", lit(&leak)),
        format!("COPY A TO {}", lit(&leak)),
    ] {
        assert!(ctx.engine.exec(&sql).is_err(), "{sql}");
    }
    assert!(!leak.exists());
    let settings = ctx
        .engine
        .query(
            "SELECT current_setting('enable_external_access'), \
             current_setting('lock_configuration')",
        )
        .unwrap();
    assert_eq!(settings.rows, vec![vec![json!(false), json!(true)]]);
}

/// A symlinked `.cache`, or a spill folder outside the project, is refused on open.
#[cfg(unix)]
#[test]
fn symlinked_cache_or_outside_temp_is_refused() {
    let (f, ctx) = fixture();
    drop(ctx);
    let cfg = EngineConfig {
        temp_directory: Some(f.outside().join("spill")),
        ..Default::default()
    };
    assert!(Ctx::open(&f.root, &cfg, false).is_err());
    let cfg = EngineConfig {
        temp_directory: Some(PathBuf::from("data/../../outside/spill")),
        ..Default::default()
    };
    assert!(Ctx::open(&f.root, &cfg, false).is_err());
    let cache = f.root.join(".cache");
    if cache.exists() {
        std::fs::rename(&cache, f.dir.path().join("old-cache")).unwrap();
    }
    std::os::unix::fs::symlink(f.outside(), &cache).unwrap();
    assert!(Ctx::open(&f.root, &EngineConfig::default(), false).is_err());
}

/// `data/` itself linked to a folder outside the project: nothing in it becomes readable through
/// the project catalog, saved views, charts or dashboards.
#[cfg(unix)]
#[test]
fn symlinked_data_folder_is_not_readable() {
    let (f, ctx) = fixture();
    drop(ctx);
    let data = f.root.join("data");
    std::fs::rename(&data, f.dir.path().join("old-data")).unwrap();
    std::os::unix::fs::symlink(f.outside(), &data).unwrap();
    let mut ctx = Ctx::open(&f.root, &EngineConfig::default(), false).unwrap();
    assert!(ctx.engine.query("TABLE A").is_err());
    let secret = data.join("secret.csv");
    assert!(ctx
        .engine
        .query(&format!("SELECT * FROM read_csv({})", lit(&secret)))
        .is_err());
    let own = format!("SELECT * FROM read_csv_auto({}, header=true)", lit(&secret));
    assert!(save_view(&mut ctx, "SV", &own).is_err());
    assert!(save_chart(&mut ctx, "SC", &own).is_err());
    let r = render_dashboard(&ctx, &own);
    assert!(r["tiles"][0]["error"].is_string(), "{r}");
    let db = data.join("other.duckdb");
    assert!(ctx
        .engine
        .exec(&format!("ATTACH {} AS o (READ_ONLY)", lit(&db)))
        .is_err());
}

// ------------------------------------------------------------ item 1: import inspection

/// A user-chosen DuckDB file whose stored view reads a file outside its folder.
#[cfg(feature = "db-connect")]
fn database_with_leaky_view(dir: &Path) -> PathBuf {
    let src = dir.join("src");
    let other = dir.join("elsewhere");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("secret.csv"), "s\nelsewhere\n").unwrap();
    let db = src.join("chosen.duckdb");
    let e = kalq_engine::Engine::open_memory().unwrap();
    e.exec(&format!(
        "ATTACH {} AS c; CREATE TABLE c.t AS SELECT 7 AS v; \
         CREATE VIEW c.leak AS SELECT * FROM read_csv({}); DETACH c",
        lit(&db),
        lit(&other.join("secret.csv"))
    ))
    .unwrap();
    db
}

/// Import inspection runs on a restricted engine: the chosen file is readable, its stored
/// view's outside file is not, and nothing can be loaded or reconfigured.
#[test]
#[cfg(feature = "db-connect")]
fn import_inspection_engine_reads_only_the_chosen_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = database_with_leaky_view(dir.path());
    let e = kalq_engine::Engine::open_inspection(&[db.as_path()], &[]).unwrap();
    assert_eq!(
        e.database_tables(&db, false).unwrap(),
        vec![("main".to_string(), "t".to_string())]
    );
    e.exec(&format!("ATTACH {} AS c (READ_ONLY)", lit(&db)))
        .unwrap();
    assert_eq!(
        e.query("SELECT v FROM c.t").unwrap().rows,
        vec![vec![json!(7)]]
    );
    let err = e.query("SELECT * FROM c.leak").unwrap_err().to_string();
    assert!(err.contains("Permission Error"), "{err}");
    let settings = e
        .query(
            "SELECT current_setting('enable_external_access'), \
             current_setting('autoload_known_extensions'), \
             current_setting('autoinstall_known_extensions'), \
             current_setting('allow_persistent_secrets'), \
             current_setting('lock_configuration')",
        )
        .unwrap();
    assert_eq!(
        settings.rows,
        vec![vec![
            json!(false),
            json!(false),
            json!(false),
            json!(false),
            json!(true)
        ]]
    );
    for sql in [
        "SET enable_external_access=true",
        "SET allowed_directories=['/']",
        "INSTALL httpfs",
        "LOAD httpfs",
    ] {
        assert!(e.exec(sql).is_err(), "{sql}");
    }
    let sibling = db.with_file_name("sibling.csv");
    std::fs::write(&sibling, "x\n1\n").unwrap();
    assert!(e
        .query(&format!("SELECT * FROM read_csv({})", lit(&sibling)))
        .is_err());
}

/// Importing that database brings in its base table only; the project never reads the
/// outside file and the imported table works in project SQL.
#[test]
#[cfg(feature = "db-connect")]
fn importing_a_database_with_an_outside_view_reads_only_its_tables() {
    let (f, mut ctx) = fixture();
    let db = database_with_leaky_view(f.dir.path());
    let out = ops::import(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            namespace: Some("chosen".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(out.row_count, 1);
    assert_eq!(
        ctx.engine.query("SELECT v FROM chosen.t").unwrap().rows,
        vec![vec![json!(7)]]
    );
    let selected = ops::import_with_table(
        &mut ctx,
        &ImportArgs {
            path: db.display().to_string(),
            namespace: Some("again".into()),
            ..Default::default()
        },
        Some("leak"),
    );
    // The selected view now runs, on the inspection engine, which refuses its file.
    let err = selected
        .map(|o| o.table)
        .expect_err("the view's outside file must not be read");
    assert_eq!(err.code, "engine", "{err}");
    assert!(err.message.contains("Permission Error"), "{err}");
}

/// A linked table file in the project root (outside data/) is readable in the same session
/// after import, and the rest of the root stays unreadable.
#[test]
fn linked_project_root_file_is_readable_after_import() {
    let (f, mut ctx) = fixture();
    std::fs::write(f.root.join("linked.csv"), "y\n3\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: f.root.join("linked.csv").display().to_string(),
            name: Some("L".into()),
            link: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        ctx.engine.query("SELECT y FROM L").unwrap().rows,
        vec![vec![json!(3)]]
    );
    assert_eq!(ctx.engine.query("TABLE A").unwrap().row_count(), 2);
    assert!(ctx
        .engine
        .query(&format!(
            "SELECT * FROM read_csv({})",
            lit(&f.root.join("root-secret.csv"))
        ))
        .is_err());
}
