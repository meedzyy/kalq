# Track F: Plugins and language kernels

- **Date:** 2026-11-21
- **Status:** Research complete, feeds [ADR-0005](../adr/0005-plugins-kernels.md)
- **Scripts:**
  - `bench/f_arrow_ipc.py`: Arrow IPC overhead across a process boundary (measured)
  - `bench/f_wasm_overhead/`: wasmtime 51 call overhead and vectorised UDF throughput against native Rust (measured)
  - `bench/f_duckdb_udf.py`: DuckDB 2.0.1 built-in expressions against Python UDFs (measured)
  - `bench/f_score.py`: MCDA per role
  - `bench/g_crate_meta.py`: crate versions and licences

> **Measurement caveat.** All measurements ran on an Apple M3 with 8 GB RAM while other research tracks were compiling in parallel, with load averages between 20 and 77 on 8 cores. Absolute numbers are pessimistic and noisy. Ratios and orders of magnitude are what matter. Rerun on an idle machine before setting CI thresholds.

## 1. Question

Where should the boundary between in-process and out-of-process code sit? Which sandbox should run third-party plugins? How do Python, R, Julia and JS kernels exchange data with the Rust core? What is the simplest MVP that is also safe?

## 2. Landscape (versions checked 2026-11-21 on crates.io and the projects' sites)

| Mechanism | Version / status | Licence | Notes |
|---|---|---|---|
| **wasmtime** + WASI component model / WIT | 51.0.0 (2026-11-20). **WASI 0.3.0 ratified and released 2026-06-11.** Native `async`, `stream<T>`, `future<T>`; `wasi:io` removed. Wasmtime 46+ enables WASI 0.3 and component-model async by default. 0.3.1 (Aug 2026) added `map<K,V>`. **WASI 1.0 expected late 2026 or early 2027.** | Apache-2.0 WITH LLVM-exception | Reference implementation. Capability-based: no fs, net, env or clock unless the host grants it. `wit-bindgen` 0.63; Rust target `wasm32-wasip2`. Rust's 2026 project goals include first-class wasm components. ([wasi.dev P3](https://wasi.dev/releases/wasi-p3), [Bytecode Alliance](https://bytecodealliance.org/articles/WASI-0.3), [Rust goals 2026](https://rust-lang.github.io/rust-project-goals/2026/wasm-components.html)) |
| **Extism** | 1.41.0 (2026-10-09) | BSD-3 | Plugin framework over wasmtime with a byte-buffer ABI, PDKs for many languages, host functions, and a manifest with `allowed_hosts`, `allowed_paths`, memory limits and timeout. **Maintainers have declined to adopt the component model for now** ([issue #666](https://github.com/extism/extism/issues/666)). |
| **Wasmer** | 7.5.0 (2026-10-01) | MIT | Pushes WASIX (non-standard POSIX extensions). Component-model support trails wasmtime. |
| **Native dylib** (`libloading` 0.9, `abi_stable` 0.11, `stabby` 72) | Mature | ISC / MIT-Apache / EPL-2.0 OR Apache-2.0 | No isolation: a plugin crash or UB takes down the app. Rust has no stable ABI, so plugins must use the C ABI or `abi_stable`. `abi_stable`'s last release was 2023-10. |
| **DuckDB extensions and UDFs** | DuckDB **2.0.0 LTS (2026-10-21)**, 2.0.1 out. `duckdb-rs` 1.20001.0. | MIT | In-process. Rust scalar UDFs use the `vscalar` / `vscalar-arrow` features (`VScalar`, `VArrowScalar`); table functions use `vtab`. **C Extension API = stable, backward-compatible subset** (`extension-template-c`). `extension-template-rs` is still experimental. Community `quack-rs` exists. C# ExtensionKit appeared in 2026-03. Distributed extensions must be signed unless `allow_unsigned_extensions` is set. ([Rust functions docs](https://duckdb.org/docs/2.0/clients/rust/functions.html), [C# ExtensionKit](https://duckdb.org/2026/03/20/duckdb-extensionkit-csharp.html), [C template](https://github.com/duckdb/extension-template-c)) |
| **Embedded interpreters** (PyO3 0.30, extendr 0.9, jlrs 0.24, rquickjs 0.14, deno_core 0.413) | Mature to young | MIT/Apache | In-process: one bad C extension, GIL deadlock or Julia GC fault crashes the host. Each one also ties the binary to a language runtime. |
| **Jupyter messaging protocol** | v5.x, very mature. Rust client crates `jupyter-protocol` 2.0.3 and `runtimelib` 5.0.0 (nteract, BSD-3) | BSD-3 | ZeroMQ with 5 sockets (shell, iopub, stdin, control, heartbeat), HMAC-signed JSON, optional binary buffers. 100+ kernels exist (ipykernel, IRkernel, IJulia, `deno jupyter`, xeus-cpp, evcxr, lean4_jupyter). Outputs are MIME bundles, so it is **not a bulk-data protocol**. |
| **Custom subprocess + Arrow IPC** | Arrow IPC format stable since Arrow 1.0. Rust `arrow-ipc` 60.1.0. | Apache-2.0 | Arrow libraries exist for Python (pyarrow), R (arrow, nanoarrow), Julia (Arrow.jl), JS (apache-arrow 21.2), C/C++, C#, Go and Java. |

## 3. Measurements

### 3.1 Arrow IPC across a process boundary (`bench/f_arrow_ipc.py`, pyarrow 26.0.1)

Table: int64, float64, float64 and a short utf8 column; 65,536-row batches.

| Scenario | 2M rows (66 MB IPC) | 10M rows (330 MB IPC) |
|---|---|---|
| Encode to a preallocated buffer (pure codec) | 3.8 ms (17 GB/s) | 15.3 ms (**21.6 GB/s**) |
| Decode from buffer (zero-copy) | 0.1 ms | 0.5 ms (effectively free) |
| Encode to a growable buffer (realloc copies) | 5.6 ms | 650 ms (memory pressure on an 8 GB box) |
| Parent → kernel over an OS pipe, streaming batches (excluding spawn) | **2.7 GB/s** | **2.5 GB/s** |
| Round trip parent → kernel → parent over pipes, streaming (excluding spawn) | 1.4 GB/s | 1.3 GB/s |
| Persistent warm kernel, length-framed round trip, whole table buffered | 83.5 ms (0.8 GB/s) | 2.3 s (swapping; framing buffers 3 copies) |
| **Round-trip latency floor, 1k rows, warm kernel** | **0.16 ms** | 0.16 ms |
| Kernel memory-maps an IPC file and sums a column (excluding spawn) | 0.9 GB/s | 3.6 GB/s |
| **Python kernel cold start** (`python -c "import pyarrow"`) | **122–262 ms** | n/a |

What the numbers show:
1. Arrow's encode and decode are not the bottleneck: about 20 GB/s encode and zero-copy decode. **The cost is moving bytes through the kernel.** Pipes stream about 1.3–2.7 GB/s on this machine. Spawning a process costs 0.1–0.3 s, so **kernels must be persistent** (start once per session, restart on crash).
2. Moving 100M rows of the test table (about 3.3 GB) to Python and back would take about 2.5 s over pipes. That is acceptable for "run this notebook cell over a table", and wrong for a per-row UDF inside a query. **Policy:** push filters and aggregations into DuckDB first, and send kernels only what they need.
3. **Stream, don't buffer.** Streaming batch-by-batch beat the "frame the whole table" variant by up to 30× under memory pressure. The protocol must therefore stream record batches, with backpressure.
4. Large tables (more than about 256 MB) should go through **memory-mapped Arrow IPC files** in `.cache/` (the kernel maps them, so reads are zero-copy and page-cache shared). Small results go back inline on the pipe.

These numbers are consistent with published figures: Arrow Flight at about 3–6 GB/s ([Arrow blog](https://arrow.apache.org/blog/2019/10/13/introducing-arrow-flight/), [TU Delft Flight benchmark](https://repository.tudelft.nl/record/uuid:01bc0e27-5d91-4a3f-bdea-dfa01df3e5b9)), and shared-memory hand-off reaching tens of GB/s ([Arrow "Data wants to be free"](https://arrow.apache.org/blog/2025/02/28/data-wants-to-be-free/)).

### 3.2 WASM call overhead (`bench/f_wasm_overhead`, wasmtime 51, Cranelift, kernel `y = 2.5x + 1` over f64)

10M f64 rows, 65,536-row batches. Three runs on a contended machine; the range is shown.

| Measure | Result |
|---|---|
| Module compile (Cranelift, tiny module) | 18–28 ms (cache with `Module::serialize` / wasmtime's compilation cache) |
| Instantiate | **0.09–0.12 ms**, so per-query instantiation is affordable |
| Host → guest typed call (noop) | **45–140 ns/call** (contended; uncontended wasmtime calls are typically tens of ns) |
| Row-at-a-time UDF (one wasm call per row) | 47–118 ns/row (0.47–1.18 s per 10M rows) |
| **Vectorised UDF** (one call per 64k batch, including copying the batch into and out of linear memory) | **0.95–2.9 ns/row (9.5–29 ms per 10M rows)** |
| Native Rust loop (auto-vectorised NEON) | 0.28–1.55 ns/row |
| **Vectorised wasm / native** | **1.9–3.4×** (the hand-written WAT is scalar; compilers emitting wasm SIMD128 narrow the gap) |

What the numbers show:
- **Vectorise or die.** Row-at-a-time calls are 40–50× slower than batch calls. The plugin ABI must take an Arrow batch per call.
- Vectorised, a WASM UDF processes 10M rows in about 10–30 ms. That is ~350–1000 Mrows/s, faster than DuckDB's built-in expression throughput in §3.3 (120 Mrows/s for the whole query), so **sandboxing costs little at query level**.
- Compared with a Python Arrow UDF inside DuckDB (§3.3, ~1 Mrows/s), WASM is about **two to three orders of magnitude faster**, and it is sandboxed.

### 3.3 DuckDB UDF boundary (`bench/f_duckdb_udf.py`, DuckDB 2.0.1, 10M rows, 8 threads)

| Expression | Time | Throughput |
|---|---:|---:|
| Built-in SQL `sum(x*2.5+1)` | 83 ms | **120 Mrows/s** |
| Python **Arrow** (vectorised) UDF | 10.2 s | 1.0 Mrows/s |
| Python **native** (row-at-a-time) UDF (extrapolated from 1M rows) | 12.8 s | 0.8 Mrows/s |

In-process Python UDFs are about **120× slower** than built-in SQL on this run, which was contended. DuckDB's docs say Arrow UDFs are "much more efficient" than native ones ([docs](https://duckdb.org/docs/2.0/clients/python/function)), and one third-party blog measured 26.7 s for a native UDF against 3 s for an Arrow UDF on 10M rows ([bnm3k](https://bnm3k.github.io/blog/duckdb-jit-udfs-numba)). The direction is clear: **hot functions belong in SQL, in Rust as `VArrowScalar` UDFs, or in WASM, not in Python callbacks inside queries.**

## 4. Scoring (per role; weighted, normalised, Pareto, ±30%)

These mechanisms are complementary, so `bench/f_score.py` scores them **separately for two roles**. Criteria (1–5, evidence above): isolation, security (sandbox plus an enforceable manifest), per-call latency, bulk throughput, language reach, MVP simplicity, maturity in Nov 2026, and licence.

**Role 1: sandboxed function / importer / exporter / visual plugins.** Weights: security 20, isolation 15, latency 15, maturity 15, throughput 10, reach 10, simplicity 10, licence 5.

| Option | Score |
|---|---:|
| **wasmtime + WIT components** | **74.2** |
| Extism | 71.3 |
| subprocess + Arrow IPC | 63.7 |
| Wasmer | 62.5 |
| Jupyter kernel | 50.0 |
| native dylib | 44.2 |
| embedded interpreter | 34.2 |
| DuckDB loadable extension | 33.8 |

**Role 2: language kernels (Python, R, Julia, JS…).** Weights: reach 25, isolation 20, throughput 15, simplicity 15, maturity 10, security 5, latency 5, licence 5.

| Option | Score |
|---|---:|
| **subprocess + Arrow IPC (stdio)** | **79.0** |
| Extism | 70.4 |
| wasmtime components | 62.5 |
| Jupyter kernel | 61.3 |
| Wasmer | 55.8 |
| native dylib | 46.7 |
| embedded interpreter / DuckDB extension | 27.5 |

- **Pareto frontier** (latency + throughput against isolation, security, reach, simplicity and maturity): {native dylib, **wasmtime components**, Extism, **subprocess + Arrow IPC**}. Native dylib is fast but unsafe. wasmtime is the fast, safe option. Subprocess + Arrow IPC has the widest reach and is the simplest.
- **±30% sensitivity:** wasmtime holds Role 1 in **16 of 16** perturbations, and subprocess + Arrow IPC holds Role 2 in **16 of 16**.
- **Honesty note.** An earlier version of the script used one combined "perf" criterion. With that, subprocess + Arrow IPC narrowly won Role 1 (71.7 against Extism 70.4 against wasmtime 65.8). Splitting perf into latency and throughput reflects that functions are called per batch *inside* queries, where a 0.16 ms process round trip per batch matters. The Role 1 result therefore depends on how perf is modelled. The wasmtime–Extism gap (about 3 points) is also small. Extism remains a credible fallback if WIT tooling proves painful.

## 5. How each language fits

| Language | MVP path | Later / alternative | Why |
|---|---|---|---|
| **Python** | Persistent subprocess kernel speaking AKP (below) with `pyarrow`. Environment managed by `uv` per project (`kernels/python/pyproject.toml`). | Jupyter bridge to `ipykernel`; `componentize-py` WASM functions (large, about 10s of MB) | Biggest ecosystem, and crash isolation from C extensions |
| **R** | Subprocess AKP kernel using the `nanoarrow` (light) or `arrow` R package | Jupyter bridge to IRkernel | extendr in-process was rejected because R's longjmp error model crashes hosts |
| **Julia** | Subprocess AKP kernel with `Arrow.jl`, **kept warm** (time-to-first-execution is seconds) | Jupyter bridge to IJulia; `jlrs` embedding rejected for crash isolation | Same as R |
| **JS / TS** | Subprocess **Deno** kernel with `apache-arrow` (permissions flags map onto our manifest) | WASM functions via `jco componentize` (StarlingMonkey) | Deno's `--allow-net/--allow-read` give OS-free sandboxing for kernels |
| **C / C++** | **WASM component** built with wasi-sdk + `wit-bindgen c` for hot numeric UDFs (sandboxed, near native when vectorised) | Trusted native DuckDB extension (C API, signed); xeus-cpp Jupyter kernel for notebooks | Matches the spec: "C/C++ for hot numeric UDFs via WASM" |
| **C#** | AKP subprocess using the `Apache.Arrow` NuGet package | `componentize-dotnet` (experimental) for WASM; DuckDB.ExtensionKit for trusted extensions | **Microsoft deprecated Polyglot Notebooks / .NET Interactive in Feb–Apr 2026** ([The Register](https://theregister.com/2026/02/12/polyglot_notebooks_deprecation)), so don't depend on a .NET Jupyter kernel |
| **Lean 4** | Subprocess using **leanprover-community/repl** (JSON over stdin/stdout, environments, pickling) to check "verified formula" proofs. This is control-plane only, with no bulk data. | Lean → C → wasi-sdk → WASM for verified executable functions (experimental) | The REPL already fits our stdio JSON model ([repl README](https://raw.githubusercontent.com/leanprover-community/repl/master/README.md)) |
| **Rust** (third-party) | WASM component (`cargo component` / `wasm32-wasip2`) | Signed native plugin, first-party only | Same sandbox for everyone |

## 6. Recommended MVP architecture

```
                       ┌──────────── core (Rust, in-process, trusted) ─────────────┐
 SQL / formulas ──────►│ DuckDB 2.x  ◄── first-party Rust UDFs (VScalar/VArrowScalar, │
                       │                 vtab) from crates `analysis`, `io`         │
                       │      ▲ VArrowScalar shim per plugin function               │
                       │      │ Arrow batch ⇄ linear memory                         │
                       │ plugin-host: wasmtime 51 (component model, WASI 0.2/0.3)   │
                       │      • fuel/epoch timeouts • memory caps • no ambient caps │
                       └──────┬─────────────────────────────────────────────────────┘
                              │ stdio: AKP = length-prefixed JSON-RPC control frames
                              │        + Arrow IPC record-batch streams (+ mmap files)
              ┌───────────────┼────────────────┬───────────────┬──────────────┐
          python kernel    R kernel        julia kernel     deno kernel    lean repl
          (uv env)         (nanoarrow)     (Arrow.jl, warm) (apache-arrow) (JSON only)
```

**1. Kernels: "AKP" (Arrow Kernel Protocol), built first because it is simplest.**
- Transport: the child's stdin/stdout (stderr goes to the log). Each frame is `u32 kind | u64 len | payload`. `kind` is either a JSON-RPC 2.0 message (`execute`, `put_table`, `get_table`, `interrupt`, `shutdown`, `complete`, `inspect`) or an Arrow IPC stream chunk tied to a request id. Unix domain sockets or Windows named pipes come later when stdio is needed for user output.
- Tables above a threshold (default 256 MB) are passed as paths to Arrow IPC **files** in `.cache/ipc/`, which the kernel memory-maps (zero-copy).
- Output: MIME bundles (text/plain, text/html, image/png, application/vnd.dataplat.viz+json) plus named Arrow tables written back to the catalog.
- Lifecycle: one warm kernel per language per project. Supervised, with crash → restart and a structured error, and interrupt via signal or control frame. This matches spec §5.
- Each language helper is about 200–400 LOC (Python first, then R, Julia, Deno). The host side is a single Rust crate, `kernels`.
- **Jupyter bridge (M5+)**: a generic adapter (using `runtimelib`) that drives any Jupyter kernel. Data is exchanged through the same IPC/Parquet files, and code snippets load them. This gives us 100+ languages at low cost.

**2. WASM function plugins, second.**
- WIT world `dataplat:plugin@0.1` exports `function` (`describe() -> list<signature>`, `call(name, arrow-ipc-batch) -> result<arrow-ipc-batch, error>`). One call per DuckDB vector or 64k batch, never per row.
- The host registers each exported function as a DuckDB `VArrowScalar`, so `SELECT geo_distance(a,b,c,d) FROM t` just works.
- Target WASI 0.2 (`wasm32-wasip2`) now for toolchain breadth. Adopt 0.3 async for importers and exporters (streams) once language toolchains catch up, and track WASI 1.0.

**3. Later, in this order:** importer/exporter plugins (WIT `resource reader { schema, next }`, granted preopened directories or `wasi:http` hosts); visual plugins (a JS bundle that registers a `viz-spec` mark type, run in a sandboxed iframe in the Tauri webview); native plugins (first-party or signed only, C ABI, for things WASM cannot do yet, such as GPU work).

### 6.1 Permission manifest (`plugin.toml`, deny by default)

```toml
[plugin]
id        = "org.example.geo-tools"
name      = "Geo tools"
version   = "0.3.1"
api       = "dataplat:plugin@0.1"        # WIT world + semver; host refuses unknown majors
kinds     = ["function"]                 # function | importer | exporter | visual | kernel
component = "geo_tools.wasm"
sha256    = "9f2c…"                      # checked on load
signature = "minisign:RWQ…"              # optional now; required for the registry later
licence   = "Apache-2.0"

[[function]]
name       = "geo_distance"
args       = ["DOUBLE", "DOUBLE", "DOUBLE", "DOUBLE"]
returns    = "DOUBLE"
volatility = "immutable"                 # immutable | stable | volatile (affects caching)

[permissions]                            # everything absent = denied
fs.read    = ["${project}/data/**"]      # mapped to WASI preopens (read-only)
fs.write   = []                          # e.g. ["${project}/.cache/geo/**"]
net.http   = ["api.example.com:443"]     # wasi:http outgoing allow-list
env        = []                          # named env vars only
secrets    = ["GEO_API_KEY"]             # read from OS keychain via host fn, user prompt once
clock      = true
random     = true

[limits]
memory_mb   = 256                        # wasmtime ResourceLimiter
timeout_ms  = 5000                       # epoch interruption
max_rows    = 10_000_000
```

Kernels use `kernel.toml` with the same `[permissions]` table plus `command = ["python", "-m", "dataplat_kernel"]`, `env = { manager = "uv", lock = "uv.lock" }` and `protocol = "akp/1" | "jupyter/5.3"`.

**Enforcement differs by mechanism.** WASM permissions are **enforced** by capability (WASI). For kernels in the MVP they are **declared and consented** (the user approves on first run). Hard enforcement follows per OS: Deno flags for JS, Linux Landlock + seccomp, macOS Seatbelt profiles, and Windows AppContainer / Job objects. Docs must say plainly that kernels run user code with user privileges.

## 7. Recommendation (summary)
1. **Kernels = persistent subprocesses speaking AKP** (length-prefixed JSON-RPC + streaming Arrow IPC over stdio, with mmap'd IPC files above 256 MB). Python first, then R, Julia and Deno. Lean 4 through its JSON REPL. A Jupyter bridge comes later. Measured: 1.3–2.7 GB/s streaming, 0.16 ms round-trip latency, 0.1–0.3 s cold start, so keep kernels warm.
2. **Sandboxed plugins = wasmtime 51 components (WIT, WASI 0.2 now → 0.3/1.0)** with a deny-by-default `plugin.toml` manifest. Functions are vectorised over Arrow batches and exposed to SQL through DuckDB `VArrowScalar` shims.
3. **First-party analysis functions are in-process Rust UDFs registered with DuckDB** (`vscalar-arrow`, `vtab`). They are trusted and are the fastest path.
4. **Not in MVP:** native third-party dylibs, embedded Python/R/Julia, DuckDB loadable extensions from third parties (ties the plugin ABI to the engine and has no isolation), and Extism (credible, but outside the WIT standard; kept as fallback).

## Sources
- WASI 0.3: <https://wasi.dev/releases/wasi-p3>, <https://bytecodealliance.org/articles/WASI-0.3>, <https://wasi.dev/roadmap>, <https://component-model.bytecodealliance.org/design/migrating-to-p3.html>
- Rust 2026 goal, wasm components: <https://rust-lang.github.io/rust-project-goals/2026/wasm-components.html>
- Extism and the component model: <https://github.com/extism/extism/issues/666>, <https://docs.rs/crate/extism/latest>
- DuckDB 2.0: <https://duckdb.org/2026/10/21/announcing-duckdb-200>; Rust UDFs: <https://duckdb.org/docs/2.0/clients/rust/functions.html>; Python UDFs: <https://duckdb.org/docs/2.0/clients/python/function>; C extension template: <https://github.com/duckdb/extension-template-c>; C# ExtensionKit: <https://duckdb.org/2026/03/20/duckdb-extensionkit-csharp.html>
- DuckDB native vs Arrow UDF blog: <https://bnm3k.github.io/blog/duckdb-jit-udfs-numba>
- Arrow Flight / IPC throughput: <https://arrow.apache.org/blog/2019/10/13/introducing-arrow-flight/>, <https://repository.tudelft.nl/record/uuid:01bc0e27-5d91-4a3f-bdea-dfa01df3e5b9>, <https://arrow.apache.org/blog/2025/02/28/data-wants-to-be-free/>, <https://arxiv.org/html/2504.06151v1>
- Polyglot Notebooks deprecation: <https://theregister.com/2026/02/12/polyglot_notebooks_deprecation>, <https://www.devclass.com/databases/2026/02/14/microsoft-deprecates-polyglot-notebooks-developers-react/4091167>
- Lean 4 REPL: <https://raw.githubusercontent.com/leanprover-community/repl/master/README.md>, lean4_jupyter: <https://pypi.org/project/lean4-jupyter>
- crates.io API for every crate version and licence quoted (wasmtime, wasmtime-wasi, extism, wasmer, wit-bindgen, cargo-component, libloading, abi_stable, stabby, arrow-ipc, duckdb, jupyter-protocol, runtimelib, pyo3, extendr-api, jlrs, deno_core, rquickjs, lean-sys), 2026-11-21: <https://crates.io/api/v1/crates/>
