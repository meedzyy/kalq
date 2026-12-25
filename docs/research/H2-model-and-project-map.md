# H2: Model page, semantic layer and Project Map

**Question:** What should Kalq's Model tab, semantic layer and planned whole-project lineage map look like, given everything ER, BI, semantic-layer, lineage and node-canvas tools have tried?
**Inputs read:** `crates/server/web/js/model.js`, `crates/server/web/js/model-layout.js`, `crates/cli/src/ops/model.rs` (the model engine landed mid-research; it replaced the stopgap `crates/server/src/model_adapter.rs`).
**Date:** 2026-11-23.

**TL;DR**
1. The best semantic layers split the work in two. **Relationships are declared once, and the engine proves they are safe** before it uses them: Looker symmetric aggregates, MetricFlow entity types, Malloy join_one/join_many, Cube's ambiguous-path compile error. Kalq should treat a relationship as an **assertion it checks against data**, not only a line on a diagram.
2. The biggest source of wrong numbers in Power BI-style models is **filter-direction ambiguity**: bidirectional filters and many-to-many on top of multiple paths. Kalq should default to single-direction filtering and *show* the path a filter takes.
3. Every graph view that scales past ~50 nodes uses the same handful of patterns: **collapse to groups, focus on the N-hop neighbourhood, filter by kind, cache the layout, cull edges off screen**. Showing "everything at once" does not survive real projects (dbt, Dagster, DataHub, Unity Catalog, Obsidian).
4. The Model tab and the Project Map should be **one canvas engine with two lenses**. The Model lens shows tables, columns and relationships. The Map lens shows artefacts and dependency edges. Both are fed by a single `ops::lineage` graph.

---

## 1. Landscape

| Tool | Feature | Strengths | Weaknesses | Source |
|---|---|---|---|---|
| Chen ER (1976) | Entities, relationships, attributes; cardinality on edges | Separates the conceptual model from storage; cardinality is the central idea | Diamonds and ovals explode visually; no notion of aggregation or filters | https://doi.org/10.1145/320434.320440 |
| MS Access Relationships window | Drag a field onto a field; "Enforce referential integrity"; 1/∞ markers | The drag-to-relate gesture everyone copied; integrity checked when you save | One flat canvas; no layout help; no ambiguity concept | https://support.microsoft.com/en-us/office/guide-to-table-relationships-30446197-4fbe-457b-b992-2f6fb812b58f |
| ERwin / Visio DB diagrams | Logical vs physical model, subject areas, crow's-foot (IE) notation | Subject areas, which are named subsets of a large model; forward and reverse engineering | Heavy desktop tools; diagrams drift from reality | https://www.erwin.com/products/erwin-data-modeler/ |
| dbdiagram / DBML | Text-first schema (`Ref: a.id < b.a_id`), auto-rendered diagram, TableGroups | Diffable text is the source of truth and the diagram is a view; very fast to author | Static: no data checks and no semantics beyond FKs | https://dbml.dbdiagram.io/docs/ |
| Power BI model view | Card diagram; multiple **layouts** (subset tabs); display folders; properties pane; TMDL code view | Layouts tame 100+ tables; TMDL makes the model diffable; autodetect on load | Bidirectional filtering and ambiguity are easy to create; perspectives need external tools | https://learn.microsoft.com/power-bi/transform-model/desktop-modeling-view , https://learn.microsoft.com/power-bi/transform-model/desktop-tmdl-view |
| Power BI relationships | Active/inactive, single/both cross-filter, M:N, `USERELATIONSHIP` | Role-playing dates through inactive relationships; deterministic paths are enforced | Inactive paths can only be used from DAX, which is unclear to users; "both" causes ambiguity and slowdowns | https://learn.microsoft.com/power-bi/transform-model/desktop-relationships-understand , https://learn.microsoft.com/power-bi/guidance/relationships-bidirectional-filtering |
| Power BI calc groups and auto date | Calculation groups (one time-intel pattern applied to every measure); hidden auto date/time tables | Calc groups cut measure sprawl | Auto date/time makes one hidden table per column, which bloats the model and can't be shared across facts; Microsoft says turn it off | https://learn.microsoft.com/power-bi/transform-model/calculation-groups , https://learn.microsoft.com/power-bi/guidance/auto-date-time |
| Tableau relationships ("noodles") | Logical layer (relationships, no join type) over physical layer (joins/unions inside a logical table) | Joins are chosen per viz at query time, so aggregates stay at native grain and there is no fan-out by default | Two layers confuse users; behaviour is "magic" and hard to explain | https://help.tableau.com/current/pro/desktop/en-us/datasource_datamodel.htm |
| Qlik associative model | Implicit joins on same-named fields; green/white/grey selection states; synthetic keys and circular-reference warnings | Users *see* what is excluded, which is the best filter-propagation UX ever shipped | Naming accidents create links; synthetic keys and loops need script surgery | https://help.qlik.com/en-US/cloud-services/Subsystems/Hub/Content/Sense_Hub/Selections/associative-selection-model.htm |
| Looker LookML explores | Explore = base view plus declared joins with `relationship:`; symmetric aggregates keyed on primary key | Correct SUM/COUNT under fan-out automatically; Explore is a curated, named join path | Needs a declared unique PK, and violations only show up at query time; YAML-heavy | https://docs.cloud.google.com/looker/docs/best-practices/understanding-symmetric-aggregates |
| Cube | Directed joins (`many_to_one`…); views with `join_path`; ambiguous path is a compile error | Ambiguity is caught at build time; views pin one path; `extends` handles role-playing | Directed join graph is unintuitive; same-table-twice needs a copy | https://docs.cube.dev/docs/data-modeling/joins |
| dbt Semantic Layer / MetricFlow | Semantic models with typed **entities** (primary/unique/foreign/natural); join graph inferred; fan-out joins rejected | Entity *types* make join safety decidable; metrics are first-class and versioned | Limited join depth; YAML only; no diagram | https://docs.getdbt.com/docs/build/join-logic |
| Malloy | `join_one` / `join_many`; aggregate locality (`orders.amount.sum()`) | Fan and chasm traps cannot happen by design; aggregates know their grain | New language; small ecosystem | https://docs.malloydata.dev/documentation/language/join , https://docs.malloydata.dev/documentation/patterns/foreign_sums |
| SAP BusinessObjects universes | Contexts and aliases to resolve loops, fan traps and chasm traps | Named the traps and built tools to detect them | Manual, expert-only | https://learning.sap.com/courses/sap-businessobjects-information-design-tool/identifying-a-chasm-trap_bbb315ee-edce-494b-a41b-b381fd7f80a7 |
| SSAS / OLAP / MDX, AtScale | Cubes with dimensions, hierarchies, measure groups, a dimension-usage matrix | The dimension-usage *matrix* (facts × dimensions) is a compact alternative to a graph; hierarchies are first-class | Rigid; processing step; MDX is hard | https://learn.microsoft.com/en-us/sql/mdx/mdx-language-reference-mdx , https://www.atscale.com/ |
| Palantir Foundry Ontology | Object types, link types (1:1, 1:N, M:N backed by join datasets), each side named | Business names on *both* directions of a link ("customer → orders" and "order → customer") | Enterprise-only; heavy governance | https://www.palantir.com/docs/foundry/object-link-types/link-types-overview |
| dbt docs / Catalog DAG | Model DAG with `+model+` selectors; column-level lineage from SQL parsing | Selector grammar (`+x`, `x+`, `@x`, `tag:`) is a precise way to say "show me this neighbourhood" | Full DAG is unreadable past a few hundred nodes; CLL only on paid tier and SELECT-only | https://docs.getdbt.com/reference/node-selection/syntax , https://docs.getdbt.com/docs/explore/column-level-lineage |
| OpenLineage / Marquez | Standard run/job/dataset events; column-lineage facet (DIRECT/INDIRECT transformations) | Open interchange format; DIRECT vs INDIRECT edges are a useful distinction | Needs instrumentation; Marquez UI is basic | https://openlineage.io/docs/spec/facets/dataset-facets/column_lineage_facet/ |
| DataHub / Amundsen / Atlan | Catalog lineage; impact analysis by degree (1-hop / 2-hop / all); CSV export | "Degree of dependency" filter plus export of affected owners is the reference impact-analysis UX | Ingestion-heavy; graphs get noisy | https://docs.datahub.com/docs/act-on-metadata/impact-analysis , https://www.amundsen.io/ |
| Unity Catalog lineage | Runtime table and column lineage; graph expands one level per click | Expand-on-demand by default; column click highlights upstream columns | Lineage is lost on rename; UDF lineage is table-level only | https://docs.databricks.com/aws/en/data-governance/unity-catalog/data-lineage |
| Dagster asset graph | Asset groups, collapsible groups, live materialisation status on nodes | Engineering notes on scaling to 2,000+ nodes: viewport virtualisation, edge culling, cached dagre layouts | Layout not user-editable | https://dagster.io/blog/scaling-dag-visualization |
| Airflow / Prefect graph views | Task graph with run state colours; TaskGroups collapse | Status colour as the primary encoding | Run-centric, not data-centric | https://airflow.apache.org/docs/apache-airflow/stable/ui.html |
| Obsidian graph | Force graph; **local graph** with depth slider; colour groups by query | Local graph plus depth is the right default; groups by search query | The global graph is decorative and has no direction | https://obsidian.md/help/plugins/graph |
| Node-RED / KNIME / Alteryx / Orange | Workflow canvases; groups, metanodes/components, containers, port types | Collapsing a sub-flow into one node with ports; typed ports prevent invalid wiring | Hand layout becomes spaghetti; no auto-layout | https://nodered.org/docs/user-guide/editor/workspace/groups , https://docs.knime.com/latest/analytics_platform_components_guide/ |
| Unreal Blueprints / Houdini / TouchDesigner / ComfyUI | Typed pins, reroute nodes, comment boxes, subnetworks, node-preview thumbnails | Live previews on nodes (Houdini/TD/ComfyUI); colour per pin type; subgraphs | Expert UIs; dense | https://www.sidefx.com/docs/houdini/network/index.html , https://docs.comfy.org/ |
| React Flow, dagre, ELK | Canvas library; layered (Sugiyama) layout; ELK supports ports and compound nodes | ELK handles hierarchy and port-aware edge routing, which ER cards with column rows need | ELK is large (≈1 MB JS); dagre has no compound support | https://reactflow.dev/ , https://eclipse.dev/elk/reference/algorithms/org-eclipse-elk-layered.html |
| Research | Fisheye/DOI (Furnas 1986); semantic zoom (Pad++, 1994); hierarchical edge bundling (Holten 2006); "Search, Show Context, Expand on Demand" (van Ham & Perer 2009) | DOI = a-priori importance − distance gives a principled way to decide what to show | Bundling hides individual edges, which is bad for editing | https://cspages.ucalgary.ca/~saul/581/exer.eps/4furnas86.pdf , https://doi.org/10.1145/192426.192435 , https://doi.org/10.1109/TVCG.2006.147 , https://doi.org/10.1109/TVCG.2009.108 |
| Kimball | Star schema, conformed dimensions, role-playing dimensions, bridge tables | Still the right default shape; role-playing means one date table with N views | Assumes a warehouse team | https://www.kimballgroup.com/data-warehouse-business-intelligence-resources/kimball-techniques/dimensional-modeling-techniques/role-playing-dimension/ , https://learn.microsoft.com/power-bi/guidance/star-schema |

**How tools auto-detect keys and relationships.** Power BI autodetects on load and creates a relationship only "with high confidence", using name and type matching. Community threads say it both misses links and invents wrong ones, so many experts turn it off ([MS Learn](https://learn.microsoft.com/en-gb/power-BI/transform-model/desktop-create-and-manage-relationships)). Qlik links on identical field names, which is the most aggressive approach and the most accident-prone. MetricFlow and Malloy infer nothing: the author declares entity or join type, and the engine enforces it. The robust recipe combines **name similarity, type compatibility, uniqueness on the "one" side and value containment on a sample**. Kalq's suggester already uses the first three plus containment (`crates/cli/src/ops/model.rs` `relationships_suggest`). Then require a human accept, which Kalq does too.

---

## 2. Pitfalls and how tools guard against them

| Pitfall | What goes wrong | Best-in-class guard | Recommendation for Kalq |
|---|---|---|---|
| **Fan trap** (1:N then 1:N, or summing a "one"-side measure after joining to the "many" side) | Sums are inflated, e.g. the order header's shipping cost is counted once per line | Looker symmetric aggregates (`SUM(DISTINCT pk-hash + value)`); Malloy aggregate locality; MetricFlow rejects fan-out joins; Tableau relationships aggregate at native grain | Aggregate each measure **at its home table's grain, then join** (pre-aggregate CTE per table), the Tableau/Malloy approach. DuckDB makes this cheap. Never join-then-sum across a 1:N |
| **Chasm trap** (two facts share a dimension, e.g. sales and returns by product) | Joining both facts through the dim gives a cross product per key | BO contexts / "multiple SQL per measure"; MetricFlow full-outer-joins pre-aggregated facts; Cube multi-fact views | Same strategy: aggregate each fact separately by the shared dimension keys, then FULL OUTER JOIN on those keys |
| **Ambiguous paths** (A→B→D and A→C→D both active) | Filters take an arbitrary or unintended route | Power BI forbids ambiguous *active* paths and resolves by priority; Cube fails to compile; Qlik warns of circular references | Detect **multi-hop** ambiguity (cycle detection over active edges), not only same-pair duplicates. Show the two paths and offer "deactivate one / make role-playing copy" |
| **Bidirectional filtering** | Over-filtering, ambiguity and slow queries; Microsoft: use only "if you fully understand the ramifications" | Default single; warn when "both" creates a second path | Default `single`; when toggling `both`, run the ambiguity check and show what changes ("dim_country will now be filtered by wdi") |
| **Many-to-many** | Double counting; hidden blank rows | Power BI guidance: model a bridge table plus one bidirectional relationship; Cube associative cube; Palantir join dataset | Offer **"Create bridge table"** when M:N is detected (distinct keys from both sides → `bridge_<a>_<b>` view), not a raw M:N edge |
| **Role-playing dimensions** (order_date, ship_date → one date table) | Two active paths to one table, so Power BI forces all but one inactive and users must write `USERELATIONSHIP` | Kimball: one physical table, one view per role; Cube `extends` | Make **role-playing first-class**: a relationship has an optional `role`, the engine aliases the dimension per role, and the UI shows `dim_date (as Ship date)` as ghost cards |
| **Orphans / referential integrity** | Fact keys with no dimension row silently land in a "(Blank)" bucket (Power BI adds a virtual blank row) | Access enforces RI on write; Power BI shows a blank member | Kalq already counts orphans at create time. Make it **continuous**: re-check on refresh and badge edges with orphan % drift |
| **Cardinality drift** (the "one" side gains duplicates after a refresh) | Many-to-one silently becomes many-to-many, so totals inflate | Looker checks PK uniqueness at query time but there is no validator warning | Re-validate uniqueness on refresh (`COUNT(*) vs COUNT(DISTINCT)` is cheap in DuckDB) and turn the edge red |
| **Naming accidents** | Qlik auto-links `date` to `date`; suggesters propose `name`↔`name` | Qlik synthetic-key warnings | Keep the existing float/bool/high-null exclusions; down-rank generic names (`name`, `date`, `value`, `type`) unless containment is ≥ 0.95 |
| **Hidden magic** | Users can't predict which join a chart used (Tableau, Power BI) | dbt and Cube "compiled SQL" views | "Explain this join": every chart and filter can show the path and the generated SQL |

---

## 3. Layout and interaction patterns that scale to 50–500 nodes

1. **Never show everything by default past ~60 nodes.** dbt, Unity Catalog and DataHub all open on the selected node plus one degree and expand on click. This is van Ham and Perer's "search, show context, expand on demand". Power BI's own team advises several layouts of ~20 tables rather than one big diagram.
2. **Semantic zoom with three levels.** (a) *Groups*: one blob per folder or kind, with edge counts. (b) *Nodes*: cards with name, kind icon, status and row count. (c) *Detail*: columns, key markers and column-level edges. Switch on zoom scale, not a toggle (Pad++). Kalq's cards already collapse columns past `MAX_ROWS = 9` (`model-layout.js`). That is a static version of level (c).
3. **Degree-of-interest focus.** Fade nodes beyond N hops of the selection, with N on a slider like Obsidian's local graph depth. Add a dbt-style selector box: `+panel+`, `charts:+dim_country`, `kind:chart`. Furnas's DOI (importance − distance) lets the canvas keep "important" nodes visible, such as facts and nodes with errors.
4. **Layered layout for lineage, star layout for models.** Lineage is a DAG, so use left-to-right Sugiyama layout (dagre/ELK) with columns ordered by stage: sources → tables → queries → views → charts → dashboards → exports. Models are not DAGs, so use a facts-centre/dimensions-ring layout. Kalq's `autoLayout` already roots on facts. ELK's port-aware routing lets edges attach to the *column row*, not the card centre.
5. **Swimlanes by kind** for the Map, as in Dagster groups and Airflow TaskGroups. A fixed column per artefact kind makes position meaningful and keeps layouts stable across edits.
6. **Stable, cached, incremental layout.** Dagster cut 2,000-node layout from minutes to about 5 s by switching dagre's ranker to `tight-tree` and caching by input hash. Kalq should also **pin user-moved nodes** and lay out only new ones, which the contract's persisted `model_layout` already supports.
7. **Edge culling and bundling.** Cull edges whose endpoints are both off screen once there are more than ~50 visible (Dagster). Bundle parallel edges between collapsed groups into one edge with a count badge. Avoid Holten-style curved bundling in edit mode because it hides which edge you're clicking.
8. **Status as the primary colour channel** (Airflow, Dagster): ok, stale, error, broken reference. Keep kind as an icon and shape, never colour alone (accessibility).
9. **Hover previews** (Houdini, ComfyUI): row count and sparkline for tables, a thumbnail for charts, tile count for dashboards. Fetch lazily per node and batch the requests, like Dagster's `AssetLiveDataProvider`.
10. **Typed drag-to-connect** (Blueprints, KNIME ports): while dragging, valid targets light up and invalid ones grey out. The *meaning* of the drop is shown before release ("Add as tile to Dashboard 'Overview'"). Wrong drops are impossible rather than producing an error after the fact.
11. **Keyboard and search first.** Use `/` to search and jump (Kalq has this), arrow keys to walk edges, and Enter to open. Do not ship an SVG-only canvas without a list alternative: a "Table view" of nodes and edges serves both accessibility and very large graphs.
12. **Rendering budget.** SVG is fine up to ~1–2k elements. Past that, use Canvas/WebGL or virtualise (render only in-viewport nodes, as Dagster does). For Kalq's no-framework vanilla JS, SVG plus viewport virtualisation plus level-of-detail is enough for 500 nodes.

---

## 4. Gap analysis: Kalq today

**What exists (good foundation):**
- An SVG diagram with no library (`crates/server/web/js/model.js`). It has table cards with type icons, key markers and column collapse (`model-layout.js` `visibleColumns`, `MAX_ROWS`). It also has crow's-foot markers (`manyMark`/`oneMark`), filter-direction arrows including "both" (`model.js` ~L455–497), zoom/pan/fit, a minimap, `/` search, export (SVG/PNG/Mermaid via `toMermaid`), and keyboard moves.
- Drag a column onto a column to relate. The dialog analyses detected cardinality, key distinct counts and orphans (`openRelDialog`, ~L1059), with an edge popover to edit, deactivate or delete.
- A layered auto-layout rooted on facts, with components shelf-packed and isolated tables in a grid (`model-layout.js` `autoLayout`, `layoutComponent`, `gridLayout`).
- A suggester using name rules, type filtering, float/bool exclusion and value containment (`crates/cli/src/ops/model.rs` `relationships_suggest`). The engine now persists relationships in `project.yaml` and migrates the old `.kalq-model.json` sidecar (`migrate`).
- Contract plans for `RELATED`/`RELATEDTABLE`, chart auto-joins and dashboard filter propagation.

**Gaps:**

| # | Gap | Evidence |
|---|---|---|
| G1 | Ambiguity is now path-based, but it only asks "does *a* path already exist?" and silently saves the new edge inactive. It doesn't enumerate the competing paths, show them, or offer a resolution. `relationship_path` is a first-found DFS, so when several paths exist (e.g. after toggling `both`), the route used depends on declaration order | `crates/cli/src/ops/model.rs` `prepare` (~L363–372), `relationship_path` (~L677) |
| G2 | **No fan-trap guard in chart auto-joins (confirmed in code).** With `filters=false`, `relationship_path` also walks one→many, and `chart_source` LEFT JOINs every hop onto the base rows with one join chain per field. A chart on a dimension that uses a field from a fact therefore multiplies the dimension's rows and inflates its measures. Chasm traps (two facts through one dim) are also unguarded | `crates/cli/src/ops/model.rs` `chart_source` (~L707–732); `model-contract.md` "Charts" bullet |
| G3 | No role-playing concept: a second fact→date relationship is forced inactive with no way to use it outside a formula | `crates/cli/src/ops/model.rs` `prepare` warning "this one is saved inactive" |
| G4 | No measures on the model: formulas are calculated *columns*. There are no named aggregations, folders or descriptions | the contract lists only tables, columns and relationships |
| G5 | Health is checked once at create time; nothing re-checks orphans or uniqueness after refresh | the `analyze` call in `prepare` only |
| G6 | Focus is one hop only (`applyFocus` uses `adj` neighbours); no depth slider, no path between two tables, no filter-flow view | `model.js` `applyFocus` ~L525 |
| G7 | One layout for the whole model; no named subsets or groups; no semantic zoom levels | `model_layout` is a flat map in the contract |
| G8 | No lineage op, impact analysis or column-level edges. The Project Map is planned only | no `lineage` in `crates/cli/src/ops/` |
| G9 | (Being resolved) The sidecar `.kalq-model.json` is migrated into `project.yaml` by the new engine. The UI still needs to switch from the deleted adapter to the real ops | `crates/cli/src/ops/model.rs` `migrate`; QUEUE note |
| G10 | No date dimension story, although the world-economy example is yearly panel data where a `dim_year` / calendar is the natural shared dimension | — |
| G11 | No text representation to diff or review the model beyond the Mermaid export (cf. TMDL, DBML) | `toMermaid` is export-only |

---

## 5. Ranked Kalq backlog

Ranking is impact on correctness and everyday use, divided by effort. Items 1–4 are prerequisites for trusting numbers; 5–11 make the Model page great; 12–18 are the Project Map.

### 1. Grain-safe auto-joins (fan/chasm guard)
- **User:** "Charts and dashboard filters that use related tables never double-count."
- **UX:** Invisible when it works. In "Explain this join" (#3) a badge reads "Aggregated at `orders` grain before joining".
- **Engine/API:** In the chart and filter SQL builder, for each measure compute `SELECT keys, agg(m) FROM home_table GROUP BY keys` per table, then join the aggregated CTEs on dimension keys (FULL OUTER for multi-fact). Validate the "one" side's uniqueness before treating an edge as N:1. Minimum viable fix: in `chart_source`, refuse (or pre-aggregate) any hop that goes one→many, and reuse one alias per related table rather than one join chain per field. Apply the same rule in `RELATEDTABLE` aggregation. Unit tests: header/line shipping-cost fan trap; sales and returns chasm trap.
- **Impact L · Effort M**

### 2. Path-aware ambiguity detection with resolution
- **User:** "Kalq stops me before two routes between tables give different answers."
- **UX:** On save, or on toggling `both`, a dialog shows both paths side by side, highlighted on the canvas, with actions: *Deactivate this one*, *Make it a role (see #4)*, *Keep single-direction*.
- **Engine/API:** `ops::model::ambiguities(ctx) -> [{from,to,paths:[[rel_id]]}]` via BFS over active edges, honouring direction (`single` = one→many only; `both` = undirected). Call it in `relationship_add/update` instead of the boolean `relationship_path(...).is_some()` check. Make `relationship_path` return an error, never an arbitrary choice, when more than one path exists.
- **Impact L · Effort S**

### 3. "Explain this join" / path inspector
- **User:** "Click any chart field, filter or relationship and see exactly how tables connect, with real row counts."
- **UX:** Pick two tables (or click a chart's related field). The path lights up on the canvas and a side panel lists each hop with cardinality, match rate, orphans, a sample of 5 joined rows and the generated SQL (copyable). Also reachable from the chart builder ("Why this number?").
- **Engine/API:** `ops::model::explain_path(ctx, from, to) -> {hops:[{rel, match_rate, orphans}], sql, sample_rows}` reusing the auto-join builder. MCP: `kalq_model explain`.
- **Impact L · Effort S–M**

### 4. Role-playing relationships
- **User:** "One date or country table can play several roles (Order date, Ship date; Exporter, Importer) without inactive-relationship gymnastics."
- **UX:** When a second relationship to the same dimension would be ambiguous, the dialog offers *Add as role…* with a name field. The canvas shows a faint ghost card `dim_date · Ship date` linked by its own edge. In chart builders, fields appear as `Ship date › year`.
- **Engine/API:** Add an optional `role` to the Relationship schema (core). The auto-join aliases the dimension per role (`dim_date AS ship_date`). Field refs become `table@role.column` or role-named. Formulas: `RELATED(dim_date[year], "ship")` or a role-named table. Fits Kimball and Cube's `extends`.
- **Impact M–L · Effort M**

### 5. Relationship health (continuous)
- **User:** "Edges tell me when data stops matching: orphans rising, the 'one' side no longer unique, type drift."
- **UX:** Edge colour (ok, warning, broken) with a small badge such as "3.2% orphans" or "dim not unique (12 dupes)". The health panel lists issues with *Show orphan rows* (opens a filtered grid) and *Fix* actions (dedupe query, add "Unknown" member).
- **Engine/API:** `ops::model::health(ctx)` runs cheap DuckDB checks per relationship: `COUNT(*)` vs `COUNT(DISTINCT key)` on the one side, and an anti-join count. Sample when there are more than 10M rows. Run after `kalq run`/refresh and cache in `.kalq/`. Status feeds the Project Map's health colours.
- **Impact M · Effort S**

### 6. Measures on the model, with folders and descriptions
- **User:** "Define *Total GDP* once, with a format and description, and use it in any chart, KPI or formula."
- **UX:** Each table card gets a ∑ section listing its measures. A properties pane holds name, formula (Excel syntax), format, folder and description. Field lists in chart and dashboard builders group by display folder. A small "home table" pin makes the grain explicit (needed by #1).
- **Engine/API:** `measures:` in project.yaml: `{name, table, formula, format, folder, description}`. Compile via the formula crate to an aggregate expression bound to the home table. `ops::measures` CRUD; chart specs reference `measure:Total GDP`. *Evaluation:* worthwhile and core to a semantic layer, but keep it lean: no calculation groups yet. Measures are the unit that #1, #3 and lineage all reason about.
- **Impact L · Effort M–L**

### 7. Filter-flow view ("what does this slicer touch?")
- **User:** "Pick a slicer or table and watch which tables and tiles it filters, and which it can't reach."
- **UX:** Choose a field (e.g. `dim_country.region`). An animated pulse travels along edges in filter direction. Reached tables tint green, unreachable ones grey (Qlik's colour vocabulary). In the dashboard editor the same overlay marks tiles that *won't* respond. *Evaluation:* the animation itself is a nicety. The static reachability tint plus the "tiles that ignore this filter" warning delivers 90% of the value; animate only on demand.
- **Engine/API:** `ops::model::reach(ctx, table, field) -> {tables, tiles_reached, tiles_unreached}`, the same traversal as dashboard filter propagation.
- **Impact M · Effort S**

### 8. Named layouts and semantic zoom on the Model canvas
- **User:** "Keep a 'Trade' view and a 'Macro' view of a big model; zoom out to see subject areas."
- **UX:** Layout tabs like Power BI's (an "All" tab plus named subsets, where a table can be in several). Zoomed out, cards become pills (name + row count), and groups (folders) become blobs. Zoomed in, columns and column-level edges appear.
- **Engine/API:** `model_layout` becomes `{layouts: {name: {tables, positions}}}`, keeping backward compatibility with a flat map as "All". Front end: LOD thresholds in `model.js` render.
- **Impact M · Effort M**

### 9. Bridge-table assistant for many-to-many
- **User:** "When two tables are many-to-many, Kalq builds the right bridge instead of a risky direct link."
- **UX:** The relationship dialog detects M:N and offers *Create bridge* (preview: "312 distinct keys") or *Keep M:N (advanced)* with a warning.
- **Engine/API:** Create view `bridge_a_b` = `SELECT DISTINCT key FROM a UNION SELECT DISTINCT key FROM b`, plus two N:1 relationships. Reuses the views machinery.
- **Impact M · Effort S**

### 10. Date dimension, generated once and shared (not per column)
- **User:** "One click adds a calendar (or year table) that every fact with a date or year can share for time slicing."
- **UX:** Model toolbar → *Add date table*. Range is auto-detected from all date/year columns, and it relates to each with a preview. Year-only data (world-economy) gets `dim_year`. *Evaluation:* do **not** copy Power BI's hidden per-column auto date/time, which Microsoft itself says to disable. One explicit, visible, shared table, combined with role-playing (#4).
- **Engine/API:** `ops::model::date_table(ctx, {grain, start, end})` → DuckDB `range()`-generated view with year/quarter/month/week/fiscal columns, plus suggested relationships.
- **Impact M · Effort S**

### 11. Model as text (diffable `model:` section plus a code pane)
- **User:** "Review model changes in git like code; edit relationships in text when it's faster."
- **UX:** A "Code" toggle on the Model tab shows the YAML of relationships, measures and roles with live validation. Edits re-render the canvas (the TMDL view and DBML idea).
- **Engine/API:** Already YAML in project.yaml once G9 is resolved. Add `kalq model show --yaml` and validation errors with spans.
- **Impact S–M · Effort S**

### 12. `ops::lineage` graph (the Project Map backbone)
- **User:** (enabling) "Kalq knows how everything in my project depends on everything else."
- **UX:** `kalq map --json|--mermaid|--dot`, MCP tool `kalq_lineage`.
- **Engine/API:** As in QUEUE.md: nodes `{id, kind, name, status, meta}` and edges `{from, to, kind}`. Edge sources: project.yaml (sources, queries/clean steps, charts, dashboards, exports), DuckDB parsing for views (`json_serialize_sql` or table refs from the binder), formula binder refs, relationships. Cache keyed by project.yaml hash plus file mtimes. Must finish under 200 ms for 500 nodes.
- **Impact L · Effort M**

### 13. Impact analysis before rename, delete or relationship change
- **User:** "Before I rename or delete, I see what breaks: '3 charts, 1 dashboard page, 2 formulas depend on this.'"
- **UX:** Every destructive action (table/column rename or delete, edge delete, query step removal) opens a panel grouped by kind with a degree filter (1-hop / all, as in DataHub). Each item has an *Open* link, and *Rename everywhere* shows a diff preview.
- **Engine/API:** `ops::impact(ctx, node, {depth}) -> [node]`; `ops::refactor_rename(ctx, from, to, dry_run)` rewrites formulas (binder-based, not regex), chart and dashboard field refs, and view SQL (AST-level).
- **Impact L · Effort M (impact) + M (rename propagation)**

### 14. Project Map canvas: swimlanes, health and focus
- **User:** "See my whole project as one map: sources → tables → queries → charts → dashboards. Red means broken, amber means stale."
- **UX:** Left-to-right swimlanes by kind. Status colours with kind icons. Default view is the selected artefact ± 2 hops with a depth slider. A dbt-style selector box (`+dim_country+`, `kind:dashboard`). Click to open the artefact; hover shows a preview (row count, chart thumbnail). Groups collapse to one node with edge counts. A list/table alternative is available.
- **Engine/API:** #12 plus lazy `ops::node_preview(id)`. Front end shares the canvas core with the Model tab (pan/zoom/minimap/search already exist in `model.js`; extract them into a `canvas.js` module).
- **Impact L · Effort L**

### 15. Typed drag-to-connect on the Map
- **User:** "Drag a table onto a dashboard to start a chart for it; drag a chart onto a dashboard to add a tile."
- **UX:** During a drag, valid targets glow with a verb label ("Add tile", "New chart from panel", "Relate", "Clean this table") and invalid targets dim. Dropping opens the right builder pre-filled. Deleting an edge shows the impact panel (#13). *Evaluation:* high delight but the risk of ambiguous semantics is real. Restrict to 5 unambiguous verbs from the QUEUE list and always confirm via the builder rather than mutating silently.
- **Engine/API:** A compatibility matrix `(src_kind, dst_kind) -> verb` served by `ops::map_actions`, plus existing chart, dashboard and cleanse ops.
- **Impact M · Effort M**

### 16. Column-level lineage
- **User:** "Click a column and see where it came from and everything that uses it."
- **UX:** At detail zoom, or in a side panel, clicking a column highlights upstream columns and downstream formulas, chart encodings and filters (Unity Catalog style). Edges are tagged *direct* (value flows) or *indirect* (used in a filter/join/group-by), following OpenLineage.
- **Engine/API:** Column refs from the formula binder (exact). For view SQL, use DuckDB's parsed AST, or a Rust port of sqlglot-style lineage resolution over `SELECT` projections (handling `*` expansion via the catalog). Chart and dashboard specs already name fields. *Evaluation:* very valuable for rename (#13) and trust, but SQL parsing is the long tail. Ship formula/chart/dashboard columns first (cheap and exact) and view SQL second.
- **Impact M–L · Effort L**

### 17. Stale/freshness propagation
- **User:** "When a source file changes, everything downstream shows 'stale' until rerun, with one button to refresh the chain."
- **UX:** Amber nodes; *Refresh downstream* on any node.
- **Engine/API:** Source mtimes/hashes vs last-run hashes in `.kalq/`. Status is computed in `ops::lineage`. `kalq run --select node+`.
- **Impact M · Effort S–M**

### 18. Perspectives / curated field lists (Looker "explores" lite)
- **User:** "Give dashboard builders a clean 'Trade' field list with only the tables and measures they need."
- **UX:** A perspective = named subset of tables, measures and fields, reused from named layouts (#8). Builders pick a perspective to filter the field picker.
- **Engine/API:** `perspectives:` in project.yaml as a projection only (no security). *Evaluation:* useful at 30+ tables; defer until measures exist.
- **Impact S · Effort S**

**Considered and deprioritised:** calculation groups (premature before measures exist; Power BI needs them for time-intelligence sprawl, but Kalq can offer time-intel *measure templates* instead); Holten edge bundling (hurts editing); 3D/force graphs (decorative, Obsidian-style global graph); Qlik-style implicit linking on field names (accident-prone; keep explicit accept).

---

## 6. Recommended sequencing

1. **Correctness first, with the model engine in flight:** #2 ambiguity and #5 health (both small, in `ops::model`), then #1 grain-safe joins before chart auto-join ships widely.
2. **Model page v2:** #3 explain, #4 roles, #10 date table, #9 bridge, #7 filter reach, #6 measures, #8 layouts/LOD, #11 text.
3. **Project Map:** #12 lineage op, then #13 impact (needed for safe refactors everywhere), then #14 canvas (extract the shared canvas core from `model.js`), #17 stale, #15 drag verbs, #16 column lineage.

**New deps:** none required. If layout quality at more than 300 nodes demands it, `elkjs` (EPL-2.0) is a candidate. EPL is weak copyleft, so check licence compatibility before adopting. Otherwise extend the in-house layered layout in `model-layout.js` with a Dagster-style tight-tree ranker and a layout cache.
