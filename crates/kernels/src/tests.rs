#![cfg(test)]
use super::*;
use kalq_engine::arrow::array::{Float64Array, Int64Array, StringArray};
use kalq_engine::arrow::datatypes::{DataType, Field, Schema};

fn python_spec() -> Option<KernelSpec> {
    let venv =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example-projects/.venv/bin/python");
    if !venv.exists() {
        eprintln!("SKIP: example-projects/.venv/bin/python missing (needs pyarrow+pandas)");
        return None;
    }
    let mut s = KernelSpec::new(Language::Python);
    s.executable = Some(venv);
    s.timeout = Duration::from_secs(60);
    Some(s)
}

fn table(rows: usize) -> Vec<RecordBatch> {
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("x", DataType::Float64, false),
        Field::new("g", DataType::Utf8, false),
    ]));
    let chunk = 65_536;
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < rows {
        let n = chunk.min(rows - i);
        out.push(
            RecordBatch::try_new(
                schema.clone(),
                vec![
                    Arc::new(Int64Array::from_iter_values((i..i + n).map(|v| v as i64))),
                    Arc::new(Float64Array::from_iter_values(
                        (i..i + n).map(|v| v as f64 * 0.5),
                    )),
                    Arc::new(StringArray::from_iter_values((i..i + n).map(|v| {
                        if v % 2 == 0 {
                            "a"
                        } else {
                            "b"
                        }
                    }))),
                ],
            )
            .unwrap(),
        );
        i += n;
    }
    out
}

fn rows(b: &[RecordBatch]) -> usize {
    b.iter().map(|x| x.num_rows()).sum()
}

#[test]
fn python_roundtrip_1m_rows_throughput_and_warm_reuse() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    let t = table(1_000_000);
    let mb = t.iter().map(|b| b.get_array_memory_size()).sum::<usize>() as f64 / 1e6;
    let code = "t = kalq.tables['T']\nkalq.output('copy', t)\nlen(t)";
    let t0 = Instant::now();
    let cold = m.run(&spec, code, vec![("T".into(), t.clone())]).unwrap();
    let cold_d = t0.elapsed();
    assert_eq!(cold.value, Some(json!(1_000_000)));
    assert_eq!(rows(&cold.tables[0].1), 1_000_000);
    assert_eq!(cold.tables[0].0, "copy");
    let t1 = Instant::now();
    m.run(&spec, code, vec![("T".into(), t)]).unwrap();
    let warm_d = t1.elapsed();
    let mbps = 2.0 * mb / warm_d.as_secs_f64();
    eprintln!(
        "1M rows, {mb:.1} MB: cold {cold_d:?}, warm {warm_d:?} round-trip => {mbps:.0} MB/s (in+out)"
    );
    assert!(warm_d < cold_d, "warm run must be faster than cold");
    assert!(mbps > 20.0, "throughput too low: {mbps}");
}

#[test]
fn python_output_value_namespace_and_stdout() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    let code = "import pandas as pd\nprint('hello')\ndf = kalq.tables['S']\n\
                agg = df.groupby('g', as_index=False)['x'].sum()\nkalq.output('agg', agg)\nx = 41\nx + 1";
    let out = m.run(&spec, code, vec![("S".into(), table(1000))]).unwrap();
    assert_eq!(out.value, Some(json!(42)));
    assert_eq!(out.stdout, "hello\n");
    let (name, b) = &out.tables[0];
    assert_eq!(name, "agg");
    assert_eq!(rows(b), 2);
    // state persists across runs (warm kernel)
    let out = m.run(&spec, "x * 2", vec![]).unwrap();
    assert_eq!(out.value, Some(json!(82)));
}

#[test]
fn python_exception_keeps_kernel_alive() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    m.run(&spec, "keep = 7", vec![]).unwrap();
    match m.run(&spec, "1/0", vec![]) {
        Err(KernelError::User {
            message, traceback, ..
        }) => {
            assert!(message.contains("ZeroDivisionError"));
            assert!(traceback.contains("Traceback"));
        }
        other => panic!("expected User error, got {other:?}"),
    }
    let out = m.run(&spec, "keep", vec![]).unwrap();
    assert_eq!(
        out.value,
        Some(json!(7)),
        "kernel state survived the exception"
    );
    assert!(matches!(
        m.run(&spec, "def (:", vec![]),
        Err(KernelError::User { .. })
    ));
}

#[test]
fn python_timeout_kills_and_restarts() {
    let Some(mut spec) = python_spec() else {
        return;
    };
    let mut m = KernelManager::new();
    m.run(&spec, "1", vec![]).unwrap();
    spec.timeout = Duration::from_millis(800);
    let t = Instant::now();
    assert!(matches!(
        m.run(&spec, "import time\ntime.sleep(30)", vec![]),
        Err(KernelError::Timeout(_))
    ));
    assert!(t.elapsed() < Duration::from_secs(10));
    spec.timeout = Duration::from_secs(60);
    assert_eq!(m.run(&spec, "2+2", vec![]).unwrap().value, Some(json!(4)));
}

#[test]
fn python_crash_restarts_transparently() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    assert!(matches!(
        m.run(&spec, "import os\nos._exit(3)", vec![]),
        Err(KernelError::Crashed { .. })
    ));
    assert_eq!(m.run(&spec, "1+1", vec![]).unwrap().value, Some(json!(2)));
}

#[test]
fn python_prints_cannot_corrupt_protocol() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    let code = "import sys, os\nprint('\\x00\\x00\\x00\\x05{\"id\"')\n\
                sys.stderr.write('to-stderr\\n')\nos.write(1, b'raw fd write\\n')\n'ok'";
    let out = m.run(&spec, code, vec![]).unwrap();
    assert_eq!(out.value, Some(json!("ok")));
    assert!(out.stdout.contains("\"id\""));
    assert!(out.stderr.contains("to-stderr"));
    assert!(out.stderr.contains("raw fd write"));
    assert_eq!(m.run(&spec, "3", vec![]).unwrap().value, Some(json!(3)));
}

#[test]
fn python_missing_executable_is_unavailable() {
    let mut spec = KernelSpec::new(Language::Python);
    spec.executable = Some("/nonexistent/python".into());
    let mut m = KernelManager::new();
    assert!(matches!(
        m.run(&spec, "1", vec![]),
        Err(KernelError::Unavailable { .. })
    ));
}

fn have(l: Language) -> bool {
    let ok = KernelManager::new()
        .available()
        .into_iter()
        .any(|(x, v)| x == l && v.is_some());
    if !ok {
        eprintln!("SKIP: {l:?} not installed");
    }
    ok
}

#[test]
fn node_basic_run_with_json_table_fallback() {
    if !have(Language::JavaScript) {
        return;
    }
    let spec = KernelSpec::new(Language::JavaScript);
    let mut m = KernelManager::new();
    let out = m
        .run(
            &spec,
            "console.log('hi'); const t = kalq.tables.T; \
             kalq.output('doubled', t.map(r => ({id: r.id, y: r.x * 2}))); t.length",
            vec![("T".into(), table(100))],
        )
        .unwrap();
    assert_eq!(out.value, Some(json!(100)));
    assert_eq!(out.stdout, "hi\n");
    assert_eq!(out.tables[0].0, "doubled");
    assert_eq!(rows(&out.tables[0].1), 100);
    assert!(matches!(
        m.run(&spec, "throw new Error('boom')", vec![]),
        Err(KernelError::User { .. })
    ));
    assert_eq!(m.run(&spec, "1+1", vec![]).unwrap().value, Some(json!(2)));
}

#[test]
fn r_and_julia_run_if_installed() {
    for (l, code) in [(Language::R, "1 + 1"), (Language::Julia, "1 + 1")] {
        if !have(l) {
            continue;
        }
        let mut m = KernelManager::new();
        match m.run(&KernelSpec::new(l), code, vec![]) {
            Ok(out) => assert_eq!(out.value, Some(json!(2))),
            // interpreter present but the arrow/JSON packages are not
            Err(KernelError::Unavailable { message, .. }) => eprintln!("SKIP {l:?}: {message}"),
            Err(e) => panic!("{l:?}: {e}"),
        }
    }
}

#[test]
fn available_lists_all_languages() {
    let a = KernelManager::new().available();
    assert_eq!(a.len(), 4);
}

#[test]
fn temp_files_are_deleted_after_run_and_shutdown() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    m.run(
        &spec,
        "kalq.output('o', kalq.tables['T'])",
        vec![("T".into(), table(1000))],
    )
    .unwrap();
    let dir = m.kernels[&Language::Python].dir.path().to_path_buf();
    let leftover: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("run") && n != "runner.py")
        .collect();
    assert!(
        leftover.is_empty(),
        "per-run table files must be removed: {leftover:?}"
    );
    // a failed run cleans up too
    let _ = m.run(&spec, "1/0", vec![("T".into(), table(10))]);
    assert!(std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .all(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            !n.starts_with("run") || n == "runner.py"
        }));
    m.shutdown();
    assert!(
        !dir.exists(),
        "kernel temp dir (runner script, stderr log) removed on shutdown"
    );
}

#[test]
fn python_kalq_chart_returns_marked_payload() {
    let Some(spec) = python_spec() else { return };
    let mut m = KernelManager::new();
    let code =
        "kalq.chart({'xAxis': {'type': 'category'}, 'yAxis': {}, 'series': [{'type': 'bar'}]}, \
                data={'k': ['a', 'b'], 'v': [1, 2]})";
    let out = m.run(&spec, code, vec![]).unwrap();
    let v = out.value.unwrap();
    assert_eq!(v["__kalq_chart__"]["series"][0]["type"], json!("bar"));
    assert_eq!(
        v["__kalq_chart__"]["dataset"]["source"],
        json!([["k", "v"], ["a", 1], ["b", 2]])
    );
    // a spec with a source passes through untouched
    let out = m
        .run(
            &spec,
            "kalq.chart({'mark': 'bar', 'encodings': {}, 'source': {'table': 'T'}})",
            vec![],
        )
        .unwrap();
    assert_eq!(
        out.value.unwrap()["__kalq_chart__"]["source"]["table"],
        json!("T")
    );
    // non-dict input is a user error, not a crash
    assert!(matches!(
        m.run(&spec, "kalq.chart(42)", vec![]),
        Err(KernelError::User { .. })
    ));
}

#[test]
fn node_kalq_chart_returns_marked_payload() {
    if !have(Language::JavaScript) {
        return;
    }
    let spec = KernelSpec::new(Language::JavaScript);
    let mut m = KernelManager::new();
    let out = m
        .run(
            &spec,
            "kalq.chart({xAxis:{type:'category',data:['A','B']},yAxis:{},series:[{type:'bar',data:[1,2]}]})",
            vec![],
        )
        .unwrap();
    assert_eq!(
        out.value.unwrap()["__kalq_chart__"]["series"][0]["data"],
        json!([1, 2])
    );
    assert!(matches!(
        m.run(&spec, "kalq.chart('nope')", vec![]),
        Err(KernelError::User { .. })
    ));
}

#[test]
fn read_frame_rejects_oversized_header() {
    let huge: [u8; 4] = u32::MAX.to_be_bytes();
    let mut cursor = std::io::Cursor::new(huge);
    let err = read_frame(&mut cursor).unwrap_err();
    assert!(err.contains("exceeds maximum"), "{err}");
}
