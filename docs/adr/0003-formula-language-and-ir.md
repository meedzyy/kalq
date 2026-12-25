# ADR 0003: Formula languages, shared expression IR and reference syntax

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/C-formula-languages.md`

## Context

The platform promises Excel-style formulas at 100M+ row scale. The owner's example is `=SUMIFS(Table1[Money Amount], Table1[Category 1], "YES")`. Users must be able to pick their formula syntax, and formulas must reference other tables and other files.

The likely engine is DuckDB (ADR-B), so table formulas should **compile to set-based SQL** rather than be interpreted cell by cell. Cell-grid recalculation is Track D's concern; it reuses the same IR.

## Options considered

1. **Frontends:** Excel syntax, SQL (DuckDB), Python expressions, PRQL, Malloy, DAX, Power Query M, Polars expressions. Grist and Quadratic were reviewed as product references.
2. **Intermediate layer:**
   - (a) no IR: each frontend emits SQL directly;
   - (b) reuse an existing engine's AST (formualizer, IronCalc, HyperFormula) as the IR;
   - (c) our own typed expression IR plus a small relational layer, lowered to DuckDB SQL.
3. **Cross-file reference syntax:**
   - (a) `'sales.parquet'!Orders[Amount]` (Excel's form for a workbook-scoped name in another workbook);
   - (b) `[sales.parquet]Orders[Amount]` (Excel's bracket-workbook form);
   - (c) a new syntax such as `sales.parquet::Orders.Amount`.
4. **Run-time error representation:**
   - (a) a tagged struct per value;
   - (b) a value column plus a nullable `UTINYINT` error column, emitted only when static analysis says an error is possible;
   - (c) SQL errors abort the query.

## Decision method

### Frontends

**Criteria and weights:**

| Criterion | Weight |
|---|---|
| Persona reach | 25 |
| Compile-to-SQL feasibility | 25 |
| Implementation cost | 20 |
| Licence of reusable implementation (also a gate) | 15 |
| Learnability | 15 |

Scores are 1–5 judgements; language choice has no runtime benchmark. Normalised score = Σw·(s−1)/4 / Σw × 100.

| Frontend | Score |
|---|---|
| SQL | 86.2 |
| Excel | 83.8 |
| PRQL | 73.8 |
| Python-expr | 67.5 |
| Polars-expr | 57.5 |
| Malloy | 48.8 |
| DAX | 36.2 |
| M | 30.0 |

- **Pareto frontier (reach vs cost):** Excel, SQL and PRQL.
- **±30% weight sensitivity:** Excel and SQL swap ranks 1 and 2; no other rank changes.
- **Python-expr** is kept despite rank 4 because the spec requires it for the data-scientist persona, and it is restricted to a subset that lowers to IR.
- **Licence gate:** HyperFormula is GPL-3.0-only or commercial, so it is excluded. Quadratic uses a non-OSI source-available licence, so it is excluded.

### Intermediate layer

Option (c) wins:

- (a) duplicates Excel semantics in every frontend: case-insensitive equality, blank-as-zero, `"<>X"` matching blanks, wildcards, error propagation.
- (b) ties us to cell-grid ASTs that have no grain, decorrelation or relational layer, and would block SQL and PRQL.

**Measured on DuckDB 1.4.5** (findings that force explicit lowering rules):
- `1/0` returns `inf`.
- `round(1.005::DOUBLE, 2)` returns `1.0` (Excel gives `1.01`).
- `-5 % 3` returns `-2` (Excel `MOD` gives `1`).
- `ln(0)` and `sqrt(-1)` raise query errors.

**Confirmed working on DuckDB 1.4.5:**
- the `ASOF LEFT JOIN` (`>=` and `<=`) rewrite for approximate lookups;
- `agg FILTER (WHERE …)` batching;
- lateral column aliases;
- `read_parquet(file_row_number = true)` as a stable row order.

### Reference syntax

Option (a) wins:

- It is Excel's own rule (`Budget.xlsx!Sales`, quoted with `'…'` when needed).
- It is unambiguous for the lexer. With (b), a leading `[` collides with the host-column reference `[Col]`.
- It maps 1:1 onto a DuckDB schema per file.
- (b) is still accepted on input and canonicalised.

### Error representation

Option (b) wins:

- It costs nothing when an expression cannot error, which is the common case because base data contains no errors.
- It reproduces "first error wins" with `coalesce`.
- (a) slows every column. (c) cannot show per-row `#DIV/0!`.

## Decision

1. **MVP frontends:**
   - **Excel syntax** (primary), with the parser reused from `formualizer-parse` (MIT OR Apache-2.0) after a spike;
   - **SQL** (DuckDB dialect, bound with `sqlparser`);
   - **Python expressions** (restricted subset parsed with `ruff_python_parser`; anything outside the subset becomes an out-of-process UDF).
2. **PRQL** is an optional cargo feature `prql`, using `prqlc` (Apache-2.0, `Dialect::DuckDb`). It plugs into the IR's relational layer as `RelExpr::Sql`.
3. **Malloy, DAX and M** are not frontends. The DAX **measure vs calculated column** split is adopted as IR *grain*.
4. **Syntax selection:** the project default is `formula.default_syntax`. A single formula can override it with a prefix: `=` (Excel), `sql:`, `py:`, `prql:`.
5. **A shared typed IR lives in `crates/formula`.** It has these parts, all defined in research §B.2–B.3:
   - `Expr` with these kinds: `Literal`, `Col{ctx}`, `Range`, `Param`, `Var`, `Error`, `Unary`, `Binary`, `Call`, `Cond`, `Cast`, `Catch`, `Let`, `Lambda`, `Apply`, `Aggregate{filter: Vec<Predicate>}`, `Lookup`, `Window`, `Rel`, `Udf`;
   - a `RelExpr` relational layer;
   - `TypeInfo { scalar, nullable, may_error, grain: Scalar | Row(TableId) | Table }`;
   - Excel error codes (`ERROR.TYPE` numbering 1–8, plus `#SPILL!` and `#CALC!`).
6. **Pipeline:** frontend → binder (catalog, types, coercions) → optimiser → DuckDB lowering. The optimiser does:
   - constant folding;
   - null and error elision from catalog statistics;
   - decorrelation of `*IFS` into window or pre-aggregated join;
   - lookup to `LEFT JOIN` or `ASOF JOIN`;
   - batching of same-table aggregates into one scan;
   - CSE.
7. **Reference syntax:**
   - `[@Col]` is the current row of the host table;
   - `Table[Col]` is a column in this project;
   - `file!Table[Col]` or `'path or name with spaces'!Table[Col]` is a table in another file;
   - `alias!Table[Col]` uses a source alias from `project.yaml`;
   - `'@project/file'!Table[Col]` is another project (P1);
   - single-table files expose a table named after the file stem;
   - each file is registered as a DuckDB schema;
   - every table has a stable hidden `__row` for first-match and display order.
8. **Errors at run time** use a value column plus a `"<col>$err" UTINYINT` column, emitted only when `may_error ≠ ∅`. `#REF!` and `#NAME?` are bind-time diagnostics with source spans.
9. **Function scope:** about 79 P0 functions for M2, about 120 by v0.1 (research §B.10). Semantics are checked against a conformance corpus with expected values from Excel, cross-checked with the formualizer engine and formulajs.

## Consequences

**Positive:**
- The owner's example compiles to a single filtered aggregate:
  `SELECT COALESCE(SUM("Money Amount") FILTER (WHERE lower("Category 1") = 'yes'), 0) FROM "Table1"`
- Dashboards with many `SUMIFS` run as one scan.
- Lookups and correlated `SUMIFS` become joins and windows, so they scale to 100M+ rows.
- Excel, SQL, Python and PRQL users share one catalog, one dependency graph and one error model.
- Formulas stay git-diffable text in a canonical Excel-compatible form.

**Negative or risks:**
- Exact Excel parity requires helper macros and UDFs (`xl_round`, `xl_mod`, `xl_crit_match`, `xl_text`), and some paths are slower: dynamic criteria, unsupported `TEXT` formats, Python UDFs.
- Documented deviation: a bare blank reference displays as empty, not 0.
- Dependency on `formualizer-parse` (single maintainer). Mitigation: the grammar is fully specified in research §B.9, so we can fork it or replace it with a `logos`-based Pratt parser.
- PRQL release cadence has slowed, so it stays optional.
- A1, sheet and 3-D references are deferred to the cell-grid mode (Track D).

**Follow-ups:**
- Spike `formualizer-parse` on source-qualified table refs.
- Build the conformance corpus (~2,000 cases).
- Write the reference IR interpreter for property tests.
- Coordinate the IR-to-incremental-evaluator interface with ADR-D.
- Revisit if ADR-B does not choose DuckDB. Only the lowering module changes.
