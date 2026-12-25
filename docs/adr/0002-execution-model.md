# ADR 0002: Execution model: vectorised column formulas + coarse incremental graph

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/D-execution-model.md`

## Context

Users write Excel-style formulas such as `=SUMIFS(T[amount], T[cat], "YES")` and `=[@amount]*1.1` over tables of 10⁶–10⁹ rows. They also write free-form scalar cells: parameters, KPIs and what-if inputs. Two models were candidates:

- a spreadsheet-style cell-level dependency graph with incremental recalc;
- compiling formulas to vectorised engine expressions.

The spec targets keystroke-latency feedback (under about 50 ms) and 100M+ rows.

## Options considered

1. **Pure cell graph.** Every cell is a node, as in classic spreadsheet engines.
2. **Pure vectorised.** Every formula becomes a column or query expression, and any edit triggers a full recompute.
3. **Hybrid.** Vectorised column, table and aggregate formulas, inside a coarse dependency graph (nodes = columns, tables, queries, charts, scalar cells). A cell-granularity incremental subgraph applies only to scalar and irregular cells.

## Decision method

Measured with `bench/exec_model_bench.py` on an 8-core, 8 GB macOS machine:

- **Vectorised throughput:**
  - SUMIFS over 10M rows: 66–88 ms (114–152 M rows/s).
  - Computed column over 10M rows: 7–33 ms (0.3–1.5 G rows/s).
- **Python cell graph (100k cells):**
  - Full recalc: 230 ms, which is 218k cells/s and about 4,300× slower per cell than vectorised.
  - Incremental edit with a tiny dirty set: 7–16 µs if the aggregate is delta-maintained, but 7–15 ms if SUMIFS rescans.
  - Running-total chain edit: 145 ms, against under 1 ms for a vectorised cumsum of the whole sheet.
- **DuckDB round trip** for a tiny recalc: about 1–10 ms, against about 0.5–0.7 ms for in-process Arrow kernels.

There is no weighted MCDA here. Every measured case is decided by a margin of 30× to 4,000×, so the choice is not sensitive to weights.

## Decision

Adopt **option 3 (hybrid)**:

- Computed columns, conditional aggregates (`*IFS`), lookups, FILTER/SORT/UNIQUE/GROUPBY/PIVOTBY, joins and windows compile through the shared IR to **vectorised** plans:
  - **in-process Arrow kernels** for small or interactive data;
  - the **SQL engine** chosen in ADR-0001 for large or complex plans.
- The project keeps one **coarse dependency graph**. Each column formula is a single node, recomputed as a whole column when dirty.
- Scalar and irregular cells form an **incremental cell subgraph**, implemented in Rust with u32 cell IDs and a bytecode or arena AST. Rules:
  - delta-maintained SUM/COUNT/AVERAGE when a scalar aggregates a column;
  - volatile flags;
  - bounded iteration for circular references.
- The planner lifts repeated R1C1-identical cell formulas into column nodes, and rewrites `prev + x` chains into scans or windows.
- If a dirty set exceeds about 1k cells, or the estimated cost of a vectorised recompute, the planner recomputes the node vectorised.

## Consequences

- **Positive:** table formulas scale to engine speed, at 10⁸ rows per second and up. Scalar edits stay in microseconds. One graph drives notebooks, sheets and dashboards alike.
- **Negative:** pattern lifting and chain detection add compiler complexity to Track C's IR. Excel semantics must be preserved when cells are lifted into columns: errors, blanks and implicit intersection. That needs a conformance suite.
- **Follow-ups:**
  - In M2, build a Rust micro-benchmark of the cell subgraph to confirm the assumed 30–100× gain over Python.
  - Measure IR-to-Arrow-kernel compile latency.
  - Define the "small vs large" routing threshold between Arrow kernels and the SQL engine (initial guess: about 1M rows, or any join or window).
