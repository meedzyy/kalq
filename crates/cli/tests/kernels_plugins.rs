//! CLI end-to-end tests for `kalq run`, `kalq kernels` and `kalq plugin`.
use assert_cmd::Command;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SALES: &str = "Category 1,Money Amount,Region,Qty\nYES,100,north,1\nNO,50,south,2\nYES,25.5,north,3\nYES,10,east,4\nNO,5,east,5\n";

fn venv_python() -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-projects/.venv/bin/python");
    p.exists().then_some(p)
}

fn node_ok() -> bool {
    std::process::Command::new("node")
        .arg("-v")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn kalq(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kalq"));
    c.current_dir(dir).env("COLUMNS", "120");
    if let Some(py) = venv_python() {
        c.env("KALQ_PYTHON", py);
    }
    c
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

fn data(dir: &Path, args: &[&str]) -> Value {
    let out = kalq(dir).arg("--json").args(args).output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
    assert_eq!(v["ok"], true, "{v}");
    v["data"].clone()
}

macro_rules! need_python {
    () => {
        if venv_python().is_none() {
            eprintln!("skipping: example-projects/.venv/bin/python not present");
            return;
        }
    };
}

#[test]
fn kernels_lists_languages() {
    let (_d, p) = project();
    let v = data(&p, &["kernels"]);
    let names: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["language"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["python", "r", "julia", "js"]);
    let out = kalq(&p).arg("kernels").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("language"));
}

#[test]
fn run_python_with_input_table() {
    need_python!();
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "run",
            "--lang",
            "python",
            "df = kalq.tables['Sales']\nprint(len(df), 'rows')\nkalq.result(float(df['Money Amount'].sum()))",
            "--input",
            "Sales",
        ],
    );
    assert_eq!(v["stdout"], "5 rows\n");
    assert_eq!(v["value"], 190.5);
    let h = kalq(&p)
        .args(["run", "--lang", "python", "print('hello')\nkalq.result(7)"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&h.stdout);
    assert!(s.contains("hello") && s.contains('7'), "{s}");
}

#[test]
fn run_python_file_and_output_grid() {
    need_python!();
    let (_d, p) = project();
    std::fs::write(
        p.join("s.py"),
        "kalq.output('byregion', kalq.tables['Sales'].groupby('Region', as_index=False)['Qty'].sum())\n",
    )
    .unwrap();
    let v = data(
        &p,
        &[
            "run", "--lang", "python", "--file", "s.py", "--input", "Sales",
        ],
    );
    assert_eq!(v["tables"][0]["name"], "byregion");
    assert_eq!(v["tables"][0]["row_count"], 3);
    assert_eq!(v["tables"][0]["columns"][0], "Region");
    let h = kalq(&p)
        .args([
            "run", "--lang", "python", "--file", "s.py", "--input", "Sales",
        ])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&h.stdout).contains("Region"));
}

#[test]
fn run_python_save_output_registers_table() {
    need_python!();
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "run",
            "--lang",
            "python",
            "kalq.output('big', kalq.tables['Sales'].query('Qty > 2'))",
            "--input",
            "Sales",
            "--save-output",
            "big",
        ],
    );
    assert_eq!(v["tables"][0]["saved_as"], "big");
    assert!(p.join("data/big.parquet").exists());
    let q = data(
        &p,
        &["query", "SELECT COUNT(*) AS n, SUM(Qty) AS q FROM big"],
    );
    assert_eq!(q["rows"][0][0], 3);
    assert_eq!(q["rows"][0][1], 12);
    let t = data(&p, &["tables"]);
    assert!(t.as_array().unwrap().iter().any(|x| x["name"] == "big"));
    let d = data(&p, &["describe", "big"]);
    assert_eq!(d["row_count"], 3);
}

#[test]
fn run_python_error_is_reported_and_exit_1() {
    need_python!();
    let (_d, p) = project();
    let out = kalq(&p)
        .args(["--json", "run", "--lang", "python", "1/0"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "kernel_error");
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("ZeroDivisionError"));
}

#[test]
fn run_javascript() {
    if !node_ok() {
        eprintln!("skipping: node not available");
        return;
    }
    let (_d, p) = project();
    let v = data(
        &p,
        &[
            "run",
            "--lang",
            "js",
            "console.log('hi'); kalq.result(1 + 2)",
        ],
    );
    assert_eq!(v["stdout"], "hi\n");
    assert_eq!(v["value"], 3);
    let v = data(
        &p,
        &[
            "run",
            "--lang",
            "js",
            "kalq.result(kalq.tables['Sales'].length)",
            "--input",
            "Sales",
        ],
    );
    assert_eq!(v["value"], 5);
}

#[test]
fn run_usage_errors() {
    let (_d, p) = project();
    let out = kalq(&p)
        .args(["--json", "run", "--lang", "cobol", "x"])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "usage");
    kalq(&p).args(["run", "--lang", "python"]).assert().code(1);
    let out = kalq(&p)
        .args(["--json", "run", "--lang", "python", "1", "--input", "Ghost"])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "not_found");
}

#[test]
fn run_unavailable_interpreter() {
    let (_d, p) = project();
    let out = kalq(&p)
        .env("KALQ_NODE", "/nonexistent/node")
        .args(["--json", "run", "--lang", "js", "kalq.result(1)"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "unavailable");
}

// ------------------------------------------------------------------ plugins

fn finance_dir(base: &Path) -> PathBuf {
    let dir = base.join("finance-src");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("plugin.toml"),
        include_str!("../../plugins/examples/finance-udf/plugin.toml"),
    )
    .unwrap();
    std::fs::write(
        dir.join("plugin.wasm"),
        wat::parse_str(include_str!(
            "../../plugins/examples/finance-udf/plugin.wat"
        ))
        .unwrap(),
    )
    .unwrap();
    dir
}

fn install(p: &Path) {
    let src = finance_dir(p);
    kalq(p)
        .args(["plugin", "install", src.to_str().unwrap()])
        .assert()
        .success();
}

#[test]
fn plugin_install_shows_permissions_and_lists() {
    let (_d, p) = project();
    let src = finance_dir(&p);
    let out = kalq(&p)
        .args(["plugin", "install", src.to_str().unwrap()])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        s.contains("finance") && s.contains("permissions") && s.contains("net=false"),
        "{s}"
    );
    assert!(p.join("plugins/finance/plugin.toml").exists());
    assert!(p.join("plugins/finance/plugin.wasm").exists());
    let l = data(&p, &["plugin", "list"]);
    assert_eq!(l[0]["name"], "finance");
    assert_eq!(l[0]["functions"][1]["name"], "discount");
    assert_eq!(l[0]["sql_functions"].as_array().unwrap().len(), 2);
    // second install of the same plugin is rejected
    kalq(&p)
        .args(["plugin", "install", src.to_str().unwrap()])
        .assert()
        .code(1);
}

#[test]
fn plugin_install_rejects_bad_dirs() {
    let (_d, p) = project();
    let empty = p.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    kalq(&p)
        .args(["plugin", "install", empty.to_str().unwrap()])
        .assert()
        .code(1);
    let src = finance_dir(&p);
    std::fs::write(src.join("plugin.wasm"), b"not wasm").unwrap();
    let out = kalq(&p)
        .args(["--json", "plugin", "install", src.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], "plugin");
    assert!(!p.join("plugins/finance").exists());
    let src = finance_dir(&p);
    let toml = std::fs::read_to_string(src.join("plugin.toml")).unwrap();
    std::fs::write(
        src.join("plugin.toml"),
        toml.replace("net = false", "net = true"),
    )
    .unwrap();
    kalq(&p)
        .args(["plugin", "install", src.to_str().unwrap()])
        .assert()
        .code(1);
}

#[test]
fn plugin_call_over_table_columns() {
    let (_d, p) = project();
    install(&p);
    std::fs::write(p.join("cf.csv"), "v,r,y\n100,0.05,1\n200,0.1,2\n").unwrap();
    kalq(&p)
        .args(["import", "cf.csv", "--name", "cf"])
        .assert()
        .success();
    let v = data(
        &p,
        &[
            "plugin", "call", "finance", "discount", "--table", "cf", "--args", "v,r,y", "--out",
            "pv",
        ],
    );
    assert_eq!(v["columns"][3], "pv");
    let pv0 = v["rows"][0][3].as_f64().unwrap();
    assert!((pv0 - 100.0 / 1.05).abs() < 1e-9);
    let pv1 = v["rows"][1][3].as_f64().unwrap();
    assert!((pv1 - 200.0 / 1.21).abs() < 1e-9);
    // wrong arity / unknown function
    kalq(&p)
        .args([
            "plugin", "call", "finance", "discount", "--table", "cf", "--args", "v,r",
        ])
        .assert()
        .code(1);
    kalq(&p)
        .args([
            "plugin", "call", "finance", "nope", "--table", "cf", "--args", "v",
        ])
        .assert()
        .code(1);
}

#[test]
fn plugin_function_callable_from_sql() {
    let (_d, p) = project();
    install(&p);
    let v = data(
        &p,
        &[
            "query",
            "SELECT discount(\"Money Amount\", 0.05, 3) AS d FROM Sales ORDER BY d DESC",
        ],
    );
    let d0 = v["rows"][0][0].as_f64().unwrap();
    assert!((d0 - 100.0 / 1.05f64.powi(3)).abs() < 1e-9);
    assert_eq!(v["row_count"], 5);
    // a literal-only call works too (constant vectors)
    let v = data(&p, &["query", "SELECT discount(1000, 0.1, 2) AS d"]);
    assert!((v["rows"][0][0].as_f64().unwrap() - 1000.0 / 1.21).abs() < 1e-9);
}

#[test]
fn plugin_function_null_in_null_out() {
    let (_d, p) = project();
    install(&p);
    let v = data(
        &p,
        &["query", "SELECT npv_rate(0.05, CAST(NULL AS DOUBLE)) AS d"],
    );
    assert!(v["rows"][0][0].is_null());
}

#[test]
fn plugin_function_callable_from_formula() {
    let (_d, p) = project();
    install(&p);
    let v = data(
        &p,
        &["eval", "=SUM(discount(Sales[Money Amount], 0.05, 3))"],
    );
    let want: f64 = [100.0, 50.0, 25.5, 10.0, 5.0]
        .iter()
        .map(|x| x / 1.05f64.powi(3))
        .sum();
    assert!((v["value"].as_f64().unwrap() - want).abs() < 1e-9, "{v}");
    let v = data(&p, &["eval", "=DISCOUNT(1000, 0.1, 2)"]);
    assert!((v["value"].as_f64().unwrap() - 1000.0 / 1.21).abs() < 1e-9);
    // row formula + saved calculated column using a plugin function
    data(
        &p,
        &[
            "eval",
            "=discount([@[Money Amount]], 0.05, 3)",
            "--table",
            "Sales",
            "--save",
            "pv",
        ],
    );
    let q = data(&p, &["query", "SELECT COUNT(pv) AS n FROM Sales__calc"]);
    assert_eq!(q["rows"][0][0], 5);
    // wrong arity is a formula error, unknown names still #NAME?
    let e = data_err(&p, &["eval", "=discount(1, 2)"]);
    assert_eq!(e["error"]["code"], "formula");
    let e = data_err(&p, &["eval", "=nosuchfn(1)"]);
    assert!(e["error"]["message"]
        .as_str()
        .unwrap()
        .contains("unknown function"));
}

fn data_err(dir: &Path, args: &[&str]) -> Value {
    let out = kalq(dir).arg("--json").args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn plugins_survive_restart_and_unknown_without_install() {
    let (_d, p) = project();
    let e = data_err(&p, &["query", "SELECT discount(1, 0.1, 2)"]);
    assert_eq!(e["error"]["code"], "engine");
    install(&p);
    // each kalq invocation is a fresh process: functions are re-registered on open
    let v = data(&p, &["query", "SELECT npv_rate(0.05, 105.0) AS x"]);
    assert!((v["rows"][0][0].as_f64().unwrap() - 100.0).abs() < 1e-9);
}

#[test]
fn plugin_install_wat_only_and_prebuilt_example() {
    let (_d, p) = project();
    let src = p.join("wat-only");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(
        src.join("plugin.toml"),
        include_str!("../../plugins/examples/finance-udf/plugin.toml"),
    )
    .unwrap();
    std::fs::write(
        src.join("plugin.wat"),
        include_str!("../../plugins/examples/finance-udf/plugin.wat"),
    )
    .unwrap();
    kalq(&p)
        .args(["plugin", "install", src.to_str().unwrap()])
        .assert()
        .success();
    assert!(!src.join("plugin.wasm").exists());
    assert_eq!(
        std::fs::read(p.join("plugins/finance/plugin.wasm")).unwrap(),
        wat::parse_file(src.join("plugin.wat")).unwrap()
    );
    let q = data(&p, &["query", "SELECT discount(100, 0.05, 3)"]);
    assert!((q["rows"][0][0].as_f64().unwrap() - 100.0 / 1.05_f64.powi(3)).abs() < 1e-10);

    let (_other, other) = project();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/examples/finance-udf");
    kalq(&other)
        .args(["plugin", "install", example.to_str().unwrap()])
        .assert()
        .success();
    let q = data(&other, &["query", "SELECT discount(100, 0.05, 3)"]);
    assert!((q["rows"][0][0].as_f64().unwrap() - 100.0 / 1.05_f64.powi(3)).abs() < 1e-10);
}

#[test]
fn plugin_scaffold_is_installable_and_vectorised() {
    let (_d, p) = project();
    kalq(&p).args(["plugin", "new", "demo"]).assert().success();
    assert!(p.join("demo/README.md").is_file());
    kalq(&p)
        .args(["plugin", "install", "demo"])
        .assert()
        .success();
    let q = data(&p, &["query", "SELECT demo_identity(42)"]);
    assert_eq!(q["rows"][0][0], 42.0);
    kalq(&p).args(["plugin", "new", "demo"]).assert().failure();
}

#[test]
fn plugin_scaffold_does_not_require_a_project_or_allow_path_traversal() {
    let dir = tempfile::tempdir().unwrap();
    kalq(dir.path())
        .args(["plugin", "new", "standalone"])
        .assert()
        .success();
    assert!(dir.path().join("standalone/plugin.toml").is_file());
    assert!(!dir.path().join("project.yaml").exists());
    kalq(dir.path())
        .args(["plugin", "new", "../escape"])
        .assert()
        .failure();
}
