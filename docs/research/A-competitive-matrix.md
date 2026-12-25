# Track A: Competitive Matrix, Reusable OSS and Name Shortlist

- **Date:** 2026-11-21
- **Status:** Research output (input to the spec and to ADRs B–G)
- **Method:** vendor pages, release notes and press, checked via web search on 2026-11-21. Licences were checked against the GitHub API (`/repos/<owner>/<repo>` and `/license`) on the same day [24]. Registry availability was checked with live `curl` calls to crates.io, PyPI and npm.
- **Legend:** ● strong / first-class · ◐ partial, add-on or code-only · ○ absent or weak. Prices are list USD per user per month unless noted. "est." means an engineering estimate, not a vendor figure.

---

## 0. Market shifts in 2025–2026 that matter to us

| Event | Date | Implication for us |
|---|---|---|
| Quadratic went **closed-source**. `quadratichq/quadratic` now returns 404 on the GitHub API; only `quadratic-selfhost` (needs a licence key) and an MIT MCP plugin remain public [8][24] | Mar 2026 | The only "modern code+formula spreadsheet with source" slot is empty again. |
| Rows (AI spreadsheet) was acquired by Superhuman and **shut down** on 31 May 2026 [21] | Feb–May 2026 | Users of SaaS spreadsheets get stranded. Local-first plus an open format is a selling point. |
| Row Zero (billion-row spreadsheet) **acquired by Databricks** and folded into Genie/Unity Catalog [20] | 24 Sep 2026 | The "big-data spreadsheet" idea is proven, but it is now tied to one warehouse vendor. Nobody owns it on the laptop. |
| Deepnote **open-sourced** its YAML `.deepnote` format and toolkit (Apache-2.0) [16] | Nov 2025 | Notebook vendors are moving to plain-text formats. Ours must be at least as diffable. |
| marimo **acquired by CoreWeave**; stays Apache-2.0 [17] | Oct 2025 | The strongest reactive Python notebook is now owned by a cloud vendor. |
| Observable Notebooks 2.0 / **Observable Desktop** (macOS 15+, Apple Silicon only, preview, account required); Notebook Kit is ISC [7] | Jul 2025 → | A local file-based notebook, but single-platform and tied to an account. |
| Tableau Next / "Agentic Analytics Platform" across Cloud, Server and Desktop [4] | May 2026 | Incumbents compete on AI agents. We compete on openness, plus agents driving our CLI/MCP. |
| Excel **Agent Mode** ("Editing with Copilot") is GA on the web, but needs an M365 Copilot or M365 Premium licence [5] | 2025–26 | AI inside a spreadsheet is now expected. Ours must be BYO-key/local and visible. |
| Superset 6.1 ships an MCP service and an extensions framework [12] | May 2026 | MCP is now table stakes for BI. Shipping it is not enough to stand out; it has to be complete and well designed. |
| Power BI Pro price went from $10 to $14, PPU from $20 to $24; Copilot needs F2+/P1+ capacity [1] | Apr 2025 | Lock-in costs keep rising. This helps the "free and open" pitch. |

---

## 1. Competitor profiles

**Power BI (Microsoft).** Proprietary. Desktop is free; Pro is **$14**, PPU **$24** (annual billing), Fabric capacity extra [1]. Engine: VertiPaq in-memory columnar plus DirectQuery; Power Query (M) for ETL. Languages: DAX, M, plus R/Python visuals. Practical size: a Pro import model is about 1 GB compressed (PPU larger); DirectQuery is warehouse-bound. Strengths: huge visual catalogue (AppSource custom visuals), pervasive in the enterprise, Excel/Teams integration, PBIP/TMDL/PBIR text formats (PBIR is the default for new reports from Jan 2026) [23]. Weaknesses: **Desktop is Windows-only**, DAX has a steep learning curve, git support has come slowly, sharing is cloud-licensed, there are no animated charts without custom visuals, and the AI needs paid capacity.

**Tableau (Salesforce).** Proprietary. Cloud Standard: Creator **$75**, Explorer $42, Viewer $15. Enterprise: $115/$70/$35 [2][3]. Tableau Public is free. Engine: **Hyper**, a compiling in-memory/extract engine [25], plus live connections. Languages: VizQL calc fields, LOD expressions, TabPy/Rserve. Practical size: hundreds of millions to billions of rows in extracts. Strengths: the **gold standard for drag-and-drop shelves**, beautiful defaults, Pages shelf animation, a strong marks card (colour/size/shape/detail). Weaknesses: expensive, `.twb` is verbose XML and diffs poorly, no Linux desktop, weak programmatic authoring, the AI features (Tableau Next) are tied to Salesforce/Agentforce [4].

**Excel + Power Query (Microsoft 365).** Proprietary, M365 subscription; Copilot/Agent Mode needs extra licensing [5]. Engine: cell-based recalc engine plus Power Query (M) plus Data Model (VertiPaq). Languages: Excel formulas (LET/LAMBDA/dynamic arrays), M, DAX (Power Pivot), Python in Excel (cloud-executed), VBA/Office.js. Practical size: **1,048,576 rows per sheet**; the Data Model reaches tens of millions of rows, limited by RAM. Strengths: universal skills, the formula language *is* the moat, offline desktop, a vast add-in ecosystem. Weaknesses: row limit, poor reproducibility (logic hidden in cells), binary-ish `.xlsx` diffs, Python runs in Microsoft's cloud rather than locally, no Linux, weak charts for modern dataviz.

**Hex.** Proprietary SaaS. Community is free; Professional **$36**/editor; Team **$75**/editor (raised from $50 on 2026-11-01 per a third-party tracker) [6]. Raised a $100M round in Oct 2026 [30]. Engine: warehouse pushdown plus a Python kernel plus DuckDB-based "dataframe SQL". Languages: SQL, Python, no-code cells. Practical size: warehouse-bound; in-memory limited by kernel RAM tier. Strengths: polished notebook-to-app publishing, strong AI agent ("Magic"), good charts, reactive DAG of cells. Weaknesses: cloud-only, closed, per-editor cost, no offline use, no Excel formulas, project files are not portable.

**Observable (Framework / Notebooks 2.0).** Framework and Notebook Kit are open source (**ISC**) [24]; the hosted platform is paid; Desktop is a free macOS-only preview that needs an account [7]. Engine: browser JS plus DuckDB-wasm; "data loaders" in any language precompute at build time. Languages: JS, SQL, Markdown, plus any language in loaders. Practical size: browser memory (low GBs) unless pre-aggregated. Strengths: **best-in-class chart craft** (D3, Observable Plot), static-site output, files live in git. Weaknesses: developer-only (no grid, no drag-and-drop, no formulas). Framework's last push was May 2026 while effort moved to Notebook Kit [24], so its direction is uncertain. Desktop runs on macOS only.

**Quadratic.** **Now closed-source** (was "Quadratic Source Available License", non-commercial) [8][24]. Free personal plan; Pro about $18–20/user (aggregators disagree) [8]. Engine: Rust/WASM grid on WebGL, with Pyodide and JS cells. Languages: Excel formulas, Python, JS, SQL. Practical size: browser memory, roughly millions of cells (est.). Strengths: the closest product to our "formulas + code in a grid" vision, an infinite canvas, AI. Weaknesses: browser/cloud only, closed, self-hosting needs a licence key, not out-of-core, no BI dashboards or shelves.

**Grist.** `grist-core` is **Apache-2.0** (12k stars) [9]. Hosted plans about $8–10/user; the desktop app is free and works offline [26]. Engine: SQLite document plus a Python formula sandbox. Languages: Python formulas (Excel-like function names), REST API. Practical size: about 100k rows per document (est., recalculation is per document). Strengths: relational spreadsheet (column types, references), access rules, self-hostable, desktop app on all three OSes. Weaknesses: small-data scale, basic charts, no SQL querying, row-level Python recalc is slow at scale.

**Rill.** **Apache-2.0** [24]. Team plan from **$250/mo** (unlimited seats, usage-based) [10]. Engine: DuckDB locally, ClickHouse/DuckDB in the cloud. Languages: SQL plus YAML metrics views. Practical size: tens of GB locally, TB in the cloud. Strengths: **fastest "explore" UX** (sub-second slice-and-dice), dashboards-as-code, single binary, local-first development, CLI. Weaknesses: narrow chart vocabulary, no formulas or spreadsheet, no Python, no animation, opinionated metrics-only model.

**Evidence.** Framework is **MIT** [11]; Evidence Studio is a paid hosted product (editor, agent, MCP, scheduling) [11]. Engine: source queries cached to Parquet, then DuckDB-wasm in the browser. Languages: SQL plus Markdown (plus Svelte components). Practical size: browser-bound for interactive filtering (est. tens of millions of rows if pre-aggregated). Strengths: reports-as-code, git-native, nice ECharts defaults, static HTML output. Weaknesses: no GUI authoring in open source, no drag-and-drop, no Python, and one tracker reports the OSS repo as "dormant" in Q3 2026 (unverified) [11].

**Apache Superset.** **Apache-2.0**, 75k stars [24]; Preset sells hosting. v6.0 brought an Ant Design v5 redesign and dark mode; v6.1 (May 2026) added an MCP service and extensions [12]. Engine: pushes SQL to the warehouse (sqlglot parsing). Languages: SQL, Jinja. Practical size: warehouse-bound. Strengths: 40+ chart types (ECharts), SQL Lab, RBAC, plugin visualisations, large community. Weaknesses: server deployment only (Python/Redis/metadata DB), clunky authoring UX, no local files without a database, dashboards are not truly diff-friendly.

**Metabase.** **AGPL** core plus a commercial `enterprise/` directory [24]. Cloud Starter **$100/mo** for 5 users (+$6/user), Pro **$575/mo** for 10 (+$12/user) [13]. Engine: warehouse pushdown. Languages: GUI query builder, SQL, custom expressions. Practical size: warehouse-bound. Strengths: the friendliest query builder for non-coders, clean visuals, Metabot AI, easy embedding. Weaknesses: the AGPL licence rules out code reuse for us, it is server-only, has limited advanced charts and serialisation only in paid tiers.

**Lightdash.** MIT core plus a commercial `ee/` directory [24]. Cloud Pro **$2,400/mo** (unlimited users) [14]. Engine: dbt semantic layer pushed down to the warehouse. Languages: dbt YAML plus SQL. Practical size: warehouse-bound. Strengths: metrics defined in dbt, "dashboards as code" CLI, AI agents. Weaknesses: needs dbt and a warehouse, no local files, average charts, expensive cloud plans.

**Count.** Proprietary SaaS. Free tier (1 project, 3 canvases, 5 users), Pro about $49/editor (third-party) [15]. Engine: warehouse plus in-browser DuckDB. Languages: SQL, low-code cells. Practical size: warehouse-bound. Strengths: an infinite **canvas** mixing SQL cells, charts and whiteboard for collaborative "data storytelling". Weaknesses: cloud-only, closed, no formulas or offline use, limited exports.

**Deepnote.** Notebook format and toolkit are **Apache-2.0** since Nov 2025 [16]; the cloud (compute, agent, collaboration) is paid. Engine: Jupyter kernels. Languages: Python, SQL, R. Practical size: kernel RAM. Strengths: collaborative notebook, SQL blocks, AI agent, the new YAML project format. Weaknesses: the rich UI is still cloud-centric, so local use is mostly through IDE extensions; no spreadsheet or BI shelves.

**marimo.** **Apache-2.0**, 23.6k stars [24]; owned by CoreWeave [17]. Engine: a reactive Python DAG; DuckDB SQL cells; Polars-friendly. Languages: Python, SQL. Practical size: host RAM; out-of-core via DuckDB/Polars lazy APIs. Strengths: **notebooks stored as pure `.py`** (git-perfect), reactive execution, app mode, WASM HTML export, CLI, AI with BYO key or Ollama. Weaknesses: coders only, charts depend on Altair/Plotly code, no formulas or drag-and-drop dashboards.

**Perspective.** **Apache-2.0**, repo moved from `finos/perspective` to `perspective-dev/perspective` (GitHub redirect) [18][24]; Prospective.co sells the enterprise version. Engine: C++ compiled to WASM (and native Python/Rust), Arrow-native, streaming. Languages: JS, Python, Rust; ExprTK-style expression columns. Practical size: tens of millions of rows in the browser; more through server or virtual backends. Strengths: **fastest pivoting grid and WebGL charts for streaming data**, drag-and-drop pivot configuration, embeddable. Weaknesses: a component, not an app; basic chart styling; no notebooks, formulas or project model.

**Datasette.** **Apache-2.0** [24]; still **1.0 alpha** (1.0a43 on 15 Nov 2026, milestone 53% complete) [19]. Engine: SQLite. Languages: SQL, Python plugins. Practical size: multi-GB SQLite. Strengths: publish data as an instant JSON/HTML API, 100+ plugins, CLI-first, LLM tooling around it. Weaknesses: SQLite performance for analytics, minimal charts (plugins), no formulas or dashboards.

**Row Zero.** Proprietary SaaS, **acquired by Databricks on 24 Sep 2026** [20]. The standalone product continues for existing users. Free tier ("10s of millions of rows"), paid tiers about $12–30/user (sources conflict) [20]. Engine: a cloud columnar engine behind an Excel-compatible grid. Languages: Excel formulas, Python, SQL connectors. Practical size: **1B+ rows** (cloud). Strengths: proves that Excel UX at billion-row scale is wanted. Weaknesses: cloud-only, closed, and its future is now inside Databricks.

**Notable 2025–2026 entrants and adjacent projects**
- **Univer** (Apache-2.0, 31k stars) is an embeddable spreadsheet/doc engine in TypeScript [24]. It is a candidate reuse component, not a competitor.
- **IronCalc** (Apache-2.0, 4.3k stars) is a Rust spreadsheet engine with an Excel formula evaluator [24]. A strong candidate for the cell-level formula path.
- **Graphic Walker / PyGWalker** (Apache-2.0, 16k stars) provides a Tableau-style drag-and-drop UI on dataframes [24].
- **OpenSheet** (Show HN, 22 Jan 2026) is a duckdb-wasm, local-first spreadsheet built for AI agents [22]. It validates the "agent-drivable sheet" idea.
- **Julius, Fabi.ai, Zerve** are closed AI-native "chat with data" tools that generate SQL/Python [31]. Their weaknesses are opacity, cloud-only operation and no formulas.
- **Teable** (core AGPL) is an Airtable-style, Postgres-backed tool [24].
- **Positron** (Posit IDE) uses a custom source-available licence [24].

---

## 2. Feature × competitor matrix

Columns: **PBI** Power BI · **Tab** Tableau · **XL** Excel+PQ · **Hex** · **Obs** Observable · **Quad** Quadratic · **Gri** Grist · **Rill** · **Evi** Evidence · **Sup** Superset · **Meta** Metabase · **LD** Lightdash · **Cnt** Count · **Dn** Deepnote · **mar** marimo · **Per** Perspective · **Dst** Datasette · **R0** Row Zero.

| Feature | PBI | Tab | XL | Hex | Obs | Quad | Gri | Rill | Evi | Sup | Meta | LD | Cnt | Dn | mar | Per | Dst | R0 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Formula language | ● DAX/M | ● calc/LOD | ● | ◐ | ○ | ● | ● Py | ◐ | ○ | ◐ | ◐ | ◐ | ◐ | ○ | ○ | ◐ | ○ | ● |
| SQL | ◐ | ◐ | ○ | ● | ● | ● | ○ | ● | ● | ● | ● | ● | ● | ● | ● | ◐ | ● | ● |
| Python | ◐ | ◐ | ◐ cloud | ● | ◐ | ● | ● | ○ | ○ | ○ | ○ | ○ | ◐ | ● | ● | ◐ | ◐ | ● |
| R | ◐ | ◐ | ○ | ○ | ◐ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ● | ○ | ○ | ○ | ○ |
| Out-of-core scale (laptop) | ◐ | ● | ○ | ◐ | ◐ | ◐ | ○ | ● | ◐ | ◐¹ | ◐¹ | ◐¹ | ◐ | ◐ | ◐ | ● | ◐ | ●² |
| Chart beauty (defaults) | ◐ | ● | ◐ | ● | ● | ◐ | ○ | ● | ● | ◐ | ● | ◐ | ● | ◐ | ◐ | ◐ | ○ | ◐ |
| Drag-and-drop shelves | ● | ● | ◐ | ◐ | ○ | ○ | ◐ | ◐ | ○ | ◐ | ● | ● | ◐ | ◐ | ◐ | ● | ○ | ◐ |
| Animated / time-play charts | ◐ | ● | ○ | ○ | ● code | ◐ | ○ | ○ | ○ | ○ | ○ | ○ | ○ | ◐ | ◐ | ◐ live | ○ | ○ |
| n-dim encodings (≥5 channels + facets) | ◐ | ● | ○ | ◐ | ● | ◐ | ○ | ○ | ◐ | ◐ | ○ | ◐ | ◐ | ◐ | ● code | ◐ | ○ | ○ |
| Export: H C P X D V B³ | C X D | C X D B* | C X D | C D | H C P B | C X P | C X B | C X P | H C D | C X D | C X D | C X D | C D | C D B | H C B | H C | C | C X P |
| Reproducible / git-friendly | ◐ PBIP | ○ | ○ | ◐ | ● | ○ | ○ | ● | ● | ◐ | ◐ | ● | ○ | ● | ● | ◐ | ◐ | ○ |
| Plugins / extensions | ● | ● | ● | ○ | ● | ○ | ◐ | ○ | ◐ | ● | ◐ | ◐ | ○ | ◐ | ◐ | ● | ● | ○ |
| Offline / local-first | ◐ Win | ◐ | ● | ○ | ◐ | ○ | ● | ● | ● | ○ | ○ | ○ | ○ | ◐ | ● | ● | ● | ○ |
| CLI / agent drivability (CLI, API, MCP) | ◐ | ◐ | ◐ | ◐ | ◐ | ◐ | ◐ | ● | ◐ | ◐ | ◐ | ● | ○ | ◐ | ● | ○ | ● | ○ |
| AI assist | ● $ | ● $ | ● $ | ● | ◐ | ● | ◐ | ◐ | ◐ | ◐ | ● | ● | ● | ● | ● | ○ | ◐ | ◐ |
| Cross-platform desktop (mac/Win/Linux) | ○ | ◐ | ◐ | ○ | ◐ mac | ○ | ● | ◐ | ◐ | ○ | ○ | ○ | ○ | ○ | ◐ | ◐ lib | ◐ | ○ |
| Licence | prop | prop | prop | prop | ISC + prop | closed | Apache | Apache | MIT | Apache | AGPL | MIT+ee | prop | Apache + prop | Apache | Apache | Apache | prop |

¹ Warehouse-bound: these tools scale only if you already run a database. They have no local file engine.
² Cloud only.
³ H = standalone HTML, C = CSV, P = Parquet, X = XLSX, D = PDF/PNG, V = video (MP4/GIF), B = reproducible bundle. B* = Tableau `.twbx` (packaged but proprietary). **No competitor exports video.** Export cells are best-effort from product docs and familiarity (est.).

**Observed gap:** no product scores ● on all of *formula language + out-of-core local scale + drag-and-drop + git-friendly + CLI/MCP + cross-platform desktop*. Tableau comes closest on the BI axes but fails on openness, Linux and git. marimo and Rill come closest on the open axes but fail on formulas and drag-and-drop.

---

## 3. How we beat it (per feature)

| Feature | Best today | How we beat it (concrete requirement) |
|---|---|---|
| Formula language | Excel (syntax), Power BI DAX (model semantics) | Excel syntax including LET/LAMBDA/XLOOKUP and structured refs, **compiled to vectorised engine plans**, so `=SUMIFS(T[Amt],T[Cat],"YES")` runs on 1B rows in seconds. Add cross-file namespaces and a conformance suite against Excel results published as a public scoreboard. Errors use Excel codes plus source spans. |
| SQL | Hex, Rill, Superset | One SQL dialect (DuckDB/DataFusion via ADR-B) over every table, sheet and file. SQL ⇄ formula ⇄ Python are interchangeable views of the same IR, and you can see the generated SQL for any formula. |
| Python | Hex, marimo, Deepnote | Out-of-process kernel with **zero-copy Arrow IPC**, so a Python crash cannot kill the app. Python runs locally, unlike Excel's cloud Python. marimo-style reactivity across formula, SQL and Python cells. |
| R | Deepnote, Power BI visuals | First-class R kernel through the same Arrow IPC contract. This is cheap once the kernel protocol exists, and nobody in BI does R well. |
| Out-of-core scale | Tableau Hyper, Row Zero (cloud), Rill | Target **100M–1B rows on a laptop** through spill-to-disk engine, lazy catalog and Parquet cache. Publish reproducible benchmarks (`bench/`) against Excel, Power BI Desktop, Tableau extracts and Quadratic. Use a virtualised grid that never materialises more than the viewport. |
| Chart beauty | Tableau, Observable Plot, Evidence | Ship a design system (type scale, perceptual palettes, light/dark parity) applied by default, plus auto-aggregation and binning so large data never renders as mush. r/dataisbeautiful-grade templates (ridgeline, beeswarm, slope, small multiples). |
| Drag-and-drop | Tableau shelves, Metabase builder | Tableau-grade shelves (rows/cols/marks card/filters/pages) that **emit a readable viz-spec YAML**. Every drag is code, and code edits round-trip back to the shelves. |
| Animated / time charts | Tableau Pages, Observable (code) | A first-class `time`/`frame` encoding channel with a play bar, tweening and frame-by-frame scrubbing, plus deterministic offline rendering to MP4/GIF/WebM from the CLI. |
| n-dim encodings | Tableau, Observable/Vega-Lite (code) | x, y, z, colour, size, shape, opacity, facet row/col and time, all available on shelves *and* in the spec. Add a GPU path (WebGL/WebGPU) for millions of marks. |
| Export formats | Observable (HTML), Rill/Quad (Parquet) | All of CSV/TSV/Parquet/Arrow/JSON/XLSX/HTML/PNG/SVG/PDF/MP4/GIF from CLI and GUI. The **reproducible zip bundle** (HTML + data + code + `manifest.json` with hashes) is unique: no competitor has it. |
| Reproducibility / git | marimo (`.py`), Evidence/Rill (code) | A plain-text project folder (YAML/MD/SQL/PY), stable key ordering, one object per file, a `diff` CLI that explains semantic changes, deterministic re-runs with seeded RNG and version pinning in the manifest. |
| Plugins | Power BI visuals, Superset, Datasette | WASM component-model plugins with a **permission manifest** (fs/net), a versioned API, and crash isolation. Same plugin types (function/importer/exporter/visual) everywhere, with an index and signing. |
| Offline / local-first | Excel, Grist, marimo, Rill | Fully offline by default; no account; secrets in the OS keychain; opt-in telemetry only. |
| CLI / agent drivability | Rill, marimo, Datasette, Lightdash | **Every GUI action has a CLI verb with `--json` and an MCP tool.** Schema-described, idempotent operations with dry-run, structured errors, and a progress/cancel protocol. Ship agent eval tasks in CI. This is our strongest differentiator against incumbents. |
| AI assist | Excel Copilot, Tableau Next, Hex | Off by default; BYO key or local Ollama. Output is always **visible, editable formula/SQL/code**, never hidden logic. Excel, Power BI and Tableau charge extra for AI ($ in the matrix); ours costs nothing beyond the user's own model. |
| Cross-platform desktop | Grist (Electron), Tableau (mac/Win) | Tauri app on macOS/Windows/Linux, signed and notarised, with auto-update. A small binary (Tauri vs Electron) and native-speed Rust core. Power BI Desktop is Windows-only, which is our easiest wedge. |

---

## 4. What we can legally reuse

All licences below were verified via the GitHub API on 2026-11-21 [24] unless marked.

### 4.1 Compatible with Apache-2.0 (MIT / BSD / ISC / Apache)

| Area | Component | Licence | Stars | Notes / fit |
|---|---|---|---|---|
| Engine | DuckDB | MIT | 43k | Out-of-core SQL, Parquet/CSV/XLSX readers; C API, Rust crate. ADR-B candidate. |
| Engine | Polars | MIT | 40k | Lazy, streaming dataframe in Rust. ADR-B candidate. |
| Engine | Apache DataFusion | Apache-2.0 | 9.6k | Rust-native extensible query engine; best for a custom IR. ADR-B candidate. |
| Engine | arrow-rs / Arrow | Apache-2.0 | 3.7k / 17k | Interchange backbone; IPC for kernels. |
| Engine | ClickHouse / chDB | Apache-2.0 | 51k / 2.9k | Embedded alternative for huge aggregations. |
| SQL tooling | sqlglot | MIT | 9.8k | Dialect transpile and parse (Superset uses it). |
| Lang | PRQL | Apache-2.0 | 11k | Optional pipeline frontend (Track C). |
| Lang | Malloy | MIT | 2.6k | Semantic-model ideas (Track C). |
| Formula | IronCalc | Apache-2.0 | 4.3k | Rust Excel engine and function library. Best candidate for the cell-level path (Track C/D). |
| Formula | Formula.js | MIT | 0.8k | JS Excel function implementations, useful as a reference and test oracle. |
| Grid | Glide Data Grid | MIT | 5.4k | Canvas-rendered, millions of rows, React. Top pick for Table sheets. |
| Grid | Perspective + regular-table | Apache-2.0 | 11.6k / 0.4k | Streaming pivot grid plus WebGL charts; embed for pivot/explore. |
| Grid | AG Grid **Community** | MIT | 16k | Only the MIT packages. Enterprise packages are commercial, so avoid them. |
| Spreadsheet UI | Univer | Apache-2.0 | 31k | Full spreadsheet UI/engine (TS); option if we want Excel-like editing chrome. |
| Spreadsheet UI | Fortune-sheet | MIT | 3.8k | Lighter alternative; last push Dec 2025. |
| Charts | Vega / Vega-Lite | BSD-3 | 12k / 5.6k | Grammar-of-graphics spec; natural basis for `viz-spec`. |
| Charts | Mosaic (UW IDL) | BSD-3 | 1.4k | Vega-Lite-like grammar plus **DuckDB-backed scalable linked views**; very close to our architecture. |
| Charts | Apache ECharts | Apache-2.0 | 68k | Broad catalogue, animation timeline component, canvas/SVG, good defaults. |
| Charts | Observable Plot / D3 | ISC | 5.4k / 114k | Best-in-class craft; D3 for bespoke visuals. |
| Charts | deck.gl | MIT | 15k | GPU layers for millions of points and maps. |
| Charts | uPlot | MIT | 11k | Fastest time-series line charts. |
| Charts | Plotly.js / AntV G2 / AntV S2 | MIT | 18k / 13k / 1.7k | Plotly for 3D/animation frames; S2 for pivot tables. |
| Shelves | Graphic Walker / PyGWalker | Apache-2.0 | 3.3k / 16k | Tableau-style drag-and-drop to study or fork for shelves. |
| IO | calamine | MIT | 2.5k | Fast XLSX/XLS/ODS reader in Rust. |
| IO | rust_xlsxwriter | Apache-2.0 (dual MIT) | 0.6k | XLSX writer with charts and formulas. |
| IO | excelize (Go) / SheetJS CE | BSD-3 / Apache-2.0 | 21k / 36k | Reference only. SheetJS moved off GitHub (last GH push 2024) and its npm package is stale, so pin carefully. |
| App | Tauri | Apache-2.0/MIT | 113k | Desktop shell. |
| Plugins | wasmtime | Apache-2.0 | 19k | WASM component-model host. |
| GPU | wgpu / egui | Apache-2.0/MIT | 19k / 32k | Native GPU rendering if we leave the webview for charts. |
| Patterns | Superset, Rill, Grist-core, Evidence, marimo, Deepnote toolkit, Datasette, Redash (BSD-2), Observable Framework (ISC) | permissive | — | Study and borrow code: marimo's `.py` format, Rill's YAML dashboards, Evidence's Markdown+SQL, Datasette's plugin hooks. |

### 4.2 Incompatible: avoid copying code

| Component | Licence | Why avoid |
|---|---|---|
| HyperFormula (Handsontable) | **GPLv3** or proprietary | Copyleft would force GPL on us. Use IronCalc/Formula.js instead. |
| Handsontable | Commercial (since v7) | Paid licence. |
| AG Grid Enterprise packages | Commercial | Only the MIT community packages are allowed. |
| Metabase core | **AGPL-3.0** (+ commercial `enterprise/`) | Network copyleft. Ideas only. |
| Teable core apps | **AGPL-3.0** (its `packages/` are MIT) | Same. |
| VisiData | **GPL-3.0** | Copyleft. |
| Mito | Mixed, with pro/enterprise directories under separate licences | Unclear; avoid. |
| Lightdash `ee/`, Metabase `enterprise/` | Commercial | Only the MIT/AGPL portions are open. Lightdash MIT outside `ee/` is fine. |
| Quadratic | Closed (formerly Source-Available, non-commercial) | Not reusable. |
| Positron | Custom source-available | Not OSI. |
| Highcharts, amCharts, Tableau Hyper API, Power BI visuals SDK runtime | Proprietary | Not redistributable under Apache. |
| backtesting.py and similar quant libraries | AGPL-3.0 | Relevant to Track G: check every analysis library. |
| Anything under BSL / SSPL / Elastic-2.0 / Commons Clause | Source-available | Not OSI. Flag in `cargo-deny` / license-checker deny-lists. |

**Action:** add a `deny.toml` licence allow-list (Apache-2.0, MIT, BSD-2/3, ISC, Zlib, Unicode-3.0, MPL-2.0 file-level only after review) and an equivalent npm check in CI from M1.

---

## 5. MVP-critical takeaways: top 10 features by value vs build cost

Value and cost are scored 1–5 (est.). The ratio is value÷cost, and ranking weighs both the ratio and absolute value.

| # | Feature | Value | Cost | Why it matters / who | Reuse that lowers cost |
|---|---|---|---|---|---|
| 1 | **Instant local import + query of CSV/Parquet/XLSX/JSON at 100M+ rows** (lazy catalog, Parquet cache) | 5 | 2 | The core promise ("fastest in class"); all personas; beats Excel's 1M rows | DuckDB/Polars/DataFusion, calamine |
| 2 | **CLI with `--json` + MCP server over the same core API** | 5 | 2 | The unique wedge; agents can build analyses; enables E2E testing for free | core API design; MCP SDK |
| 3 | **Virtualised Table sheet** (sort/filter/column stats/type inference) on Arrow | 5 | 2 | The Excel persona's first five minutes | Glide Data Grid |
| 4 | **Plain-text, git-friendly project format** + atomic writes | 4 | 1 | Openness and reproducibility; nearly free if designed now | marimo/Rill/Evidence patterns |
| 5 | **Excel-syntax column formulas with structured refs → vectorised plans** (top ~150 functions incl. SUMIFS/XLOOKUP/LET) | 5 | 4 | The headline differentiator against notebooks and BI tools | IronCalc functions; Formula.js as oracle |
| 6 | **Grammar-of-graphics charts with excellent defaults + auto-aggregation** (bar/line/area/scatter/heatmap/histogram/box, facets) | 5 | 3 | "Beautiful" is a stated goal; needed for dashboards | Vega-Lite / Mosaic / ECharts (Track E) |
| 7 | **Standalone HTML dashboard + reproducible zip bundle export** (plus CSV/Parquet/XLSX/PNG/SVG) | 5 | 3 | No competitor has the bundle; sharing without a server | rust_xlsxwriter; Vega/ECharts static rendering |
| 8 | **Drag-and-drop shelves + pivot** that round-trip to the viz-spec | 4 | 3 | The BI persona; Tableau parity on the most-loved interaction | Graphic Walker ideas; Perspective pivot |
| 9 | **Python kernel over Arrow IPC** (out-of-process, restartable) | 4 | 3 | The coder/scientist persona; R/Julia reuse the same protocol later | pyarrow; Jupyter messaging ideas |
| 10 | **Animated time-channel charts + MP4/GIF export from CLI** | 4 | 3 | Unique (no competitor exports video); shareable "wow" demos | ECharts timeline or Vega + headless render + ffmpeg (LGPL, invoke as an external binary) |

Next in line: optional NL→formula/SQL AI (value 3, cost 2), Monte Carlo/actuarial toolkits (4, 3; Track G), WASM plugins (3, 4), R/Julia kernels (3, 2 once Python exists), dashboards canvas (4, 3).

**Strategic takeaways**
1. The open, local, fast Excel-at-scale slot is **vacant**: Quadratic closed its source, Row Zero went to Databricks, and Rows shut down.
2. Agent drivability (CLI + MCP) is emerging everywhere (Superset 6.1, Lightdash, Rill, Evidence Studio), but nowhere does it span spreadsheet, notebook and BI together. Make it complete and best-documented.
3. Competitors charge for AI. Ours costs nothing beyond the user's own key or local model, and its output is visible, editable code.
4. Linux and Windows-free users are unserved by Power BI and Tableau Desktop. Cross-platform is an easy wedge.
5. Reuse aggressively: the engine, grid, chart grammar and XLSX IO are all available under permissive licences. Our own code should concentrate on the **formula→IR→plan compiler, the viz-spec/shelves round-trip, the project format, and the CLI/MCP surface**.

---

## 6. Project-name shortlist

All registry checks are live HTTP status codes from 2026-11-21: 404 = free, 200 = taken. The URLs used were crates.io `/api/v1/crates/<n>` (with a User-Agent), PyPI `/pypi/<n>/json` and npm `registry.npmjs.org/<n>`. "DNS" means an A record exists for `.com`/`.dev`/`.io`. That shows a domain is in use but does not prove it is for sale or unavailable. Trademark status comes from a web search only; **no USPTO/EUIPO clearance search was done**, so commission one before launch.

| Name | Evokes | crates | PyPI | npm | GitHub handle | DNS (.com/.dev/.io) | Existing product / mark found | Verdict |
|---|---|---|---|---|---|---|---|---|
| **Cellerate** | cell + accelerate = fast spreadsheet | free | free | free | user `cellerate` exists (0 repos) | none / none / none | CellerateRX (wound-care collagen) and a UK battery-automation firm [29]. Both are non-software classes. | **Top pick** |
| **Velocell** | velocity + cell | free | free | free | free | none / none / none | None found (one hobby GitHub repo "VeloCell") | **Top 3** |
| **Kalq** | calc, 4 letters, nice CLI (`kalq run`) | free | free | free | user exists (1 repo) | all resolve | Discontinued GPL Windows calculator "Kalq" (2014) [27]; KALQ thumb-keyboard layout (2013 research) | **Top 3** (moderate risk; domains taken) |
| **Cheetab** | cheetah + tab = fastest table | free | free | free | free | none / none / none | None found | Strong, but reads like a typo of "cheetah" |
| **Tabulix** | tabula + -ix | free | free | free | org exists (0 repos, squatted) | .com resolves | None found | OK, but feels generic |
| **Sumrise** | SUM + sunrise | free | free | free | user exists (33 repos) | .io resolves | None found | Pleasant but soft; "speed" is missing |
| **Plotwise** | plotting + wise | free | free | free | org exists (0 repos) | all resolve | None found | Too chart-only for a full platform |
| **Tabulo** | Latin/Esperanto "table" | free | free | free | user exists | .com/.dev resolve | **Existing macOS data-list app "Tabulo"** (sort/total/filter, CSV export) [28], which is the same category | Avoid |

Names that were checked and rejected because they are taken on all three registries and/or are major marks: `velox` (Meta's Velox engine), `calcite` (Apache Calcite), `tesseract`, `quanta`, `lumen`, `vellum`, `celerity`, `axiom`, `tessel`, `quilt`, `numbat`. Also `fathm` (Fathom data-analysis edu software / Fathom Analytics conflict) and `kolumn` (npm taken).

**Recommendation**
1. **Cellerate**. It is the most on-message name (cells, made fast), free on all three registries, has no `.com/.dev/.io` in use, and the only marks found are in unrelated classes (medical, battery hardware). Use a short CLI alias (`cel`) because the full word is nine characters to type.
2. **Velocell**. Same message, completely clean (no GitHub handle, no domains, no products).
3. **Kalq**. The shortest and best as a CLI command. Lower confidence: the domains are in use and the name collides with an old GPL calculator and the KALQ keyboard.

Before committing: reserve the crates/PyPI/npm names with placeholder packages, the GitHub org, and the domain. Then run a USPTO/EUIPO class 9/42 search.

---

## Sources
1. Power BI pricing — https://www.microsoft.com/en-us/power-platform/products/power-bi/pricing
2. Tableau Cloud pricing — https://www.tableau.com/pricing/cloud
3. Tableau Server/Enterprise pricing — https://www.tableau.com/pricing/server
4. Tableau Next / agentic analytics — https://salesforce.com/analytics/tableau-next ; https://www.tableau.com/es-es/blog/top-announcements-tableau-conference-2026
5. Excel Agent Mode — https://support.microsoft.com/office/agent-mode-in-excel-a2fd6fe4-97ac-416b-b89a-22f4d1357c7a
6. Hex pricing — https://hex.tech/pricing/ ; https://www.usagepricing.com/blueprint/hex
7. Observable Desktop / Notebook Kit — https://observablehq.com/notebook-kit/desktop ; https://observablehq.com/notebook-kit/
8. Quadratic closed-source note — https://www.quadratichq.com/blog/comparing-the-5-best-open-source-spreadsheets ; pricing https://quadratichq.com/pricing ; former licence https://scancode-licensedb.aboutcode.org/quadratic-sal-2024.html
9. Grist core — https://github.com/gristlabs/grist-core
10. Rill plans — https://docs.rilldata.com/other/plans ; https://github.com/rilldata/rill
11. Evidence — https://github.com/evidence-dev/evidence ; https://evidence.dev/blog/evidence-studio ; activity tracker https://ideaproof.io/open-source/project/evidence
12. Superset 6.1 — https://preset.io/blog/apache-superset-6-1-release/ ; 6.0 https://preset.io/blog/apache-superset-6-0-release/
13. Metabase pricing — https://www.metabase.com/upgrade/
14. Lightdash pricing — https://lightdash.com/pricing ; https://www.g2.com/products/lightdash/pricing
15. Count pricing — https://count.co/pricing ; https://www.modern-datatools.com/tools/count/pricing
16. Deepnote open source — https://deepnote.com/changelog/2025-11-05
17. CoreWeave acquires marimo — https://coreweave.com/news/coreweave-acquires-marimo-to-unify-the-generative-ai-developer-workflow
18. Perspective — https://github.com/perspective-dev/perspective
19. Datasette 1.0a43 — https://simonwillison.net/2026/Nov/15/datasette/
20. Databricks acquires Row Zero — https://www.databricks.com/company/newsroom/press-releases/databricks-acquires-row-zero-bringing-live-governed-spreadsheets ; https://techcrunch.com/2026/09/24/databricks-buys-row-zero-and-is-scouting-for-more-startups-to-acquire/ ; pricing https://rowzero.com/pricing
21. Rows joins Superhuman / sunset — https://rows.com/blog/post/rows-is-joining-superhuman
22. OpenSheet — https://baeseokjae.github.io/posts/opensheet-spreadsheet-framework-agents-2026/
23. Power BI TMDL/PBIP — https://powerbi.microsoft.com/en-gb/blog/tmdl-in-power-bi-desktop-developer-mode-preview/
24. GitHub REST API licence/star checks, 2026-11-21 — `https://api.github.com/repos/<owner>/<repo>` and `/license`
25. Tableau Hyper — https://help.tableau.com/current/server/en-us/data_engine2_intro.htm
26. Grist pricing / desktop — https://toolradar.com/tools/grist/pricing
27. Kalq calculator — https://alternativeto.net/software/kalq/about
28. Tabulo (macOS) — https://www.macupdate.com/app/mac/52404/tabulo
29. Cellerate (company) — https://www.cbinsights.com/company/cellerate
30. Hex $100M round — https://www.usagepricing.com/blueprint/activity/hex-2026-10-27-100m-funding-round
31. Julius vs Fabi — https://www.fabi.ai/blog/julius-ai-vs-fabi-ai
