# Track E: Visualisation stack

- **Date:** 2026-11-21
- **Status:** Research complete, feeds [ADR-0004](../adr/0004-visualisation.md)
- **Scripts:** `bench/e_bundle_sizes.py` (bundle sizes, measured), `bench/e_ssr_frames.mjs` (headless frame export, measured), `bench/f_duckdb_udf.py` (DuckDB downsampling cost, measured), `bench/e_score.py` (MCDA: weighted score, Pareto frontier, ±30% sensitivity)

## 1. Question

Which browser charting library should render the `viz-spec`? What is the fallback when one chart must draw millions of individual marks? How do we export static images and animations from a Rust CLI with no browser? And how do charts stay interactive over 100M+ rows?

## 2. Candidates and facts (checked 2026-11-21)

Versions and licences come from the npm registry (`registry.npmjs.org/<pkg>/latest`). Bundle sizes are **measured**: `bench/e_bundle_sizes.py` downloads the published minified browser bundles from jsDelivr and reports raw bytes and gzip -9 bytes. A standalone HTML file has to inline the raw bytes.

| Library | Version | Licence | Standalone payload, raw KB | gzip KB | Renderer |
|---|---|---|---:|---:|---|
| uPlot | 1.6.32 | MIT | 50 | 21 | Canvas 2D |
| regl (base for a custom WebGL renderer) | 2.1.1 | MIT | 85 | 28 | WebGL |
| Chart.js | 4.6.1 | MIT | 205 | 69 | Canvas 2D |
| Observable Plot + d3 | 0.6.19 / 7.9.2 | ISC | 481 | 158 | SVG (plus a raster mark) |
| Vega runtime only (precompiled spec) | vega 6.4.0 | BSD-3 | 509 | 175 | SVG / Canvas |
| ECharts "simple" build | 6.1.0 | Apache-2.0 | 489 | 165 | Canvas / SVG |
| **Vega-Lite + Vega + vega-embed** | 6.5.0 / 6.4.0 / 7.4.0 | BSD-3 | **821** | **276** | SVG / Canvas |
| Mosaic vgplot (esbuild IIFE bundle; Plot, d3 and mosaic-core included; DuckDB not included) | 0.35.1 | BSD-3 | 841 | 262 | SVG via Plot |
| **ECharts full** | 6.1.0 | Apache-2.0 | **1,096** | **360** | Canvas / SVG |
| ECharts + echarts-gl | 6.1.0 + 2.1.0 | Apache-2.0 + MIT | 1,720 | 530 | + WebGL |
| deck.gl (full UMD) | 9.4.1 | MIT | 2,029 | 563 | WebGL2 / WebGPU (in progress) |
| Perspective (js + server wasm + viewer + datagrid + d3fc) | 3.8.0 | Apache-2.0 | 3,828 | 3,446 | WASM engine + Canvas/SVG |
| Plotly.js (dist-min, every trace type) | 4.3.0 | MIT | 4,729 | 1,445 | SVG + WebGL (scattergl) |
| apache-arrow JS (to decode embedded Arrow data) | 21.2.0 | Apache-2.0 | 188 | 50 | n/a |
| *DuckDB-WASM (for in-browser re-query), for reference* | 1.33 dev | MIT | ~34,900 (`duckdb-eh.wasm`) | n/a | n/a |

**Licences.** Every candidate is permissive and compatible with Apache-2.0. The traps are in the **export toolchain**, not the chart libraries. `gifski` is **AGPL-3.0-or-later**, `imagequant` (libimagequant) is **GPL-3.0-or-later**, and ffmpeg builds are LGPL or GPL. None of these may be linked into an Apache-2.0 binary. See §6.

## 3. Performance evidence at 100k–10M points

| Library | Evidence | Source |
|---|---|---|
| uPlot | 166,650 points cold render in 25 ms; "may struggle beyond 100k in-view points" when streaming. 100k-point line in 9 ms (M4 Pro, Chromium 147, July 2026). | [uPlot README](https://github.com/leeoniya/uPlot), [ApexCharts benchmark 2026](https://apexcharts.com/blog/javascript-chart-library-benchmark/) |
| Chart.js 4.5 | 100k line in 33 ms; about 232 updates/s at 50k | [ApexCharts benchmark 2026](https://apexcharts.com/blog/javascript-chart-library-benchmark/) |
| ECharts 6.1 | 100k line in 47 ms; about 81 updates/s at 50k. `large` + `progressive` mode, with the homepage claiming "10 million data in realtime" through chunked rendering. echarts-gl `scatterGL` for GPU point clouds. | [ApexCharts benchmark 2026](https://apexcharts.com/blog/javascript-chart-library-benchmark/), [echarts.apache.org](https://echarts.apache.org/), [scatterGL docs](https://apache.googlesource.com/echarts-doc/+/refs/tags/4.8.0/en/option-gl/series/scatterGL.md) |
| Plotly.js | WebGL `scattergl` examples reach about 1M points. Only 8–16 WebGL contexts per page, so roughly 4–8 WebGL figures per dashboard. SVG traces lag beyond about 10k. | [Plotly WebGL vs SVG](https://plotly.com/javascript/webgl-vs-svg/), [Plotly performance](https://plotly.com/python/performance/) |
| deck.gl | `ScatterplotLayer` holds 60 fps up to about 1M items and drops to 10–20 fps near 10M. Buffer generation can crash between 10M and 100M items. Picking supports up to 16M items per layer. Binary/Arrow attributes skip JS object creation. | [deck.gl performance guide](https://deck.gl/docs/developer-guide/performance) |
| Observable Plot | Draws SVG, so each mark is a DOM node. Browsers lag above about 10k nodes. Observable's own answer for big data is SQL-side aggregation. | [Observable blog](https://observablehq.com/blog/big-data-fast-data-visualizations), [Observable forum](https://talk.observablehq.com/t/d3-scaling-when-there-is-a-large-amount-of-data-can-cause-lag/8526) |
| Vega / Vega-Lite | All transforms run in the client. The Mosaic paper reports Mosaic beating Vega, VegaFusion and Observable Plot "typically by one or more orders of magnitude" at 1M+ rows. VegaFusion (Rust/DataFusion) moves transforms to a server, but crates.io shows only about 100 downloads in 90 days and no release since 2025-09-29. | [Mosaic paper](https://par.nsf.gov/servlets/purl/10521982), crates.io |
| Mosaic vgplot | Plot marks act as DuckDB query clients, with server-side aggregation and pre-aggregated materialised views. Claims "real-time exploration of billion-plus record datasets" and about 1 ms selection latency with optimisations. | [Mosaic paper](https://idl.uw.edu/papers/mosaic), [arXiv 2507.19690](https://arxiv.org/pdf/2507.19690v1) |
| SciChart / LightningChart (commercial, excluded) | Vendor suites show WebGL/WASM engines reaching 10M+ points; useful as a ceiling reference only | [SciChart Chart Bench](https://www.scichart.com/blog/chart-bench-compare-javascript-chart-libraries/) |

**Conclusion.** No client library makes "100M rows" interactive by itself. Even deck.gl tops out around 10M items. **Aggregation therefore has to happen in the engine** (§7), and the browser should never get much more than about 1M marks. With that rule in place, raw client throughput matters less than spec quality, beauty, animation and export.

## 4. Feature comparison

| | Beauty of defaults | n-dim encodings | Animation / time slider | Spec from a Rust CLI | Static export without a browser |
|---|---|---|---|---|---|
| **ECharts 6** | Excellent. 6.0 (2025-07-30) shipped a redesigned default theme; polished tooltips, legends and dataZoom out of the box | x, y, z (GL), colour/size/opacity through `visualMap`, symbol, multiple grids for facets; 3D through echarts-gl | **Best of the field**: `timeline` component with per-frame `options`, built-in tweened transitions, "universal transition" morphing between charts | JSON `option`; the Rust crate [`charming`](https://docs.rs/charming) (MIT/Apache-2.0, 0.6.0) gives typed builders | **Yes.** Zero-dependency SSR `renderToSVGString()` since 5.3, no DOM needed ([handbook](https://echarts.apache.org/handbook/en/how-to/cross-platform/server)). `charming` runs it inside embedded `deno_core` to produce SVG/PNG |
| Vega-Lite 6 | Very good and academically principled | x, y, colour, size, shape, opacity, row/column facets, **`time` channel (present in the 6.5 schema, verified)**; no z/3D | `time` channel (basic frame animation, per [PR #8921](https://github-redirect.dependabot.com/vega/vega-lite/pull/8921)) plus slider-bound params; no tweening | **Best**: a true grammar, a JSON schema, and familiar to LLMs and Altair users | **Yes.** [`vl-convert`](https://github.com/vega/vl-convert) (Rust, BSD-3, 1.9.0) embeds V8 and produces SVG/PNG/JPEG/PDF/HTML |
| Plotly.js | Good, but looks dated | Richest: 3D scatter/surface, size, symbol, colour, facets, `animation_frame` | Frames plus slider (good) | JSON figure | **No.** Kaleido v1 needs an installed Chrome ([Kaleido](https://github.com/plotly/Kaleido)) |
| Observable Plot | Excellent | fx/fy facets, r, symbol, fill; no 3D | None built in | JS API, not JSON (Mosaic adds a JSON/YAML spec) | Needs jsdom in a JS runtime |
| deck.gl | Map/scene oriented; no axes or legends | x, y, z, colour, radius, elevation; time through `DataFilterExtension`/`TripsLayer` | Good (GPU filtering by time) | `@deck.gl/json` layer spec | Needs WebGL (headless GPU or a webview) |
| Perspective | Utilitarian | Pivot-driven; colour/size in d3fc | None | Viewer config JSON | Needs a browser |
| uPlot | Plain | Time series only | None (by design) | JS | Needs a browser |
| Chart.js | Good | x, y, colour, radius; no facets | Tweened, but no time slider | JSON plus JS callbacks | node-canvas |
| regl/WebGPU custom | Whatever we build | Unlimited | Whatever we build | Our own | Whatever we build (large effort) |

## 5. Scoring (weighted criteria, normalised, Pareto, ±30%)

`bench/e_score.py` uses the measured bundle size (lower is better). For perf it uses log10 of the points a library can render interactively on the client, taken from the evidence in §3. The other criteria are judged on a 1–5 scale from §4. Each criterion is min-max normalised to 0–1 before weighting.

Weights: perf 20, beauty 15, spec 15, n-dim 12, export 12, animation 10, bundle 8, ecosystem 5, licence 3.

| Rank | Option | Score (0–100) | Score if perf weight is halved (server-side aggregation) |
|---:|---|---:|---:|
| 1 | **Apache ECharts (+GL)** | **83.7** | **84.1** |
| 2 | Vega-Lite + vega-embed | 68.0 | 73.4 |
| 3 | Mosaic vgplot | 62.6 | 60.6 |
| 4 | deck.gl | 57.4 | 52.7 |
| 5 | regl/WebGPU custom | 55.4 | 50.5 |
| 6 | Plotly.js | 55.3 | 54.8 |
| 7 | Chart.js | 42.7 | 45.3 |
| 8 | Observable Plot | 39.3 | 43.6 |
| 9 | Perspective | 38.2 | 33.6 |
| 10 | uPlot | 25.7 | 24.1 |

- **Pareto frontier** (speed = perf + bundle against quality = beauty + n-dim + animation + spec + export): {regl custom (speed 1.00, quality 0.42), Mosaic vgplot (0.82, 0.52), **ECharts (0.79, 0.84)**}. ECharts is the only option on the frontier with high quality. deck.gl falls just off the frontier only because of its bundle size. It stays the highest-perf off-the-shelf option for individually drawn marks.
- **±30% sensitivity:** ECharts stays the winner in **18 of 18** one-at-a-time weight changes, both in the base case and in the server-aggregation scenario.
- **Robustness note.** Vega-Lite is a clear second. It wins on spec purity and static export. It loses on animation, on large-data behaviour (all transforms run client-side) and on 3D. If spec purity were weighted above about 30, Vega-Lite would close most of the gap. This is why the `viz-spec` we design **borrows the Vega-Lite grammar** even though it renders with ECharts (§8).

## 6. Static and animated export from a Rust CLI

**Pipeline (no browser needed):**

```
viz-spec ──compile──► SQL (aggregation/downsampling) + ECharts option JSON
      │                                   │
      │      embedded JS runtime (deno_core/V8 as in `charming`, or rquickjs for a smaller binary)
      │                 echarts.init(null,{renderer:'svg',ssr:true}).renderToSVGString()
      ▼                                   ▼
   HTML export                         SVG ──resvg (Apache/MIT)──► PNG
 (echarts.min.js + data inlined)        └──svg2pdf (MIT/Apache)──► PDF
```

**Measured feasibility** (`bench/e_ssr_frames.mjs`, Node + ECharts 6.1 SSR + resvg-js, 1280×720, Apple M3, 8 GB). This ran during **heavy contention** from parallel build jobs (load average 21–77 on 8 cores), so CPU time per frame is the more reliable figure:

| Frame type | SVG ms/frame (wall) | PNG raster ms/frame (wall) | CPU ms/frame | Frames/s per core |
|---|---:|---:|---:|---:|
| Bar-chart race frame (20 bars, labels, title) | 21.9 | 129.0 | 77.5 | **12.9** |
| Scatter, 1,000 points, colour via visualMap | 197 | 316 | 197 | 5.1 |
| Scatter, 10,000 points | 764 | 867 | 1,004 | 1.0 |
| Scatter, 100,000 points (SVG is 23.8 MB) | 10,792 | 20,494 | 10,952 | 0.1 |

What this means:
- A 10 s, 30 fps bar-race animation has 300 frames, about **23 CPU-seconds**. Frames render independently, so 8 parallel frames finish in about 3–6 s. **MP4/GIF export of typical animated charts is feasible.**
- Scatter frames cost roughly 0.1 ms per mark through SVG, scaling linearly (100k marks gives a 24 MB SVG and about 11 s per frame). For animated scatters above about 5k marks, the **marks layer should be rasterised directly in Rust** with `tiny-skia` (BSD-3) and composited under the SVG axes, legend and title from ECharts SSR. A screenshot of a WebGL canvas is the other option, but it needs a GPU or webview.
- One lesson from building the benchmark: font discovery dominated PNG time (13.5 s per frame) until fonts were loaded once. In Rust, build the `fontdb` once per process and bundle a default font (e.g. Inter, OFL) so output is deterministic.

**Encoders, by licence:**

| Output | Choice | Licence | Note |
|---|---|---|---|
| PNG | `resvg` 0.50 / `tiny-skia` 0.12 / `png` 0.18 | Apache-2.0 OR MIT / BSD-3 / MIT OR Apache-2.0 | In-process |
| SVG | ECharts SSR string | Apache-2.0 | In-process (embedded JS) |
| PDF | `svg2pdf` 0.13 | MIT OR Apache-2.0 | Vector PDF from the same SVG |
| GIF | `gif` 0.14 + `quantette` 0.6 (palette quantisation) | MIT OR Apache-2.0 | **Avoid `gifski` (AGPL-3.0) and `imagequant` (GPL-3.0)** |
| MP4 (H.264) | Run the user's `ffmpeg` as a **subprocess** (`ffmpeg-sidecar` 2.7, MIT), piping raw RGBA frames | ffmpeg's own licence stays out of our binary | Detect it on PATH. Optional `openh264` crate (BSD-2), but Cisco's patent cover applies only to Cisco's prebuilt binary |
| WebM/AV1 (royalty-free fallback) | `rav1e` 0.8 | BSD-2 | Use when ffmpeg is absent |
| Animated WebP / APNG | `image` 0.25 | MIT OR Apache-2.0 | Lightweight fallback |

**Pure-Rust charting** with `plotters` (MIT) is rejected as the primary renderer. Its last release was 0.3.7 on 2024-09-08, and a second renderer would make static and interactive charts look different. The SSR path gives pixel-identical output.

## 7. Server-side aggregation and downsampling (charts that stay fast at 100M+ rows)

**Principle: never ship more marks than pixels.** Each mark type has a budget, for example `width_px × 4` points for lines, about 200k points for scatter, and 512² bins for density. The `viz-spec` compiler emits SQL that respects the budget. DuckDB runs it, and only Arrow results cross into the chart.

| Mark | Strategy | SQL / implementation |
|---|---|---|
| Line / area (time series) | **M4** ([Jugel et al.](https://datavis.cs.columbia.edu/files/papers/m4.pdf)): min, max, first and last per pixel column. Pixel-perfect, O(n), at most 4·W points | `GROUP BY floor((t - t0)/px_width)` with `min, max, arg_min(y,t), arg_max(y,t)` |
| Line, "looks the same" with fewer points | **LTTB**, built into DuckDB 2.0 as the `lttb(x, y, n)` aggregate ([docs](https://duckdb.org/docs/2.0/sql/functions/aggregates.html)). **MinMaxLTTB** ([paper](https://arxiv.org/pdf/2305.00332)) in Rust for more than 10× speed over LTTB | `SELECT lttb(t, y, 2000) FROM ...` |
| Scatter ≤ about 200k | Send the points as they are (Arrow → typed arrays → ECharts `large` mode) | `SELECT x, y, c FROM ... WHERE viewport` |
| Scatter > 200k | **2D binning** into a heatmap or hexbin density, sized to the viewport. Re-query on zoom with viewport predicates, which DuckDB zone maps prune. Optional sample overlay with `USING SAMPLE reservoir(50000)` | `GROUP BY floor(x/bw), floor(y/bh)` with `count(*)` and `avg(c)` |
| Histogram | Server-side bins | `histogram_values(tbl, col, bins, 'equi-width-nice')` (DuckDB 2.0 table macro) |
| Bar / pie / pivot | Natural `GROUP BY` (low cardinality); top-k plus "Other" when more than about 50 categories | `approx_top_k` / window `rank()` |
| Cross-filter dashboards | **Mosaic-style pre-aggregation**: materialise a small data cube per brushable dimension (binned), then answer brush queries from the cube (Mosaic reports about 1 ms) | Rust `viz-spec` planner + DuckDB temp tables |
| Animation (time shelf) | One aggregate query per frame key, done in a single `GROUP BY frame, …` and streamed as frames | `GROUP BY year, category` |

**Measured on DuckDB 2.0.1** (`bench/f_duckdb_udf.py`, 10M rows, 8 threads, same contended M3, so expect lower numbers on an idle machine):

| Query over 10M rows | Time | Throughput |
|---|---:|---:|
| M4, 2,000 pixel buckets | 92–408 ms (2 runs) | 25–109 Mrows/s |
| `lttb(x, y, 2000)` built-in | 828–868 ms | about 12 Mrows/s |
| 2D bin, 1000×1000 grid | 2,783 ms (about 1M output groups; use coarser bins on screen) | 3.6 Mrows/s |

Extrapolated linearly, M4 on **100M rows takes about 1–4 s cold**. That is acceptable for a first paint. Interaction latency then comes from a **result cache keyed on (spec hash, viewport, data version)**, from **multi-resolution pre-aggregates** for time series (minute/hour/day roll-ups built during import), and from the Parquet cache sorted on the time column so zone maps prune viewport queries. Progressive rendering shows a `TABLESAMPLE` preview within 100 ms, then the exact aggregate replaces it.

## 8. How a Tableau-style shelves UI maps onto the spec

The `viz-spec` crate defines a **Vega-Lite-shaped** declarative spec, extended with `z` and `time`. The shelves UI only edits this spec, and the CLI or an AI can write the same YAML.

| Tableau shelf / card | viz-spec field | ECharts compile target |
|---|---|---|
| Columns | `encoding.x` (with `facet.column` when the field is a discrete dimension and a measure is already on x) | `xAxis` + `series.encode.x`; extra grids for facets |
| Rows | `encoding.y` / `facet.row` | `yAxis`, grid matrix |
| Marks type (Automatic, Bar, Line, Circle, Area, Square…) | `mark` (`auto` picks by field types: Tableau's "Show Me" rules) | `series.type` |
| Colour | `encoding.color` | `visualMap` (continuous/piecewise) or one series per category |
| Size | `encoding.size` | `visualMap` with `inRange.symbolSize` |
| Shape | `encoding.shape` | `series.symbol` per category |
| Label / Tooltip / Detail | `encoding.text` / `tooltip` / `detail` | `label`, `tooltip.formatter` template, extra `GROUP BY` key |
| Path (line order) | `encoding.order` | sort in SQL |
| **Pages** | **`encoding.time`** (frame field, play speed, loop, interpolate) | `timeline` + `options[]` (one per frame), universal transition |
| (new) Z / 3D | `encoding.z` | echarts-gl `scatter3D` / `bar3D` / `surface`; deck.gl in big-data mode |
| Filters | `transform.filter` (SQL `WHERE`) | pushed into the engine query |
| Measure vs dimension (green/blue pills) | `type: quantitative \| temporal \| nominal \| ordinal` plus `aggregate` (default `sum` for measures) | `GROUP BY` dimensions, aggregate measures |
| Analytics pane (trend line, reference line, forecast) | `layer` with `transform.regression` / `rule` / `forecast` | `markLine`, an extra series computed by the `analysis` crate |

Example (one file in `dashboards/*.yaml`):

```yaml
mark: circle
data: {table: gapminder}
encoding:
  x:     {field: gdp_per_capita, type: quantitative, scale: {type: log}}
  y:     {field: life_expectancy, type: quantitative}
  size:  {field: population, aggregate: sum}
  color: {field: continent, type: nominal}
  time:  {field: year, type: ordinal, fps: 4, interpolate: true}   # = Tableau "Pages"
  tooltip: [{field: country}]
render: {engine: auto}   # auto -> echarts, or deck.gl when estimated marks > 200k after aggregation
```

The compiler: (1) works out the grouping (dimensions are x, colour and time; measures get aggregated), (2) estimates cardinality with `approx_count_distinct` and applies the §7 budget, (3) emits DuckDB SQL, (4) emits the ECharts option (or deck.gl layers), and (5) records both in the bundle manifest so the HTML export can be reproduced.

## 9. Recommendation

1. **Primary renderer: Apache ECharts 6.x** (Apache-2.0, 1,096 KB raw / 360 KB gz full; 489 KB for the simple build). Use echarts-gl (MIT) for 3D and `scatterGL`. It wins every ±30% weight scenario. It has the best animation and time-slider story (`timeline`, universal transitions), polished defaults, and a zero-dependency SVG SSR path for PNG/SVG/PDF/GIF/MP4 export from the CLI.
2. **Big-data fallback: deck.gl 9.x** (MIT, 2,029 KB raw). Use it when more than about 200k individually drawn marks remain after aggregation, and for maps, point clouds and GPU time filtering: 1M items at 60 fps, about 10M at 10–20 fps. It gets Arrow buffers as binary attributes.
3. **Spec: our own Vega-Lite-shaped `viz-spec`** (mark / encoding / transform / layer / facet, plus `z` and `time`). It is the single source of truth that shelves, the CLI, MCP and AI all write. An **optional Vega-Lite exporter** (with `vl-convert-rs`, BSD-3) comes later for interoperability with the Altair/Vega ecosystem.
4. **Aggregation always runs in the engine**: M4/LTTB (DuckDB 2.0 `lttb`), 2D binning, pre-aggregated cubes for cross-filtering, and a result cache. This keeps 100M+ row charts fast. The browser never receives more than about 1M marks.
5. **Export:** ECharts SSR in an embedded JS runtime → `resvg` (PNG) / `svg2pdf` (PDF); GIF with `gif` + `quantette`; MP4 through an external `ffmpeg` subprocess; AV1 with `rav1e` as a fallback. **Never link `gifski`, `imagequant` or ffmpeg.**
6. **Not chosen:** Plotly (4.7 MB and Chrome-dependent export), Perspective (3.8 MB; a good candidate for a future "pivot grid" plugin), uPlot (a possible plugin for live streaming sensors), Chart.js and Observable Plot (no time animation or no JSON spec), and a custom regl/WebGPU renderer (Pareto-fast but too costly now; revisit for a v1.x GPU renderer).

### Risks
- echarts-gl went more than 4 years between 2.0.9 (2022-03) and 2.1.0 (2026-05). Mitigation: keep 3D behind the `viz-spec` abstraction and fall back to deck.gl.
- An embedded V8 (`deno_core`) adds tens of MB to the CLI binary. Mitigation: evaluate `rquickjs` (QuickJS, much smaller but slower) for SSR, or put SSR in a lazily downloaded "render" plugin.
- The SSR benchmark ran on a heavily loaded machine. Rerun `bench/e_ssr_frames.mjs` on an idle machine before setting CI thresholds.

## Sources
- npm registry metadata and jsDelivr bundles (measured), 2026-11-21: <https://registry.npmjs.org>, <https://cdn.jsdelivr.net/npm/>
- ApexCharts, *100,000 Points: A JavaScript Chart Rendering Benchmark* (July 2026): <https://apexcharts.com/blog/javascript-chart-library-benchmark/>
- uPlot README: <https://github.com/leeoniya/uPlot>
- deck.gl performance guide: <https://deck.gl/docs/developer-guide/performance>
- Plotly WebGL vs SVG: <https://plotly.com/javascript/webgl-vs-svg/>; Kaleido v1 Chrome requirement: <https://github.com/plotly/Kaleido>, <https://plotly.com/python/static-image-generation-changes/>
- ECharts SSR handbook: <https://echarts.apache.org/handbook/en/how-to/cross-platform/server>; ECharts homepage: <https://echarts.apache.org/>
- charming (Rust ECharts bindings with SSR through deno_core): <https://docs.rs/crate/charming/latest>
- vl-convert: <https://github.com/vega/vl-convert>
- Animated Vega-Lite (time channel): <https://vis.mit.edu/pubs/animated-vega-lite>
- Mosaic: <https://idl.uw.edu/papers/mosaic>, <https://par.nsf.gov/servlets/purl/10521982>, <https://arxiv.org/pdf/2507.19690v1>
- M4: <https://datavis.cs.columbia.edu/files/papers/m4.pdf>; MinMaxLTTB: <https://arxiv.org/pdf/2305.00332>; tsdownsample: <https://arxiv.org/pdf/2307.05389>
- DuckDB 2.0 aggregates (lttb, histogram_values): <https://duckdb.org/docs/2.0/sql/functions/aggregates.html>; DuckDB 2.0 announcement: <https://duckdb.org/2026/10/21/announcing-duckdb-200>
- SciChart Chart Bench (vendor): <https://www.scichart.com/blog/chart-bench-compare-javascript-chart-libraries/>
- Observable on big data: <https://observablehq.com/blog/big-data-fast-data-visualizations>
- crates.io API (versions/licences of resvg, svg2pdf, gif, quantette, gifski, imagequant, rav1e, openh264, ffmpeg-sidecar, plotters, vl-convert-rs, vegafusion), 2026-11-21: <https://crates.io/api/v1/crates/>
