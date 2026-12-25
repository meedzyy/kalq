//! Test gaps and residual findings from earlier reviews, and the
//! the decision to copy outside files into the project when bundling. Synthetic data in temp folders only.
use kalq_cli::ops::{self, ImportArgs};
use kalq_cli::Ctx;
use kalq_core::{Format, Project, Source, TableDef};
use kalq_engine::EngineConfig;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `<tmp>/proj` with table `A(x)` in `data/`, and an `outside/` folder with a secret CSV.
fn fixture() -> (tempfile::TempDir, PathBuf, Ctx) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    ops::init(&root, Some("t")).unwrap();
    let root = kalq_core::paths::canonical(&root).unwrap();
    std::fs::write(root.join("a.csv"), "x\n1\n2\n").unwrap();
    std::fs::create_dir_all(dir.path().join("outside")).unwrap();
    std::fs::write(dir.path().join("outside/secret.csv"), "s\noutside-secret\n").unwrap();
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
    (dir, root, ctx)
}

/// Append `t` to the saved project.yaml (bypassing the import checks, like a hand edit).
fn add_raw_table(root: &Path, t: TableDef) {
    let mut p = Project::load(root).unwrap();
    p.add_table(t).unwrap();
    p.save().unwrap();
}

fn csv_table(name: &str, path: &str, schema: Option<&str>) -> TableDef {
    TableDef {
        name: name.into(),
        source: Source {
            path: Some(path.into()),
            ..Default::default()
        },
        format: Format::Csv,
        options: BTreeMap::new(),
        schema: schema.map(Into::into),
    }
}

// ------------------------------------------------------------ N4 ops::project_subdir

/// `..` in a part is refused before anything is created (it used to create the folder
/// outside the project, then refuse it).
#[test]
fn project_subdir_refuses_parent_parts_without_creating_outside() {
    let (dir, root, _ctx) = fixture();
    let err = ops::project_subdir(&root, &["..", "escape"]).unwrap_err();
    assert_eq!(err.code, "forbidden", "{err}");
    assert!(!dir.path().join("escape").exists(), "created outside");
    assert!(ops::project_subdir(&root, &[".cache/../../escape2"]).is_err());
    assert!(!dir.path().join("escape2").exists(), "created outside");
}

/// The error names the folder relative to the project, also when the project is opened
/// through a link (the canonical project dir is stripped, not only the given one).
#[cfg(unix)]
#[test]
fn project_subdir_error_names_the_folder_inside_the_project() {
    let (dir, root, _ctx) = fixture();
    let via = dir.path().join("via-link");
    std::os::unix::fs::symlink(&root, &via).unwrap();
    let cache = root.join(".cache");
    std::fs::rename(&cache, dir.path().join("old-cache")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("outside"), &cache).unwrap();
    let err = ops::project_subdir(&via, &[".cache", "uploads"]).unwrap_err();
    assert_eq!(err.code, "forbidden", "{err}");
    assert!(err.message.contains("'.cache'"), "{err}");
    assert!(
        !err.message.contains(&*dir.path().to_string_lossy()),
        "{err}"
    );
    assert_eq!(
        std::fs::read_dir(dir.path().join("outside"))
            .unwrap()
            .count(),
        1,
        "only secret.csv"
    );
}

// ------------------------------------------------------------ reviews

/// A successful rebuild (a table linked from the project root) does not repeat the warning
/// of a table that was already broken.
#[test]
fn successful_reopen_does_not_duplicate_warnings() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Broken", "data/missing.csv", None));
    let mut ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let broken = |c: &Ctx| c.warnings.iter().filter(|w| w.contains("'Broken'")).count();
    assert_eq!(broken(&ctx), 1, "{:?}", ctx.warnings);
    std::fs::write(root.join("linked.csv"), "y\n3\n").unwrap();
    ops::import(
        &mut ctx,
        &ImportArgs {
            path: root.join("linked.csv").display().to_string(),
            name: Some("L".into()),
            link: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ctx.engine.query("SELECT y FROM L").unwrap().row_count(), 1);
    assert_eq!(broken(&ctx), 1, "{:?}", ctx.warnings);
}

/// The open-time warning names a broken table with its namespace.
#[test]
fn open_warning_names_the_namespace() {
    let (_dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("T", "data/missing.csv", Some("ns")));
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    assert!(
        ctx.warnings.iter().any(|w| w.contains("table 'ns.T'")),
        "{:?}",
        ctx.warnings
    );
}

// ------------------------------------------------------------ B4 cross filter, page 1

/// A click on a tile of the rendered page (not page 0) resolves through that page's tile:
/// page `main` has a `bygrp` tile over `dim2`, page `other` one over `dim`.
#[test]
fn cross_filter_resolves_the_tile_on_a_page_other_than_the_first() {
    let tmp = tempfile::tempdir().unwrap();
    ops::init(tmp.path(), None).unwrap();
    let mut ctx = Ctx::open(tmp.path(), &Default::default(), false).unwrap();
    ctx.engine
        .exec(
            "CREATE TABLE fact AS SELECT * FROM (VALUES ('AUS',10),('NZL',5),('USA',60)) t(iso3,v); \
             CREATE TABLE dim AS SELECT * FROM (VALUES ('AUS','Oceania'),('NZL','Oceania'),('USA','Americas')) t(iso3,grp); \
             CREATE TABLE dim2 AS SELECT iso3, 'X' grp FROM dim",
        )
        .unwrap();
    for to in ["dim", "dim2"] {
        ops::model::relationship_add(
            &mut ctx,
            &serde_json::json!({"from":{"table":"fact","column":"iso3"},"to":{"table":to,"column":"iso3"},"cardinality":"many_to_one"}),
        )
        .unwrap();
    }
    let d = kalq_core::Dashboard::from_yaml(
        r#"parameters:
- {id: minv, kind: select, values: [0, 1], default: 0}
pages:
- id: main
  tiles:
  - {id: bygrp, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim2 USING (iso3) GROUP BY grp"}
- id: other
  tiles:
  - {id: bygrp, kind: table, sql: "SELECT grp, sum(v) v FROM fact JOIN dim USING (iso3) WHERE v >= {{minv}} GROUP BY grp"}
  - {id: k, kind: kpi, sql: "SELECT sum(v) v FROM fact"}
"#,
    )
    .unwrap();
    ops::dashboards::put(&ctx, "p", &d).unwrap();
    let req = serde_json::json!({"page": "other", "cross":[{"field":"grp","values":["Oceania"],"from":"bygrp"}]});
    let r = ops::dashboards::render(&ctx, "p", &serde_json::from_value(req).unwrap()).unwrap();
    let k = r["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "k")
        .unwrap();
    assert_eq!(k["kpi"]["value"], 15.0, "{r}");
}

// ------------------------------------------------------------ copy outside files

/// A table that reads a file outside the project makes the bundle fail with an offer to
/// copy the file in; nothing is written and the outside file is not read.
#[test]
fn bundle_refuses_outside_files_and_offers_to_copy_them() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv", None));
    let ctx = Ctx::open(&root, &EngineConfig::default(), false).unwrap();
    let out = dir.path().join("b.zip");
    let err = ops::bundle(&ctx, &out).map(|b| b.files).unwrap_err();
    assert_eq!(err.code, "outside_sources", "{err}");
    assert!(err.message.contains("outside the project"), "{err}");
    assert!(err.message.contains("Ext"), "{err}");
    assert!(err.message.contains("--copy-outside"), "{err}");
    assert!(!out.exists());
}

/// CLI: `kalq bundle` fails with the offer; `kalq bundle --copy-outside` copies and bundles.
#[test]
fn cli_bundle_copy_outside_flag() {
    let (dir, root, ctx) = fixture();
    drop(ctx);
    add_raw_table(&root, csv_table("Ext", "../outside/secret.csv", None));
    let run = |args: &[&str]| -> serde_json::Value {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
            .current_dir(&root)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        serde_json::from_str(s.trim()).unwrap_or_else(|e| panic!("bad json {e}: {s}"))
    };
    let out = dir.path().join("b.zip");
    let o = out.to_str().unwrap();
    let v = run(&["bundle", "--out", o]);
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["error"]["code"], "outside_sources", "{v}");
    assert!(!out.exists());
    let v = run(&["bundle", "--out", o, "--copy-outside"]);
    assert_eq!(v["ok"], true, "{v}");
    assert!(out.exists());
    assert_eq!(v["data"]["copied"].as_array().map(Vec::len), Some(1), "{v}");
}
