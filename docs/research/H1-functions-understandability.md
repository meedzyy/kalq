# Research H1: Making functions and formulas understandable

Status: research, 2026-11-23. Scope: calculated fields, measures vs calculated columns, and "data points" (per-value explanation, drill-down, provenance, annotations). Builds on `C-formula-languages.md`, which covers the language, IR and SQL lowering. This document does not repeat that material and covers only how people come to *understand* formulas and the numbers they produce.

**Thesis.** Every tool that made formulas understandable did one of three things. It **named things** (Improv, structured references, LET, Calculation View). It **showed the data flowing through the formula** (Evaluate Formula, Bret Victor, Observable). Or it **grounded explanations in facts the engine computed** (Tableau Explain Data and Pulse, Power BI Analyze, grounded abstraction matching). Kalq compiles formulas to a typed IR and then to DuckDB SQL, which suits all three. Any subexpression can be lowered to SQL and evaluated on real rows. Any aggregate's filter can be turned back into a `WHERE` that lists the contributing rows. Explanations can be generated from the IR rather than guessed.

---

## 1. Landscape

| Tool | Feature | What makes it understandable | Source |
|---|---|---|---|
| VisiCalc (1979) | Visible grid with recalculation | The model *is* the data. Every intermediate value is a visible cell. | https://www.bricklin.com/history/saiidea.htm |
| Lotus 1-2-3 | Range names, `@` functions, `/Range Name` | The first mass-market move from addresses to names | https://en.wikipedia.org/wiki/Lotus_1-2-3 |
| Javelin (1985) | Variables and time-series models, with diagram and formula views | Several views of one model. Formulas are written over named variables, not cells. | https://en.wikipedia.org/wiki/Javelin_Software |
| Lotus Improv (1991) | Categories (up to 12) and items. Formulas live outside the grid and name items (`Profit = Sales - Costs`). | Formulas read as sentences. Pivoting cannot break them. Data and logic are kept separate. | https://en.wikipedia.org/wiki/Lotus_Improv ; review: https://zisman.ca/Articles/1993/Improv.html |
| Trapeze (Mac, 1987) | Blocks of named arrays placed freely on a canvas | Whole-array formulas with no copy-down | https://en.wikipedia.org/wiki/Trapeze_(spreadsheet) |
| Quattro Pro | Notebook tabs, Optimizer/Solver UI | Navigation by named sheets | https://en.wikipedia.org/wiki/Quattro_Pro |
| Excel | Formula AutoComplete and argument ScreenTips | Help appears where you type, with the current argument in bold | https://support.microsoft.com/office/use-formula-autocomplete-6d13daa5-e003-4431-abab-9edef51fae6b |
| Excel | Evaluate Formula | Replaces the underlined subexpression with its value step by step, with Step In/Out. Modal, one cell at a time, and you cannot edit. | https://support.microsoft.com/en-us/office/evaluate-a-nested-formula-one-step-at-a-time-59a201ae-d1dc-4b15-8586-a70aa409b8a7 |
| Excel | Trace Precedents/Dependents | Arrows over the grid that make dependencies spatial | https://support.microsoft.com/office/display-the-relationships-between-formulas-and-cells-a59bef2b-3701-46bf-8ff1-d3518771d507 |
| Excel | LET / LAMBDA / Name Manager | Name intermediate results and reusable functions | https://support.microsoft.com/office/let-function-34842dd8-b92b-4d3f-b325-b8b8f9908999 ; https://www.microsoft.com/en-us/research/blog/lambda-the-ultimatae-excel-worksheet-function/ |
| Excel Labs | Advanced Formula Environment | A real code editor for names and LAMBDAs, with comments, inline errors and import from gists | https://github.com/microsoft/Excel-Labs |
| Excel | Copilot "Explain this formula" (on-grid card) | The explanation is tailored to the user's data and context | https://support.microsoft.com/topic/understanding-formulas-with-copilot-7838fb47-7309-4dac-ba7a-8080cb75ee06 |
| Excel | Flash Fill (2013) | Programming by example from 1–3 outputs. The result is static values; no formula is shown. | https://www.microsoft.com/en-us/research/publication/automating-string-processing-spreadsheets-using-input-output-example-projects/ |
| Excel | Check Performance | Diagnoses the workbook and explains what it can optimise | https://support.microsoft.com/en-us/excel/cleanup-cells-in-your-workbook |
| Google Sheets | Formula help card (inline signature, summary, example, "learn more") | Collapsible and attached to the caret | https://support.google.com/docs/answer/46977 |
| Google Sheets | Smart Fill, plus enhanced Smart Fill with Gemini | Pattern detection that proposes a *formula*, so the user can inspect it | https://support.google.com/docs/answer/9914525 ; https://support.google.com/docs/answer/14226603 |
| Google Sheets | Named functions | Argument descriptions and examples are written by the author | https://support.google.com/docs/answer/12504534 |
| Power BI | Measures vs calculated columns | Explicit separation: columns are computed per row and stored; measures are computed at query time in filter context | https://learn.microsoft.com/power-bi/transform-model/desktop-calculations-options |
| Power BI | Quick measures | Pick a calculation and fields, then get templated DAX | https://learn.microsoft.com/power-bi/transform-model/desktop-quick-measures |
| Power BI | Visual calculations | DAX that runs on the visual's own matrix (RUNNINGSUM, PREVIOUS), so the context is what you see | https://learn.microsoft.com/power-bi/transform-model/desktop-visual-calculations-overview |
| Power BI | DAX query view | Write and inspect queries over measures, with "define with references" | https://learn.microsoft.com/power-bi/transform-model/dax-query-view |
| Power BI | Analyze → Explain the increase/decrease | Ranked contributing categories for a change between adjacent points | https://learn.microsoft.com/power-bi/consumer/end-user-analyze-visuals |
| Power BI | Key influencers / Drillthrough | Drivers of a target, and right-click a value to open a page filtered to it | https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-influencers ; https://learn.microsoft.com/power-bi/create-reports/desktop-drillthrough |
| Tableau | Calculated field editor | Inline function reference panel, a validity line ("The calculation is valid"), and drag-in fields | https://help.tableau.com/current/pro/desktop/en-us/calculations_calculatedfields_create.htm |
| Tableau | LOD expressions `{FIXED [Region] : SUM([Sales])}` | Makes the aggregation grain explicit in the syntax | https://help.tableau.com/current/pro/desktop/en-us/calculations_calculatedfields_lod.htm |
| Tableau | Table calculations, "Compute Using" | A UI for the addressing and partitioning dimensions | https://help.tableau.com/current/pro/desktop/en-us/calculations_tablecalculations.htm |
| Tableau | Explain Data | Models the expected range of a mark and scores explanations (extreme values, record counts, unvisualised dimensions). Explicitly "not causal". | https://help.tableau.com/current/pro/desktop/en-us/explain_data_explained.htm |
| Tableau | Ask Data, later Pulse | NL querying, which was retired. Pulse produces deterministic statistical "insights" that are then turned into language. | https://help.tableau.com/current/online/en-us/pulse_insights_platform_insight_types.htm |
| Qlik | Set analysis `Sum({<Year={2024}>} Sales)` | Filter context is written as a set modifier | https://help.qlik.com/en-US/sense/Subsystems/Hub/Content/Sense_Hub/ChartFunctions/SetAnalysis/set-analysis.htm |
| Looker | LookML measures (`type: sum`, `sql:`) and dimensions | Measures are declared once, with a description, and reused everywhere | https://cloud.google.com/looker/docs/reference/param-measure-types |
| Sigma | Spreadsheet formulas over warehouse tables, with grouping levels | Excel syntax with the grain shown as table levels | https://help.sigmacomputing.com/docs/intro-to-formulas |
| Hex / Mode / Observable | Reactive cells and a DAG view | Every intermediate is a named cell with visible output, and the dependency graph is drawn | https://observablehq.com/@observablehq/how-observable-runs ; https://learn.hex.tech/docs |
| Airtable / Notion / Coda | Field formulas with an inline reference panel. Notion Formulas 2.0 shows an inline live preview of the result. | The result is shown while you type | https://support.airtable.com/docs/formula-field-reference ; https://www.notion.com/help/formulas ; https://coda.io/formulas |
| Grist | One Python formula per column, with an AI assistant | Column-level, not cell-level, logic. The assistant writes inspectable code. | https://support.getgrist.com/formulas ; https://support.getgrist.com/ai-assistant |
| Quadratic / Rows / Equals | Code cells in the grid (Python/SQL), AI analysts | Mixing code and grid exposes intermediates | https://docs.quadratichq.com |
| Causal | Variables with dimensions; formulas over named variables, with `//` comments | Improv-like formulas over named variables and dimensions | https://docs.causal.app/formulas/creating-formulas ; https://docs.causal.app/concept/dimensions |
| Pigment | Metrics with dimensions, modifiers `[BY: …]`, *dimension alignment indicator* | Shows the implicit allocation and aggregation the engine applied | https://kb.pigment.com/docs/modifiers-in-modeling ; https://kb.pigment.com/docs/dimension-alignment-indicator |
| Anaplan | Line items with format, summary method and time summary | Every metric declares how it aggregates | https://help.anaplan.com/32821c05-3e6c-4b36-b04e-2fb840418936 |
| Mathematica docs | Basic Examples → Scope → Applications → Properties & Relations → Possible Issues | Layered and runnable. "Possible Issues" documents the traps. | https://reference.wolfram.com/language/ref/Plus.html |
| R / Julia | `example()` runs the help examples; `jldoctest` tests them | Examples are executable and kept true | https://stat.ethz.ch/R-manual/R-devel/library/utils/html/example.html ; https://docs.julialang.org/en/v1/manual/documentation/ |
| Research: Bret Victor | "Learnable Programming", "Explorable Explanations" | "Show the data", show the steps in between, and make every value inspectable | https://worrydream.com/LearnableProgramming ; https://worrydream.com/ExplorableExplanations/ |
| Research: MSR | Calculation View (Sarkar, Gordon, Peyton Jones, Toronto 2018) | A textual second representation of the grid, with names and range assignment | https://www.microsoft.com/en-us/research/publication/calculation-view-multiple-representation-editing-in-spreadsheets/ |
| Research: MSR | "A user-centred approach to functions in Excel" (Peyton Jones, Blackwell, Burnett 2003) | Uses cognitive dimensions and attention investment as design criteria | https://www.microsoft.com/en-us/research/?p=259302 |
| Research: MSR | LAMBDA reception study (Sarkar et al. 2022), about 2,700 comments | Abstraction is powerful but polarising: "is this programming?" | https://advait.org/files/sarkar_2022_lambdas.pdf |
| Research: MSR | Grounded abstraction matching (Liu, Sarkar et al., CHI 2023) | Translate generated code back into predictable NL, which improved users' understanding (N=24) | https://arxiv.org/abs/2304.06597 |
| Research | Formula smells (Hermans et al. 2012/2015) | Long formulas, many references and conditional complexity predict errors | https://research.tudelft.nl/files/177577679/Hermans2015-smells.pdf |
| Research | Spreadsheet error audits (Panko) | Most audited spreadsheets contain errors (about 90% in post-1995 audits) | https://arxiv.org/pdf/0802.3457.pdf |
| Research | Fine-grained lineage: Smoke / SmokedDuck | Row-level lineage captured inside DuckDB operators | https://arxiv.org/abs/1801.07237 ; https://unpaywall.org/10.1145/3555041.3589731 |

---

## 2. Patterns that worked, and patterns that failed

### Worked

**P1. Names over positions, inside a familiar container.** Improv's insight was that `Profit = Sales - Costs` survives any pivot and reads like prose. Its ideas lived on in Excel structured references and tables, Apple Numbers' natural-language headers, LET, Name Manager, Causal variables, Pigment metrics and LookML measures. Hermans' formula-smell work found that long formulas with many references are the error-prone ones, and naming is the standard refactoring for them. Calculation View (2018) found that naming plus range assignment was the main benefit of a textual view. *Evidence of the limit:* Improv itself failed commercially (development paused in 1994, ended in 1996). Users did not want to give up the free-form grid. The lesson is to adopt names **inside** the familiar model, not as a separate paradigm. Kalq's `Table[Column]` syntax already does this.

**P2. Show the data, not just the code.** Victor states the principle; Evaluate Formula, Observable/Hex reactive cells and Notion's live preview implement it. The value of each intermediate is what learners lack. Excel's Evaluate Formula shows the demand: it is one of the most-taught auditing features. It also shows the failure modes. It is modal, covers one cell, cannot be edited, and runs strictly left to right. Users and trainers work around it with F9-on-selection (see the ICAEW article on checking intermediate results: https://icaew.com/technical/technology/excel-community/excel-community-articles/2023/checking-intermediate-formula-results).

**P3. Grounded explanation: the engine computes facts and language describes them.** Tableau Pulse states this outright: deterministic statistical models find the facts, and an LLM only renders them. Explain Data scores candidate explanations and refuses to explain when no model fits. Liu et al. (CHI 2023) showed that paraphrasing generated code back into a *predictable, system-grounded* NL form improved users' mental models compared with an ungrounded baseline. Copilot's on-grid explanation is marketed as "tailored to your actual data". The common thread is that explanations should be anchored to computed values.

**P4. Make evaluation context explicit.** The hardest concept in BI is *where* a formula is evaluated. Tableau needed LOD syntax and a "Compute Using" UI. Qlik made filter context a syntax element (set analysis). Power BI's measure/column split is the most-asked beginner question, and Microsoft's newest answer is visual calculations, where the context is "what you see in this visual". Pigment's dimension alignment indicator surfaces implicit allocations. The lesson is that grain and context need a visible representation, not just documentation.

**P5. Help at the caret, with runnable examples.** AutoComplete and argument ScreenTips (Excel), the help card (Sheets) and the reference panel (Tableau, Airtable) beat modal wizards for everyday use. Mathematica's layered pages, R's `example()` and Julia's doctests keep examples executable and true. The "Possible Issues" section is the closest thing in documentation to teaching traps.

**P6. Drill to rows, and explain changes.** Power BI drillthrough and Analyze, and Tableau's View Data and Explain Data, answer the two questions a reader actually has about a number: *what is in it?* and *why did it move?* Both ship with listed caveats. Power BI's Analyze excludes TopN, measure filters and non-numeric measures. Tableau says "not causal". Those caveats are part of what makes the features trustworthy.

### Failed or mixed

**F1. Separate-paradigm modelling for mass users** (Improv, Javelin). Both were technically admired and commercially marginal. They succeeded only in planning niches, and later Essbase, Anaplan and Pigment captured that market.

**F2. Ungrounded NL querying.** Tableau Ask Data was retired in 2024 and replaced by Pulse, which grounds language in metrics, and by a copilot. NL that guesses a query fails silently on ambiguous vocabulary. Grounded abstraction matching exists to repair exactly this.

**F3. Opaque by-example output.** Flash Fill produces *values*, so the result neither updates nor explains itself. Google's Smart Fill proposes a *formula*, which is the better design. The PBE literature notes ambiguity as the core risk: many programs fit three examples.

**F4. Modal wizards.** The Insert Function dialog and Evaluate Formula are used by beginners and abandoned by intermediates. Quick measures generate templated DAX that users cannot read afterwards, so the black box is just moved.

**F5. Abstraction without visibility.** LAMBDA made Excel Turing-complete. Sarkar et al. (2022) document the backlash and the attention-investment cost: a named function hides its intermediates unless the tooling shows them, as the Advanced Formula Environment tries to do.

**F6. Unsolicited insights.** Auto-insight panes have long lists of unsupported cases and licence gates (Power BI Insights). When an explanation feature works on some visuals and not others, users stop trying it. Explanations must work everywhere, or say clearly why not.

**Why this matters.** Panko's audits found errors in most spreadsheets (about 90% in post-1995 audits, with cell error rates of roughly 1–5%). Understanding tools are risk control, not decoration.

---

## 3. Gap analysis: Kalq today

| Area | What Kalq has (file) | Gap |
|---|---|---|
| Editor | Syntax colouring, autocomplete, signature tooltip with the active argument, auto-close, and debounced live validation with a **result preview**: a scalar value, or the first four row values (`crates/server/web/js/formula-editor.js`, `_validate`, about lines 655–720; server `crates/server/src/api_formulas.rs::validate` runs `ops::eval` with `limit: 5`) | Only the *final* result is shown. There are no intermediate values and no per-subexpression hover. The preview rows have no row context (which row produced `12.4`?). |
| Grain | The validator reports `grain` and `result_type` ("Valid · row number"). The IR has `Grain::{Table, Scalar, Row}` (`crates/formula/src/ir.rs`). | Grain appears as jargon in a status line. Nothing explains "one value per row of Sales" versus "one value for the whole table", and nothing addresses filter context. |
| Function browser | A catalog from `GET /api/formulas`, with cards showing signature, args and examples. "Describe" is turned into formulas by rules. There is a guided builder (`crates/server/web/js/function-browser.js`). | Examples are fixture formulas on `Table1`, rewritten to the active table by **regex** (`adapt`, line 138). They are never run on the user's data, and column names are not substituted, so the inserted example usually gives `#REF!`. |
| Catalog content | `crates/formula/src/catalog.rs`: one example per function. The category is derived from the name suffix ("General", "Statistical (conditional)", "Window / row"). The return type comes from hard-coded name lists. | Argument descriptions repeat the argument name (`docs/guide/formulas.md`: "`number` (number): number."). There are no "possible issues", no related functions, no Excel-difference notes and no second example. |
| NL ↔ formula | `formula_from_intent` is a rule-based phrase matcher with template explanations ("{phrase} of {col} in {table}.", `crates/cli/src/ops/formulas.rs`, about lines 391–573). The Describe tab shows candidates with previews. | Only NL → formula exists. There is no formula → NL for arbitrary formulas. The explanation is a template for the matched phrase, not derived from the formula. |
| Calc columns | A manager with add, edit, rename, reorder and delete, plus a dependents warning and undo (`crates/server/web/js/calc-columns.js`). The table wizard adds calc fields with live preview (`table-wizard.js`). | There is no description or "why" field, no type or unit, no dependency view beyond the delete warning, and no way to explain a value. |
| Measures | **None.** Saved *scalar* formulas exist (`kalq formula saved`) but are static: they do not respond to filters and are not usable in charts. KPI tiles are "Big number … from SQL" (`crates/server/web/js/dash-app.js:708`, `crates/cli/src/ops/dashboards.rs:271`). | There is no measure object evaluated in chart, dashboard or filter context. This is the largest conceptual gap compared with Power BI, Looker and Tableau. |
| Drill / provenance | Cross-filtering exists in dashboards. `drill(sel)` appears **only in a JSDoc comment** (`crates/server/web/js/dash-tiles.js:101`). Formula errors get a `$err` companion column (good per-row error provenance; `docs/guide/formulas.md`). | There is no "show contributing rows", no drillthrough, and no lineage from a value back to its import file, Clean steps, filters and formula. |
| Annotations | Chart-only "Story" annotations (`crates/server/web/js/chart-panels.js`, about lines 256–360; `charts.js` `s.annotations`) | There are no annotations on rows, cells, measures or tables, and no shared notes on a data point. |
| Units / types | Display formats per column (`crates/core/src/lib.rs::ColumnFormat`: kind currency/percent/…, currency code) | Formats are display-only. They do not propagate through formulas, and there is no unit-mismatch warning. |
| IR support for explain | A typed IR with `children()` and `walk()` (`ir.rs`), and SQL lowering via `sql::generate` (`crates/formula/src/sql.rs:152`). Spans exist in `parser.rs` and `bind.rs`. | `ir::Expr { kind, ty }` carries **no source span**, so IR nodes cannot be mapped back to formula text for highlighting. |
| Agents | MCP `kalq_formula_catalog`, `_validate`, `_complete`, `_from_intent` (`crates/mcp/src/lib.rs`) | There is no `kalq_formula_explain` or provenance tool. Agents cannot justify the numbers they report. |
| Learning aids | `--show-sql` (`docs/guide/formulas.md`) | Good for engineers, opaque for analysts. |

Overall, Kalq already does P5 partly (catalog and caret help) and P1 (structured names). It is missing P2 (intermediates), P3 (grounded explanation), P4 (visible context and measures) and P6 (drill, provenance, explain-change).

---

## 4. Ranked Kalq backlog

The ranking is by impact divided by effort, with ties broken by how many later items each one unlocks. Impact and effort use S, M and L. "Explain op" is the foundation, so items 2, 5, 6 and 15 reuse it.

### 1. Formula Explain op: a step tree with intermediate values on real rows
- **User-facing:** An "Explain" button in every formula editor, and `kalq formula explain`. It shows the formula as a tree of subexpressions, each with its value on 3–5 real rows, or the single value for scalars.
- **UX:** A split view: the formula on top with each subexpression underlined, and below it a table with one row per sample row and one column per subexpression (`[@Qty]` → 4, `[@Price]` → 2.5, `[@Qty]*[@Price]` → 10, `IF(…>5,…)` → "big"). Clicking a node highlights its text span. A row picker offers "first rows", "rows where the result is an error", "rows with the max/min result", or a typed row id. Unlike Excel's Evaluate Formula, it is not modal and you can edit the formula while it is open.
- **Engine/API:** `ops::formula_explain(ctx, table, formula, rows) -> ExplainTree {node_id, span, label, ty, grain, values[], err_codes[]}`. Bind once, `walk()` the IR, lower every non-literal node with `sql::generate`, then emit **one** DuckDB query: `SELECT rowid, <n1> AS n1, …, <nk> AS nk FROM t WHERE rowid IN (…)` for row grain, or `SELECT <agg1>, <agg2>, …` for scalar grain. DuckDB evaluates common subexpressions once, so cost is O(k nodes × sample) with a target of under 50 ms on large tables. For aggregate nodes also return `match_count` (a COUNT with the same predicate). Requires adding `span: Option<(u32,u32)>` to `ir::Expr`, populated in `bind.rs`. Surfaces: `POST /api/formula/explain`, MCP `kalq_formula_explain`, CLI `--json`.
- **Impact L · Effort M**

### 2. "Show contributing rows" for any number
- **User-facing:** Right-click any scalar result, KPI, chart mark, pivot cell or aggregate step in Explain and choose "Show the rows behind this number". This opens the grid filtered to exactly those rows, with a footer that adds up to the clicked value.
- **UX:** It opens as a grid tab titled "Rows behind SUMIFS(…) = 262.59 (3 rows)". The footer shows the aggregate recomputed ("Σ Money Amount = 262.59 ✓"). Each active filter appears as a removable chip, which also makes it a natural drillthrough.
- **Engine/API:** For conditional aggregates the criteria already compile to SQL predicates (`criteria_sql`, `rows_with_criteria` in `api_formulas.rs`). Generalise this as `ops::contributing_rows(ctx, source) -> {sql_where, table, count, check_value}`, where `source` is a formula node, a chart mark (series key plus filters from the viz spec) or a dashboard tile (plus the filter state). It is *re-derivation* provenance: the predicate is rewritten, not captured, so the query path gets no lineage overhead (unlike SmokedDuck-style capture). Supported: aggregates over filters, GROUP BY cells, and relationships (join keys). Unsupported cases such as TOPN, window functions and percentiles return an explicit "cannot isolate rows because …", never silence (F6).
- **Impact L · Effort M**

### 3. Function cards with a live mini-example on the user's own data
- **User-facing:** Each card in the function browser shows the example *already run on your active table, with your columns*, as a small input → output table.
- **UX:** The SUMIFS card picks your first numeric column as `sum_range` and a low-cardinality text column as the criteria range with its most common value, and shows `=SUMIFS(Sales[Amount], Sales[Region], "North") = 1,204.50 (37 rows)`. Each argument slot is a dropdown, so changing a column re-runs the example. Insert pastes the working formula, not a fixture formula that breaks.
- **Engine/API:** Add an argument-role schema to the catalog (`catalog.rs` args gain `role: numeric_range | criteria_range | criteria | key | date | text | scalar`). `ops::example_for(ctx, table, fn)` fills the roles from column types and statistics (distinct count, top value via a cheap `approx_top_k` or a `GROUP BY … LIMIT 1` on a sample), then calls `ops::eval` with `limit 3`. This replaces the regex `adapt` in `function-browser.js`.
- **Impact L · Effort S**

### 4. Visible evaluation context: a grain chip, and measures vs calc columns made obvious
- **User-facing:** Every editor shows a plain-language chip, such as "Per row of Sales · 974,312 values", "One value for all of Sales", or "One value per bar (Region) · filtered: Year = 2024". Creating something asks in words: "A new column (a value on every row)" or "A measure (a total that follows filters)". The choice is pre-selected from the formula's grain.
- **UX:** Calc columns get a `ƒ▦` icon and measures a `Σ` icon, everywhere: the field list, model diagram, chart fields and dashboard editor. If a user writes `=SUM(Sales[Amount])` as a calc column, they see an inline nudge: "This gives the same total on every row. Did you want a measure?" A `[@Col]` used in a measure gets the reverse nudge.
- **Engine/API:** The grain is already in the validate response, so this is mostly UI. Row counts come from catalog statistics. Filter-context text comes from the chart or dashboard spec. Item 7 provides the measure object.
- **Impact L · Effort S**

### 5. Plain-English explanation generated from the IR (deterministic first, LLM optional)
- **User-facing:** Below every formula, a sentence such as: "Adds up **Money Amount** for rows of **Sales** where **Category 1** is not "YES" and **Date** is in the last 30 days." Nested logic becomes a bullet list.
- **UX:** It sits under the editor and is refreshed while you type. Hovering a phrase highlights the matching span (the formula ↔ NL mapping that Liu et al. found builds mental models). It also appears in the calc manager, on hover in the field list and in exported docs.
- **Engine/API:** `explain_text(&Expr) -> Vec<Phrase{text, span}>` in `crates/formula`. Each catalog entry gets a template (`"adds up {sum_range} for rows where {criteria…}"`). The criteria parser renders criteria back to words (`"<>YES"` → "is not YES", `"10..20"` → "between 10 and 20", `"ytd"` → "this year to date"). This is the same parser, so it cannot drift. An optional LLM rewrite is allowed only for fluency and must keep every phrase span. If the rewrite drops or adds an entity, the deterministic text is shown (P3, F2). There are no network calls by default.
- **Impact L · Effort M**

### 6. Inline peek and "why is this cell an error?"
- **User-facing:** Hovering or selecting any subexpression in the editor shows its value on the preview rows, the way F9 does in Excel but without destroying the formula. Clicking any `#DIV/0!` or other error cell in the grid shows which subexpression failed on *that* row.
- **UX:** A tooltip on the selected text shows "= 4, 7, 0, 12". For an error cell, a popover shows the Explain tree for that rowid with the failing node in red, for example "Qty is 0 on this row → division by zero", plus a one-click fix suggestion (`IFERROR`, or `DIVIDE`-style guarding).
- **Engine/API:** Reuses item 1 with `rows=[rowid]` and a node filter. Error rows can be found cheaply with `WHERE "<name>$err" IS NOT NULL LIMIT n` using the existing companion error column.
- **Impact M · Effort S** (after item 1)

### 7. Measures as first-class model objects
- **User-facing:** Named, described aggregate formulas such as `Total Sales = SUM(Sales[Amount])` and `Margin % = SUM(Sales[Profit])/SUM(Sales[Amount])`. They can be used in charts, KPI tiles, pivots and other measures, and are re-evaluated for each bar, cell and filter state.
- **UX:** A "New measure" button in the model diagram and the field list. Each measure shows a description, format, owner and a "used in" list. KPI tiles get a measure picker as an alternative to SQL. Chart builders list measures under Σ.
- **Engine/API:** Add a `measures:` section to `project.yaml` (in `crates/core`, `skip_serializing_if` empty so the file round-trips): `{name, table, formula, description, format}`. The formula must have scalar grain. In viz and dashboards, the measure lowers to a SQL aggregate expression placed in the chart's `GROUP BY` query. Filter context comes from the WHERE clause plus relationship joins, which the model-engine task already builds. Measures that reference measures inline the expression; cycles are detected in the binder. This deliberately avoids DAX's CALCULATE semantics in v1. Context modification can come later as Qlik-style explicit criteria arguments, which Kalq's criteria strings already support. The design must be done jointly with `docs/adr/` (C-formula). This is a cross-crate change in core, formula, viz, cli/dashboards and server.
- **Impact L · Effort L**

### 8. Provenance panel: "Where did this number come from?"
- **User-facing:** For any value, a panel that traces it back: source file and import time → Clean steps applied → table → filters → formula → result. Each stage links to its editor.
- **UX:** A vertical breadcrumb: `Sales.csv → Clean → Sales → Filter by product → Measure "Total sales"`. "Show rows" (item 2) is available at each stage. For calc columns the panel also lists the upstream calc columns.
- **Engine/API:** `ops::provenance(ctx, target) -> Vec<Stage>`, assembled from metadata Kalq already holds: `project.yaml` tables (path, format, namespace), Clean step lists, calc column and measure definitions, and the dependency graph from item 10. It is computed on demand with no per-row capture. Exposed through MCP so agents can cite their numbers.
- **Impact L · Effort M**

### 9. Explain the change ("why did this go up?")
- **User-facing:** Right-click a KPI delta or a line or bar point and choose "Explain the change". It ranks dimension values by their contribution to the delta between this point and the previous one.
- **UX:** A small waterfall with the top five contributors, for example "Europe +2.1M (64%) · Asia +0.9M · …", plus a plain-language summary built from those facts. A caveat footer reads "Contribution, not causation", stating what was tested and, where applicable, the record-count warning.
- **Engine/API:** One DuckDB query per candidate dimension: `SELECT dim, SUM(m) FILTER (WHERE period=cur) - SUM(m) FILTER (WHERE period=prev) AS d FROM … GROUP BY dim`. Candidate dimensions come from the table and related dimension tables, limited to low-cardinality columns. Candidates are scored by the share of delta explained, with a penalty for dimension cardinality, in the same spirit as Explain Data's complexity penalty. Only additive measures (SUM, COUNT) are supported in v1. Ratio measures are decomposed into numerator and denominator effects, or refused with an explicit reason. The deterministic facts can optionally go to an LLM for prose (P3).
- **Impact M · Effort M**

### 10. Dependency graph: trace precedents and dependents
- **User-facing:** For any column, calc column, measure, chart or dashboard tile, see what it depends on and what depends on it.
- **UX:** An overlay mode in the existing model diagram (`model.js`): selecting a node highlights its upstream path in one colour and its downstream path in another, with counts ("used by 3 charts, 1 dashboard"). The calc column delete warning links to it.
- **Engine/API:** `ops::dependencies(ctx) -> Graph`, built by binding every saved formula and spec and collecting column and measure references with `Expr::walk`. Cache it, keyed by a project hash.
- **Impact M · Effort M**

### 11. Deeper function documentation in the Mathematica style
- **User-facing:** Each function gets real argument descriptions, 2–4 examples (Basic, Scope, Possible issues), related functions, and "Differs from Excel" notes (such as relative dates and `|` OR criteria).
- **UX:** Tabs on the function card and in `kalq formula describe`. "Possible issues" lists traps such as a criteria number stored as text, case-insensitive matching, empty FILTER giving `#CALC!`, and a missing `order_by` on window functions.
- **Engine/API:** Extend `FunctionDoc` (`catalog.rs`) with `arg.description`, `examples[] {formula, kind, expect}`, `related[]`, `issues[]` and `excel_diff`. Keep the doctest property: every example is compiled and executed in tests, and `kalq formula list --markdown` regenerates `docs/guide/formulas.md`. Most of the work is content.
- **Impact M · Effort M**

### 12. Unit and type hints
- **User-facing:** Columns can declare a unit (USD, %, kg, count, days). Formulas show the inferred unit of the result, and there are soft warnings for unit mismatches.
- **UX:** The signature tooltip and preview show "→ USD". Adding `[@Price USD] + [@Discount %]` gets a yellow note: "Adding USD and percent: did you mean `[@Price]*(1-[@Discount])`?". Results are formatted automatically from the inferred unit.
- **Engine/API:** Extend `ColumnFormat` with `unit: Option<String>`. Add a unit lattice in the binder's type pass: + and − require the same unit; × and ÷ compose units; SUM, AVERAGE, MIN and MAX keep the unit; COUNT gives "count"; a ratio of the same unit is dimensionless. Mismatches are *warnings, never errors*, because full dimensional analysis is brittle with real data (currency conversion, mixed sources). Mixed or unknown units degrade silently to no unit.
- **Impact M · Effort M**

### 13. Annotations on data points, rows and measures
- **User-facing:** Notes attached to a cell, a row, a measure value in a context ("Revenue, Europe, 2024-Q3: one-off asset sale"), or a whole column. They appear wherever that data appears.
- **UX:** A small corner marker in the grid, a marker on chart points (reusing the chart annotation renderer) and an icon on dashboard tiles. A hover shows the note, author and date. There is an "All notes" list per project.
- **Engine/API:** An `annotations:` section in project metadata or a sidecar keyed by `{table, key_column, key_value, column?}`, or by `{measure, filter_context_hash}`. Rows are matched by declared key, not rowid, so notes survive reimport. The viz layer gets matching annotations for the rendered keys in one join.
- **Impact M · Effort M**

### 14. Named segments: Improv-style names for slices, not a new paradigm
- **User-facing:** Users can save a named filter, such as `Europe = dim_country[region] = "Europe & Central Asia"`, and use it anywhere a criteria pair fits: `=SUMIFS(wdi[value], Europe)`, measure filters and dashboard presets.
- **UX:** "Save as segment" from any filter chip or criteria builder. Segments appear in autocomplete with a distinct colour, and their definition shows on hover.
- **Engine/API:** A segment is a stored `(range, criteria)` set that the binder expands into criteria pairs, so it lowers to the existing SQL predicates. This takes the useful part of Improv (formulas that read as business language) and avoids a multidimensional cube model, which would conflict with Kalq's relational DuckDB core and repeat F1. Full Improv-style categories and items are explicitly **not** recommended.
- **Impact M · Effort S–M**

### 15. Formula by example: the output is a formula
- **User-facing:** In a new column, type the wanted output for 2–3 rows. Kalq proposes formulas (not values), each verified against every row.
- **UX:** Candidate formulas appear ranked, each with its plain-English text (item 5) and "matches 3/3 examples · 974,310 rows filled · 2 rows give errors". Disagreements are highlighted so the user can add one more example to disambiguate.
- **Engine/API:** An enumerative search over a small DSL: text functions (LEFT, MID, RIGHT, FIND, UPPER, TRIM, SUBSTITUTE, TEXT, concatenation), arithmetic between column pairs, and a threshold IF. Candidates are pruned on the examples in Rust. The survivors are checked in **one** DuckDB pass (`SELECT COUNT(*) FILTER (WHERE cand_i IS NULL OR is_err) …`). The design follows the Flash Fill and BlinkFill literature but emits Kalq formulas, so results are live and explainable (fixing F3). It ranks this low because the effort is real and the main audience (analysts on structured data) more often needs aggregates than string surgery.
- **Impact M · Effort L**

### 16. Formula lint and LET refactoring
- **User-facing:** Gentle suggestions: "This formula repeats `[@Qty]*[@Price]` 3 times; name it with LET". "The magic number 0.2 appears in 4 formulas; make it a parameter". "This nested IF has 7 levels; IFS or a lookup table is clearer".
- **UX:** A lightbulb in the editor status line and a "Clean up" button that applies the rewrite, with an Explain diff showing the values are unchanged.
- **Engine/API:** Smell detectors from Hermans et al. (formula length, reference count, nesting depth, duplicated subtrees) implemented by hashing IR subtrees. The automatic rewrite emits LET. The equivalence check runs both formulas over a sample and compares them in one query.
- **Impact S–M · Effort S–M**

### Requested ideas, judged critically

- **Step-by-step evaluate on real rows:** Yes, #1. This is the foundation. The win comes from doing it non-modally and on many rows at once, which Excel cannot do.
- **Plain-English explanation:** Yes (#5), but generated from the IR first. An LLM-only version would repeat F2 and could not be tested.
- **Per-cell provenance:** Yes (#2 and #8), as on-demand re-derivation. Lineage capture inside DuckDB (SmokedDuck) is research-grade, a fork, and taxes every query, which conflicts with speed-first.
- **Example-driven creation:** Worth doing (#15) only if it outputs formulas. It is lower priority because of the effort.
- **Live mini-examples on the user's data:** Yes (#3). It is cheap and fixes a real bug: today's inserted examples reference `Table1` columns.
- **Measures vs calc columns made obvious:** Yes. The cheap UI half is #4 and the real object is #7. Without measures, Kalq dashboards stay SQL-authored.
- **Named dimensions à la Improv:** Only the lightweight version (#14). Full categories repeat a known commercial failure and fight the relational engine.
- **Unit and type hints:** Yes (#12), but only as advisory warnings.

---

## 5. Sequencing note

1. Add spans to the IR, then build #1 (Explain).
2. #3 and #4 are mostly UI and can run in parallel with #1.
3. #5, #6 and #2 follow #1.
4. #7 (measures) needs an ADR, and should land after the relationships work.
5. #8 to #10 then follow.

All engine work stays in DuckDB SQL: every op above is one or a few set-based queries over bounded samples or grouped aggregates, with no per-row Rust.

## Sources

Primary sources are cited inline in the table and text. Additional sources:
- Microsoft Research, "Influencing mainstream software: applying PL research ideas to transform spreadsheets": https://www.microsoft.com/en-us/research/blog/influencing-mainstream-software-applying-programming-language-research-ideas-to-transform-spreadsheets/
- Power BI insight types: https://learn.microsoft.com/power-bi/create-reports/desktop-insights
- Excel Labs and AFE announcement: https://techcommunity.microsoft.com/blog/excelblog/advanced-formula-environment-is-becoming-excel-labs-a-microsoft-garage-project/3736518
- Explain formulas on the grid (Copilot): https://techcommunity.microsoft.com/blog/excelblog/explain-formulas-with-copilot%E2%80%94now-on-the-grid/4424028
- BlinkFill (VLDB 2016): https://www.microsoft.com/en-us/research/wp-content/uploads/2016/09/vldb16.pdf
- Calculation View paper PDF: https://core.ac.uk/download/219873728.pdf
- Pigment modifiers and source-to-target mapping: https://kb.pigment.com/docs/map-source-to-target-dimensions
- Causal dimensions: https://docs.causal.app/concept/dimensions

Caveat: a few Microsoft and Google support URLs above use article GUIDs quoted from the vendors' help sites. If one moves, search its title on the vendor site.
