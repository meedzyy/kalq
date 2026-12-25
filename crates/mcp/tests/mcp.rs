use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SALES: &str = "Category 1,Money Amount,Region,Qty\nYES,100,north,1\nNO,50,south,2\nYES,25.5,north,3\nYES,10,east,4\nNO,5,east,5\n";

fn project() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().to_path_buf();
    kalq_cli::ops::init(&p, Some("t")).unwrap();
    std::fs::write(p.join("sales.csv"), SALES).unwrap();
    let mut ctx = kalq_cli::Ctx::open(&p, &Default::default(), false).unwrap();
    kalq_cli::ops::import(
        &mut ctx,
        &kalq_cli::ops::ImportArgs {
            path: p.join("sales.csv").display().to_string(),
            name: Some("Sales".into()),
            ..Default::default()
        },
    )
    .unwrap();
    (d, p)
}

/// Spawn kalq-mcp, feed `msgs` (one per line), return parsed responses.
fn session(p: &Path, extra: &[&str], msgs: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kalq-mcp"))
        .arg("--project")
        .arg(p)
        .args(extra)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut si = child.stdin.take().unwrap();
        for m in msgs {
            writeln!(si, "{m}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn init() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}})
}

fn call(id: u64, name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
}

/// Run one tool call and return (isError, parsed envelope).
fn tool(p: &Path, extra: &[&str], name: &str, args: Value) -> (bool, Value) {
    let r = session(p, extra, &[init(), call(2, name, args)]);
    let res = &r[1]["result"];
    let text = res["content"][0]["text"].as_str().unwrap();
    (
        res["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

#[test]
fn initialize_handshake() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            init(),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        ],
    );
    assert_eq!(r.len(), 1, "notifications get no response");
    assert_eq!(r[0]["id"], 1);
    assert_eq!(r[0]["result"]["serverInfo"]["name"], "kalq-mcp");
    assert_eq!(r[0]["result"]["protocolVersion"], "2025-06-18");
    assert!(r[0]["result"]["capabilities"]["tools"].is_object());
}

#[test]
fn ping() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[json!({"jsonrpc":"2.0","id":"a","method":"ping"})],
    );
    assert_eq!(r[0]["id"], "a");
    assert_eq!(r[0]["result"], json!({}));
}

#[test]
fn tools_list_has_all_tools_with_schemas() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            init(),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        ],
    );
    let tools = r[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.iter().all(|name| name.starts_with("kalq_")));
    for n in [
        "kalq_tables",
        "kalq_describe",
        "kalq_head",
        "kalq_query",
        "kalq_eval",
        "kalq_import",
        "kalq_chart",
        "kalq_export",
        "kalq_analyze",
        "kalq_bundle",
    ] {
        assert!(names.contains(&n), "{n}");
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].is_string());
    }
}

#[test]
fn read_only_hides_and_blocks_writers() {
    let (_d, p) = project();
    let r = session(
        &p,
        &["--read-only"],
        &[
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            call(3, "kalq_export", json!({"table":"Sales","out":"x.csv"})),
        ],
    );
    let names: Vec<&str> = r[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        !names.contains(&"kalq_import")
            && !names.contains(&"kalq_export")
            && !names.contains(&"kalq_bundle")
    );
    assert_eq!(r[1]["result"]["isError"], true);
    let env: Value =
        serde_json::from_str(r[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(env["error"]["code"], "read_only");
    assert!(!p.join("x.csv").exists());
}

#[test]
fn read_only_blocks_save() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &["--read-only"],
        "kalq_eval",
        json!({"formula":"=SUM(Sales[Qty])","save":"t"}),
    );
    assert!(err);
    assert_eq!(env["error"]["code"], "read_only");
    let (err, env) = tool(
        &p,
        &["--read-only"],
        "kalq_chart",
        json!({"table":"Sales","mark":"bar","x":"Region","y":"Qty","agg":"sum","save":"c"}),
    );
    assert!(err);
    assert_eq!(env["error"]["code"], "read_only");
}

#[test]
fn read_only_allows_queries() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &["--read-only"],
        "kalq_query",
        json!({"sql":"SELECT COUNT(*) AS n FROM Sales"}),
    );
    assert!(!err);
    assert_eq!(env["data"]["rows"][0][0], 5);
}

#[test]
fn unknown_method_and_tool() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"nope"}),
            call(2, "kalq_nope", json!({})),
        ],
    );
    assert_eq!(r[0]["error"]["code"], -32601);
    assert_eq!(r[1]["error"]["code"], -32602);
}

#[test]
fn parse_error() {
    let (_d, p) = project();
    let mut child = Command::new(env!("CARGO_BIN_EXE_kalq-mcp"))
        .arg("--project")
        .arg(&p)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{{not json").unwrap();
    let out = child.wait_with_output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["error"]["code"], -32700);
}

#[test]
fn tables_describe_head() {
    let (_d, p) = project();
    let (_, t) = tool(&p, &[], "kalq_tables", json!({}));
    assert_eq!(t["data"][0]["name"], "Sales");
    let (_, d) = tool(&p, &[], "kalq_describe", json!({"table":"Sales"}));
    assert_eq!(d["data"]["row_count"], 5);
    let (_, h) = tool(&p, &[], "kalq_head", json!({"table":"Sales","n":2}));
    assert_eq!(h["data"]["row_count"], 2);
    let r = session(&p, &[], &[call(1, "kalq_describe", json!({}))]);
    assert_eq!(r[0]["error"]["code"], -32602);
}

#[test]
fn query_tool() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_query",
        json!({"sql":"SELECT SUM(\"Money Amount\") AS t FROM Sales"}),
    );
    assert!(!err);
    assert_eq!(env["ok"], true);
    assert_eq!(env["data"]["rows"][0][0], 190.5);
}

#[test]
fn query_tool_rejects_writes() {
    let (_d, p) = project();
    let target = p.join("leak.csv");
    let (err, env) = tool(
        &p,
        &[],
        "kalq_query",
        json!({"sql": format!("COPY (SELECT 1) TO '{}'", target.display())}),
    );
    assert!(err);
    assert_eq!(env["error"]["code"], "read_only");
    assert!(!target.exists());
    let (err, _) = tool(
        &p,
        &[],
        "kalq_query",
        json!({"sql":"SELECT 1; DROP VIEW Sales"}),
    );
    assert!(err);
}

#[test]
fn query_tool_sql_error_is_tool_error() {
    let (_d, p) = project();
    let r = session(&p, &[], &[call(1, "kalq_query", json!({"sql":"SELEC"}))]);
    assert!(r[0].get("error").is_none());
    assert_eq!(r[0]["result"]["isError"], true);
}

#[test]
fn eval_owner_example() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_eval",
        json!({"formula":"=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")"}),
    );
    assert!(!err);
    assert_eq!(env["data"]["value"], 135.5);
}

#[test]
fn eval_row_and_error() {
    let (_d, p) = project();
    let (_, env) = tool(
        &p,
        &[],
        "kalq_eval",
        json!({"formula":"=[@Qty]*2","table":"Sales","limit":2}),
    );
    assert_eq!(env["data"]["rows"].as_array().unwrap().len(), 2);
    let (err, env) = tool(&p, &[], "kalq_eval", json!({"formula":"=SUM(Sales[Qty"}));
    assert!(err);
    assert_eq!(env["error"]["code"], "formula");
    assert!(env["error"]["span"].is_object());
}

#[test]
fn read_only_eval_accepts_sql_row_expressions() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &["--read-only"],
        "kalq_eval",
        json!({"formula":"Qty * 2","syntax":"sql","table":"Sales","limit":2}),
    );
    assert!(!err, "{env}");
    assert_eq!(env["data"]["rows"], json!([[2], [4]]));
}

#[test]
fn read_only_eval_refuses_write_shaped_sql() {
    let (_d, p) = project();
    let leak = p.join("leak.csv");
    // Each refusal has one exact cause: the formula compiler refuses a second statement, and
    // the read-only SQL guard refuses the rest (not a generic compile or engine error).
    for (formula, expected) in [
        (
            format!("Qty + (SELECT 1); COPY (SELECT 1) TO '{}'", leak.display()),
            "formula",
        ),
        ("Qty + nextval('s')".to_string(), "read_only"),
        ("Qty + current_setting('threads')".to_string(), "read_only"),
        (
            "Qty + (SELECT count(*) FROM read_text('/etc/hostname'))".to_string(),
            "read_only",
        ),
    ] {
        let (err, env) = tool(
            &p,
            &["--read-only"],
            "kalq_eval",
            json!({"formula": formula, "syntax":"sql","table":"Sales"}),
        );
        assert!(err, "{formula}: {env}");
        assert_eq!(env["error"]["code"], expected, "{formula}: {env}");
        if expected == "read_only" {
            let message = env["error"]["message"].as_str().unwrap();
            assert!(message.contains("read-only"), "{formula}: {env}");
        }
    }
    let (err, env) = tool(
        &p,
        &["--read-only"],
        "kalq_eval",
        json!({"formula":"Qty * 2","syntax":"sql","table":"Sales","save":"Dbl"}),
    );
    assert!(err, "{env}");
    assert_eq!(env["error"]["code"], "read_only");
    assert!(!leak.exists());
    let y = std::fs::read_to_string(p.join("project.yaml")).unwrap();
    assert!(!y.contains("Dbl"), "{y}");
}

#[test]
fn eval_save_persists_between_calls() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            call(
                1,
                "kalq_eval",
                json!({"formula":"=[@Qty]*2","table":"Sales","save":"Dbl"}),
            ),
            call(
                2,
                "kalq_query",
                json!({"sql":"SELECT SUM(Dbl) FROM Sales__calc"}),
            ),
        ],
    );
    let env: Value =
        serde_json::from_str(r[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(env["data"]["rows"][0][0], 30);
}

#[test]
fn import_then_query_in_one_session() {
    let (_d, p) = project();
    std::fs::write(p.join("b.csv"), "a\n1\n2\n").unwrap();
    let r = session(
        &p,
        &[],
        &[
            call(
                1,
                "kalq_import",
                json!({"path": p.join("b.csv").display().to_string(), "name": "B"}),
            ),
            call(2, "kalq_query", json!({"sql":"SELECT SUM(a) FROM B"})),
        ],
    );
    let a: Value =
        serde_json::from_str(r[0]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(a["data"]["row_count"], 2);
    let b: Value =
        serde_json::from_str(r[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(b["data"]["rows"][0][0], 3);
}

#[test]
fn chart_returns_path() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_chart",
        json!({"table":"Sales","mark":"bar","x":"Region","y":"Qty","agg":"sum"}),
    );
    assert!(!err, "{env}");
    let path = env["data"]["path"].as_str().unwrap();
    assert!(Path::new(path).exists());
    assert!(path.ends_with("chart.html"));
}

#[test]
fn chart_relative_out_and_save() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_chart",
        json!({"table":"Sales","mark":"bar","x":"Region","y":"Qty","agg":"sum","save":"c1","out":"o/c1.html"}),
    );
    assert!(!err, "{env}");
    assert!(p.join("o/c1.html").exists());
    assert!(p.join("charts/c1.yaml").exists());
}

#[test]
fn export_tool_and_bundle() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_export",
        json!({"table":"Sales","out":"e.parquet"}),
    );
    assert!(!err);
    assert_eq!(env["data"]["rows"], 5);
    assert!(p.join("e.parquet").exists());
    let (err, env) = tool(&p, &[], "kalq_bundle", json!({"out":"b.zip"}));
    assert!(!err, "{env}");
    assert!(p.join("b.zip").exists());
}

#[test]
fn analyze_tool() {
    let (_d, p) = project();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_analyze",
        json!({"spec":{"kind":"describe","table":"Sales","column":"Qty"}}),
    );
    assert!(!err, "{env}");
    assert_eq!(env["data"]["count"], 5);
    let (err, env) = tool(
        &p,
        &[],
        "kalq_analyze",
        json!({"spec":{"kind":"montecarlo","distributions":[{"name":"a","dist":"normal","mean":10,"std":1}],"model":"a*2","n":2000,"seed":1}}),
    );
    assert!(!err, "{env}");
    assert!((env["data"]["mean"].as_f64().unwrap() - 20.0).abs() < 0.3);
    let r = session(
        &p,
        &[],
        &[call(1, "kalq_analyze", json!({"spec":{"kind":"bogus"}}))],
    );
    assert_eq!(r[0]["error"]["code"], -32602);
}

#[test]
fn project_from_env_var() {
    let (_d, p) = project();
    let mut child = Command::new(env!("CARGO_BIN_EXE_kalq-mcp"))
        .env("KALQ_PROJECT", &p)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        call(1, "kalq_tables", json!({}))
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["result"]["isError"], false);
}

#[test]
fn missing_project_is_tool_error_not_crash() {
    let d = tempfile::tempdir().unwrap();
    let r = session(
        d.path(),
        &[],
        &[
            call(1, "kalq_tables", json!({})),
            json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        ],
    );
    assert_eq!(r[0]["result"]["isError"], true);
    assert_eq!(r[1]["result"], json!({}));
}

#[test]
fn batch_request() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[json!([
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","id":2,"method":"ping"}
        ])],
    );
    assert_eq!(r[0].as_array().unwrap().len(), 2);
}

// ---------------------------------------------------------------- review 2 regressions

fn text_env(r: &Value) -> Value {
    serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn chart_spec_source_sql_cannot_run_copy() {
    let (d, p) = project();
    let leak = d.path().join("leak.csv");
    let bad = json!({"mark":"bar","encodings":{"x":{"field":"x"}},
        "source":{"sql": format!("SELECT 1 AS x; COPY (SELECT 42) TO '{}' (FORMAT CSV)", leak.display())}});
    for extra in [&["--read-only"][..], &[][..]] {
        let r = session(&p, extra, &[call(1, "kalq_chart", json!({"spec": bad}))]);
        assert_eq!(r[0]["result"]["isError"], true, "{extra:?}");
        assert!(!leak.exists());
    }
}

#[test]
fn read_only_chart_returns_html_inline_and_writes_nothing() {
    let (d, p) = project();
    let victim = d.path().parent().unwrap().join("kalq-victim-file");
    std::fs::write(&victim, "keep").unwrap();
    let r = session(
        &p,
        &["--read-only"],
        &[call(
            1,
            "kalq_chart",
            json!({
        "sql":"SELECT 1 AS x","mark":"bar","x":"x","out":"../kalq-victim-file"}),
        )],
    );
    let env = text_env(&r[0]);
    assert_eq!(env["ok"], true, "{env}");
    assert!(env["data"]["html"].as_str().unwrap().contains("<html"));
    assert!(env["data"]["path"].is_null());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    assert!(!p.join("output").exists());
    std::fs::remove_file(victim).unwrap();
}

#[test]
fn chart_out_must_stay_inside_project() {
    let (d, p) = project();
    let victim = d.path().parent().unwrap().join("kalq-victim-file2");
    std::fs::write(&victim, "keep").unwrap();
    for out in [
        "../kalq-victim-file2".to_string(),
        victim.display().to_string(),
    ] {
        let (err, env) = tool(
            &p,
            &[],
            "kalq_chart",
            json!({"sql":"SELECT 1 AS x","mark":"bar","x":"x","out":out}),
        );
        assert!(err);
        assert_eq!(env["error"]["code"], "forbidden");
    }
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    std::fs::remove_file(victim).unwrap();
}

#[cfg(unix)]
#[test]
fn symlink_escape_is_rejected() {
    let (_d, p) = project();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), p.join("link")).unwrap();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_export",
        json!({"table":"Sales","out":"link/x.csv"}),
    );
    assert!(err);
    assert_eq!(env["error"]["code"], "forbidden");
    assert!(!outside.path().join("x.csv").exists());
}

#[test]
fn bundle_is_contained_and_does_not_overwrite() {
    let (d, p) = project();
    let victim = d.path().parent().unwrap().join("kalq-victim-bundle");
    std::fs::write(&victim, "keep").unwrap();
    let (err, env) = tool(
        &p,
        &[],
        "kalq_bundle",
        json!({"out":"../kalq-victim-bundle"}),
    );
    assert!(err);
    assert_eq!(env["error"]["code"], "forbidden");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    std::fs::remove_file(victim).unwrap();
    std::fs::write(p.join("exists.zip"), "keep").unwrap();
    let (err, env) = tool(&p, &[], "kalq_bundle", json!({"out":"exists.zip"}));
    assert!(err);
    assert_eq!(env["error"]["code"], "exists");
    let (err, _) = tool(
        &p,
        &[],
        "kalq_bundle",
        json!({"out":"exists.zip","overwrite":true}),
    );
    assert!(!err);
}

#[test]
fn invalid_chart_name_writes_nothing_over_mcp() {
    let (d, p) = project();
    let (err, _) = tool(
        &p,
        &[],
        "kalq_chart",
        json!({"sql":"SELECT 1 AS x","mark":"bar","x":"x","save":"../victim"}),
    );
    assert!(err);
    assert!(!d.path().join("victim.html").exists());
    assert!(!p.join("output/../victim.html").exists());
}

#[test]
fn invalid_envelopes_get_32600() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            json!({"jsonrpc":"1.0","id":1,"method":"ping"}),
            json!({"jsonrpc":"2.0","id":{},"method":"ping"}),
            json!({"jsonrpc":"2.0","id":2,"method":5}),
            json!({"jsonrpc":"2.0","id":3,"method":"ping","params":7}),
            json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
            json!("just a string"),
            json!({"id":4,"method":"ping"}),
        ],
    );
    assert_eq!(r.len(), 7);
    for resp in &r {
        assert_eq!(resp["error"]["code"], -32600, "{resp}");
    }
    assert_eq!(r[0]["id"], 1);
    assert!(r[1]["id"].is_null());
}

#[test]
fn version_negotiation() {
    let (_d, p) = project();
    let ask = |v: &str| {
        let r = session(
            &p,
            &[],
            &[json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":v}})],
        );
        r[0]["result"]["protocolVersion"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(ask("2025-03-26"), "2025-03-26");
    assert_eq!(ask("2025-06-18"), "2025-06-18");
    assert_eq!(ask("2099-01-01"), "2025-06-18");
    assert_eq!(ask("2024-11-05"), "2025-06-18");
}

#[test]
fn bad_tool_arguments_are_32602_but_execution_errors_are_iserror() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            call(1, "kalq_describe", json!({})),
            call(2, "kalq_describe", json!({"table": 5})),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"kalq_tables","arguments":[1]}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{}}),
            call(5, "kalq_describe", json!({"table":"Ghost"})),
            call(6, "kalq_eval", json!({})),
        ],
    );
    assert_eq!(r[0]["error"]["code"], -32602);
    assert_eq!(r[1]["error"]["code"], -32602);
    assert_eq!(r[2]["error"]["code"], -32602);
    assert_eq!(r[3]["error"]["code"], -32602);
    assert_eq!(r[4]["result"]["isError"], true);
    assert_eq!(r[5]["error"]["code"], -32602);
}

#[test]
fn deep_model_does_not_crash_server() {
    let (_d, p) = project();
    let model = format!("{}1", "-".repeat(200_000));
    let r = session(
        &p,
        &[],
        &[
            call(
                1,
                "kalq_analyze",
                json!({"spec":{"kind":"montecarlo","distributions":[{"name":"a","dist":"normal","mean":0,"std":1}],"model":model,"n":10}}),
            ),
            json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        ],
    );
    assert_eq!(r.len(), 2, "server must survive");
    assert_eq!(r[0]["result"]["isError"], true);
    assert_eq!(r[1]["result"], json!({}));
}

// ---------------------------------------------------------------- kalq_run

fn venv_python() -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-projects/.venv/bin/python");
    p.exists().then_some(p)
}

fn session_py(p: &Path, extra: &[&str], msgs: &[Value]) -> Vec<Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kalq-mcp"));
    cmd.arg("--project").arg(p).args(extra);
    if let Some(py) = venv_python() {
        cmd.env("KALQ_PYTHON", py);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut si = child.stdin.take().unwrap();
        for m in msgs {
            writeln!(si, "{m}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn kalq_run_is_listed_and_hidden_in_read_only() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})],
    );
    let names: Vec<&str> = r[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"kalq_run"));
    let r = session(
        &p,
        &["--read-only"],
        &[json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})],
    );
    let names: Vec<&str> = r[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"kalq_run"));
}

#[test]
fn kalq_run_rejected_in_read_only_mode() {
    let (d, p) = project();
    let marker = d.path().join("pwned.txt");
    let code = format!("open({:?}, 'w').write('x')", marker.display().to_string());
    let r = session(
        &p,
        &["--read-only"],
        &[call(1, "kalq_run", json!({"lang":"python","code":code}))],
    );
    assert_eq!(r[0]["result"]["isError"], true);
    let env = text_env(&r[0]);
    assert_eq!(env["error"]["code"], "read_only");
    assert!(!marker.exists());
}

#[test]
fn kalq_run_python_with_input_and_saved_output() {
    let Some(_) = venv_python() else {
        eprintln!("skipping: example-projects/.venv/bin/python not present");
        return;
    };
    let (_d, p) = project();
    let r = session_py(
        &p,
        &[],
        &[
            call(
                1,
                "kalq_run",
                json!({"lang":"python","inputs":["Sales"],
            "code":"df = kalq.tables['Sales']\nprint(len(df))\nkalq.result(int(df['Qty'].sum()))\nkalq.output('big', df.query('Qty > 2'))",
            "save_output":"big"}),
            ),
            call(2, "kalq_query", json!({"sql":"SELECT COUNT(*) FROM big"})),
        ],
    );
    let env = text_env(&r[0]);
    assert_eq!(env["ok"], true, "{env}");
    assert_eq!(env["data"]["stdout"], "5\n");
    assert_eq!(env["data"]["value"], 15);
    assert_eq!(env["data"]["tables"][0]["saved_as"], "big");
    assert_eq!(text_env(&r[1])["data"]["rows"][0][0], 3);
}

#[test]
fn kalq_run_bad_arguments_are_32602() {
    let (_d, p) = project();
    let r = session(
        &p,
        &[],
        &[
            call(1, "kalq_run", json!({"code":"1"})),
            call(2, "kalq_run", json!({"lang":"python"})),
        ],
    );
    assert_eq!(r[0]["error"]["code"], -32602);
    assert_eq!(r[1]["error"]["code"], -32602);
}

#[test]
fn dashboard_tool_contract() {
    let defs = kalq_mcp::tool_defs(true);
    let tool = defs
        .iter()
        .find(|v| v["name"] == "kalq_dashboard")
        .expect("dashboard tool missing");
    assert_eq!(
        tool["inputSchema"]["properties"]["action"]["enum"],
        serde_json::json!(["list", "render"])
    );
}

#[test]
fn formula_authoring_tools_round_trip() {
    let (_d, p) = project();
    for (name, args) in [
        ("kalq_formula_catalog", json!({})),
        (
            "kalq_formula_validate",
            json!({"table":"Sales","formula":"=MEDIANIFS(Sales[Money Amount],Sales[Region],\"north\")"}),
        ),
        (
            "kalq_formula_complete",
            json!({"table":"Sales","text":"=SUM(Sales[","cursor":11}),
        ),
        (
            "kalq_formula_from_intent",
            json!({"table":"Sales","text":"median money amount where region is north"}),
        ),
        (
            "kalq_create_table",
            json!({"name":"NetSales","from":{"Table":"Sales"},"calc":[{"name":"Net","formula":"=[@Money Amount]*0.9"}],"filter":"=[@Money Amount]>50"}),
        ),
    ] {
        let (error, result) = tool(&p, &[], name, args);
        assert!(!error, "{name}: {result}");
        assert_eq!(result["ok"], true, "{name}: {result}");
    }
    let (error, result) = tool(
        &p,
        &[],
        "kalq_query",
        json!({"sql":"SELECT Net FROM NetSales"}),
    );
    assert!(!error, "{result}");
    assert_eq!(result["data"]["rows"][0][0], 90.);
    let (error, _) = tool(
        &p,
        &["--read-only"],
        "kalq_create_table",
        json!({"name":"Blocked","from":{"Table":"Sales"}}),
    );
    assert!(error);
}

#[test]
fn model_tool_shows_and_persists_layout_and_respects_read_only() {
    let (_d, p) = project();
    let (error, v) = tool(&p, &[], "kalq_model", json!({"action":"show"}));
    assert!(!error, "{v}");
    assert_eq!(v["data"]["tables"][0]["name"], "Sales");
    let (error, v) = tool(
        &p,
        &[],
        "kalq_model",
        json!({"action":"layout_save","positions":{"Sales":{"x":12,"y":24}}}),
    );
    assert!(!error, "{v}");
    let (_, value) = tool(&p, &[], "kalq_model", json!({"action":"show"}));
    assert_eq!(value["data"]["layout"]["Sales"]["x"], 12.0);
    let (error, _) = tool(
        &p,
        &["--read-only"],
        "kalq_model",
        json!({"action":"layout_save","positions":{"Sales":{"x":99,"y":99}}}),
    );
    assert!(error);
    let (_, value) = tool(&p, &[], "kalq_model", json!({"action":"show"}));
    assert_eq!(value["data"]["layout"]["Sales"]["x"], 12.0);
}
