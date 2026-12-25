//! Track F micro-benchmark (run: cargo run --release in bench/f_wasm_overhead).
//! 1. per-call overhead of a host->guest typed call (noop export)
//! 2. scalar-at-a-time UDF: one wasm call per row (the anti-pattern)
//! 3. vectorised UDF: one call per 64k-row batch, guest loops over linear memory
//!    (the Arrow-batch pattern), versus the same loop in native Rust.
//! Kernel: y = x * 2.5 + 1.0 over f64.
use std::time::Instant;
use wasmtime::*;

const WAT: &str = r#"
(module
  (memory (export "memory") 1600)          ;; 1600 * 64KiB = 100 MiB
  (func (export "noop"))
  (func (export "one") (param f64) (result f64)
    local.get 0 f64.const 2.5 f64.mul f64.const 1.0 f64.add)
  (func (export "batch") (param $ptr i32) (param $n i32)
    (local $end i32)
    local.get $ptr local.get $n i32.const 8 i32.mul i32.add local.set $end
    block $done loop $l
      local.get $ptr local.get $end i32.ge_u br_if $done
      local.get $ptr
      local.get $ptr f64.load f64.const 2.5 f64.mul f64.const 1.0 f64.add
      f64.store
      local.get $ptr i32.const 8 i32.add local.set $ptr
      br $l
    end end))
"#;

fn main() -> wasmtime::Result<()> {
    let n: usize = 10_000_000;
    let batch: usize = 65_536;
    let engine = Engine::default();
    let t0 = Instant::now();
    let module = Module::new(&engine, WAT)?;
    let compile = t0.elapsed();
    let mut store = Store::new(&engine, ());
    let t1 = Instant::now();
    let inst = Instance::new(&mut store, &module, &[])?;
    let instantiate = t1.elapsed();
    let noop = inst.get_typed_func::<(), ()>(&mut store, "noop")?;
    let one = inst.get_typed_func::<f64, f64>(&mut store, "one")?;
    let batchf = inst.get_typed_func::<(i32, i32), ()>(&mut store, "batch")?;
    let mem = inst.get_memory(&mut store, "memory").unwrap();

    // 1. noop call overhead
    let calls = 10_000_000u32;
    let mut per_call_ns = f64::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        for _ in 0..calls { noop.call(&mut store, ())?; }
        per_call_ns = per_call_ns.min(t.elapsed().as_nanos() as f64 / calls as f64);
    }

    let data: Vec<f64> = (0..n).map(|i| i as f64 * 0.001).collect();

    // 2. row-at-a-time
    let t = Instant::now();
    let mut acc = 0.0;
    for &x in &data { acc += one.call(&mut store, x)?; }
    let row_ms = t.elapsed().as_secs_f64() * 1e3;

    // 3. vectorised: copy batch into guest memory, call, copy back
    let mut out = vec![1f64; n];
    let mut vec_ms = f64::MAX;
    for _rep in 0..5 {
    let t = Instant::now();
    for (ci, chunk) in data.chunks(batch).enumerate() {
        let bytes: &[u8] = unsafe { std::slice::from_raw_parts(chunk.as_ptr() as *const u8, chunk.len() * 8) };
        mem.write(&mut store, 0, bytes)?;
        batchf.call(&mut store, (0, chunk.len() as i32))?;
        let dst = &mut out[ci * batch..ci * batch + chunk.len()];
        let dbytes: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut u8, dst.len() * 8) };
        mem.read(&store, 0, dbytes)?;
    }
    vec_ms = vec_ms.min(t.elapsed().as_secs_f64() * 1e3);
    }

    // 4. native
    // pre-faulted output buffer; best of 5 to reduce noise
    let mut nat = vec![1f64; n];
    let mut nat_ms = f64::MAX;
    for _ in 0..5 {
        let t = Instant::now();
        for (o, &x) in nat.iter_mut().zip(&data) { *o = x * 2.5 + 1.0; }
        nat_ms = nat_ms.min(t.elapsed().as_secs_f64() * 1e3);
    }
    std::hint::black_box(&nat);
    assert!((nat[n - 1] - out[n - 1]).abs() < 1e-9);

    println!("wasmtime 51, rows={n}, batch={batch}");
    println!("module compile (cranelift)       {:>10.2} ms", compile.as_secs_f64() * 1e3);
    println!("instantiate                      {:>10.3} ms", instantiate.as_secs_f64() * 1e3);
    println!("host->guest noop call            {:>10.1} ns/call", per_call_ns);
    println!("row-at-a-time UDF (1 call/row)   {:>10.1} ms  ({:.1} ns/row) [acc={acc:.0}]", row_ms, row_ms * 1e6 / n as f64);
    println!("vectorised UDF (1 call/64k rows) {:>10.1} ms  ({:.2} ns/row, incl. copy in/out)", vec_ms, vec_ms * 1e6 / n as f64);
    println!("native Rust loop                 {:>10.1} ms  ({:.2} ns/row)", nat_ms, nat_ms * 1e6 / n as f64);
    println!("vectorised wasm / native          {:>10.2} x", vec_ms / nat_ms);
    Ok(())
}
