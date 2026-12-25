# Track H5: Plugins and extensibility (lessons and architecture v2)

- **Date:** 2026-11-23
- **Status:** Research complete. Proposes plugin architecture v2 (successor to ABI v1 in `crates/plugins/ABI.md`; would amend [ADR-0005](../adr/0005-plugins-kernels.md)).
- **Builds on:** [F-plugins-kernels.md](F-plugins-kernels.md), which made the runtime choice (wasmtime components for sandboxed plugins, AKP subprocess kernels) with measurements. This track does not redo that. It asks **what an ecosystem needs beyond a runtime**: contribution points, trust, distribution and developer experience.
- **Method:** reading the extension docs of editors, data tools and WASM runtimes (checked 2026-11-23), plus Kalq's own state: `crates/plugins` (ABI v1), `crates/kernels` and `crates/server/web/js/plugins.js`.

## 0. Where Kalq is today

| Area | State (ABI v1) |
|---|---|
| Runtime | wasmtime, **core modules** (not components), WASI preview1, one instance per batch, fuel + epoch deadline + memory cap, serialised calls |
| Contribution points | **Scalar numeric functions only** (`f64`/`i64` in, one column out). Bool, strings, nulls, aggregates, table functions, importers and visuals are "future work" |
| Manifest | `plugin.toml`: name, version, description, licence, `api_version = 1`, functions (args, returns, `vectorised = true` mandatory, description, example), permissions (`fs_read`, `fs_write` exact dirs, `env` names; `net = true` rejected) |
| Install UX | Studio Plugins sidebar: pick folder → validation (clear "not a plugin folder" hints) → review card (version, licence, functions, "Permissions: none") → trust checkbox → Install. Disable/uninstall discloses dependent columns and charts and keeps definitions. CLI `kalq plugin new` / `install` |
| Kernels | Python/R/Julia/JS warm subprocesses with Arrow IPC files; permissions declared, not enforced |
| Plugin author experience | Three problems: (1) wrong-arity errors leak the DuckDB binder, (2) **no formula autocomplete** for plugin functions, (3) **no gallery or update action**. Per-permission consent was never exercised because the test plugin requested none |
| Toolchain note | `ABI.md`: the example is WAT because the dev machine has no `rustup` wasm target. **DX must not assume a Rust wasm toolchain** |

## 1. Survey

### 1.1 Editor and desktop extension models

| System | Isolation | Contribution model | Distribution and trust | What worked / what hurt |
|---|---|---|---|---|
| **VS Code** | Separate *extension host* process; **no sandbox** (full Node) | Declarative `contributes` in `package.json` (commands, menus, views, languages, themes, settings, …). **Activation events** load code lazily; since 1.74 most are implicit from contributions ([activation events](https://code.visualstudio.com/api/references/activation-events), [contribution points](https://code.visualstudio.com/api/references/contribution-points)) | Marketplace with verified publishers, auto-update, Workspace Trust / Restricted Mode; Open VSX as an open alternative | **Declarative contributions let the UI render menus before code loads**, which keeps startup fast. A process boundary protects stability but not security: recurring malicious-extension takedowns show that "no sandbox + marketplace" is a supply-chain risk |
| **Figma** | Plugin logic runs in a **JS sandbox on the main thread** (no DOM, no network); UI runs in an **iframe**; the two talk by `postMessage` ([how plugins run](https://developers.figma.com/docs/plugins/how-plugins-run/), [engineering blog](https://www.figma.com/blog/how-we-built-the-figma-plugin-system/)) | `manifest.json` with `editorType`, `menu`, `parameters` (quick actions), `networkAccess.allowedDomains` | Community publishing with review | **The split between sandboxed logic and iframe UI is the template for Kalq visual and panel plugins.** Declared network domains are shown to users |
| **Obsidian** | None (full Electron/Node) | Imperative API (`addCommand`, `registerView`, settings tab) | PR to `obsidian-releases` adds the repo to a JSON index; review **only at first submission**; Restricted mode off by default ([submission](https://docs.obsidian.md/Plugins/Releasing/Submit+your+plugin)) | Thrives (2,000+ plugins) on a **zero-infrastructure git-index registry** and an engaged community, despite weak security |
| **JetBrains** | In-process JVM | `plugin.xml` **extension points**; plugins can define their own | Marketplace + **Plugin Verifier** checks binary compatibility against IDE builds ([verifier](https://plugins.jetbrains.com/docs/intellij/verifying-plugin-compatibility.html)) | Automated API-compatibility checking before publishing is worth copying |
| **Eclipse / OSGi** | In-process; OSGi bundles with versioned imports | Extension points/extensions in `plugin.xml`; services | Update sites | Powerful but heavyweight. Version-range and classloader complexity became a cautionary tale |
| **Emacs** | None | Everything is a function or hook | ELPA/MELPA (git recipes, built by CI) | MELPA's **recipe repo + CI build from source** scaled to 6,000+ packages with volunteers |
| **Browser MV3** | Per-extension process; content scripts isolated | `manifest.json`; service worker; `declarativeNetRequest` | Store review; **remotely hosted code banned**; optional host permissions granted at runtime; updates that add permissions disable the extension until the user re-approves ([MV3 overview](https://developer.chrome.com/docs/extensions/develop/migrate/what-is-mv3), [permissions](https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions)) | **Permission escalation on update requires re-consent.** No remote code means the reviewed artifact is the running artifact. The forced MV2→MV3 migration cost real ecosystem goodwill |

### 1.2 Data-tool extension models

| System | Mechanism | Trust | Lesson |
|---|---|---|---|
| **Excel XLL / COM / VBA** | Native DLL (C API since Excel 97), COM, VBA macros | None; macro warnings | **The XLL C API has been stable for about 25 years**, and that is why finance still runs on it. Abuse led Microsoft to block internet macros by default in 2022 ([MS](https://learn.microsoft.com/deployoffice/security/internet-macros-blocked)) |
| **Office.js add-ins** | Web add-ins in a webview; XML/JSON manifest; custom functions in JS | AppSource validation | Cross-platform reach at the cost of power. Custom functions are batched async |
| **Python in Excel** | Code runs **in Microsoft's cloud container** (Anaconda distribution), no local Python ([MS](https://support.microsoft.com/office/introduction-to-python-in-excel-55643c2e-ff56-4168-b1ce-9428c8308545)) | Isolated, no network/file access | Users accept a fixed, curated package set in exchange for zero setup and safety |
| **Power BI custom visuals** | `pbiviz` TypeScript project, runs in a **sandboxed iframe**; `capabilities.json` declares data roles | AppSource plus **certification** (code review; certified visuals may not call external services, which allows export to PDF/PPT); admin toggles to block uncertified visuals ([certification](https://learn.microsoft.com/power-bi/developer/visuals/power-bi-custom-visuals-certified)) | **A "certified = no egress" badge** maps cleanly to a deny-by-default manifest. Data-role declarations let the field-well UI work without plugin code |
| **Tableau Extensions** | Dashboard and viz extensions: web apps in an iframe, `.trex` manifest; **sandboxed extensions** (hosted by Tableau, no network) vs network-enabled ([docs](https://tableau.github.io/extensions-api/docs/security/trex_security)) | Admin allow-list | Two trust tiers decided by egress; adoption was modest because extensions needed external hosting |
| **Grafana** | Panel, data source and app plugins (React frontend + optional Go backend over gRPC) | **Signing is mandatory**: unsigned plugins do not load. Levels: private (self-signed for listed URLs), community (reviewed, free), commercial, marketplace ([signature levels](https://grafana.com/docs/grafana/latest/administration/plugin-management/plugin-sign/)) | **Data-source plugins drove the ecosystem**: each new backend brought its own users. `create-plugin` scaffolding and an e2e harness lowered the bar |
| **Apache Superset** | Viz plugins are npm packages **compiled into the frontend bundle**; "dynamic plugins" stayed behind an experimental flag | Operator rebuilds | **Requiring a rebuild to install a plugin choked the ecosystem.** Runtime loading is non-negotiable |
| **DuckDB extensions** | C/C++ (stable C API subset), Rust templates; **community-extensions repo**: PR a descriptor, CI builds for every platform including WASM, then signs ([announcement](https://duckdb.org/2024/07/05/community-extensions.html), [docs](https://duckdb.org/docs/stable/extensions/community_extensions)) | All binaries signed; signing proves CI provenance, **not safety**; `allow_community_extensions` switch | **CI-built-from-source + signing + `INSTALL x FROM community`** grew the catalogue to 100+ quickly. Per-platform native builds remain the main maintenance burden, a burden WASM avoids |
| **Postgres** | `CREATE EXTENSION` from a control file and SQL scripts; C or **pgrx** (Rust); PGXN | Superuser by default; **trusted extensions** (PG13+) let non-superusers install vetted ones | Versioned upgrade scripts (`ALTER EXTENSION … UPDATE`) and pure-SQL extensions show that **many useful extensions need no native code** |
| **Jupyter** | JupyterLab prebuilt extensions via `pip` (module federation); ipywidgets comm protocol; **anywidget**: a widget is one ESM module with `render({model, el})`, no build step ([anywidget](https://anywidget.dev)) | None | **anywidget beat the official widget cookiecutter on DX**: one file, hot reload, works in many hosts. The model for Kalq visual plugins |

### 1.3 WASM runtimes and ABIs

| Runtime / ABI | Notes for Kalq |
|---|---|
| **Component Model / WIT** (WASI 0.2 stable, 0.3 released 2026-06 with async/streams; see F) | Typed interfaces, language-neutral bindings (`wit-bindgen`, `jco`, `componentize-py`), resources for streaming readers. **The right long-term contract**: versioned packages (`kalq:plugin@2.0.0`) give semver on interfaces |
| **Extism** | Byte-buffer ABI, many PDKs, host functions, manifest with `allowed_hosts`/`allowed_paths`, timeouts. Simplest polyglot DX. Not component-model-based ([#666](https://github.com/extism/extism/issues/666)) |
| **Spin** (Fermyon) | Component-model apps with `spin.toml` capability manifest (`allowed_outbound_hosts`), `spin new` templates, `spin watch` hot reload ([Spin docs](https://spinframework.dev)) | **Copy its DX loop**: templates, watch, a manifest that is also the permission list |
| **proxy-wasm** (Envoy, Istio, others) | A host-neutral ABI spec implemented by several proxies ([spec](https://github.com/proxy-wasm/spec)) | Shows that a **small, versioned, documented ABI** lets one plugin run across hosts. Kalq's equivalent is: one plugin runs in the CLI, Studio, the MCP server and the browser |

### 1.4 What made ecosystems thrive or die

**Thrived:**
1. **A narrow, valuable first contribution point.** Grafana data sources, DuckDB file formats, VS Code language support, Excel XLL functions.
2. **Declarative before imperative.** VS Code contributions, Power BI `capabilities.json`, Postgres SQL-only extensions. Hosts can list, search, lazy-load and validate without running code.
3. **Zero-friction publishing through a git index with CI builds** (MELPA, Obsidian, DuckDB community, crates.io index). No servers are needed at the start.
4. **ABI stability measured in decades** (XLL, Postgres C API, DuckDB's stable C API subset), plus automated compatibility checks (JetBrains Plugin Verifier).
5. **Scaffold, run, hot reload in under 5 minutes** (Grafana `create-plugin`, Spin `new/watch`, anywidget).
6. **The host itself is extended by its own plugin API** (VS Code's built-in languages are extensions), which keeps the API honest.

**Died or stalled:**
1. **Breaking the ABI wholesale.** Firefox's 2017 switch to WebExtensions wiped out XUL add-ons; NPAPI removal; MV2→MV3 friction.
2. **Rebuild-to-install** (Superset), or external hosting required (early Tableau Extensions).
3. **Unsandboxed + marketplace = supply-chain incidents.** VS Code and npm-style takedowns; Office macro lockdown.
4. **Over-general frameworks.** OSGi complexity; Eclipse's decline relative to lighter editors.
5. **The host product dying.** Atom took its 9,000 packages with it. Ecosystems follow users, so plugins must not distract from core quality.

## 2. Recommended Kalq plugin architecture v2

### 2.1 Principles

1. **Four tiers, one manifest.** The lowest tier that can express a contribution wins:
   - **T0 declarative**: TOML/JSON/SQL only, no code. Themes, SQL macros, cleanse-step templates, chart templates, analysis recipes over SQL, sample datasets.
   - **T1 WASM component**: functions, aggregates, table functions, importers and exporters, cleanse transforms, native analyses.
   - **T2 web UI**: ESM in a sandboxed iframe for visuals and panels.
   - **T3 kernel recipe**: Python/R script with `uv`/renv dependencies; declared, not enforced.
2. **Everything runs on every surface.** CLI, Studio, MCP and headless dashboards all see the same contributions. T2 has a CLI fallback: static render, or "visual unavailable" plus the data table.
3. **Lazy activation.** The host reads manifests at startup. Components compile on first use and cache via `Module::serialize`, so startup cost stays near zero (VS Code lesson).
4. **Vectorised or nothing** (carried over from v1): batches of Arrow arrays, never one row per call.
5. **ABI v1 keeps working forever.** v1 core modules load through a compatibility shim into the v2 `function` contribution. No XUL moment.
6. **Kalq dogfoods the API.** Move at least one built-in of each kind (a theme, one importer, the trend-line analysis, one chart type) into first-party plugins.

### 2.2 Contribution points

| Contribution | Tier | Contract | Surfaces |
|---|---|---|---|
| `functions` (scalar) | T0 SQL macro / T1 | Arrow arrays in, array out. Types: f64, i64, bool, utf8, date/timestamp, **nulls via validity bitmap**. Volatility (`immutable`/`stable`/`volatile`) | SQL, formulas (autocomplete from manifest), MCP |
| `aggregates` / `window` | T1 | `init/update(batch)/combine/finalize` state machine (parallel-safe) | SQL, pivots, charts |
| `table-functions` | T0 SQL / T1 | Params → stream of record batches | SQL `FROM fn(...)`, import dialog |
| `importers` / `connectors` | T1 | WIT `resource reader { schema(), next() -> option<batch> }`; file globs or URL schemes; preopened dirs or allow-listed hosts; secrets by reference | Import dialog ("Get data" list), `kalq import --via` |
| `exporters` | T1 | `resource writer { write(batch), finish() }` | Export menu, CLI |
| `cleanse-steps` | T0 (SQL template compiled to one CTE, matching `clean_adapter.rs`) / T1 transform | Param schema (JSON Schema subset) → generated form; preview on a sample | Cleanse step gallery, Power Query-style pane |
| `analyses` | T0 SQL / T1 / T3 | Input table + param schema → **result table + optional viz spec + provenance** (the H4 output contract) | Analysis panel, chart Analytics pane, column menu, `kalq analyze plugin:<id>`, MCP `kalq_analyze` |
| `chart-types` (visuals) | T0 ECharts option template (extends `Mark::Custom` / `raw_option`) / T2 ESM | Declares **data roles** (Power BI-style: `x: dimension`, `y: measure[]`, …) so the field wells work without code; T2 gets `render({data, roles, theme, el, emit})` in an iframe with no network by default | Chart builder, dashboards, HTML/PNG export (T0 renders headless; T2 needs a webview) |
| `panels` | T2 | Iframe in the sidebar or a tab; `postMessage` RPC to a **capability-scoped host API** (`query`, `listTables`, `openTable`, `toast`) | Studio only |
| `commands` | T0 + any | Named action with a palette entry and optional menu placements (`column`, `chart.mark`, `table`) | Command palette, context menus, CLI `kalq run` |
| `themes` | T0 | JSON tokens (palette, fonts, ECharts theme) | Studio, chart exports, dashboards |
| `kernel-recipes` | T3 | Script template + `requirements` + I/O tables | Notebook "+ Recipe", analysis panel "More" |
| `mcp-tools` | derived | Every function, analysis and command is auto-exposed with its manifest schema | MCP server |

### 2.3 Manifest example (`kalq-plugin.toml`, api 2)

```toml
[plugin]
id          = "io.github.alice.retail-pack"   # reverse-DNS, globally unique in registry
name        = "Retail analytics pack"
version     = "1.2.0"
api         = "kalq:plugin@2.0"               # host refuses unknown majors; minor = additive
kalq        = ">=0.4, <1.0"                   # host version range
licence     = "Apache-2.0"
publisher   = "alice"                          # verified via registry account / sigstore identity
repository  = "https://github.com/alice/kalq-retail-pack"
component   = "retail_pack.wasm"               # one component, many contributions
sha256      = "9f2c…"

[[contributes.functions]]
name = "basket_margin"; args = ["f64", "f64", "i64?"]; returns = "f64"
volatility = "immutable"; doc = "Margin after volume discount"; example = "basket_margin(price, cost, qty)"

[[contributes.aggregates]]
name = "weighted_median"; args = ["f64", "f64"]; returns = "f64"

[[contributes.cleanse-steps]]                 # T0: pure SQL template, no code runs
id = "normalise_sku"; title = "Normalise SKU codes"
params = { column = { type = "column", kind = "text" } }
sql = "upper(regexp_replace({{column}}, '[^A-Za-z0-9]', '', 'g'))"

[[contributes.analyses]]
id = "rfm"; title = "RFM segmentation"; entry = ["panel", "table.menu"]
inputs = { customer = "column:any", date = "column:date", amount = "column:number" }
params = { bins = { type = "int", default = 5, min = 2, max = 10 } }
sql = "analyses/rfm.sql"                       # T0; or `export = "rfm"` for T1 component
outputs = { table = "rfm_segments", viz = "viz/rfm-heatmap.json" }

[[contributes.chart-types]]
id = "bullet"; title = "Bullet chart"; module = "web/bullet.js"   # T2 ESM, sandboxed iframe
roles = { category = "dimension", actual = "measure", target = "measure", bands = "measure[]?" }

[[contributes.importers]]
id = "shopify_orders"; title = "Shopify orders"; scheme = "shopify://"
export = "shopify-reader"

[[contributes.themes]]
id = "retail-dark"; file = "themes/retail-dark.json"

[permissions]                                  # absent = denied
net        = ["*.myshopify.com:443"]           # only the importer needs this…
secrets    = ["SHOPIFY_TOKEN"]                 # …OS keychain, user enters once
fs.read    = []
[permissions.scope]                            # least privilege per contribution
"importers.shopify_orders" = ["net", "secrets"]
"*"                        = []                # functions/analyses get no capabilities

[limits]
memory_mb = 256; timeout_ms = 5000

[test]
golden = "tests/*.yaml"                        # run by `kalq plugin test` and registry CI
```

Key design points:
- **Per-contribution permission scoping.** The importer may reach the network. The functions that see query data cannot. The host instantiates the component with different WASI contexts per contribution, which is cheap at 0.1 ms per instance (F §3.2). This removes the most common "can exfiltrate your data" combination.
- `?` marks nullable arguments. Null handling defaults to "null in, null out" unless declared.
- T0 SQL is parsed and **restricted to expressions and SELECTs over declared inputs**: no `ATTACH`, `COPY`, `INSTALL` or `read_*` functions. It is safe without a sandbox.

### 2.4 Runtime

- **Migrate core modules to components** (WIT world `kalq:plugin@2.0`, `wasm32-wasip2`), as F recommended. Data crosses as Arrow C-data-like buffers in linear memory (extend the ABI v1 layout with validity bitmaps and offsets for utf8) rather than IPC bytes, to keep the 1–3 ns/row budget.
- Register functions and aggregates as DuckDB `VArrowScalar` / aggregate UDFs so SQL, formulas and charts share them. The v1 registry already serialises calls. v2 should use a **pool of instances per plugin** for parallel DuckDB threads (instances are isolated, so this is safe).
- Importers stream over WASI 0.3 `stream<T>` when toolchains allow; until then a pull-based `next()` resource.
- T2 iframes use `sandbox="allow-scripts"` (no same-origin), CSP `connect-src 'none'` unless `net` is granted, and data passed as Arrow IPC or JSON over `postMessage` (the Figma and Power BI pattern).
- Kernels (T3): keep the AKP subprocess. Add OS enforcement over time (Deno flags; macOS `sandbox-exec` profile; Linux Landlock). Until then the UI labels T3 **"runs with your user permissions"**.

### 2.5 Permission UX

1. **Install card** (extends today's review dialog). Group contributions by kind. Show permissions in plain language with a risk tier:
   - green "No access": compute only.
   - amber "Reads files in `data/`".
   - red **"Can send data to `*.myshopify.com`"**, with *which contribution* holds it.
   - T3: "Runs Python code with your user permissions."
   Show publisher verification, signature status, licence and download count.
2. **Just-in-time grants** for secrets and network (MV3 optional permissions): the importer asks on first use; it is not pre-granted at install.
3. **Grants are per project** and recorded in the project file, so opening a shared project with plugins triggers a Workspace-Trust-style prompt ("This project uses 2 plugins; 1 needs network").
4. **Updates that add permissions or contributions with permissions are held** until re-approval (MV3). The diff is shown: "v1.3 adds: network to api.example.com".
5. **Revocation and audit:** a Plugins → Permissions page lists grants, the last use of each capability (the host logs host-function calls), and a one-click revoke.
6. **Enterprise policy file** (`kalq-policy.toml`): allow-list publishers, block T2/T3 or network, and require signatures. This mirrors Power BI admin toggles and DuckDB's `allow_community_extensions`.

### 2.6 Registry plan

| Phase | What | Notes |
|---|---|---|
| **R0 (now)** | Local folder / `.kalqx` file install (zip: manifest + component + assets + signature); `kalq plugin install <path|git-url>` | Today's flow plus git URLs |
| **R1 index repo** | `kalq-plugins/registry` on GitHub: one descriptor per plugin (`id`, repo, tag, commit). **CI builds from source** in a pinned toolchain container, runs `kalq plugin check` + golden tests + the perf budget, produces `.kalqx`, signs with **Sigstore keyless (or minisign) bound to the CI identity**, and publishes to GitHub Releases plus a static `index.json` | MELPA/DuckDB-community/Obsidian model: no servers. **One WASM artifact works on all platforms**, so there is no per-platform build matrix (the DuckDB pain avoided). Human review only for permissioned plugins (T1 with net/fs, T2 with net, all T3) |
| **R2 gallery** | Studio "Browse" tab and `kalq plugin search` over `index.json`; update checks; **verified publisher** badge (GitHub org verification); "No egress" badge (Power BI certification analogue) automatically derived from the manifest | Adds discovery and updates |
| **R3 safety ops** | Yank, **revocation feed** (signed denylist checked on start), transparency log of releases, download counts, security contact per plugin, `SECURITY.md` process | Kill switch for malicious releases |
| Never | Paid marketplace, hosted code execution | Kalq stays free and local-first |

Versioning: plugin semver; API `kalq:plugin@MAJOR.MINOR` with additive minors. The registry CI runs a **compatibility check** against the last two host majors (JetBrains Verifier analogue). A host deprecation policy keeps at least 12 months of overlap.

### 2.7 Developer experience

| Command | Behaviour |
|---|---|
| `kalq plugin new <name> --kind function\|aggregate\|analysis\|cleanse\|chart\|importer\|theme --lang sql\|rust\|c\|js\|python\|wat` | Scaffolds manifest, source, `tests/` with a golden example, README, licence, and a CI workflow for the registry. **Defaults to T0 or JS/WAT when no Rust wasm target is installed**, and prints the exact `rustup target add wasm32-wasip2` / wasi-sdk / `jco` hint |
| `kalq plugin dev [--project P]` | Watches sources, rebuilds (`cargo component` / `jco componentize` / wasi-sdk / `wat`), **hot-reloads into a running Studio** over the server's websocket (registry swap; T2 iframes reload in place, anywidget-style); prints per-call timing |
| `kalq plugin test` | Golden harness: YAML cases (`input` inline or CSV, `call`, `expect` with tolerance), plus auto-generated **null / empty / 1M-row / type-mismatch fuzz**, a perf budget (ns/row) and a permission audit (fails if code calls an ungranted host function) |
| `kalq plugin check` | Manifest lint, SQL template safety check, API compatibility, licence allow-list (SPDX), size limits |
| `kalq plugin pack` / `publish` | Builds `.kalqx`, opens the registry PR |
| `kalq plugin docs` | Generates function docs used by Studio's function browser and formula autocomplete |

Errors: argument-count and type errors are produced by Kalq from the manifest **before** DuckDB binding. Example: `basket_margin expects 2–3 arguments (price f64, cost f64, qty i64?); got 1`.

## 3. Ranked backlog (17 items)

Impact 1–5; Effort S (≤2 d), M (≤1 wk), L (≤3 wk), XL (>3 wk).

| Rank | Item | Why | Impact | Effort |
|---:|---|---|:-:|:-:|
| 1 | **Manifest-driven arity/type errors + formula autocomplete for plugin functions** | Helps authors diagnose incorrect calls | 4 | S |
| 2 | **T0 SQL-macro functions and cleanse-step templates** (restricted SQL, compiled to DuckDB macros / one CTE) | Highest value for the effort: vectorised by construction, no sandbox needed, opens contribution to SQL users | 5 | M |
| 3 | **ABI v1.1: nulls (validity bitmap), bool, utf8, date/timestamp** | Numeric-only blocks most real UDFs; additive, keeps v1 compatibility | 5 | M |
| 4 | **`kalq plugin test` golden harness + `check` lint** | Prerequisite for a registry and for quality; matches the TDD culture | 4 | M |
| 5 | **`kalq plugin dev` hot reload into Studio** | DX loop that grew Spin/anywidget/Grafana; cuts iteration from minutes to seconds | 4 | M |
| 6 | **Analysis contribution point** (table + viz spec + provenance; T0 SQL and T1) surfaced in the analysis panel, column menu and MCP | Connects H4's backlog to plugins; lets the community add analyses Kalq won't ship | 5 | L |
| 7 | **Themes and chart templates (T0)** via `Mark::Custom`/ECharts option templates with data roles | No code, visible wins; dogfoods the contribution model | 3 | S |
| 8 | **Permission UX v2**: risk tiers, per-contribution scoping, JIT grants for net/secrets, per-project grants, re-consent on escalation | Must exist before any permissioned plugin ships | 5 | M |
| 9 | **Aggregate and table-function contributions** (parallel `combine`) | Pivots and charts can use plugin math; table functions enable generators | 4 | M |
| 10 | **Registry R1: git index + CI build-from-source + Sigstore/minisign signing** | Distribution without servers; single WASM artifact for all platforms | 5 | L |
| 11 | **Studio gallery and update flow (R2)** with verified-publisher and "No egress" badges | Discovery drives adoption | 4 | M |
| 12 | **Migrate to the component model / WIT `kalq:plugin@2.0`** with a v1 shim; instance pool for parallel calls | Typed polyglot bindings (Rust, C, JS via jco, Python via componentize-py); parallel UDFs | 4 | L |
| 13 | **Importer/connector contributions** (WIT `reader` resource, allow-listed hosts, keychain secrets) | Grafana lesson: connectors bring users; needs #8 first | 5 | L |
| 14 | **T2 chart-type visuals** (ESM `render()` in a sandboxed iframe, data roles, no network by default; static fallback for export) | Power BI/anywidget model; viz-innovator demand | 4 | L |
| 15 | **Revocation feed, yank and enterprise policy file (R3)** | Safety operations before the ecosystem grows | 3 | M |
| 16 | **Panels and commands** (iframe panels with capability-scoped host RPC; context-menu placements) | Lets plugins add workflows; lower priority than data contributions | 3 | L |
| 17 | **Kernel OS sandboxing** (Deno flags, macOS Seatbelt, Linux Landlock) + kernel recipes as T3 contributions | Closes "declared not enforced" for kernels | 3 | XL |

**Sequencing:** 1 → 2/3 → 4/5 (DX) → 8 (permissions) → 6/9 → 10/11 (registry) → 12–14 (component model, importers, visuals) → 15–17.

## Sources

- VS Code activation events: <https://code.visualstudio.com/api/references/activation-events>; contribution points: <https://code.visualstudio.com/api/references/contribution-points>; extension host: <https://code.visualstudio.com/api/advanced-topics/extension-host>; Workspace Trust: <https://code.visualstudio.com/docs/editor/workspace-trust>
- Figma plugin execution model: <https://developers.figma.com/docs/plugins/how-plugins-run/>; "How we built the Figma plugin system": <https://www.figma.com/blog/how-we-built-the-figma-plugin-system/>
- Obsidian plugin submission: <https://docs.obsidian.md/Plugins/Releasing/Submit+your+plugin>
- JetBrains Plugin Verifier: <https://plugins.jetbrains.com/docs/intellij/verifying-plugin-compatibility.html>
- Chrome MV3: <https://developer.chrome.com/docs/extensions/develop/migrate/what-is-mv3>; permissions: <https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions>
- Office macros blocked from the internet: <https://learn.microsoft.com/deployoffice/security/internet-macros-blocked>; Python in Excel: <https://support.microsoft.com/office/introduction-to-python-in-excel-55643c2e-ff56-4168-b1ce-9428c8308545>; Excel XLL SDK: <https://learn.microsoft.com/office/client-developer/excel/welcome-to-the-excel-software-development-kit>
- Power BI certified visuals: <https://learn.microsoft.com/power-bi/developer/visuals/power-bi-custom-visuals-certified>
- Tableau extension security/sandboxing: <https://tableau.github.io/extensions-api/docs/security/trex_security>
- Grafana plugin signatures: <https://grafana.com/docs/grafana/latest/administration/plugin-management/plugin-sign/>; signature levels: <https://grafana.com/docs/learning-hub/plugin-development/03-publish-to-the-catalog/04-signature-levels/>
- Superset dynamic plugins: <https://superset.apache.org/docs/configuration/networking-settings/> (feature flag `DYNAMIC_PLUGINS`), viz plugin guide: <https://superset.apache.org/docs/contributing/howtos/>
- DuckDB community extensions: <https://duckdb.org/2024/07/05/community-extensions.html>, <https://duckdb.org/docs/stable/extensions/community_extensions>; securing extensions: <https://duckdb.org/docs/operations_manual/securing_duckdb/securing_extensions>
- Postgres trusted extensions: <https://www.postgresql.org/docs/current/sql-createextension.html>; pgrx: <https://github.com/pgcentralfoundation/pgrx>
- anywidget: <https://anywidget.dev>; JupyterLab extensions: <https://jupyterlab.readthedocs.io/en/stable/user/extensions.html>
- WASI/component model: see F §Sources; Extism and the component model: <https://github.com/extism/extism/issues/666>; Spin: <https://spinframework.dev>; proxy-wasm spec: <https://github.com/proxy-wasm/spec>
- Kalq internals read: `crates/plugins/src/lib.rs`, `crates/plugins/ABI.md`, `crates/kernels/src/lib.rs`, `crates/server/web/js/plugins.js`, `crates/viz/src/spec.rs`
