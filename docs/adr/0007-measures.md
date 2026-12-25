# ADR 0007: First-Class Semantic Measures

- **Status:** Accepted
- **Date:** 2026-11-28
- **Research:** `docs/research/H1-functions-understandability.md`, `docs/research/H2-model-and-project-map.md`

## Context

Kalq currently supports two formula forms:
1. **Calculated columns** (`Grain::Row`), which compute one value per row of a host table and materialize as columns on `<table>__calc`.
2. **Saved scalar formulas** (`Grain::Scalar`), which evaluate a fixed aggregate over an entire table (`kalq eval`) and do not respond to chart groupings, dashboard slicers, cross-filters, or model relationships.

As a result, BI builders in Kalq Studio have to write raw SQL for KPI tiles and cannot define reusable business metrics (such as `Margin % = SUM(Sales[Profit]) / SUM(Sales[Revenue])` or `GDP per Capita = SUM(wdi[gdp]) / SUM(wdi[pop])`) once and slice them safely across charts, dashboards, and related tables. Without measures, ratios get averaged incorrectly across groups, KPI tiles drift from charts, and grain-safe auto-joins have no explicit metric home table to aggregate against.

## Options considered

1. **Keep scalar formulas + SQL KPIs only.** Zero core work, but leaves Kalq fundamentally behind Power BI / Looker / Tableau for BI authoring and forces ratio metrics into brittle SQL duplication.
2. **Full DAX-style evaluation context (`CALCULATE`, implicit row-to-filter context transition).** Maximum expressive power, but notoriously confusing to analysts, high binder complexity, and directly cited in H1/H2 as the #1 source of silent wrong numbers in Power BI.
3. **Named home-table measures lowered to grouped DuckDB SQL aggregate expressions (chosen).** Measures are declared in `project.yaml` under `measures:`, bound to an explicit home table (grain), written in Kalq's Excel formula syntax, and compiled to DuckDB aggregate SQL evaluated directly inside chart `GROUP BY` and dashboard filter contexts.

## Decision method

Evaluated against Kalq's design principles (speed-first DuckDB pushdown, Excel approachability, mathematical correctness under joins, plain-text git-friendliness, small core):
- Option 3 pushes 100% of aggregation into DuckDB SQL (zero per-row Rust overhead).
- Declaring `table:` (home grain) makes fan-trap and chasm-trap pre-aggregation CTEs decidable (H2 #1).
- Reusing `kalq-formula` gives analysts one syntax (`=SUM(Sales[Profit])/SUM(Sales[Amount])`) with cycle detection, live validation, and IR-based plain-English explanation.

## Decision

1. **Project Schema (`kalq-core`):** Add `measures: Vec<MeasureDef>` to `Project` (`skip_serializing_if = "Vec::is_empty"`):
   - `name: String` — unique measure name (case-insensitive across the project).
   - `table: String` — home table establishing the measure's native grain.
   - `formula: String` — Excel-syntax formula; must bind to scalar/aggregate grain (row-only formulas like `=[@Amount]*2` are rejected with a nudge to create a calculated column).
   - `description: Option<String>`, `folder: Option<String>`, `format: Option<ColumnFormat>` — metadata for field pickers, documentation, and automatic number formatting.
2. **Formula Binding & Composition (`kalq-formula`):**
   - `Catalog` exposes declared measures. Formulas may reference another measure via `[Measure Name]` (or `HomeTable[Measure Name]`).
   - Measure references inline the referenced measure's bound IR with cycle detection (`#REF!` cycle error).
   - `compile_measure_expr(&Catalog, &MeasureDef)` lowers an aggregate IR tree into a grouped SQL expression (e.g. `SUM("Amount") / NULLIF(SUM("Revenue"), 0)`) rather than a full `SELECT ... FROM ...` query, plus returns `referenced_tables` so the join planner knows which home tables need pre-aggregation.
3. **Charts & Dashboards (`kalq-viz`, `kalq-cli::ops`):**
   - Chart encodings may reference `measure:<Name>` (resolved to a pre-aggregated SQL expression in `aggregation_sql` without double-wrapping `SUM(...)`).
   - Dashboard KPI tiles accept `measure: "<Name>"` as a first-class alternative to raw `sql:`, automatically inheriting page/dashboard slicers, cross-filters, and model relationship propagation.
4. **Deferred to v1.1:** Explicit filter-context overrides (`ALL(...)` / Qlik-style set modifiers) and calculation groups are intentionally deferred until v1 measures are proven in production.

## Consequences

- **Positive:** One metric definition works across CLI (`kalq measure`), MCP (`kalq_measure`), charts, KPI tiles, and formulas; ratios aggregate mathematically correctly at every slice; DuckDB executes every measure natively at full speed; `project.yaml` remains clean, diffable YAML.
- **Trade-off:** Context-modifying metrics (e.g. `% of grand total` across an unfiltered denominator) require a window function or SQL view until explicit set-modifier syntax lands in v1.1.
