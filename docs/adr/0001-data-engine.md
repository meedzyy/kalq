# ADR 0001: Data engine: DuckDB primary, Polars secondary, behind an engine-agnostic adapter

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/B-engine.md`

## Context

The core is in Rust and the product is CLI-first, with a Tauri desktop app later. We need an embedded analytical engine with these properties:

- fastest in class;
- handles 100M–1B rows out-of-core on an 8 GB laptop;
- broad SQL;
- strong connectors;
- Arrow interop with kernels and plugins;
- a path to WASM (HTML export, browser);
- an Apache-2.0-compatible licence.

## Options considered

1. DuckDB (duckdb-rs, C++ core).
2. Polars (Rust crate, lazy/streaming).
3. Apache DataFusion (Rust, arrow-rs native).
4. A DuckDB + Polars hybrid.

pandas was measured as a baseline only.

## Decision method

**Criteria and weights:**

| Criterion | Weight |
|---|---|
| Speed | 0.30 |
| Memory / out-of-core | 0.15 |
| Features / SQL | 0.15 |
| IO / connectors | 0.12 |
| Rust embeddability | 0.10 |
| Maturity | 0.08 |
| Binary size | 0.05 |
| WASM | 0.05 |

**Measurements:** 20 benchmark cells (8 tasks) at 10M, 50M and 100M rows, from Parquet and CSV. Each cell ran in a fresh process, reporting the median of 3 warm runs and the peak RSS. Out-of-core was tested with a 2 GB cap. The qualitative criteria come from web research dated 2026-11-21.

**Scoring:** min-max normalisation, then a weighted sum.

| Candidate | Weighted score |
|---|---|
| DuckDB+Polars | **0.753** |
| DuckDB | 0.587 |
| DataFusion | 0.559 |
| Polars | 0.136 |

**Pareto frontier** (speed against capability): DuckDB and DuckDB+Polars.

**Sensitivity:**

- Changing any single weight by ±30% never changes the winner: the hybrid wins 16 of 16 runs.
- Monte Carlo win rates:

| Weight distribution | Hybrid | DuckDB | DataFusion |
|---|---|---|---|
| Dirichlet around the base weights, concentration 30 | 90.7% | 7.0% | 2.3% |
| Concentration 10 | 74.2% | 16.6% | 9.3% |
| Uniform weights | 20.0% | 71.4% | 8.6% |

- DuckDB is in the winner in every scenario.
- Among single engines, DuckDB wins 59% against DataFusion's 41%.

**Key measurements:**

- At 10M rows, all three native engines are within about 1.5× of each other and 5–100× faster than pandas.
- Polars streaming is 3× faster on window functions.
- DuckDB is the most memory-frugal and is fastest on low-cardinality aggregation, conditional aggregation and join at 50–100M rows.
- DataFusion is fastest on high-cardinality and spilling group-bys: 6.6 s against 27.5 s at 50M rows with a 2 GB cap.
- A 2 GB cap made the 100M group-by faster than the default limits did: 32 s against 103 s on DuckDB.

## Decision

**DuckDB is the primary engine.** It is embedded via duckdb-rs with the `bundled` feature, and pinned to the 2.0 LTS line. It handles SQL and table plans, connectors and extensions, out-of-core execution and WASM.

**Polars is a secondary in-process engine, behind a cargo feature.** It handles interactive column-formula recalc, windows and scans (ADR-0002), and DataFrame transforms. Its version is pinned and its API is wrapped thinly, because the Polars Rust API is unstable.

**Both sit behind an engine-agnostic adapter** with Arrow in and out. The pipeline is IR → logical plan → backend. DataFusion stays a documented, swap-ready alternative.

**Defaults:**

- DuckDB `memory_limit` at about 30% of physical RAM.
- A project-local `temp_directory`.
- `preserve_insertion_order=false` for large aggregations.

## Consequences

**Positive:**

- The broadest SQL and connector set from day one.
- The most mature spilling.
- Official WASM support for portable HTML bundles.
- Best-of-both speed through routing.

**Negative:**

- A C++ build. Build time is slow, Windows MSVC has path-length issues (workaround: `DUCKDB_DISABLE_UNITY`), and httpfs does not work on Windows in duckdb-rs.
- An estimated 45–75 MB of binary size for both engines.
- arrow-rs is pinned to DuckDB's version (arrow 60), which must be coordinated with Polars and the kernels' Arrow IPC.
- Two engines to test: correctness must be cross-checked with differential tests.
- Extensions download at runtime unless statically linked.

**Re-evaluate and switch to DataFusion** (Rust-native, Apache-2.0) if any of these happen:

- the C++ toolchain, Windows build or binary size becomes blocking;
- the Arrow version pinning becomes untenable;
- we need custom planner or optimiser extensibility for the formula IR.

**Follow-ups:**

- Rust-level benchmarks in M1 (the crates, not the Python bindings).
- Measure real binary size with our feature set.
- A 1B-row run on a machine with more disk.

## Decision
For v0.1, ship **DuckDB only**, behind the `dp-engine` adapter. The Polars secondary engine is deferred to after v0.1 behind a cargo feature, because its crate is still 0.x and its advantage depends on the weights. The engine defaults to `memory_limit` ≈ 30% of RAM plus a spill `temp_directory`.
