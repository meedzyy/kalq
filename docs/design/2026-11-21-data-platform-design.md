# Design Spec: Kalq — Open-source, code-first data platform

- **Date:** 2026-11-21
- **Status:** Historical draft. Features below are design goals.
- **Name:** Kalq
- **Licence:** Apache-2.0

## 1. Problem and goals
Power BI and Tableau lock analysis logic into proprietary formats and languages (DAX, VizQL, .pbix/.twbx). Excel is approachable but stops at ~1M rows and has weak reproducibility. Notebooks are powerful but intimidating. **Goal:** a free, open, cross-platform data platform that is:

1. **Fastest in class.** Speed and efficiency are the top priority; target 100M–1B+ rows out-of-core on a laptop.
2. **Approachable.** Excel-style formulas (`=SUMIFS(Table1[Money Amount], Table1[Category 1], "YES")`) and optional natural language.
3. **Open.** Real languages (SQL, Python, R, Julia, JS; later C/C++/C#/Lean 4; LaTeX for maths), open project format, git-friendly.
4. **Beautiful.** Polished default visuals, n-dimensional and animated (time) charts.
5. **Portable output.** Export to every important format, plus a reproducible zip bundle.
6. **Extensible.** Plugins for everything beyond the core, so bugs stay isolated.
7. **Research-driven.** Every core choice is justified by benchmarks and a competitive matrix.

**Non-goals for v0.1:** real-time multiplayer, hosted cloud service, distributed/cluster compute, mobile apps.

## 2. Users (all four from day 1)
| Persona | Hook | Must-have |
|---|---|---|
| Excel power user | Same formulas, more scale | Excel syntax, grid UI, structured refs |
| BI / dashboard builder | Openness, no DAX lock-in | Drag-and-drop shelves, dashboards, HTML export |
| Coder / data scientist | Fast visual front end over code | SQL/Python/R kernels, Arrow interop, CLI |
| Actuarial / quant / scientist | Domain toolkits | Monte Carlo, life tables, reserving, fitting, ODEs |

## 3. Product shape
- **CLI-first, desktop second.** All operations are exposed through a CLI with a `--json` mode and an MCP server, so terminal AI agents can drive the platform. The Tauri desktop app (macOS/Linux/Windows) calls the same core API.
- **Hybrid workspace.** A *project* contains **Table sheets** (Excel-like structured tables), **Notebooks** (formula/SQL/Python/R… cells with inline output) and **Dashboards** (canvas of visuals), all over one shared data model and catalog.
- **Local-first.** Sharing is via git or shared folders. CRDT real-time collaboration is a later plugin.
- **Privacy.** Opt-in crash reports only. Secrets are stored in the OS keychain.

## 4. Architecture (provisional; confirmed by research ADRs)
```
            ┌───────────── Desktop app (Tauri + web UI) ─────────────┐
            │ Table sheets · Notebooks · Dashboards · shelves · AI   │
            └───────────────────────────┬────────────────────────────┘
   CLI (--json) ── MCP server ──────────┤  same Rust core API
                                        ▼
 ┌────────────────────────────── core (Rust) ──────────────────────────────┐
 │ project model · catalog · namespaces (cross-table / cross-file refs)    │
 │ formula: syntax frontends ──► shared expression IR ──► engine plan      │
 │ engine adapter (Arrow in/out; engine chosen in ADR-B)                   │
 │ io: importers/exporters · analysis libs · viz-spec (n-dim, time)        │
 │ plugin-host (WASM sandbox)   kernels (Python/R/Julia/JS via Arrow IPC)  │
 └─────────────────────────────────────────────────────────────────────────┘
```
Crates: `core`, `engine`, `formula`, `io`, `analysis`, `viz-spec`, `kernels`, `plugin-host`, `cli`, `mcp`; `app/` for the Tauri UI; `crates/server/tests/e2e/`, `bench/`.

**Boundaries.** Each crate exposes a small, documented interface. The core never depends on UI. Plugins only see the versioned plugin API. Language kernels run out-of-process, so a crash in Python or R can't take down the app.

### 4.1 Data flow
Import (file/DB/API) → registered in the catalog (lazy; Parquet cache for remote/slow sources) → transformations as formulas/SQL/code compiled to engine plans → results as Arrow → visuals (viz-spec + auto aggregation/downsampling) → export.

### 4.2 Formula layer
- Multiple **user-selectable syntaxes** compile to one **shared expression IR**. MVP frontends: Excel (structured refs, modern functions incl. LET/LAMBDA/XLOOKUP), SQL and Python expressions. Track C decides the IR and any additional frontends (e.g. PRQL/Malloy-style).
- **Namespaces** cover the same table, other tables, and other files/projects (scheme decided in Track C, e.g. `[sales.parquet]Orders[Amount]`).
- **Execution:** column/table formulas compile to vectorised engine expressions; cell-level formulas use an incremental dependency graph. The hybrid split is decided by benchmarks in Track D.
- **Optional AI** (off by default; local Ollama or bring your own key) turns natural language into visible, editable formulas, SQL or code. It never runs hidden logic.

### 4.3 Visualisation
Declarative grammar-of-graphics spec with GPU (WebGL/WebGPU) rendering for millions of points, plus Tableau-style drag-and-drop shelves on top. Encodings go up to *n* dimensions: x, y, z, colour, size, shape, opacity, facet row/col, and time (animation, frame-by-frame). The catalogue includes Power BI-class visuals and r/dataisbeautiful-style visuals. Library choice is made in Track E.

### 4.4 Analysis (wider MVP)
Descriptive stats, pivots, regression, hypothesis tests, time-series basics; Monte Carlo (seeded, multithreaded, distributions, scenarios); actuarial (life tables, commutation functions, chain-ladder, Bornhuetter-Ferguson, discounting/annuities); scientific (curve fitting, ODEs, optimisation, signal basics, units). Existing libraries are reused wherever possible (Track G).

### 4.5 Export
CSV, TSV, Parquet, XLSX, JSON, Arrow; HTML (standalone interactive), PNG, SVG, PDF; MP4/GIF for animated charts. **Reproducible bundle (.zip):** standalone HTML dashboard + data (Parquet/CSV) + all formulas/code + `manifest.json` (versions, hashes, run order), rerunnable via CLI or without the app where possible.

### 4.6 Plugins and kernels
- **WASM plugins** (wasmtime, component model) for functions, importers, exporters and visuals, with a permission manifest (fs/net/etc).
- **Language kernels** as separate processes exchanging Arrow IPC: Python, R, Julia, JS in MVP; C/C++/C#/Lean 4 later (C/C++ for hot numeric UDFs via WASM, Lean 4 for verified formulas).
- Track F measures where the in-process vs out-of-process boundary should sit.

### 4.7 Project format
A folder: `project.yaml`, `tables/*.yaml`, `notebooks/*.(md|py|sql)`, `dashboards/*.yaml`, `.cache/*.parquet` (gitignored). Plain text and diff-friendly; zips into a single shareable file.

## 5. Error handling
- Formula errors use Excel-familiar codes (`#REF!`, `#VALUE!`, `#DIV/0!`, `#N/A`) plus a precise message and source span. CLI `--json` returns structured errors.
- Kernel and plugin crashes are isolated, reported and restartable. A project never corrupts on crash (atomic writes).
- Large operations are cancellable and stream progress.

## 6. Testing and quality
- Unit and property tests per crate. Formula conformance suite compares against Excel results for supported functions.
- Benchmark suite (`bench/`) with regression thresholds in CI.
- CLI end-to-end scripts: import → formula → chart → export bundle → validate HTML.
- Test Studio with WebDriver and repeatable user journeys.
- CI matrix: macOS, Linux, Windows; `cargo fmt`, `clippy`, `cargo-deny`, SBOM.

## 7. Research sprint (Phase 1, gates the architecture)
Tracks A–G as listed in `docs/research/README.md`. Decision method: weighted criteria → measured benchmarks → normalised weighted score → Pareto frontier → ±30% weight-sensitivity. Each track ends in an ADR the owner accepts.

## 8. Milestones (v0.1)
M1 Engine + IO (CLI) → M2 Formula layer → M3 Analysis → M4 Viz + export via CLI → M5 Plugins, kernels, MCP → M6 Desktop GUI → M7 Hardening, signed installers, v0.1.0. Each milestone gets its own implementation plan. Rough part-time estimate after research: 6–8 months.

## 9. Lifecycle and sustainability
SemVer, Conventional Commits, generated changelogs, signed/notarised installers, auto-update, deprecation policy, versioned plugin API; ADR/RFC process; `SECURITY.md` disclosure; GitHub Sponsors, Open Collective and grants. The software stays completely free.

## 10. Open questions (resolved by research)
Engine (B), formula IR and frontends (C), execution split (D), chart stack (E), plugin boundary (F), analysis library picks (G), project name (A).
