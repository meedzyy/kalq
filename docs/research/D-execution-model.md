# Track D: Execution model (vectorised vs incremental recalc)

- **Date:** 2026-11-21
- **Status:** Research complete, feeds [ADR-0002](../adr/0002-execution-model.md)
- **Scripts:** `bench/exec_model_bench.py` → `bench/results/exec_model_results.json`
- **Machine:** macOS (Darwin 25.5, Apple Silicon), 8 cores, 8 GB RAM, Python 3.12.13, DuckDB 2.0.1, Polars 2.1.0, NumPy 2.5.5

## Question

The spec (§4.2) says that column and table formulas compile to vectorised engine expressions, and cell-level formulas use an incremental dependency graph. This track decides where the line between the two goes, and how much each side costs.

## Method

**(a) Vectorised.** Two Excel-style formulas are compiled by hand into what the formula IR would emit:

| Excel formula | Compiled form |
|---|---|
| `=SUMIFS(T[amount], T[cat], "YES")` | `SUM(CASE WHEN cat='YES' THEN amount END)` / `pl.col("amount").filter(cat=="YES").sum()` / NumPy mask-sum |
| `=[@amount]*1.1` (computed column) | `amount * 1.1` materialised as a new column |

- These run over 10M rows (the `v3`/`cat` columns of the Track B dataset) and over 25k rows.
- Data is preloaded in memory, so the timings measure the formula and not the IO.
- Each figure is the median of 5 runs after 1 warm-up.

**(b) Cell graph.** A naive pure-Python spreadsheet engine with **100,002 cells**: N = 25,000 rows × 4 columns, plus 2 scalars.

- `A_i`: input amount. `K_i`: input category.
- `B_i = A_i*1.1`: per-row formula.
- `R_i = R_{i-1} + B_i`: running total, which makes a 25k-long dependency chain.
- `S = SUMIFS(B, K, "YES")`: a single cell that depends on 50k cells.
- `T = S / R_N`.

How the engine works:

- Formulas are stored as ASTs and evaluated by a tree-walking interpreter.
- A full recalc evaluates every formula cell in Kahn topological order.
- An edit marks the transitive dependents dirty (BFS over reverse edges), sorts the dirty set topologically, and re-evaluates it.
- A variant maintains `S` with a **delta rule**: it adds `new-old` for each changed precedent instead of rescanning all N rows.
- Results are checked against NumPy.

**(c) Vectorised recalc of the same 25k-row sheet.** After an edit, the whole sheet is recomputed as columns: `B` (multiply), `R` (cumsum), `S` (masked sum) and `T`. This is done with Polars and NumPy, and with DuckDB as `UPDATE` plus a recompute query.

## Results

### Throughput (vectorised, 10M rows, in memory)

| Formula | DuckDB | Polars | NumPy |
|---|---|---|---|
| SUMIFS (1 condition) | 88 ms (114 M rows/s) | 66 ms (152 M rows/s) | 83 ms (120 M rows/s) |
| Computed column `amount*1.1` | 33 ms (306 M rows/s) | 11 ms (931 M rows/s) | 7 ms (1.47 G rows/s) |

At 25k rows:

- **Polars and NumPy:** 0.01–0.27 ms per formula.
- **DuckDB:** 1.2–1.5 ms. Per-query overhead dominates: parse, plan, then building the result as Arrow.

### Cell graph (pure Python, 100,002 cells, 50,002 formula cells)

| Operation | Dirty cells | Latency |
|---|---|---|
| Build graph | – | 344 ms |
| **Full recalc** | 50,002 | **230 ms** (≈ 218k cells/s) |
| Edit last `A` (SUMIFS rescanned) | 4 | 7.6 ms |
| Edit last `A`, delta-SUMIFS | 4 | **0.016 ms** |
| Edit one `K` (only `S`, `T` dirty) | 2 | 14.7 ms |
| Edit one `K`, delta-SUMIFS | 2 | **0.007 ms** |
| Edit middle `A` (half the chain) | 12,503 | 66 ms |
| Edit first `A` (whole chain) | 25,003 | 145 ms |
| Edit first `A`, delta-SUMIFS | 25,003 | 133 ms |

### Same sheet, recomputed vectorised after any edit (25k rows)

| Engine | Full-sheet recalc |
|---|---|
| NumPy | 0.50 ms |
| Polars (eager) | 0.71 ms |
| DuckDB (`UPDATE` + recompute query) | 10.5 ms |

### Derived

- A vectorised computed column (Polars) runs about **4,300× faster per cell** than the interpreted cell graph: 931 M against 218k cells/s.
- Extrapolation: a 10M-row sheet built from cells, with 4 columns or 40M cells, would need about **184 s** for a full recalc in Python. The vectorised equivalent takes about 10–90 ms.
- A Rust cell graph would plausibly be 30–100× faster than this Python one. That is an *assumption*, not measured here. Even so, it would take about 2–6 s, still 2–3 orders of magnitude slower than vectorised.

## Findings

1. **Never expand table formulas into per-cell nodes.** A computed column or a SUMIFS over a table column costs microseconds to milliseconds when vectorised, and roughly 1,000× to 4,000× more when evaluated cell by cell.
2. **Incremental recalc pays off only when the dirty set is tiny and aggregates are delta-maintained.**
   - A 2–4-cell dirty set with delta-SUMIFS takes 7–16 µs. That is about 30–70× faster than recomputing the whole 25k-row sheet vectorised (0.5 ms).
   - Without delta maintenance, a single SUMIFS cell rescans O(N) on every edit, which costs 7–15 ms. That is *slower* than recomputing everything vectorised.
3. **Chains destroy incrementality.** A running total (`R_i = R_{i-1} + B_i`) turns an edit near the top into an O(N) chain walk. That cost 145 ms, about 0.6× a full recalc and 200–300× slower than a vectorised `cumsum` of the whole column. Chain patterns must be detected and lifted into vectorised window or scan operations.
4. **A SQL round trip is too heavy for keystroke-latency recalc on small data.** DuckDB needs about 1–1.5 ms per query and about 10 ms for an `UPDATE` plus recompute at 25k rows. In-process Arrow kernels (Polars, arrow-rs compute) take about 0.5–0.7 ms. For interactive small edits, the engine adapter should run IR expressions directly on Arrow arrays. SQL engines are for large or complex plans. This connects to ADR-0001's hybrid recommendation.
5. Interpreter overhead itself is large. Building the graph took 344 ms for 100k cells. A production graph must be in Rust, with compact cell IDs (u32 indices, not strings) and an arena-allocated AST or bytecode.

## Recommendation: the hybrid split

| Formula kind | Goes to | Why (measured) |
|---|---|---|
| Computed / calculated columns (`[@a]*1.1`, `IF([@x]>0,…)`) | **Vectorised** IR → Arrow kernel (small) or engine (large) | 300 M–1.5 G rows/s; 4,300× faster than cells |
| Whole-column aggregates (SUMIFS, COUNTIFS, AVERAGEIFS, MAXIFS, XLOOKUP/lookup joins, UNIQUE, FILTER, SORT, GROUPBY/PIVOTBY) | **Vectorised** | 66–88 ms per 10M rows, about 1 ms at 25k |
| Running / relative-row patterns (`R_i = R_{i-1}+…`, OFFSET-style windows, SCAN) | **Vectorised window** (pattern-lifted from cell form) | Incremental chain took 145 ms; vectorised cumsum under 1 ms |
| Table-to-table transforms, joins, pivots, dashboard queries | **Vectorised engine plan** (SQL engine) | See Track B |
| Free-form scalar cells (assumptions, parameters, KPIs, what-if inputs, notebook scalars) | **Incremental graph** | Dirty set is O(1); 7–16 µs latency |
| Irregular grid models (non-tabular Excel-style financial models, typically under about 10⁵ formula cells) | **Incremental graph** (Rust) | No column structure to vectorise |
| Scalar cell that aggregates a column (`=SUM(T[x])`) | Graph node with **delta-maintained aggregate** (SUM, COUNT, MIN/MAX with fallback) and a vectorised full fallback | 0.007 ms with delta against 7–15 ms rescanning |
| Volatile functions (NOW, RAND), iterative or circular calc | Graph, flagged volatile / iteration-bounded | Semantics require it |

**Architecture.** A single **coarse-grained dependency graph** whose nodes are *columns, tables, queries, charts and scalar cells*:

- When a table column changes, its column-formula nodes are marked dirty. They are re-executed as whole vectorised kernels: about 1 ms at 25k rows and about 10–90 ms at 10M.
- Only scalar and irregular cells get a cell-granularity subgraph.

**Rules for the planner:**

- *Lift* any cell range with a repeated R1C1-identical formula into a column node.
- *Detect* chains such as `prev + x` and rewrite them as windows or scans.
- *Delta-maintain* SUM, COUNT and AVERAGE aggregates that feed scalars.
- When a dirty set is larger than about 1k cells, or exceeds the cost of a vectorised recompute, recompute the whole node vectorised instead.

## Limitations

- The cell graph is pure Python, so absolute cell-graph latencies overstate what a Rust implementation would achieve. The ratios and the asymptotic findings (chains, O(N) rescans, the value of delta aggregation) carry over. A Rust micro-benchmark should confirm this in M2.
- Only two formula shapes were vectorised. Lookups and string functions were not measured here; Track B's join and filter timings serve as a proxy.
- The vectorised timings exclude IR compilation and planning. Planning is part of DuckDB's ~1 ms per-query floor, and is about 0 for Polars eager.
- Run-to-run noise on the 10M computed column was large: Polars measured 11 ms in the final run and 49 ms in a first run. The machine was running other apps on 8 GB RAM. Treat the vectorised numbers as ±2×. The conclusions survive that margin, because the gaps are 100–4,000×.
- No GPU path or multi-sheet persistence was measured.
