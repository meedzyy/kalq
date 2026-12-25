# Track B: Data engine (DuckDB / Polars / DataFusion / hybrid)

- **Date:** 2026-11-21
- **Status:** Research complete, feeds [ADR-0001](../adr/0001-data-engine.md)
- **Scripts:** `bench/gen_data.py`, `bench/engine_bench.py`, `bench/score.py`
- **Raw results:**
  - `bench/results/engine_results.{json,csv}` and `engine_run*.log`
  - `bench/results/score_engine.json`
  - `bench/results/pareto_engine.png`
- **Machine:** macOS (Darwin 25.5, Apple Silicon), 8 cores, 8 GB RAM, about 19 GB free disk. Python 3.12.13.
- **Versions:** DuckDB 2.0.1, Polars 2.1.0, DataFusion 55.0.0 (Python bindings), pandas 3.1.1, PyArrow 26.0.1.

## 1. Method

**Data.** `gen_data.py` writes a synthetic table modelled on the H2O db-benchmark. Columns:

- `id1`, `id2`: strings, 100 distinct values each.
- `id3`: string, N/10 distinct values (high cardinality).
- `id4`, `id5`: integers, 100 distinct values each.
- `id6`: integer, N/10 distinct values; the join key.
- `v1`, `v2`: integers.
- `v3`: float.
- `d`: date, spanning 11 years.
- `cat`: one of YES / NO / MAYBE, in proportions 30/50/20%.

Sizes written:

- **Fact tables (Parquet, zstd-3, 1M-row row groups):** 10M rows (155 MB), 50M (816 MB) and 100M (1.6 GB).
- **Dimension tables:** N/10 rows each, keyed by `id6`, holding `region` and `weight`.
- **CSV:** 10M rows (628 MB).

Total disk use was about 3.3 GB. All of it was deleted after the run.

**Tasks.** Every engine reads the Parquet files directly (lazy scan / view), so IO is part of the timing:

| Task | Query |
|---|---|
| csv_load | Load the 10M-row CSV fully into the engine's native in-memory table |
| pq_filter | `WHERE cat='YES' AND v3>80 AND id4<=50`, returning about 3% of rows as Arrow |
| gb_low | `GROUP BY id1`, 100 groups: SUM, AVG, COUNT |
| gb_high | `GROUP BY id3`, N/10 groups (1M / 5M / 10M result rows) |
| join | fact ⋈ dim on `id6` (dim = N/10 rows), then aggregate by region |
| window | `SUM(v3) OVER (PARTITION BY id1 ORDER BY d ROWS UNBOUNDED PRECEDING)`, then sum |
| sumifs | Grouped conditional sums: `SUM(CASE WHEN … THEN v3 END)` ×2 plus a conditional COUNT |
| topn | `ORDER BY v3 DESC, id3 LIMIT 100`, all columns |
| ooc_gb | gb_high at 50M/100M **with a 2 GB cap**: DuckDB `memory_limit='2GB'` plus temp_directory; DataFusion `FairSpillPool(2GB)` plus a disk manager; Polars streaming engine (it has no hard cap) |

Engine variants:

- `polars` means `collect(engine="in-memory")`.
- `polars_stream` means `collect(engine="streaming")`, which is the Polars 2.x default.
- pandas is a baseline at 10M rows only.

**Protocol.** Each (engine, task, size) cell runs in a fresh subprocess:

- 1 cold run, which includes engine warm-up.
- 3 warm runs; the median is reported.
- Peak RSS comes from `ru_maxrss`.
- An orchestrator samples RSS with psutil, with a 5.5 GB guard and a 420 s timeout.
- The three 100M `gb_high` cells that timed out were re-run with 1 warm run and a 1,500 s timeout. They are flagged `warm_runs=1` in the JSON.

## 2. Results (median warm time / peak RSS; **bold** = fastest)

| size | task | duckdb | polars (in-mem) | polars_stream | datafusion | pandas |
|---|---|---|---|---|---|---|
| 10M | csv_load | 0.820s / 0.96GB | 0.521s / 1.58GB | 0.643s / 1.64GB | **0.394s / 1.39GB** | 0.723s / 2.04GB |
| 10M | pq_filter | 0.065s / 0.29GB | 0.043s / 0.45GB | **0.042s / 0.46GB** | 0.058s / 0.60GB | 0.315s / 1.78GB |
| 10M | gb_low | **0.021s / 0.16GB** | 0.028s / 0.52GB | 0.025s / 0.50GB | 0.022s / 0.28GB | 0.179s / 1.04GB |
| 10M | gb_high | 0.187s / 1.13GB | 0.325s / 1.24GB | 0.166s / 0.76GB | **0.165s / 0.73GB** | 1.392s / 1.25GB |
| 10M | join | 0.092s / 0.31GB | 0.432s / 0.99GB | **0.085s / 0.52GB** | 0.113s / 0.57GB | 0.418s / 1.15GB |
| 10M | window | 0.653s / 0.82GB | 0.243s / 0.91GB | **0.216s / 0.96GB** | 0.638s / 1.11GB | 1.217s / 1.45GB |
| 10M | sumifs | 0.064s / 0.19GB | 0.056s / 0.79GB | **0.043s / 0.70GB** | 0.055s / 0.33GB | 0.355s / 1.47GB |
| 10M | topn | 0.102s / 0.34GB | 0.400s / 1.68GB | 0.096s / 1.12GB | **0.073s / 0.85GB** | 8.200s / 1.62GB |
| 50M | pq_filter | 0.268s / 0.84GB | **0.210s / 0.98GB** | 0.226s / 0.95GB | 0.298s / 1.32GB | – |
| 50M | gb_low | **0.092s / 0.27GB** | 0.320s / 1.64GB | 0.132s / 0.88GB | 0.093s / 0.77GB | – |
| 50M | gb_high | 3.531s / 2.93GB | 11.599s / 3.08GB | **2.672s / 2.64GB** | 3.534s / 1.51GB | – |
| 50M | join | **2.094s / 0.94GB** | 8.619s / 2.34GB | 2.346s / 1.26GB | 2.108s / 1.39GB | – |
| 50M | window | 16.814s / 1.42GB | 13.788s / 2.19GB | 15.647s / 1.88GB | **13.638s / 1.51GB** | – |
| 50M | sumifs | **0.574s / 0.42GB** | 1.912s / 1.85GB | 1.252s / 1.60GB | 0.663s / 0.83GB | – |
| 50M | topn | 2.162s / 0.93GB | 110.876s / 1.90GB | **1.633s / 1.13GB** | 1.829s / 1.24GB | – |
| 50M | ooc_gb (2 GB cap) | 27.517s / 1.22GB | 21.931s / 1.15GB† | 18.080s / 1.25GB† | **6.624s / 0.98GB** | – |
| 100M | gb_low | 0.865s / 0.45GB | 6.726s / 1.72GB | 1.254s / 1.01GB | **0.857s / 0.80GB** | – |
| 100M | gb_high (no cap) | 102.855s* / 0.95GB | **timeout >1500 s** | 97.170s* / 1.22GB | **51.387s / 0.96GB** | – |
| 100M | sumifs | **3.206s / 0.74GB** | 52.223s / 0.62GB | 5.246s / 0.93GB | 3.216s / 0.43GB | – |
| 100M | ooc_gb (2 GB cap) | 32.238s / 1.65GB | 107.536s / 1.21GB† | 89.591s / 1.28GB† | **29.035s / 1.09GB** | – |

\* = 1 warm run. † = the Polars variants both use the streaming engine for ooc_gb, because Polars has no hard cap. Nothing OOMed; the only failure was the Polars in-memory 100M high-cardinality group-by, which did not finish in 25 minutes.

Cold-run overhead (first query in a fresh process) is in `engine_results.csv`:

- DuckDB: typically +50–150 ms (extension and metadata init).
- DataFusion: +20–100 ms, plus about 0.2–0.6 s for context setup.
- Polars: near zero.

### Key observations

1. **At 10M rows all three Rust/C++ engines sit within about 1.5× of each other on most tasks.** Every one beats pandas by 5–100×; on topn the margin is 80×.
2. **The Polars streaming engine is the best Polars mode:**
   - in-memory topn at 50M: 111 s; streaming: 1.6 s;
   - in-memory join at 50M: 8.6 s; streaming: 2.3 s.
   - Polars wins outright on the 10M **window** task, at 0.22 s against about 0.65 s for DuckDB and DataFusion: 3× faster.
3. **DuckDB is most memory-frugal** on aggregations (gb_low at 0.16–0.45 GB; sumifs at 0.19–0.74 GB). It is fastest or tied on low-cardinality group-by, conditional aggregation and join at 50–100M rows.
4. **DataFusion is the fastest at high-cardinality and out-of-core group-by:**
   - 6.6 s against DuckDB's 27.5 s at 50M with a 2 GB cap;
   - 51 s against 103 s at 100M uncapped.
   - It also has the fastest CSV load.
5. **Memory caps help on an 8 GB laptop.** The 100M high-cardinality group-by ran *faster* with a 2 GB cap than with defaults:
   - DuckDB: 32 s against 103 s;
   - DataFusion: 29 s against 51 s.
   - With defaults (DuckDB uses 80% of RAM), the OS swaps and compresses memory. Explicit spilling to disk beats that. **Product implication:** set the engine memory limit to roughly 25–40% of physical RAM by default, not 80%.
6. **Polars out-of-core is the weakest.** At 100M it took 90 s against about 30 s. This matches the research finding that the Polars streaming engine does not spill group-bys or joins.

## 3. Qualitative research (web, accessed 2026-11-21)

| | DuckDB (`duckdb` crate) | Polars (`polars` crate) | DataFusion (`datafusion` crate) |
|---|---|---|---|
| Rust crate | 1.20001.0 (2026-11-20), wraps DuckDB 2.0.1 C API; `bundled` compiles C++ from source ([docs](https://duckdb.org/docs/2.0/clients/rust/overview.html), [crates.io](https://crates.io/api/v1/crates/duckdb)) | 0.55.2 (2026-08-06); Rust API breaks without deprecation ([versioning](https://docs.pola.rs/development/versioning)) | 55.3.0 (2026-11-17); the Rust library *is* the product; major release every about 10 weeks with an upgrade guide ([blog](https://datafusion.apache.org/blog/2026/08/25/datafusion-55.0.0)) |
| Arrow | `query_arrow` → arrow-rs RecordBatches, **pinned to arrow 60**; FFI copy likely ([Cargo.toml](https://raw.githubusercontent.com/duckdb/duckdb-rs/main/Cargo.toml)) | Own `polars-arrow`; arrow-rs interop via the C data interface | Native arrow-rs, zero conversion |
| Out-of-core | Spills for agg, join, sort and window; some holistic aggs can't spill ([tuning](https://duckdb.org/docs/2.0/guides/performance/how_to_tune_workloads.html)) | Streaming is the default in 2.0; spilling partial (no join or group-by spill per secondary sources) ([upgrade](https://docs.pola.rs/releases/upgrade/2/)) | Spill for sort, agg and SMJ; **hash join does not spill** ([configs](https://datafusion.apache.org/user-guide/configs.html), [sedona](https://sedona.apache.org/sedonadb/latest/memory-management/)) |
| Extensions / IO | Core: httpfs, json (primary); excel, postgres, mysql, sqlite, spatial, iceberg, delta, ducklake ([list](https://duckdb.org/docs/2.0/core_extensions/overview.html)); runtime `INSTALL/LOAD` from a signed repo; httpfs unsupported on Windows in duckdb-rs ([repo](https://github.com/duckdb/duckdb-rs)) | CSV, Parquet, IPC, JSON, cloud; Excel and DB readers are Python-side only | `datafusion-table-providers` (PG, MySQL, SQLite, DuckDB, Flight, ODBC) ([README](https://docs.rs/crate/datafusion-table-providers/0.9.3/source/README.md)); Delta and Iceberg via delta-rs / iceberg-rust |
| SQL breadth | Broadest: PIVOT, ASOF, QUALIFY, recursive CTEs, lambdas; 2.0 adds triggers, VARIANT, NEAREST joins ([2.0](https://duckdb.org/2026/10/21/announcing-duckdb-200)) | SQL secondary to the expression API ([SQL](https://docs.pola.rs/user-guide/sql/intro)) | Broad, Postgres-like: QUALIFY ([50.0](https://datafusion.apache.org/blog/2025/09/29/datafusion-50.0.0/)), recursive CTEs, windows, MERGE |
| Binary size | Prebuilt lib about 50–55 MB ([frozen-duckdb](https://docs.rs/crate/frozen-duckdb/0.1.0)); est. 30–60 MB static | Anecdote: 20–56 MB depending on LTO/strip (unverified) | datafusion-cli 68→92 MB; slim embed est. well below ([#13816](https://github.com/apache/datafusion/issues/13816)) |
| Licence / governance | MIT; DuckDB Foundation + Labs; 2.0 is LTS to Oct 2027 | MIT; Polars Inc. | Apache-2.0; ASF top-level; 175 contributors in 55.0 |
| Platforms | Win/mac/Linux; MSVC path-length issue (`DUCKDB_DISABLE_UNITY`); macOS x86_64 dropped in 2.1 | Pure Rust, routine cross-compiling | Pure Rust, routine cross-compiling |
| WASM | **Official DuckDB-Wasm** with extensions ([wasm](https://duckdb.org/docs/2.0/clients/wasm/extensions.html)) | Community `js-polars`, nightly-only ([repo](https://github.com/pola-rs/js-polars)) | Sub-crates compile; community builds only ([#7633](https://github.com/apache/datafusion/pull/7633)) |
| Public benchmarks | Fastest on most H2O sizes in the Nov 2023 DuckDB Labs refresh ([db-benchmark](https://duckdblabs.github.io/db-benchmark)) | Strong on H2O, same source | Claims ClickBench #1 on partitioned Parquet (self-reported, Aug 2026) |

Items marked "unverified" in the research notes are treated with low confidence in the scores.

## 4. Multi-criteria decision analysis (`bench/score.py`)

**Criteria and weights:**

| Criterion | Weight |
|---|---|
| Speed | 0.30 |
| Memory / out-of-core | 0.15 |
| Features / SQL breadth | 0.15 |
| IO / connectors | 0.12 |
| Rust embeddability | 0.10 |
| Maturity | 0.08 |
| Binary size | 0.05 |
| WASM | 0.05 |

**How each criterion is measured:**

- **Speed:** geometric mean of t_best / t_engine over all 20 benchmark cells. For Polars, the better of its two modes counts. A failed cell counts as 2× the slowest time.
- **Memory:** 50% measured, as relative RSS × the ooc pass rate. The other 50% is a qualitative spill-coverage score.
- **IO:** 70% connector ecosystem and 30% measured CSV load speed.
- **Everything else:** qualitative scores of 0–5, or MB for binary size.
- **Normalisation:** min-max, then a weighted sum.

**Hybrid (DuckDB+Polars):**

- Speed and memory take the per-task best of the two engines; features and IO take the max.
- Complexity penalties: Rust embeddability = min − 1; maturity = min; binary size = sum; WASM = DuckDB − 1.

| Criterion (raw → normalised) | DuckDB | Polars | DataFusion | DuckDB+Polars |
|---|---|---|---|---|
| speed (rel. geo-mean) | 0.724 → 0.00 | 0.753 → 0.17 | 0.865 → 0.85 | 0.890 → 1.00 |
| memory_ooc | 0.896 → 0.93 | 0.590 → 0.00 | 0.693 → 0.31 | 0.920 → 1.00 |
| features (0–5) | 5.0 → 1.00 | 3.5 → 0.00 | 4.0 → 0.33 | 5.0 → 1.00 |
| io | 0.844 → 0.70 | 0.647 → 0.00 | 0.790 → 0.51 | 0.927 → 1.00 |
| rust_embed (0–5) | 3.5 → 0.50 | 3.0 → 0.33 | 5.0 → 1.00 | 2.0 → 0.00 |
| maturity (0–5) | 4.5 → 1.00 | 4.0 → 0.00 | 4.0 → 0.00 | 4.0 → 0.00 |
| binary (est. MB) | 45 → 0.67 | 30 → 1.00 | 40 → 0.78 | 75 → 0.00 |
| wasm (0–5) | 5.0 → 1.00 | 2.0 → 0.00 | 2.5 → 0.17 | 4.0 → 0.67 |
| **Weighted score** | **0.587** | **0.136** | **0.559** | **0.753** |
| Score, ratio-to-best normalisation (robustness) | 0.883 | 0.740 | 0.860 | 0.891 |

**Pareto frontier** (speed against weighted capability, `bench/results/pareto_engine.png`): **DuckDB** (highest capability) and **DuckDB+Polars** (highest speed). DataFusion is close behind but dominated by the hybrid. Polars alone is dominated by everything.

**Sensitivity:**

- **±30% on each weight, one at a time (16 runs):** DuckDB+Polars wins all 16.
- **Monte Carlo, 20,000 draws:**

| Weight distribution | DuckDB | Polars | DataFusion | DuckDB+Polars |
|---|---|---|---|---|
| Dirichlet centred on base, concentration 30 | 7.0% | 0.0% | 2.3% | **90.7%** |
| Dirichlet, concentration 10 (wider) | 16.6% | 0.0% | 9.3% | **74.2%** |
| Uniform Dirichlet(1,…,1) (ignore our weights) | **71.4%** | 0.0% | 8.6% | 20.0% |
| Ratio normalisation, concentration 30 | 27.5% | 0.0% | 16.2% | **56.3%** |
| Single engines only, concentration 30 | **59.2%** | 0.0% | 40.8% | – |

**Reading the results:**

- **DuckDB is in the winning answer in every scenario.** It is either the winner or one half of the winning hybrid.
- Whether to add Polars depends on weight: it wins when speed carries weight, and loses under diffuse weights, where its complexity penalties dominate.
- Among single engines, DuckDB against DataFusion is fairly close (59/41).

## 5. Recommendation

**Primary engine: DuckDB** (duckdb-rs, `bundled`), behind the `engine` crate's adapter trait, with Arrow in and out. It handles:

- all SQL and table plans;
- connectors (excel, httpfs, postgres, mysql, sqlite, spatial, json, iceberg, delta);
- out-of-core work, with `memory_limit` defaulting to about 30% of RAM and a project-local temp_directory;
- WASM / browser export via DuckDB-Wasm.

**Secondary in-process engine: Polars (lazy, streaming)** for interactive column formulas and recalc (Track D), window/scan-heavy expressions, and DataFrame-style transforms. It is **gated** behind a cargo feature and the same adapter trait, because the Rust API is unstable. Pin versions, and wrap the small Polars surface we use. Routing rule:

- default is DuckDB;
- Polars for window, scan and cumulative patterns and for sub-1M-row interactive formula recalc;
- revisit with real IR-level benchmarks in M2.

**DataFusion is the documented runner-up / escape hatch.** It is the most Rust-native option (Apache-2.0, arrow-rs native). It was the fastest at high-cardinality and spilling group-by, and close on everything else. Switch, or add it as the Rust-native core, if any of these happen:

- the DuckDB C++ build, Windows or binary-size pain becomes blocking;
- the arrow-rs version pin conflicts with the Polars or kernel Arrow IPC stack;
- we need deep planner extensibility (custom TableProviders and optimiser rules for the formula IR).

Keep the adapter trait engine-agnostic: IR → logical plan → (DuckDB SQL | Polars LazyFrame | DataFusion LogicalPlan).

## 6. Limitations

- **No 1B-row run.** 1B rows would need about 16 GB of Parquet, against 19 GB of free disk, and more than 8 GB of RAM for any in-memory comparison. Extrapolating linearly from 50M→100M with a capped group-by (about 30 s for DuckDB/DataFusion at 100M, and super-linear for uncapped runs because of swap), a 1B-row high-cardinality group-by on this laptop would take on the order of **5–10 minutes with spilling**, needing about 20–40 GB of temp disk. Low-cardinality aggregations scale about linearly: roughly 9–10 s at 1B for DuckDB/DataFusion. These are extrapolations, not measurements.
- **Python bindings, not the Rust crates.** Binding overhead is small for these query sizes (all work happens in native code; results come back as Arrow). Rust-crate feature differences (Polars Rust 0.55 against Python 2.1) mean Polars behaviour in Rust may differ.
- **Cold disk was not measured.** The macOS page cache can't be dropped without sudo, so "cold" means a cold process with warm OS cache.
- **RSS understates memory under pressure.** macOS RSS excludes compressed and swapped pages, so RSS at 50M/100M understates true footprint; the slow uncapped 100M runs were swapping. Results at 50M and above are noisier (Polars cold < warm in places) because of memory pressure on an 8 GB machine with other apps open.
- **Some scores are judgement calls.** Qualitative scores (features, IO, embeddability, maturity, WASM) and binary sizes are estimates from web research. Several facts are marked unverified. The 16/16 ±30% result and the Monte Carlo runs show how robust the conclusion is to these.
- **The hybrid's speed is optimistic.** Its score assumes perfect per-task routing.
- **Synthetic data.** Uniform keys, no nulls, no skew. Real-world skew can change join and group-by behaviour.
