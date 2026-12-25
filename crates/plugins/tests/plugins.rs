use kalq_engine::arrow::array::{ArrayRef, Float64Array, Int64Array};
use kalq_plugins::{Limits, Manifest, PluginRegistry};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
const MANIFEST: &str = include_str!("../examples/finance-udf/plugin.toml");
const FINANCE: &str = include_str!("../examples/finance-udf/plugin.wat");
fn registry(wat: &str, limits: Limits) -> (tempfile::TempDir, PluginRegistry) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plugin.toml"), MANIFEST).unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let mut r = PluginRegistry::new(limits).unwrap();
    r.load_dir(dir.path()).unwrap();
    (dir, r)
}
fn column(v: Vec<f64>) -> ArrayRef {
    Arc::new(Float64Array::from(v))
}
#[test]
fn malformed_manifests() {
    for text in [
        "",
        &MANIFEST.replace("api_version = 1", "api_version = 2"),
        &MANIFEST.replace("vectorised = true", "vectorised = false"),
        &MANIFEST.replace("net = false", "net = true"),
        &format!("{MANIFEST}\nunknown = true"),
    ] {
        assert!(Manifest::parse(text).is_err());
    }
    let m = Manifest::parse(&MANIFEST.replace(
        "[permissions]\nfs_read = []\nfs_write = []\nnet = false\nenv = []",
        "",
    ))
    .unwrap();
    assert!(m.permissions.fs_read.is_empty() && !m.permissions.net);
}
#[test]
fn million_rows_match_native() {
    let (_dir, r) = registry(FINANCE, Limits::default());
    let n = 1_000_000;
    let rate = column(vec![0.05; n]);
    let value = column((0..n).map(|i| i as f64).collect());
    let start = Instant::now();
    let native: Vec<_> = (0..n).map(|i| i as f64 / 1.05).collect();
    let native_ns = start.elapsed().as_nanos() as f64 / n as f64;
    let start = Instant::now();
    let result = r
        .call("finance", "npv_rate", &[rate.clone(), value.clone()])
        .unwrap();
    let ns = start.elapsed().as_nanos() as f64 / n as f64;
    eprintln!("1M rows: host {ns:.2} ns/row, native {native_ns:.2} ns/row, overhead {:.2} ns/row; ADR optimized expectation 1–3 ns/row; dev build, includes instantiation/fuel/timer", ns - native_ns);
    assert_eq!(
        result
            .as_any()
            .downcast_ref::<Float64Array>()
            .unwrap()
            .values()
            .as_ref(),
        native.as_slice()
    );
    let result = r
        .call(
            "finance",
            "discount",
            &[value, rate, Arc::new(Int64Array::from(vec![3; n]))],
        )
        .unwrap();
    for (i, x) in result
        .as_any()
        .downcast_ref::<Float64Array>()
        .unwrap()
        .values()
        .iter()
        .enumerate()
    {
        assert!((x - i as f64 / (1.05 * 1.05 * 1.05)).abs() < 1e-8);
    }
}
fn hostile(body: &str) -> String {
    format!(
        r#"(module (memory (export "memory") 1)
    (func (export "kalq_alloc") (param i32) (result i32) i32.const 1024)
    (func (export "kalq_free") (param i32 i32))
    (func (export "fn_npv_rate") (param i32 i32 i32 i32) (result i32) {body}))"#
    )
}
#[test]
fn traps_and_fuel_are_errors_and_host_survives() {
    for body in ["unreachable", "loop $forever br $forever end i32.const 0"] {
        let (_dir, r) = registry(
            &hostile(body),
            Limits {
                fuel: 1000,
                ..Limits::default()
            },
        );
        assert!(r
            .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
            .is_err());
    }
    let (_dir, r) = registry(FINANCE, Limits::default());
    assert!(r
        .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .is_ok());
}
#[test]
fn epoch_interrupts_and_memory_is_capped() {
    let (_dir, r) = registry(
        &hostile("loop $l br $l end i32.const 0"),
        Limits {
            fuel: u64::MAX,
            timeout: Duration::from_millis(10),
            ..Limits::default()
        },
    );
    assert!(r
        .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .is_err());
    let (_dir, r) = registry(
        FINANCE,
        Limits {
            memory_bytes: 32,
            ..Limits::default()
        },
    );
    assert!(r
        .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .is_err());
}
#[test]
fn wasi_cannot_open_without_preopen() {
    let wat = hostile(r#"
      i32.const 3 i32.const 0 i32.const 0 i32.const 6 i32.const 0 i64.const 2 i64.const 0 i32.const 0 i32.const 100 call $open
      i32.eqz if unreachable end i32.const 0"#)
        .replace("(module", r#"(module
        (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
        (data (i32.const 0) "secret")"#);
    let (dir, r) = registry(&wat, Limits::default());
    std::fs::write(dir.path().join("secret"), "private").unwrap();
    r.call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .unwrap();
}

#[test]
fn rejects_bad_batches_and_duplicate_plugins() {
    let (dir, mut r) = registry(FINANCE, Limits::default());
    assert!(r.load_dir(dir.path()).is_err());
    assert!(r.call("missing", "npv_rate", &[]).is_err());
    assert!(r.call("finance", "missing", &[]).is_err());
    assert!(r.call("finance", "npv_rate", &[column(vec![1.])]).is_err());
    assert!(r
        .call("finance", "npv_rate", &[column(vec![1.]), column(vec![])])
        .is_err());
    let nulls: ArrayRef = Arc::new(Float64Array::from(vec![None]));
    assert!(r
        .call("finance", "npv_rate", &[nulls, column(vec![1.])])
        .is_err());
    assert_eq!(
        r.call("finance", "npv_rate", &[column(vec![]), column(vec![])])
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn wasi_explicit_read_preopen_can_open() {
    let wat = hostile(r#"
      i32.const 3 i32.const 0 i32.const 0 i32.const 6 i32.const 0 i64.const 2 i64.const 0 i32.const 0 i32.const 100 call $open
      if unreachable end i32.const 0"#)
        .replace("(module", r#"(module
        (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
        (data (i32.const 0) "secret")"#);
    let (dir, _) = registry(&wat, Limits::default());
    std::fs::write(dir.path().join("secret"), "private").unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        MANIFEST.replace("fs_read = []", "fs_read = [\".\"]"),
    )
    .unwrap();
    let mut r = PluginRegistry::new(Limits::default()).unwrap();
    r.load_dir(dir.path()).unwrap();
    r.call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .unwrap();
}

#[test]
fn sliced_columns_preserve_offsets() {
    let (_dir, r) = registry(FINANCE, Limits::default());
    let rate = column(vec![99., 0.25, 0.5]).slice(1, 2);
    let values = column(vec![99., 10., 30.]).slice(1, 2);
    let result = r.call("finance", "npv_rate", &[rate, values]).unwrap();
    assert_eq!(
        result
            .as_any()
            .downcast_ref::<Float64Array>()
            .unwrap()
            .values()
            .as_ref(),
        &[8., 20.]
    );
}

#[test]
fn integer_batches_preserve_large_values() {
    let wat = r#"(module (memory (export "memory") 1)
      (global $heap (mut i32) (i32.const 1024))
      (func (export "kalq_alloc") (param $n i32) (result i32) (local $p i32)
        global.get $heap local.tee $p local.get $n i32.add global.set $heap local.get $p)
      (func (export "kalq_free") (param i32 i32))
      (func (export "fn_identity") (param $in i32) (param $n i32) (param i32) (param $out i32) (result i32)
        local.get $out local.get $in local.get $n i32.const 8 i32.mul memory.copy i32.const 0))"#;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
      name = "integers"
      version = "1"
      description = "identity"
      licence = "Apache-2.0"
      api_version = 1
      functions = [{ name = "identity", args = ["i64"], returns = "i64", vectorised = true }]
    "#,
    )
    .unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let mut r = PluginRegistry::new(Limits::default()).unwrap();
    r.load_dir(dir.path()).unwrap();
    let values = vec![i64::MIN, (1i64 << 54) + 1, i64::MAX];
    let input: ArrayRef = Arc::new(Int64Array::from(values.clone()));
    let output = r.call("integers", "identity", &[input]).unwrap();
    assert_eq!(
        output
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap()
            .values()
            .as_ref(),
        values.as_slice()
    );
}

#[test]
fn oversized_tables_are_rejected() {
    let wat = hostile("i32.const 0").replace("(module", "(module (table 10001 funcref)");
    let (_dir, r) = registry(&wat, Limits::default());
    assert!(r
        .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
        .is_err());
}

#[test]
fn manifest_function_help_is_optional_and_preserved() {
    let base = MANIFEST.replacen(", example = \"SELECT npv_rate(0.05, 105)\"", "", 1);
    let plain = Manifest::parse(&base).unwrap();
    assert!(plain.functions[0].description.is_empty());
    assert!(plain.functions[0].example.is_empty());
    let rich = base.replacen("name = \"npv_rate\"", "name = \"npv_rate\", description = \"One-period present value\", example = \"SELECT npv_rate(0.05, 105)\"", 1);
    let m = Manifest::parse(&rich).unwrap();
    assert_eq!(m.functions[0].description, "One-period present value");
    assert_eq!(m.functions[0].example, "SELECT npv_rate(0.05, 105)");
}

#[test]
fn call_errors_identify_plugin_and_expected_signature() {
    let (_dir, r) = registry(FINANCE, Limits::default());
    for args in [
        vec![column(vec![1.0])],
        vec![
            column(vec![0.05]),
            Arc::new(Float64Array::from(vec![None])) as ArrayRef,
        ],
        vec![
            column(vec![0.05]),
            Arc::new(kalq_engine::arrow::array::StringArray::from(vec!["text"])) as ArrayRef,
        ],
    ] {
        let error = format!("{:#}", r.call("finance", "npv_rate", &args).unwrap_err());
        assert!(
            error.contains("finance") && error.contains("npv_rate") && error.contains("F64"),
            "{error}"
        );
    }
}

#[test]
fn round_b_legacy_allocator_finance_artifact() {
    let legacy = FINANCE
        .replace("kalq_alloc", "dp_alloc")
        .replace("kalq_free", "dp_free");
    let (_dir, registry) = registry(&legacy, Limits::default());
    let out = registry
        .call(
            "finance",
            "discount",
            &[
                column(vec![100.0]),
                column(vec![0.05]),
                Arc::new(Int64Array::from(vec![3])),
            ],
        )
        .unwrap();
    assert!(
        (out.as_any()
            .downcast_ref::<Float64Array>()
            .unwrap()
            .value(0)
            - 100.0 / 1.05f64.powi(3))
        .abs()
            < 1e-9
    );
}

#[test]
fn permission_paths_reject_traversal_and_absolute() {
    for bad in ["\"/etc\"", "\"/\"", "\"..\"", "\"sub/../../etc\"", "\"\""] {
        let toml = MANIFEST.replace("fs_read = []", &format!("fs_read = [{bad}]"));
        assert!(Manifest::parse(&toml).is_err(), "accepted {bad}");
    }
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        let (dir, _) = registry(FINANCE, Limits::default());
        std::os::unix::fs::symlink(outside.path(), dir.path().join("escape")).unwrap();
        std::fs::write(
            dir.path().join("plugin.toml"),
            MANIFEST.replace("fs_read = []", "fs_read = [\"escape\"]"),
        )
        .unwrap();
        let mut r = PluginRegistry::new(Limits::default()).unwrap();
        r.load_dir(dir.path()).unwrap();
        assert!(r
            .call("finance", "npv_rate", &[column(vec![1.]), column(vec![2.])])
            .is_err());
    }
}
