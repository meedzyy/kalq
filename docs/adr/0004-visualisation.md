# ADR 0004: Visualisation stack: ECharts primary, deck.gl big-data fallback, engine-side aggregation

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/E-visualisation.md`

## Context
The spec (§4.3) asks for beautiful defaults, n-dimensional encodings (x, y, z, colour, size, shape, opacity, facets, time), animation, Tableau-style shelves, interactivity over 100M+ rows, and export to standalone HTML, PNG, SVG, PDF, MP4 and GIF from a CLI-first Rust core. Everything must be Apache-2.0 compatible.

## Options considered
Vega-Lite (+vega-embed), Apache ECharts (+echarts-gl), Plotly.js, Observable Plot, Mosaic vgplot, deck.gl, a custom regl/WebGPU renderer, Perspective, uPlot and Chart.js.

## Decision method
- **Criteria and weights:** client perf at 1M+ points (log10 points, from cited benchmarks) 20, beauty 15, declarative spec suitability 15, n-dim encodings 12, browser-free static export 12, animation/time 10, standalone bundle size (**measured** from jsDelivr bundles) 8, ecosystem 5, licence 3.
- **Measurements:**
  - `bench/e_bundle_sizes.py`: raw / gzip KB. uPlot 50/21, Chart.js 205/69, Vega-Lite stack 821/276, ECharts 1,096/360, deck.gl 2,029/563, Perspective 3,828/3,446, Plotly 4,729/1,445.
  - `bench/e_ssr_frames.mjs`: ECharts SSR → resvg runs at about 78 CPU-ms per bar-race frame (about 13 fps per core), so headless MP4/GIF is feasible.
  - `bench/f_duckdb_udf.py`: M4 downsampling of 10M rows in DuckDB 2.0.1 takes 92–408 ms.
- **Normalisation:** min-max per criterion. Weighted sum in `bench/e_score.py`.
- **Result:** ECharts 83.7, Vega-Lite 68.0, Mosaic 62.6, deck.gl 57.4, custom regl 55.4, Plotly 55.3, Chart.js 42.7, Observable Plot 39.3, Perspective 38.2, uPlot 25.7.
- **Pareto frontier** (speed against quality): {custom regl, Mosaic, **ECharts**}. ECharts is the only high-quality point on it.
- **±30% weight sensitivity:** ECharts wins 18 of 18 perturbations. It also wins when the perf weight is halved (the scenario where engine-side aggregation is in place).

## Decision
1. **Render interactive charts with Apache ECharts 6.x**, plus echarts-gl for 3D and `scatterGL`.
2. **Fallback renderer: deck.gl 9.x**, chosen automatically (`render.engine: auto`) when more than about 200k individual marks remain after aggregation, and for maps and point clouds. Arrow buffers are passed as binary attributes.
3. **`viz-spec` is our own Vega-Lite-shaped grammar** (mark / encoding / transform / layer / facet) extended with `z` and `time`. The shelves UI, the CLI, MCP and AI all edit this spec. Each Tableau shelf maps to one encoding channel; "Pages" maps to `encoding.time`, which compiles to the ECharts `timeline`.
4. **Aggregation always runs in the engine.**
   - M4 per pixel column for lines.
   - DuckDB 2.0 `lttb()` / MinMaxLTTB for visually similar line reduction.
   - 2D binning for dense scatters.
   - `histogram_values` for histograms.
   - Mosaic-style pre-aggregated cubes for cross-filtering.
   - A result cache keyed by (spec hash, viewport, data version).
   - Mark budgets: about 4×width points per line, about 200k points per scatter, 512² bins.
5. **Export:**
   - HTML inlines `echarts.min.js` and the data.
   - SVG comes from ECharts SSR (`renderToSVGString`) inside an embedded JS runtime.
   - PNG from `resvg`, PDF from `svg2pdf`.
   - Frames for animation are rendered in parallel. GIF uses `gif` + `quantette`. MP4 pipes frames to an **external `ffmpeg` subprocess**, with a `rav1e` WebM/AV1 fallback.
   - Scatter layers with more than about 5k marks are rasterised directly with `tiny-skia`.
6. **Licence guard.** Add `gifski` (AGPL-3.0), `imagequant` (GPL-3.0) and linked ffmpeg to the `cargo-deny` deny-list.

## Consequences
- **Positive:**
  - One renderer for interactive and static output, so they look pixel-identical.
  - Best-in-class animation.
  - 100M+ row charts stay responsive because the browser never sees more than about 1M marks.
  - The spec is portable and familiar to LLMs, and a Vega-Lite exporter can be added later.
- **Negative:**
  - The ECharts option format is not a grammar, so we maintain a spec → option compiler (facets become multiple grids, and functions in options are replaced by templates).
  - Standalone HTML is about 1.1 MB before data. Mitigation: ship custom ECharts builds per chart-type set; the "simple" build is 489 KB.
  - An embedded JS runtime (V8 via `deno_core`, or QuickJS via `rquickjs`) grows the CLI binary. It may ship as a lazily installed render plugin.
  - echarts-gl has a sparse release history (2022 → 2026). 3D stays behind the abstraction, with deck.gl as the alternative.
- **Follow-ups:**
  - Rerun the SSR and DuckDB benchmarks on an idle machine; the numbers in this ADR were measured under heavy load.
  - Prototype the spec → SQL → option compiler for 5 chart types in M4.
  - Evaluate a custom WebGPU renderer after v0.1.
