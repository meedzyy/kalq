# ADR 0005: Plugins and kernels: wasmtime components for sandboxed plugins, Arrow-IPC subprocess kernels

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/F-plugins-kernels.md`

## Context
The spec (§4.6, §5) wants plugins for functions, importers, exporters and visuals, with a permission manifest. It wants language kernels (Python, R, Julia and JS in MVP; C, C++, C# and Lean 4 later) that cannot crash the app, and data exchange via Arrow. The core is Rust over DuckDB (DuckDB 2.0 LTS released 2026-10-21). We need the simplest architecture that is still safe and fast.

## Options considered
wasmtime + WASI component model/WIT; Extism; Wasmer/WASIX; native dylibs (C ABI / abi_stable); DuckDB loadable extensions; embedded interpreters (PyO3, extendr, jlrs, rquickjs); out-of-process Jupyter kernels; out-of-process kernels with a custom Arrow IPC protocol.

## Decision method
- **Criteria:** isolation, security (sandbox plus an enforceable manifest), per-call latency, bulk throughput, language reach, MVP simplicity, maturity (Nov 2026), licence. Scored **per role**, because the mechanisms are complementary:
  - **Role 1, sandboxed plugins.** Weights: security 20, isolation 15, latency 15, maturity 15, throughput 10, reach 10, simplicity 10, licence 5.
  - **Role 2, kernels.** Weights: reach 25, isolation 20, throughput 15, simplicity 15, maturity 10, security 5, latency 5, licence 5.
- **Measurements** (Apple M3 8 GB, heavily loaded, so values are pessimistic):
  - Arrow IPC encode is about 20 GB/s and decode is zero-copy.
  - Pipe streaming parent → kernel runs at 2.5–2.7 GB/s; round trip at 1.3–1.4 GB/s.
  - Warm-kernel round-trip latency floor is 0.16 ms.
  - Python kernel cold start is 0.12–0.26 s.
  - DuckDB 2.0.1: built-in expression 120 Mrows/s against a Python Arrow UDF at 1.0 Mrows/s.
  - wasmtime 51: instantiate about 0.1 ms; noop call 45–140 ns; vectorised UDF 1–3 ns/row including copies (1.9–3.4× native); row-at-a-time 47–118 ns/row.
- **Normalisation:** min-max per criterion, weighted sum (`bench/f_score.py`).
- **Results:**
  - Role 1: wasmtime components 74.2, Extism 71.3, subprocess 63.7, Wasmer 62.5.
  - Role 2: subprocess + Arrow IPC 79.0, Extism 70.4, wasmtime 62.5, Jupyter 61.3.
- **Pareto frontier:** {native dylib, wasmtime, Extism, subprocess + Arrow IPC}.
- **±30% sensitivity:** both winners hold in 16 of 16 perturbations.
- **Caveat:** if perf is modelled as a single criterion, subprocess narrowly wins Role 1. The wasmtime/Extism gap is about 3 points.

## Decision
1. **Language kernels are persistent subprocesses speaking AKP (Arrow Kernel Protocol).**
   - Transport: stdio frames carrying JSON-RPC 2.0 control messages and streaming Arrow IPC record batches.
   - Tables above 256 MB are passed as memory-mapped Arrow IPC files in `.cache/ipc/`.
   - One warm kernel per language per project, supervised and restartable, with interrupt support.
   - Build order: Python (uv-managed env), then R (nanoarrow), Julia (Arrow.jl), JS (Deno + apache-arrow).
   - Lean 4 through the leanprover-community JSON REPL. C# through an AKP helper on Apache.Arrow; .NET Interactive is deprecated, so no Jupyter kernel for C#.
   - A **Jupyter bridge** (`runtimelib`) follows for other languages.
2. **Sandboxed plugins are wasmtime (51.x) components** defined by a versioned WIT world `dataplat:plugin@0.1`.
   - MVP exports `function`: vectorised over Arrow IPC batches, one call per batch, exposed to SQL through a DuckDB `VArrowScalar` shim.
   - Target WASI 0.2 now. Adopt WASI 0.3 streams for importers and exporters next, and track WASI 1.0.
   - Limits: memory caps (ResourceLimiter), epoch-based timeouts, no ambient capabilities.
   - C/C++ hot numeric UDFs ship as WASM components (wasi-sdk + wit-bindgen).
3. **First-party analysis and IO functions are trusted in-process Rust UDFs** registered with DuckDB (`vscalar-arrow`, `vtab`).
4. **Permission manifest `plugin.toml` / `kernel.toml`, deny by default.**
   - Fields: `fs.read`, `fs.write` (globs relative to `${project}`), `net.http` (host:port allow-list), `env`, `secrets` (OS keychain, prompted once), `clock`, `random`, plus `[limits]` (`memory_mb`, `timeout_ms`, `max_rows`), integrity (`sha256`) and an optional signature (minisign).
   - Enforcement differs: WASM permissions are **enforced** through WASI capabilities. Kernel permissions are **declared and consented** in the MVP, with OS sandboxing later (Deno flags, Landlock/seccomp, Seatbelt, AppContainer).
5. **Not in MVP:** third-party native dylibs, embedded interpreters, third-party DuckDB loadable extensions, and Extism (the fallback if WIT tooling blocks us).

## Consequences
- **Positive:**
  - Crashes in Python/R/Julia or in plugins cannot take down the core.
  - One manifest format covers every kind of extension.
  - Arrow everywhere means no per-language serialisers.
  - The plugin ABI is a standard (WIT/WASI), not tied to DuckDB's internal ABI.
  - Kernels are about 200–400 LOC per language.
- **Negative:**
  - Kernel data crossing costs about 1 s per 1.3–2.7 GB. The planner must push filters and aggregates into DuckDB before handing data to kernels.
  - Per-row kernel UDFs inside SQL are deliberately not supported in the MVP.
  - Copying Arrow batches into WASM linear memory costs one copy per batch.
  - WASI 0.3 tooling outside Rust is still maturing, so non-Rust plugin authors may face friction.
  - Kernel sandboxing is advisory until OS-specific enforcement lands. Documentation must say so plainly.
- **Follow-ups:**
  - Write the AKP spec (frame layout, message schemas, version negotiation) as an RFC.
  - Write the WIT world draft and a sample C and Rust plugin.
  - Rerun `bench/f_*` on an idle machine and add regression thresholds.
