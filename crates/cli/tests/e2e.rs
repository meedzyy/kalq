#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/database.rs"]
mod database;
#[cfg(feature = "db-connect")]
#[path = "../../engine/tests/support/sqlite.rs"]
mod sqlite;

use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SALES: &str = "Category 1,Money Amount,Region,Qty\nYES,100,north,1\nNO,50,south,2\nYES,25.5,north,3\nYES,10,east,4\nNO,5,east,5\n";

fn kalq(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kalq"));
    c.current_dir(dir).env("COLUMNS", "120");
    c
}

fn run_json(dir: &Path, args: &[&str]) -> Value {
    let out = kalq(dir).arg("--json").args(args).output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    serde_json::from_str(s.trim()).unwrap_or_else(|e| panic!("bad json {e}: {s}"))
}

fn data(dir: &Path, args: &[&str]) -> Value {
    let v = run_json(dir, args);
    assert_eq!(v["ok"], true, "{v}");
    v["data"].clone()
}

fn stdout(dir: &Path, args: &[&str]) -> String {
    let out = kalq(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn project() -> (TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().to_path_buf();
    kalq(&p).arg("init").assert().success();
    std::fs::write(p.join("sales.csv"), SALES).unwrap();
    kalq(&p)
        .args(["import", "sales.csv", "--name", "Sales"])
        .assert()
        .success();
    (d, p)
}

fn write(p: &Path, name: &str, text: &str) -> PathBuf {
    let f = p.join(name);
    std::fs::write(&f, text).unwrap();
    f
}

// ---------------------------------------------------------------- basics

#[test]
fn version_and_help() {
    let d = tempfile::tempdir().unwrap();
    let v = kalq(d.path()).arg("--version").output().unwrap();
    assert!(String::from_utf8_lossy(&v.stdout).starts_with("kalq "));
    let h = kalq(d.path()).arg("--help").output().unwrap();
    assert!(h.status.success());
    assert!(String::from_utf8_lossy(&h.stdout).contains("import"));
}

/// Windows gives a main thread 1 MiB and the test build (no optimisation) overflowed it even
/// for `kalq version`; the work now runs on 8 MiB (`kalq_core::run_on_big_stack`). The deepest
/// argument parsing is a command four levels down; its help and a real run, and `version`, must
/// end normally, not with a stack overflow (Windows exit code -1073741571).
#[test]
fn the_deepest_commands_and_version_do_not_overflow_the_stack() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        &["version"][..],
        &["--version"][..],
        &["analyze", "stats", "regress", "--help"][..],
        &["analyze", "stats", "--help"][..],
        &["chart", "--help"][..],
    ] {
        let out = kalq(d.path()).args(args).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("overflowed its stack"), "{args:?}: {err}");
        assert!(
            out.status.code().is_some_and(|c| c >= 0),
            "{args:?}: {:?}",
            out.status
        );
    }
    let (_d, p) = project();
    let v = data(&p, &["describe", "Sales"]);
    assert!(v.is_object() || v.is_array(), "{v}");
}

#[test]
fn init_creates_project() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path())
        .args(["init", "--name", "demo"])
        .assert()
        .success();
    let y = std::fs::read_to_string(d.path().join("project.yaml")).unwrap();
    assert!(y.contains("name: demo"));
    assert!(d.path().join("data").is_dir());
}

#[test]
fn init_into_subdir() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path()).args(["init", "sub/proj"]).assert().success();
    assert!(d.path().join("sub/proj/project.yaml").exists());
}

#[test]
fn init_twice_fails() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path()).arg("init").assert().success();
    kalq(d.path()).arg("init").assert().code(1);
}

#[test]
fn init_json() {
    let d = tempfile::tempdir().unwrap();
    let v = data(d.path(), &["init", "--name", "x"]);
    assert_eq!(v["name"], "x");
}

#[test]
fn import_reports_schema_and_rows() {
    let (_d, p) = project();
    std::fs::write(p.join("b.csv"), "a,b\n1,x\n2,y\n").unwrap();
    let out = stdout(&p, &["import", "b.csv"]);
    assert!(out.contains("2 rows"), "{out}");
    assert!(out.contains("a"));
}

#[test]
fn import_json_shape() {
    let (_d, p) = project();
    std::fs::write(p.join("b.csv"), "a,b\n1,x\n2,y\n").unwrap();
    let v = data(&p, &["import", "b.csv", "--name", "B"]);
    assert_eq!(v["table"], "B");
    assert_eq!(v["row_count"], 2);
    assert_eq!(v["columns"].as_array().unwrap().len(), 2);
    assert_eq!(v["columns"][0]["name"], "a");
}

#[test]
fn import_copies_into_data_dir() {
    let (_d, p) = project();
    assert!(p.join("data/sales.csv").exists());
}

#[test]
fn import_link_keeps_path() {
    let (_d, p) = project();
    std::fs::write(p.join("l.csv"), "a\n1\n").unwrap();
    kalq(&p)
        .args(["import", "l.csv", "--name", "L", "--link"])
        .assert()
        .success();
    assert!(!p.join("data/l.csv").exists());
    let y = std::fs::read_to_string(p.join("project.yaml")).unwrap();
    assert!(y.contains("l.csv"));
}

#[test]
fn import_namespace_sets_schema() {
    let (_d, p) = project();
    std::fs::write(p.join("n.csv"), "a\n1\n").unwrap();
    kalq(&p)
        .args(["import", "n.csv", "--name", "N", "--namespace", "ns"])
        .assert()
        .success();
    let v = data(&p, &["query", "SELECT SUM(a) AS s FROM ns.N"]);
    assert_eq!(v["rows"][0][0], 1);
}

#[test]
fn import_format_override_tsv() {
    let (_d, p) = project();
    std::fs::write(p.join("t.txt"), "a\tb\n1\t2\n").unwrap();
    let v = data(&p, &["import", "t.txt", "--name", "T", "--format", "tsv"]);
    assert_eq!(v["columns"].as_array().unwrap().len(), 2);
}

#[test]
fn import_duplicate_name_errors() {
    let (_d, p) = project();
    let v = run_json(&p, &["import", "sales.csv", "--name", "Sales"]);
    assert_eq!(v["ok"], false);
}

#[test]
fn import_missing_file_errors() {
    let (_d, p) = project();
    kalq(&p).args(["import", "nope.csv"]).assert().code(1);
}

#[test]
fn import_bad_format_is_usage_error() {
    let (_d, p) = project();
    let v = run_json(
        &p,
        &["import", "sales.csv", "--name", "Z", "--format", "zzz"],
    );
    assert_eq!(v["error"]["code"], "usage");
}

#[test]
fn import_parquet_roundtrip() {
    let (_d, p) = project();
    kalq(&p)
        .args(["export", "Sales", "--out", "s.parquet"])
        .assert()
        .success();
    let v = data(&p, &["import", "s.parquet", "--name", "SP"]);
    assert_eq!(v["row_count"], 5);
    assert_eq!(v["format"], "parquet");
}

#[test]
fn tables_lists() {
    let (_d, p) = project();
    let out = stdout(&p, &["tables"]);
    assert!(out.contains("Sales"));
    let v = data(&p, &["tables"]);
    assert_eq!(v[0]["name"], "Sales");
    assert_eq!(v[0]["columns"], 4);
}

#[test]
fn tables_empty_project() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path()).arg("init").assert().success();
    assert!(stdout(d.path(), &["tables"]).contains("no tables"));
}

#[test]
fn describe_table() {
    let (_d, p) = project();
    let v = data(&p, &["describe", "Sales"]);
    assert_eq!(v["row_count"], 5);
    assert_eq!(v["columns"][1]["name"], "Money Amount");
    let out = stdout(&p, &["describe", "sales"]);
    assert!(out.contains("5 rows"));
}

#[test]
fn describe_missing_table() {
    let (_d, p) = project();
    let v = run_json(&p, &["describe", "Nope"]);
    assert_eq!(v["error"]["code"], "not_found");
}

#[test]
fn head_default_and_n() {
    let (_d, p) = project();
    let v = data(&p, &["head", "Sales", "-n", "2"]);
    assert_eq!(v["row_count"], 2);
    assert_eq!(v["truncated"], true);
    let v = data(&p, &["head", "Sales"]);
    assert_eq!(v["row_count"], 5);
}

#[test]
fn head_human_is_aligned_table() {
    let (_d, p) = project();
    let out = stdout(&p, &["head", "Sales", "-n", "3"]);
    assert!(out.lines().next().unwrap().contains("Category 1"));
    assert!(out.lines().nth(1).unwrap().starts_with("---"));
}

#[test]
fn head_truncates_to_terminal_width() {
    let (_d, p) = project();
    let out = kalq(&p)
        .env("COLUMNS", "30")
        .args(["head", "Sales"])
        .output()
        .unwrap();
    let s = String::from_utf8(out.stdout).unwrap();
    for l in s.lines().take(7) {
        assert!(l.chars().count() <= 30, "{l}");
    }
}

// ---------------------------------------------------------------- query

#[test]
fn query_basic() {
    let (_d, p) = project();
    let v = data(
        &p,
        &["query", "SELECT SUM(\"Money Amount\") AS t FROM Sales"],
    );
    assert_eq!(v["rows"][0][0], 190.5);
    assert_eq!(v["columns"][0]["name"], "t");
}

#[test]
fn query_limit_truncates() {
    let (_d, p) = project();
    let v = data(&p, &["query", "SELECT * FROM Sales", "--limit", "2"]);
    assert_eq!(v["row_count"], 2);
    assert_eq!(v["truncated"], true);
}

#[test]
fn query_bad_sql_exit_code() {
    let (_d, p) = project();
    let out = kalq(&p).args(["query", "SELEC 1"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("error:"));
}

#[test]
fn query_bad_sql_json_envelope() {
    let (_d, p) = project();
    let out = kalq(&p)
        .args(["--json", "query", "SELEC 1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "engine");
    assert!(v["error"]["message"].is_string());
}

#[test]
fn query_out_csv() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "query",
            "SELECT * FROM Sales WHERE Region='north'",
            "--out",
            "o.csv",
        ],
    );
    assert_eq!(v["exported"]["rows"], 2);
    let t = std::fs::read_to_string(p.join("o.csv")).unwrap();
    assert!(t.contains("north"));
}

/// The words must reach the person at the terminal, not only the JSON.
#[test]
fn exporting_a_total_over_failed_rows_warns_in_the_terminal() {
    let (_d, p) = project();
    kalq(&p)
        .args(["eval", "=1/([@Qty]-1)", "--table", "Sales", "--save", "Bad"])
        .assert()
        .success();
    let out = kalq(&p)
        .args([
            "query",
            "SELECT sum(Bad) v FROM Sales__calc",
            "--out",
            "t.csv",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("Sales.Bad"), "{err}");
    assert!(err.contains("left out of totals"), "{err}");
}

#[test]
fn query_out_unknown_ext_errors() {
    let (_d, p) = project();
    kalq(&p)
        .args(["query", "SELECT 1", "--out", "o.zzz"])
        .assert()
        .code(1);
}

#[test]
fn query_show_pragma_fallback() {
    let (_d, p) = project();
    let v = data(&p, &["query", "SHOW TABLES"]);
    assert!(v["row_count"].as_u64().unwrap() >= 1);
}

#[test]
fn query_footer_row_count_and_quiet() {
    let (_d, p) = project();
    let out = stdout(&p, &["query", "SELECT 1 AS a"]);
    assert!(out.contains("(1 row)"));
    let out = stdout(&p, &["-q", "query", "SELECT 1 AS a"]);
    assert!(!out.contains("row)"));
}

// ---------------------------------------------------------------- eval

#[test]
fn eval_owner_example_sumifs() {
    let (_d, p) = project();
    let out = stdout(
        &p,
        &[
            "eval",
            "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")",
        ],
    );
    assert_eq!(out.trim(), "135.5");
}

#[test]
fn eval_owner_example_json() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "eval",
            "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")",
        ],
    );
    assert_eq!(v["grain"], "scalar");
    assert_eq!(v["value"], 135.5);
    assert!(v["error"].is_null());
}

#[test]
fn eval_show_sql() {
    let (_d, p) = project();
    let out = stdout(&p, &["eval", "=SUM(Sales[Qty])", "--show-sql"]);
    assert!(out.to_lowercase().contains("select"));
    assert!(out.trim().ends_with("15"));
}

#[test]
fn eval_arithmetic_without_table() {
    let (_d, p) = project();
    let v = data(&p, &["eval", "=1+2*3"]);
    assert_eq!(v["value"], 7);
}

#[test]
fn eval_excel_error_is_value_not_failure() {
    let (_d, p) = project();
    let v = data(&p, &["eval", "=1/0"]);
    assert_eq!(v["error"], "#DIV/0!");
    assert!(v["value"].is_null());
    assert!(stdout(&p, &["eval", "=1/0"]).contains("#DIV/0!"));
}

#[test]
fn eval_syntax_error_has_span() {
    let (_d, p) = project();
    let v = run_json(&p, &["eval", "=SUM(Sales[Qty"]);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "formula");
    assert!(v["error"]["span"]["end"].is_u64());
}

#[test]
fn eval_unknown_table_errors() {
    let (_d, p) = project();
    let v = run_json(&p, &["eval", "=SUM(Nope[x])"]);
    assert_eq!(v["ok"], false);
    kalq(&p).args(["eval", "=SUM(Nope[x])"]).assert().code(1);
}

#[test]
fn eval_row_formula() {
    let (_d, p) = project();
    let v = data(&p, &["eval", "=[@Qty]*2", "--table", "Sales", "-n", "3"]);
    assert_eq!(v["grain"], "row");
    assert_eq!(v["rows"].as_array().unwrap().len(), 3);
    assert_eq!(v["rows"][0][0], 2);
    assert_eq!(v["rows"][2][0], 6);
    assert_eq!(v["truncated"], true);
}

#[test]
fn eval_row_formula_human() {
    let (_d, p) = project();
    let out = stdout(&p, &["eval", "=[@Qty]+1", "--table", "Sales"]);
    assert!(out.lines().next().unwrap().contains("result"));
}

#[test]
fn eval_sql_syntax_scalar() {
    let (_d, p) = project();
    let v = data(
        &p,
        &["eval", "SELECT COUNT(*) FROM Sales", "--syntax", "sql"],
    );
    assert_eq!(v["value"], 5);
}

#[test]
fn eval_sql_syntax_row() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "eval", "Qty * 10", "--syntax", "sql", "--table", "Sales", "-n", "2",
        ],
    );
    assert_eq!(v["rows"][1][0], 20);
}

#[test]
fn eval_bad_syntax_flag() {
    let (_d, p) = project();
    let v = run_json(&p, &["eval", "=1", "--syntax", "zzz"]);
    assert_eq!(v["error"]["code"], "usage");
}

#[test]
fn eval_save_row_formula_creates_calc_view() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "eval",
            "=[@Qty]*[@[Money Amount]]",
            "--table",
            "Sales",
            "--save",
            "Revenue",
        ],
    );
    assert_eq!(v["view"], "Sales__calc");
    let y = std::fs::read_to_string(p.join("project.yaml")).unwrap();
    assert!(y.contains("Revenue"));
    // a fresh process sees the view
    let q = data(&p, &["query", "SELECT SUM(Revenue) AS s FROM Sales__calc"]);
    assert_eq!(q["rows"][0][0], 100.0 + 100.0 + 76.5 + 40.0 + 25.0);
    let t = data(&p, &["tables"]);
    assert!(t
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["calculated"] == true));
}

#[test]
fn eval_save_scalar_and_list_remove() {
    let (_d, p) = project();
    data(&p, &["eval", "=SUM(Sales[Qty])", "--save", "TotalQty"]);
    let l = data(&p, &["formula", "saved"]);
    assert_eq!(l[0]["name"], "TotalQty");
    assert!(stdout(&p, &["formula", "saved"]).contains("TotalQty"));
    data(&p, &["formula", "remove", "TotalQty"]);
    assert_eq!(data(&p, &["formula", "saved"]).as_array().unwrap().len(), 0);
}

#[test]
fn formula_remove_drops_calc_view() {
    let (_d, p) = project();
    data(
        &p,
        &["eval", "=[@Qty]*2", "--table", "Sales", "--save", "Dbl"],
    );
    data(&p, &["formula", "remove", "Dbl"]);
    kalq(&p)
        .args(["query", "SELECT * FROM Sales__calc"])
        .assert()
        .code(1);
}

#[test]
fn formula_remove_missing() {
    let (_d, p) = project();
    let v = run_json(&p, &["formula", "remove", "nope"]);
    assert_eq!(v["error"]["code"], "not_found");
}

#[test]
fn eval_save_overwrites_same_name() {
    let (_d, p) = project();
    data(
        &p,
        &["eval", "=[@Qty]*2", "--table", "Sales", "--save", "X"],
    );
    data(
        &p,
        &["eval", "=[@Qty]*3", "--table", "Sales", "--save", "X"],
    );
    assert_eq!(data(&p, &["formula", "saved"]).as_array().unwrap().len(), 1);
    let q = data(&p, &["query", "SELECT SUM(X) FROM Sales__calc"]);
    assert_eq!(q["rows"][0][0], 45);
}

// ---------------------------------------------------------------- analyze

fn xy_project() -> (TempDir, PathBuf) {
    let (d, p) = project();
    write(
        &p,
        "xy.csv",
        "x,y,g,z\n1,2.1,a,5\n2,3.9,a,3\n3,6.2,b,8\n4,7.8,b,1\n5,10.1,c,9\n6,12.2,c,2\n",
    );
    kalq(&p)
        .args(["import", "xy.csv", "--name", "XY"])
        .assert()
        .success();
    (d, p)
}

#[test]
fn analyze_describe() {
    let (_d, p) = xy_project();
    let v = data(&p, &["analyze", "stats", "describe", "XY", "y"]);
    assert_eq!(v["count"], 6);
    assert!((v["mean"].as_f64().unwrap() - 7.05).abs() < 1e-9);
    assert!(stdout(&p, &["analyze", "stats", "describe", "XY", "y"]).contains("mean:"));
}

#[test]
fn analyze_corr() {
    let (_d, p) = xy_project();
    let v = data(&p, &["analyze", "stats", "corr", "XY", "x", "y"]);
    assert!(v["r"].as_f64().unwrap() > 0.99);
    let v = data(
        &p,
        &[
            "analyze", "stats", "corr", "XY", "x", "y", "--method", "spearman",
        ],
    );
    assert!((v["r"].as_f64().unwrap() - 1.0).abs() < 1e-9);
}

#[test]
fn analyze_regress() {
    let (_d, p) = xy_project();
    let v = data(
        &p,
        &["analyze", "stats", "regress", "XY", "--y", "y", "--x", "x"],
    );
    assert!(v["r2"].as_f64().unwrap() > 0.99);
    assert_eq!(v["coefficients"][0]["term"], "intercept");
    assert!((v["coefficients"][1]["coef"].as_f64().unwrap() - 2.0).abs() < 0.1);
}

#[test]
fn analyze_ttest_variants() {
    let (_d, p) = xy_project();
    let v = data(&p, &["analyze", "stats", "ttest", "XY", "y", "--mu", "5"]);
    assert_eq!(v["test"], "one-sample");
    let v = data(
        &p,
        &["analyze", "stats", "ttest", "XY", "y", "--column2", "z"],
    );
    assert_eq!(v["test"], "welch");
    let v = data(
        &p,
        &[
            "analyze",
            "stats",
            "ttest",
            "XY",
            "y",
            "--column2",
            "x",
            "--paired",
        ],
    );
    assert_eq!(v["test"], "paired");
    let v = run_json(&p, &["analyze", "stats", "ttest", "XY", "y", "--paired"]);
    assert_eq!(v["ok"], false);
}

#[test]
fn analyze_anova() {
    let (_d, p) = xy_project();
    let v = data(
        &p,
        &[
            "analyze", "stats", "anova", "XY", "--value", "y", "--group", "g",
        ],
    );
    assert_eq!(v["df_between"], 2);
    assert_eq!(v["groups"]["a"], 2);
}

#[test]
fn analyze_missing_column_errors() {
    let (_d, p) = xy_project();
    let v = run_json(&p, &["analyze", "stats", "describe", "XY", "nope"]);
    assert_eq!(v["ok"], false);
}

#[test]
fn analyze_fit_models() {
    let (_d, p) = xy_project();
    let v = data(&p, &["analyze", "fit", "XY", "--x", "x", "--y", "y"]);
    assert_eq!(v["params"][1]["name"], "slope");
    assert!(v["r2"].as_f64().unwrap() > 0.99);
    let v = data(
        &p,
        &[
            "analyze", "fit", "XY", "--x", "x", "--y", "y", "--model", "poly", "--degree", "2",
        ],
    );
    assert_eq!(v["params"].as_array().unwrap().len(), 3);
    let v = data(
        &p,
        &[
            "analyze", "fit", "XY", "--x", "x", "--y", "y", "--model", "power",
        ],
    );
    assert_eq!(v["model"], "power");
    let v = run_json(
        &p,
        &[
            "analyze", "fit", "XY", "--x", "x", "--y", "y", "--model", "zzz",
        ],
    );
    assert_eq!(v["error"]["code"], "usage");
}

#[test]
fn analyze_montecarlo_flags_deterministic() {
    let (_d, p) = project();
    let args = [
        "analyze",
        "montecarlo",
        "--dist",
        "a=normal(100,10)",
        "--dist",
        "b=uniform(0,10)",
        "--model",
        "a - b",
        "--n",
        "20000",
        "--seed",
        "1",
        "--level",
        "0.9",
    ];
    let a = data(&p, &args);
    let b = data(&p, &args);
    assert_eq!(a, b);
    let mean = a["mean"].as_f64().unwrap();
    assert!((mean - 95.0).abs() < 0.5, "{mean}");
    assert_eq!(a["risk"][0]["level"], 0.9);
}

#[test]
fn analyze_montecarlo_yaml_spec() {
    let (_d, p) = project();
    write(
        &p,
        "mc.yaml",
        "n: 5000\nseed: 3\nmodel: 'a * 2'\ndistributions:\n  - {name: a, dist: triangular, low: 1, mode: 2, high: 3}\n",
    );
    let v = data(&p, &["analyze", "montecarlo", "--spec", "mc.yaml"]);
    assert_eq!(v["n"], 5000);
    assert!((v["mean"].as_f64().unwrap() - 4.0).abs() < 0.1);
}

#[test]
fn analyze_montecarlo_errors() {
    let (_d, p) = project();
    let v = run_json(&p, &["analyze", "montecarlo"]);
    assert_eq!(v["error"]["code"], "usage");
    let v = run_json(
        &p,
        &[
            "analyze",
            "montecarlo",
            "--dist",
            "a=normal(1,1)",
            "--model",
            "b",
        ],
    );
    assert_eq!(v["error"]["code"], "usage");
    let v = run_json(&p, &["analyze", "montecarlo", "--dist", "bogus(1)"]);
    assert_eq!(v["ok"], false);
}

const RAA: &str = "origin,d1,d2,d3,d4\n\
2019,100,160,180,190\n\
2020,110,170,195,\n\
2021,120,185,,\n\
2022,130,,,\n";

#[test]
fn analyze_chainladder() {
    let (_d, p) = project();
    write(&p, "tri.csv", RAA);
    kalq(&p)
        .args(["import", "tri.csv", "--name", "Tri"])
        .assert()
        .success();
    let v = data(
        &p,
        &[
            "analyze",
            "actuarial",
            "chainladder",
            "Tri",
            "--columns",
            "d1,d2,d3,d4",
        ],
    );
    assert_eq!(v["ultimate"].as_array().unwrap().len(), 4);
    assert_eq!(v["ultimate"][0], 190.0);
    assert!(v["ibnr"][3].as_f64().unwrap() > 0.0);
}

#[test]
fn analyze_bf_and_capecod() {
    let (_d, p) = project();
    write(
        &p,
        "tri.csv",
        "origin,d1,d2,d3,d4,prior,prem\n2019,100,160,180,190,200,300\n2020,110,170,195,,210,310\n2021,120,185,,,220,320\n2022,130,,,,230,330\n",
    );
    kalq(&p)
        .args(["import", "tri.csv", "--name", "Tri"])
        .assert()
        .success();
    let v = data(
        &p,
        &[
            "analyze",
            "actuarial",
            "bf",
            "Tri",
            "--columns",
            "d1,d2,d3,d4",
            "--prior",
            "prior",
        ],
    );
    assert_eq!(v["ibnr"].as_array().unwrap().len(), 4);
    let v = data(
        &p,
        &[
            "analyze",
            "actuarial",
            "capecod",
            "Tri",
            "--columns",
            "d1,d2,d3,d4",
            "--premium",
            "prem",
        ],
    );
    assert!(v.is_object());
}

#[test]
fn analyze_mack_needs_enough_origins() {
    let (_d, p) = project();
    write(&p, "tri.csv", "o,d1,d2\n1,10,12\n2,11,\n");
    kalq(&p)
        .args(["import", "tri.csv", "--name", "Small"])
        .assert()
        .success();
    let v = run_json(
        &p,
        &[
            "analyze",
            "actuarial",
            "mack",
            "Small",
            "--columns",
            "d1,d2",
        ],
    );
    assert_eq!(v["error"]["code"], "analysis");
}

#[test]
fn analyze_lifetable() {
    let (_d, p) = project();
    write(&p, "lt.csv", "age,qx\n0,0.1\n1,0.2\n2,0.5\n3,1.0\n");
    kalq(&p)
        .args(["import", "lt.csv", "--name", "LT"])
        .assert()
        .success();
    let v = data(
        &p,
        &[
            "analyze",
            "actuarial",
            "lifetable",
            "LT",
            "--age",
            "age",
            "--qx",
            "qx",
            "--radix",
            "1000",
        ],
    );
    assert_eq!(v["rows"][0]["lx"], 1000.0);
    assert_eq!(v["rows"][1]["lx"], 900.0);
    let v = run_json(
        &p,
        &["analyze", "actuarial", "lifetable", "LT", "--age", "age"],
    );
    assert_eq!(v["error"]["code"], "usage");
}

// ---------------------------------------------------------------- chart / dashboard

#[test]
fn chart_bar_html() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "chart",
            "Sales",
            "--mark",
            "bar",
            "--x",
            "Region",
            "--y",
            "Money Amount",
            "--agg",
            "sum",
            "--out",
            "c.html",
            "--title",
            "Revenue",
        ],
    );
    assert_eq!(v["rows"], 3);
    let html = std::fs::read_to_string(p.join("c.html")).unwrap();
    assert!(html.contains("<html") || html.contains("<!DOCTYPE"));
    assert!(html.contains("Revenue"));
    assert!(!html.contains("src=\"http"), "must be offline");
}

#[test]
fn chart_from_sql() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "chart",
            "--sql",
            "SELECT Region, Qty FROM Sales WHERE Qty > 1",
            "--mark",
            "bar",
            "--x",
            "Region",
            "--y",
            "Qty",
            "--agg",
            "sum",
            "--out",
            "s.html",
        ],
    );
    assert!(v["rows"].as_u64().unwrap() >= 1);
    assert!(p.join("s.html").exists());
}

#[test]
fn chart_requires_mark_and_source() {
    let (_d, p) = project();
    assert_eq!(run_json(&p, &["chart", "Sales"])["error"]["code"], "usage");
    assert_eq!(
        run_json(&p, &["chart", "--mark", "bar"])["error"]["code"],
        "usage"
    );
    assert_eq!(
        run_json(&p, &["chart", "Sales", "--mark", "zzz"])["error"]["code"],
        "usage"
    );
}

#[test]
fn chart_spec_file_and_save() {
    let (_d, p) = project();
    write(
        &p,
        "spec.yaml",
        "mark: bar\nencodings:\n  x: {field: Region}\n  y: {field: Qty, aggregate: sum}\n",
    );
    let v = data(
        &p,
        &[
            "chart",
            "Sales",
            "--spec",
            "spec.yaml",
            "--save",
            "byregion",
            "--out",
            "o.html",
        ],
    );
    assert_eq!(v["saved"], "byregion");
    assert!(p.join("charts/byregion.yaml").exists());
    let y = std::fs::read_to_string(p.join("project.yaml")).unwrap();
    assert!(y.contains("byregion"));
}

#[test]
fn chart_save_bad_name() {
    let (_d, p) = project();
    let v = run_json(
        &p,
        &[
            "chart", "Sales", "--mark", "bar", "--x", "Region", "--y", "Qty", "--save", "a/b",
            "--out", "o.html",
        ],
    );
    assert_eq!(v["error"]["code"], "invalid");
}

#[test]
fn dashboard_from_saved_charts() {
    let (_d, p) = project();
    for (n, m) in [("c1", "bar"), ("c2", "line")] {
        kalq(&p)
            .args([
                "chart",
                "Sales",
                "--mark",
                m,
                "--x",
                "Region",
                "--y",
                "Qty",
                "--agg",
                "sum",
                "--save",
                n,
                "--out",
                &format!("{n}.html"),
            ])
            .assert()
            .success();
    }
    let v = data(&p, &["dashboard", "--out", "dash.html"]);
    assert_eq!(v["charts"].as_array().unwrap().len(), 2);
    assert!(p.join("dash.html").exists());
    data(
        &p,
        &[
            "dashboard",
            "--charts",
            "c1",
            "--out",
            "d1.html",
            "--title",
            "One",
        ],
    );
    assert!(std::fs::read_to_string(p.join("d1.html"))
        .unwrap()
        .contains("One"));
}

#[test]
fn dashboard_no_charts_errors() {
    let (_d, p) = project();
    kalq(&p)
        .args(["dashboard", "--out", "d.html"])
        .assert()
        .code(1);
}

#[test]
fn dashboard_unknown_chart() {
    let (_d, p) = project();
    let v = run_json(&p, &["dashboard", "--charts", "ghost", "--out", "d.html"]);
    assert_eq!(v["error"]["code"], "not_found");
}

// ---------------------------------------------------------------- export / bundle

#[test]
fn export_formats() {
    let (_d, p) = project();
    for ext in ["csv", "tsv", "parquet", "json", "ndjson", "xlsx"] {
        let f = format!("out.{ext}");
        let v = data(&p, &["export", "Sales", "--out", &f]);
        assert_eq!(v["rows"], 5, "{ext}");
        assert!(std::fs::metadata(p.join(&f)).unwrap().len() > 0, "{ext}");
    }
    let pq = std::fs::read(p.join("out.parquet")).unwrap();
    assert_eq!(&pq[..4], b"PAR1");
    let x = std::fs::read(p.join("out.xlsx")).unwrap();
    assert_eq!(&x[..2], b"PK");
    assert!(std::fs::read_to_string(p.join("out.csv"))
        .unwrap()
        .starts_with("Category 1"));
}

#[test]
fn export_sql_and_errors() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "export",
            "--sql",
            "SELECT * FROM Sales WHERE Qty>3",
            "--out",
            "a/b/q.csv",
        ],
    );
    assert_eq!(v["rows"], 2);
    assert!(p.join("a/b/q.csv").exists());
    assert_eq!(
        run_json(&p, &["export", "--out", "x.csv"])["error"]["code"],
        "usage"
    );
    assert_eq!(
        run_json(
            &p,
            &["export", "Sales", "--sql", "SELECT 1", "--out", "x.csv"]
        )["error"]["code"],
        "usage"
    );
    assert_eq!(
        run_json(&p, &["export", "Sales", "--out", "x.bin"])["error"]["code"],
        "usage"
    );
    assert_eq!(
        run_json(&p, &["export", "Ghost", "--out", "x.csv"])["error"]["code"],
        "not_found"
    );
}

#[test]
fn bundle_and_verify() {
    let (_d, p) = project();
    kalq(&p)
        .args([
            "chart", "Sales", "--mark", "bar", "--x", "Region", "--y", "Qty", "--agg", "sum",
            "--save", "c1", "--out", "c1.html",
        ])
        .assert()
        .success();
    let v = data(&p, &["bundle", "--out", "project.zip"]);
    assert_eq!(v["charts"], 1);
    assert!(v["files"].as_u64().unwrap() >= 3);
    let r = data(&p, &["verify-bundle", "project.zip"]);
    assert_eq!(r["ok"], true);
    assert!(stdout(&p, &["verify-bundle", "project.zip"]).contains("OK"));
}

#[test]
fn verify_bundle_detects_corruption() {
    let (_d, p) = project();
    data(&p, &["bundle", "--out", "b.zip"]);
    // flip bytes in the middle of the archive
    let mut bytes = std::fs::read(p.join("b.zip")).unwrap();
    let mid = bytes.len() / 2;
    for b in &mut bytes[mid..mid + 16] {
        *b ^= 0xff;
    }
    std::fs::write(p.join("bad.zip"), bytes).unwrap();
    kalq(&p).args(["verify-bundle", "bad.zip"]).assert().code(1);
}

#[test]
fn verify_bundle_missing_file() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path())
        .args(["verify-bundle", "none.zip"])
        .assert()
        .code(1);
}

// ---------------------------------------------------------------- global flags & errors

#[test]
fn no_project_errors() {
    let d = tempfile::tempdir().unwrap();
    let v = run_json(d.path(), &["tables"]);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "not_found");
    kalq(d.path()).arg("tables").assert().code(1);
}

#[test]
fn project_found_by_walking_up() {
    let (_d, p) = project();
    std::fs::create_dir_all(p.join("deep/er")).unwrap();
    let v = data(&p.join("deep/er"), &["describe", "Sales"]);
    assert_eq!(v["row_count"], 5);
}

#[test]
fn project_flag() {
    let (_d, p) = project();
    let other = tempfile::tempdir().unwrap();
    let v = data(
        other.path(),
        &["--project", p.to_str().unwrap(), "describe", "Sales"],
    );
    assert_eq!(v["row_count"], 5);
}

#[test]
fn threads_and_memory_flags_accepted() {
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "--threads",
            "2",
            "--memory-limit",
            "512MB",
            "query",
            "SELECT COUNT(*) FROM Sales",
        ],
    );
    assert_eq!(v["rows"][0][0], 5);
}

#[test]
fn usage_error_exit_2() {
    let d = tempfile::tempdir().unwrap();
    kalq(d.path()).arg("bogus-command").assert().code(2);
    let out = kalq(d.path())
        .args(["--json", "bogus-command"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "usage");
}

#[test]
fn json_success_envelope_shape() {
    let (_d, p) = project();
    let out = kalq(&p).args(["--json", "tables"]).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["data", "ok"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim().lines().count(),
        1
    );
}

#[test]
fn json_error_envelope_shape() {
    let (_d, p) = project();
    let v = run_json(&p, &["describe", "Ghost"]);
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["error", "ok"]);
    assert!(v["error"]["code"].is_string() && v["error"]["message"].is_string());
    assert!(v["error"].get("span").is_none());
}

#[test]
fn json_flag_position_independent() {
    let (_d, p) = project();
    let out = kalq(&p).args(["tables", "--json"]).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["ok"], true);
}

#[test]
fn broken_table_is_warning_not_fatal() {
    let (_d, p) = project();
    std::fs::remove_file(p.join("data/sales.csv")).unwrap();
    std::fs::write(p.join("ok.csv"), "a\n1\n").unwrap();
    kalq(&p)
        .args(["import", "ok.csv", "--name", "Ok"])
        .assert()
        .success();
    let v = run_json(&p, &["query", "SELECT * FROM Ok"]);
    assert_eq!(v["ok"], true);
    assert!(!v["warnings"].as_array().unwrap().is_empty());
}

#[test]
fn full_workflow() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    kalq(p).args(["init", "--name", "wf"]).assert().success();
    write(p, "s.csv", SALES);
    kalq(p)
        .args(["import", "s.csv", "--name", "Sales"])
        .assert()
        .success();
    let v = data(
        p,
        &[
            "eval",
            "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")",
        ],
    );
    assert_eq!(v["value"], 135.5);
    data(
        p,
        &["eval", "=[@Qty]*2", "--table", "Sales", "--save", "Dbl"],
    );
    kalq(p)
        .args([
            "chart",
            "Sales__calc",
            "--mark",
            "bar",
            "--x",
            "Region",
            "--y",
            "Dbl",
            "--agg",
            "sum",
            "--save",
            "dbl",
            "--out",
            "dbl.html",
        ])
        .assert()
        .success();
    for e in ["csv", "parquet", "xlsx"] {
        kalq(p)
            .args(["export", "Sales__calc", "--out", &format!("e.{e}")])
            .assert()
            .success();
    }
    kalq(p)
        .args(["bundle", "--out", "wf.zip"])
        .assert()
        .success();
    kalq(p).args(["verify-bundle", "wf.zip"]).assert().success();
}

// ---------------------------------------------------------------- replay bugs

#[test]
fn binary_runs_without_library_path_env() {
    let d = tempfile::tempdir().unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_kalq"))
        .arg("--version")
        .current_dir(d.path())
        .env_remove("DYLD_LIBRARY_PATH")
        .env_remove("DYLD_FALLBACK_LIBRARY_PATH")
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("kalq "));
}

#[test]
fn chart_over_dynamic_pivot() {
    let (_d, p) = project();
    write(
        &p,
        "wdi.csv",
        "iso3,year,indicator,value\nAUS,2020,a,1\nAUS,2020,b,2\nAUS,2021,a,3\nAUS,2021,b,4\nNZL,2020,a,5\nNZL,2020,b,6\n",
    );
    kalq(&p)
        .args(["import", "wdi.csv", "--name", "wdi"])
        .assert()
        .success();
    let sql = "WITH panel AS (PIVOT wdi ON indicator USING first(value) GROUP BY iso3,year) SELECT year, avg(a) AS m FROM panel GROUP BY year";
    let v = data(
        &p,
        &[
            "chart", "--sql", sql, "--mark", "line", "--x", "year", "--y", "m", "--out", "pv.html",
        ],
    );
    assert_eq!(v["rows"], 2);
    assert!(p.join("pv.html").exists());
}

#[test]
fn timezone_defaults_to_utc_regardless_of_host_tz() {
    let (_d, p) = project();
    for tz in ["Pacific/Kiritimati", "America/Los_Angeles", "Asia/Tokyo"] {
        let out = kalq(&p)
            .env("TZ", tz)
            .args([
                "--json",
                "query",
                "SELECT year(TIMESTAMPTZ '2025-12-31 12:00:00+00') AS y, current_setting('TimeZone') AS tz",
            ])
            .output()
            .unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["data"]["rows"][0][0], 2025, "TZ={tz}: {v}");
        assert_eq!(v["data"]["rows"][0][1], "UTC", "TZ={tz}");
    }
}

#[test]
fn project_timezone_setting_is_honoured() {
    let (_d, p) = project();
    let y = std::fs::read_to_string(p.join("project.yaml")).unwrap();
    std::fs::write(
        p.join("project.yaml"),
        format!("timezone: Pacific/Kiritimati\n{y}"),
    )
    .unwrap();
    let v = data(
        &p,
        &[
            "query",
            "SELECT year(TIMESTAMPTZ '2025-12-31 12:00:00+00') AS y",
        ],
    );
    assert_eq!(v["rows"][0][0], 2026);
}

#[cfg(feature = "db-connect")]
fn database_import_regression(sqlite: bool) {
    let (_d, p) = project();
    let filename = if sqlite { "shop.sqlite" } else { "shop.duckdb" };
    let path = p.join(filename);
    if sqlite {
        let scanner = sqlite::Fixture::current();
        let config = scanner.config();
        let engine = kalq_engine::Engine::open_memory_with(&config).unwrap();
        if !scanner.pinned {
            scanner.assert_unavailable(engine.ensure_sqlite().unwrap_err());
            database::write_minimal_sqlite(&path);
            let result = kalq(&p).args(["import", filename]).output().unwrap();
            assert!(!result.status.success());
            scanner.assert_unavailable(String::from_utf8_lossy(&result.stderr));
            return;
        }
        let fixture = scanner.path(config.sqlite_extension_dir.as_deref().unwrap());
        let stage = Path::new(env!("CARGO_BIN_EXE_kalq")).parent().unwrap();
        let result = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/fetch-sqlite-extension.py"
            ))
            .args(["--target", &scanner.rust_target, "--local-raw"])
            .arg(&fixture)
            .arg("--stage")
            .arg(stage)
            .output()
            .expect("start Python to stage the pinned SQLite fixture");
        assert!(
            result.status.success(),
            "SQLite fixture staging failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        engine.ensure_sqlite().unwrap();
        engine.exec(&format!(
            "ATTACH '{}' AS shop (TYPE sqlite); CREATE TABLE shop.Orders AS SELECT CAST(100 AS DOUBLE) AS Amount; CREATE TABLE shop.Customers AS SELECT 1 AS id; DETACH shop",
            path.to_string_lossy().replace('\'', "''")
        )).unwrap();
    } else {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE Orders AS SELECT CAST(100 AS DOUBLE) AS Amount; CREATE TABLE Customers AS SELECT 1 AS id").unwrap();
    }
    stdout(&p, &["import", filename]);
    // Every command reopens the project: database registration must survive reopening.
    let q = data(
        &p,
        &[
            "query",
            &format!("SELECT Amount FROM \"{filename}\".Orders"),
        ],
    );
    assert_eq!(q["rows"][0][0].as_f64().unwrap(), 100.0);
    let q = data(
        &p,
        &["query", &format!("SELECT id FROM \"{filename}\".Customers")],
    );
    assert_eq!(q["rows"][0][0], 1);
    let value = stdout(&p, &["eval", &format!("=SUM('{filename}'!Orders[Amount])")]);
    assert!(value.contains("100"), "{value}");
    stdout(
        &p,
        &[
            "import",
            filename,
            "--namespace",
            "selected",
            "--table",
            "Orders",
            "--name",
            "Purchases",
            "--link",
        ],
    );
    let q = data(&p, &["query", "SELECT Amount FROM selected.Purchases"]);
    assert_eq!(q["rows"][0][0].as_f64().unwrap(), 100.0);
    kalq(&p)
        .args(["query", "SELECT * FROM selected.Customers"])
        .assert()
        .failure();
    kalq(&p)
        .args([
            "import",
            filename,
            "--namespace",
            "missing",
            "--table",
            "Absent",
        ])
        .assert()
        .failure();
    let tables = data(&p, &["tables"]);
    assert!(!tables
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["namespace"] == "missing"));
}

#[test]
#[cfg(feature = "db-connect")]
fn import_sqlite_database_namespace() {
    database_import_regression(true);
}

#[test]
#[cfg(feature = "db-connect")]
fn import_duckdb_database_namespace() {
    database_import_regression(false);
}

#[test]
fn quadrature_without_project() {
    let d = tempfile::tempdir().unwrap();
    let result = data(
        d.path(),
        &[
            "analyze",
            "integrate",
            "--expr",
            "sin(x)",
            "--from",
            "0",
            "--to",
            "3.141592653589793",
        ],
    );
    assert!((result["value"].as_f64().unwrap() - 2.).abs() < 1e-10);
}
