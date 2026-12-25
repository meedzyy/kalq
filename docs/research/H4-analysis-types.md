# Track H4: Analysis types (what a data platform should offer)

- **Date:** 2026-11-23
- **Status:** Research complete. Feeds the analysis backlog.
- **Builds on:** [G-analysis-libraries.md](G-analysis-libraries.md) (crate picks, MVP lists) and [F-plugins-kernels.md](F-plugins-kernels.md) (kernel and WASM boundary). This track does not repeat their crate scoring. It asks **which analyses users expect**, where each should live, and in what order to build them.
- **Method:** survey of desktop stats packages, spreadsheet and BI "smart" features, R/Python ecosystems, visual workflow tools and domain toolkits. Product docs were checked on 2026-11-23, and licences against PyPI, crates.io or GitHub. Ratings are engineering judgement, not measurements.

## 0. What Kalq already has (do not redo)

`crates/analysis` (pure Rust, exposed as `kalq analyze …` and MCP `kalq_analyze`):

| Module | Shipped |
|---|---|
| `stats` | describe, type-7 quantile, Pearson/Spearman, OLS (faer) with HC0–HC3 SEs, Huber IRLS, one-sample/Welch/paired t, chi-square independence, one-way ANOVA, Freedman–Diaconis histogram, bootstrap CI |
| `inference` | percentile/BCa bootstrap (mean, median, ratio, slope), permutation tests, empirical product simulation |
| `montecarlo` | 13 distributions, seeded thread-count-invariant `simulate`, VaR/TVaR summary, LHS, Gaussian copula, GBM paths, expression models |
| `actuarial` | life tables, commutation, annuities and assurances, NPV/IRR, chain-ladder, Mack, BF, Cape Cod, Kaplan–Meier |
| `linalg` | SVD, PCA, Lee–Carter with RW-drift forecast |
| `likelihood` | generic MLE (Nelder–Mead / L-BFGS, numeric Hessian), five distribution fits with AIC/BIC, Gutenberg–Richter b-value, Omori–Utsu |
| `scientific` | linear/poly/exp/power/logistic/LM curve fit, linear and cubic interpolation, adaptive integration, Brent, RK45 ODE, FFT power spectrum, moving average, exponential smoothing |
| `quadrature` | Gauss–Kronrod over a safe expression parser |

Other surfaces: Power BI-style dashboards, Power Query-style cleansing (`clean_adapter.rs`, one CTE per step, fuzzy value clustering), a data model diagram, ECharts marks including choropleth and geo-scatter, Python/R/Julia/JS kernels (Arrow IPC files), and WASM numeric UDFs (ABI v1).

**Gaps against the market:** forecasting (ETS/ARIMA/seasonal) with a chart overlay, anomaly detection, clustering and segmentation, "explain this" (key influencers or decomposition), what-if tooling (goal seek, data tables, scenarios), GLM/logistic regression, panel econometrics, survival regression, optimisation (LP/MIP), geospatial joins, graph and text analytics, and process mining. Nearly all analysis today is CLI/MCP-first. The GUI entry points (one click from a chart or column) are the biggest user-value gap. Data scientists need column statistics, notebook SQL and reproducible results.

## 1. Landscape

### 1.1 What each tool family is known for

| Family | Tool | Signature analyses (what users come for) | Lesson for Kalq |
|---|---|---|---|
| Desktop stats | **SAS** (STAT, ETS, OR, QC) | PROC REG/GLM/MIXED/LOGISTIC/PHREG/ARIMA, survey stats, PROC OPTMODEL | Breadth plus **validated, reproducible output**. Regulated industries pay for audit trails ([SAS/STAT procs](https://documentation.sas.com/doc/en/statug/latest/titlepage.htm)) |
| | **SPSS** | Crosstabs, descriptives, t/ANOVA/GLM, factor analysis, reliability (Cronbach α), logistic, Custom Tables | Point-and-click dialogs that **generate syntax** (paste button). Each GUI action becomes a script |
| | **Stata** | Regression with robust/cluster SEs, panel (`xtreg` FE/RE), DiD, IV, `margins`, survey, survival (`st`) | Postestimation (`margins`, `predict`, `test`) is the real product |
| | **JMP** | Distribution platform, Fit Y by X, Graph Builder, DOE, Profiler, Partition (trees), process capability | **Fit Y by X picks the test from the variable types.** Linked interactive profilers |
| | **Minitab** | SPC charts, capability (Cp/Cpk), gage R&R, DOE, Assistant | The guided "Assistant" decision tree for non-statisticians |
| | Statistica, EViews, GAUSS | Data mining workflows; time-series econometrics (ARIMA, VAR, cointegration, GARCH); matrix programming | EViews: series and workfile objects with forecast and impulse-response views |
| Spreadsheet | **Excel** Analysis ToolPak | Descriptives, histogram, t/z/F tests, ANOVA, regression, correlation/covariance, moving average, exponential smoothing, sampling, rank/percentile, Fourier ([MS docs](https://support.microsoft.com/office/use-the-analysis-toolpak-to-perform-complex-data-analysis-6c67ccf0-f4a9-487c-8dec-bdb5a2cefab6)) | The baseline everyone expects. Kalq already covers about 80% in the CLI |
| | Excel Forecast Sheet / `FORECAST.ETS` | AAA exponential smoothing with automatic seasonality and confidence bands ([MS docs](https://support.microsoft.com/office/create-a-forecast-in-excel-for-windows-22c500da-6da7-45e5-bfdc-60a7062329fd)) | One click from a date-value range to a chart with a band |
| | Solver, Goal Seek, Data Tables, Scenario Manager | LP/NLP/evolutionary optimisation; invert a formula; 1-D and 2-D sensitivity grids; named input sets | What-if is a top-five spreadsheet need and absent from most BI tools |
| BI | **Power BI** AI visuals | Key influencers (logistic/linear regression plus decision trees), decomposition tree (AI splits), anomaly detection (SR-CNN), line-chart forecast (ETS), Smart narratives, Q&A ([key influencers](https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-influencers), [anomaly detection](https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-anomaly-detection)) | Analyses as **visual types**, and explanations attached to the chart point that prompted them |
| | **Tableau** | Drag-on trend lines (linear/log/exp/poly/power with p-values), forecasting (ETS family, auto model selection), k-means clustering (Calinski–Harabasz picks k), Explain Data (Bayesian models of unexpected marks) ([forecasting](https://help.tableau.com/current/pro/desktop/en-us/forecast_how_it_works.htm), [clustering](https://help.tableau.com/current/pro/desktop/en-us/clustering.htm), [Explain Data](https://help.tableau.com/current/pro/desktop/en-us/explain_data.htm)) | The **Analytics pane**: drag Trend / Forecast / Cluster / Reference band onto a chart |
| Ecosystems | **R CRAN Task Views** (Econometrics, TimeSeries, Survival, Bayesian, Spatial, Optimization, MachineLearning, NaturalLanguageProcessing, ActuarialScience, CausalInference …) ([task views](https://cran.r-project.org/web/views/)) | The canonical taxonomy. Over 40 views and about 20k packages, mostly GPL | Reach this long tail through the **R kernel**, not reimplementation |
| | Python: statsmodels (BSD-3), scikit-learn (BSD-3), Prophet (MIT), PyMC (Apache-2.0), lifelines (MIT), chainladder (MPL-2.0), DoWhy (MIT), linearmodels (NCSA), pmdarima (MIT), statsforecast (Apache-2.0), PM4Py (**AGPL-3.0**, [PyPI](https://pypi.org/project/pm4py/)), NetworkX (BSD-3), spaCy (MIT) | GLM, ARIMA/SARIMAX, VAR, ML pipelines, Bayesian, survival regression, causal effects | Python kernel recipes plus a curated "analysis pack" give breadth at near-zero core cost |
| Visual workflow | **Orange** (GPL-3), **KNIME** (GPL-3 + exceptions), **Alteryx** (commercial), **RapidMiner/Altair AI Studio** (AGPL for old versions, now commercial) | Node graphs: read → clean → model → evaluate → visualise. Widgets for k-means, trees, PCA, ROC, confusion matrix, text mining | Kalq's cleansing steps and notebook already form a linear pipeline. An **analysis step that emits a table** fits that model. Avoid a full DAG canvas |
| Domain | Actuarial: Moody's AXIS, FIS Prophet, R `lifecontingencies`/`ChainLadder`, Python `chainladder` | Cash-flow projection by model point, reserving triangles, stochastic mortality | Already strong (Lee–Carter, Mack, BF). Next: GLM pricing, Cox |
| | Econometrics: Stata, EViews, `fixest`/`plm`/`did`/`Synth` (R), linearmodels (Py) | Panel FE/RE with clustered SEs, DiD (incl. staggered), synthetic control, IV/2SLS, VAR/IRF, Granger | FE via within-transform is pure SQL (demeaning by group) plus Kalq's OLS |
| | Geospatial: QGIS, kepler.gl (MIT), Uber H3 (Apache-2.0), DuckDB `spatial` (MIT; bundles GEOS, LGPL-2.1, which is dynamic-link friendly) and community `h3` ([DuckDB community ext.](https://duckdb.org/community_extensions/)) | Spatial join, buffer, distance, hex binning, choropleth, isochrones, kernel density | DuckDB extensions do the heavy lifting in SQL. The UI adds hex-bin and spatial-join recipes |
| | Time series: STL/MSTL, ARIMA/ETS, changepoints (PELT, BOCPD), anomaly detection | augurs (MIT/Apache, Grafana) bundles ETS, MSTL, changepoint, outlier, seasonality, DTW, Prophet ([augurs](https://github.com/grafana/augurs)) | One crate covers most of the time-series backlog in pure Rust |
| | Causal: DoWhy/EconML (MIT), CausalImpact (Apache-2.0, R) | Propensity matching, IPW, DiD, synthetic control, uplift | Ship DiD and IPW natively; leave graphical identification to the kernel |
| | Survival: lifelines, R `survival` (LGPL) | KM, Nelson–Aalen, Cox PH, AFT, log-rank | KM exists. Log-rank plus Cox via faer Newton is about 300 LOC |
| | Bayesian: PyMC, Stan (BSD-3), brms | Hierarchical models, A/B posterior | Kernel only, apart from a closed-form Beta-Binomial A/B test |
| | Optimisation: OR-Tools (Apache-2.0), HiGHS (MIT), `good_lp` (MIT), `clarabel` (Apache-2.0) | LP/MIP, scheduling, routing, portfolio QP | HiGHS via the `highs` crate covers Solver-class problems |
| | Graph: NetworkX (BSD), igraph (GPL), `petgraph` (MIT/Apache), DuckDB `duckpgq` (community) | Centrality, communities, shortest paths, PageRank | PageRank and connected components are iterative SQL or petgraph |
| | Text/NLP | Tokenise, n-grams, TF-IDF, sentiment lexicon, topic models, embeddings | Tokens and TF-IDF are SQL (`string_split`, `unnest`). DuckDB `fts` (MIT) handles search. Embeddings go to the kernel |
| | Process mining: Celonis (commercial), PM4Py (AGPL), bupaR (MIT) | Directly-follows graph, variants, throughput, conformance | The DFG and variants are **pure SQL** (`lead()` over case_id ordered by time). Build natively and never link PM4Py |

### 1.2 Classification: value, home and licence

Home: **SQL** = DuckDB SQL or a macro (vectorised, out-of-core, parallel); **Rust** = `crates/analysis` (+crate, licence); **Kernel** = Python/R recipe run in a warm kernel; **Ext** = a DuckDB extension. Value is user value (H/M/L).

| # | Analysis | Value | Home | Licence of what we would link | Status |
|---:|---|:-:|---|---|---|
| 1 | Column profile / Distribution platform | H | SQL `SUMMARIZE` + Rust | n/a | Partial (describe; GUI stats card) |
| 2 | Pivot / crosstab with chi-square and residuals | H | SQL PIVOT + Rust `chi_square` | n/a | Test exists; no GUI |
| 3 | Fit Y by X auto-test (t/ANOVA/χ²/regression by type) | H | Rust dispatcher | n/a | Tests exist |
| 4 | Trend lines with stats (lin/log/exp/poly/power) | H | SQL `regr_*` + Rust `scientific` | n/a | Fit exists; no chart overlay |
| 5 | Forecast (AutoETS, seasonal MSTL) with PI band | H | Rust **augurs** | MIT/Apache-2.0 | Missing |
| 6 | Anomaly / outlier flags (MAD, STL residual, DBSCAN) | H | SQL (robust z) + augurs-outlier | MIT/Apache-2.0 | Missing |
| 7 | Changepoint detection | M | augurs-changepoint / `changepoint` | MIT | Missing |
| 8 | Seasonal decomposition (STL/MSTL) | M | augurs-mstl | MIT/Apache-2.0 | Missing |
| 9 | ARIMA/SARIMAX, auto-ARIMA | M | Kernel (statsmodels, statsforecast) first; Rust later | BSD-3 / Apache-2.0 | Missing |
| 10 | k-means / DBSCAN / GMM clustering with auto-k | H | Rust **linfa-clustering** | MIT/Apache-2.0 | Missing |
| 11 | Key influencers (what drives Y) | H | Rust: logistic/OLS on one-hot plus a depth-limited tree; SQL for lifts | linfa-logistic, linfa-trees (MIT/Apache) | Missing |
| 12 | Decomposition tree (drill by biggest contributor) | H | **SQL** (`GROUP BY` per candidate dimension, rank by share/variance) | n/a | Missing |
| 13 | Explain a change / variance bridge (price/volume/mix) | H | SQL | n/a | Missing |
| 14 | Logistic regression / GLM (Poisson, Gamma, Tweedie) | H | Rust IRLS on faer | MIT | Missing (OLS only) |
| 15 | Goal seek | H | Rust Brent over the formula engine | n/a | Brent exists |
| 16 | Data tables (1-D/2-D sensitivity) and tornado | H | Formula engine × `generate_series` (SQL) | n/a | Missing |
| 17 | Scenario manager (named input sets, compare) | M | Core project model | n/a | Missing |
| 18 | Solver / LP / MIP | M | Rust `highs` (MIT; bundles C++ HiGHS, MIT) or `good_lp` | MIT | Missing |
| 19 | Panel FE/RE, clustered SEs, DiD (2×2 and event study) | M | SQL demeaning + Rust OLS + cluster-robust sandwich | n/a | HC exists; cluster SE missing |
| 20 | Synthetic control | L | Rust (constrained QP via clarabel, Apache-2.0) or kernel | Apache-2.0 | Missing |
| 21 | VAR / Granger / IRF | L | Rust (OLS per equation) or kernel | n/a | Missing |
| 22 | Survival: log-rank, Nelson–Aalen, Cox PH | M | Rust (faer Newton) | n/a | KM only |
| 23 | Cohort retention / funnel / RFM | H | **SQL** | n/a | Missing |
| 24 | A/B test (frequentist plus Beta-Binomial Bayesian, power/sample size) | H | Rust statrs (closed form) | MIT | t/χ² exist |
| 25 | SPC charts (X̄-R, I-MR, p, c) and capability Cp/Cpk | M | SQL windows + Rust constants | n/a | Missing |
| 26 | Correlation matrix heatmap with p-values | H | SQL `corr` grid + Rust p | n/a | Pairwise exists |
| 27 | PCA biplot / factor analysis | M | Rust (PCA exists; varimax ~80 LOC) | n/a | PCA exists |
| 28 | Decision tree / random forest / gradient boosting | M | linfa-trees (Rust); kernel for XGBoost/LightGBM (Apache-2.0/MIT) | MIT/Apache | Missing |
| 29 | Geospatial: spatial join, distance, buffer, hex-bin (H3) | M | **Ext** `spatial` (MIT) and `h3` (community, Apache-2.0) | MIT/Apache-2.0 | Choropleth only |
| 30 | Graph: degree, PageRank, components, shortest path | L | SQL recursive CTE / `petgraph` (MIT/Apache) | MIT/Apache-2.0 | Missing |
| 31 | Text: tokens, n-grams, TF-IDF, lexicon sentiment, keyword search | M | SQL + Ext `fts` (MIT) | MIT | Missing |
| 32 | Process mining: DFG, variants, cycle time | M | **SQL** (never PM4Py: AGPL) | n/a | Missing |
| 33 | Bayesian hierarchical / MCMC | L | Kernel (PyMC Apache-2.0, Stan BSD-3) | Apache/BSD | Kernel only |
| 34 | Causal (IPW, matching, DoWhy graphs) | L | Rust IPW on logistic; kernel for DoWhy (MIT) | MIT | Missing |
| 35 | Embeddings / semantic clustering | L | Kernel; DuckDB `vss` (MIT) for indexes | MIT | Missing |
| 36 | GLM insurance pricing / reserving ODP bootstrap | M | Rust GLM (#14) + bootstrap | n/a | ODP missing |

**Licence rule (unchanged from ADR-0006):** link only MIT, Apache-2.0, BSD or zlib code. GPL/AGPL tools (PM4Py, igraph, Orange, KNIME, many CRAN packages) are reached **only through the user-installed kernel**, never vendored. Kalq ships recipes, not their code. PM4Py's AGPL also makes "Kalq server plus PM4Py" a network-use hazard for hosted deployments, which is why process mining is native SQL.

### 1.3 Placement heuristics

1. **If it is an aggregate over groups, it is SQL.** Decomposition trees, variance bridges, cohorts, funnels, DFGs, SPC limits, demeaning for FE, crosstabs, TF-IDF. These scale to 100M+ rows for free and should never leave DuckDB.
2. **If it iterates over a small matrix, it is Rust.** GLM IRLS, Cox, k-means, ETS, LP. Pull only the model matrix, sampled if large (rule: fit on ≤ 1M rows by default, with a visible "fitted on a 1M-row sample" badge, and score in SQL or Rust in batches).
3. **If it is the long tail, it is a kernel recipe.** ARIMA variants, Bayesian, DoWhy, XGBoost and spaCy run as a Python/R script template that receives an Arrow table and returns a table plus a chart spec.
4. **Every analysis returns a table** (registered in the catalog), so results chain into charts, dashboards and further analysis, and the MCP and CLI see the same object. This is Kalq's answer to KNIME/Orange nodes without a DAG canvas.

## 2. UI entry points (pattern)

| Pattern | Where | Analyses |
|---|---|---|
| **Chart Analytics pane** (Tableau-style drag or toggle) | Chart builder side panel | Trend line, forecast band, reference/average/percentile band, anomaly markers, changepoints, cluster colouring |
| **Right-click a mark: "Explain"** (Power BI analyse / Tableau Explain Data) | Any bar or point | Decomposition, key influencers, variance bridge between two selected marks |
| **Column header menu: "Analyze"** | Grid column menu and stats card | Profile, distribution fit, outliers, normality test, histogram, "compare by…" (Fit Y by X) |
| **Analysis panel** (SPSS dialog that writes syntax) | Left sidebar "Analyze" | Regression/GLM, clustering, survival, panel/DiD, A/B, SPC, cohort, process mining. Each dialog shows the `kalq analyze …` command it runs (copy button) |
| **What-if bar** | Formula/model view | Goal seek, data table, scenarios, solver |
| **Notebook recipe** | Notebook "+ Recipe" | Kernel analyses (ARIMA, PyMC, DoWhy, XGBoost) |

## 3. Ranked backlog (22 items)

Impact: user value × frequency × differentiation (1–5). Effort: S (≤2 days), M (≤1 week), L (≤3 weeks), XL (>3 weeks). Ranked by impact over effort, then by dependency order.

| Rank | Analysis | UI entry point | Implementation path | Impact | Effort |
|---:|---|---|---|:-:|:-:|
| 1 | **Forecast with prediction band** (AutoETS, seasonal MSTL, auto-seasonality) | Chart Analytics pane "Forecast" on any line chart with a date axis; `kalq analyze forecast` | Rust **augurs** (`ets`, `mstl`, `seasons`; MIT/Apache-2.0); input is `time_bucket` SQL output; returns a table `(t, yhat, lo, hi, is_forecast)` | 5 | M |
| 2 | **Trend lines with statistics** (linear/log/exp/poly/power, R², p, equation) | Analytics pane "Trend line"; per-series | SQL `regr_*` for linear; existing `scientific::fit_*` for others; overlay mark in ECharts | 5 | S |
| 3 | **Column "Analyze" card** (distribution, normality (Shapiro–Wilk/AD), outliers, best-fit distribution) | Column header menu → Analyze | SQL `SUMMARIZE` + `approx_quantile`; existing `fit_distribution`; add SW/AD (~250 LOC, statrs) | 5 | S |
| 4 | **Decomposition tree / "what drives this total"** | Right-click a bar → Explain; dashboard visual type | Pure **SQL**: per candidate dimension `GROUP BY`, rank by share of total or of variance; next level filters on the chosen split | 5 | M |
| 5 | **Anomaly detection** (robust z/MAD, STL residual, IQR; per-series) | Analytics pane "Anomalies" (markers); column menu | SQL for MAD/IQR over windows; **augurs-outlier** (MIT/Apache-2.0) for DBSCAN/MAD across series; STL residual via augurs-mstl | 5 | M |
| 6 | **Goal seek + data tables + tornado** | What-if bar on any formula/measure cell | Existing Brent (`scientific::brent`) driving the formula engine; data tables as `generate_series` × formula compiled to SQL (vectorised, no per-cell loop) | 5 | M |
| 7 | **Variance bridge / explain the change** (price/volume/mix, period-over-period contributors, waterfall) | Select two marks → "Explain difference"; waterfall chart | Pure **SQL** (contribution = Δ per member, mix effects closed form); output feeds a waterfall (new `Waterfall` mark, or stacked-bar emulation; `viz::Mark` has none today) | 4 | S |
| 8 | **Logistic regression and GLM** (binomial, Poisson, Gamma, Tweedie; offsets; odds ratios; HC SEs) | Analysis panel "Regression" (family dropdown) | Rust IRLS on faer (reuse OLS/HC code, ~400 LOC); validate against statsmodels golden values | 4 | M |
| 9 | **Clustering with auto-k** (k-means++, DBSCAN; silhouette or Calinski–Harabasz; cluster profile table) | Analytics pane "Cluster" on scatter; analysis panel | Rust **linfa-clustering** (MIT/Apache-2.0); standardise in SQL; profiles via SQL `GROUP BY cluster` | 4 | M |
| 10 | **Key influencers** (top drivers of a binary or continuous Y; segments) | Dashboard visual type; right-click "Explain" on a KPI | Rust: one-hot in SQL, per-factor lift in SQL, multivariate logistic/OLS (#8) for ranking, depth-3 tree (`linfa-trees`, MIT/Apache) for segments | 4 | L |
| 11 | **Cohort retention, funnel and RFM** | Analysis panel "Customer"; templates from a table with `id, date, event` | Pure **SQL** macros (`date_trunc` cohorts, `lead` funnels, `ntile` RFM) with heatmap/funnel charts | 4 | S |
| 12 | **A/B test suite** (two-proportion z, Welch t, Beta-Binomial posterior P(B>A), power/sample size, SRM check) | Analysis panel "Experiment" | Rust statrs closed forms (MIT), reusing `stats`; no MCMC | 4 | S |
| 13 | **Correlation matrix heatmap with p-values and clustering order** | Select columns → "Correlate"; heatmap mark | SQL `corr` grid in one pass + Rust t-based p; hierarchical ordering (~100 LOC) | 4 | S |
| 14 | **Fit Y by X auto-test** (JMP-style: chooses t/ANOVA/χ²/regression/Kruskal by type, with effect sizes and an assumptions check) | Drag two columns → "Compare"; column menu "Compare by…" | Rust dispatcher over existing tests + Kruskal–Wallis/Mann–Whitney (~200 LOC) | 4 | M |
| 15 | **Panel econometrics: FE/RE, cluster-robust SEs, DiD (2×2 and event study)** | Analysis panel "Econometrics" | SQL within-transform (group demeaning) + Rust OLS + cluster sandwich (~200 LOC); validate vs `linearmodels`/Stata textbook data | 4 | M |
| 16 | **Changepoint detection and seasonal decomposition view** | Analytics pane "Changepoints"; "Decompose" chart | augurs-changepoint / augurs-mstl (MIT/Apache-2.0) | 3 | S |
| 17 | **Process mining: DFG, variants, throughput, rework** | Analysis panel "Process" on a `case, activity, timestamp` table; Sankey/graph mark | Pure **SQL** (`lead()` over case ordered by time, `string_agg` for variants); flows via the existing `Sankey` mark (a force-graph mark is a small addition). **Not PM4Py (AGPL)** | 3 | M |
| 18 | **Survival: log-rank, Nelson–Aalen, Cox PH** | Analysis panel "Survival" (extends KM) | Rust Newton–Raphson on faer (Breslow ties); lifelines (MIT) golden values | 3 | M |
| 19 | **Optimisation / Solver** (LP/MIP: objective cell, decision columns, constraints) | What-if bar "Solver" | Rust `highs` crate (MIT, bundles HiGHS MIT; needs a C++ toolchain, so feature-gate it) or `good_lp` front end; `clarabel` (Apache-2.0) for QP | 3 | L |
| 20 | **Geospatial recipes** (point-in-polygon join, distance/buffer, H3 hex-bin map, nearest) | Map chart "Bin to hexagons"; analysis panel "Spatial join" | DuckDB **Ext** `spatial` (MIT; GEOS LGPL dynamically linked) and community `h3` (Apache-2.0), loaded via `engine/register.rs` | 3 | M |
| 21 | **Text basics** (token/n-gram counts, TF-IDF, lexicon sentiment, full-text search) | Column menu on a text column → "Text analysis" | SQL (`regexp_split_to_table`, `unnest`) + DuckDB `fts` (MIT); a lexicon of permissive licence (e.g. VADER, MIT) shipped as data | 3 | M |
| 22 | **Kernel recipe gallery** (ARIMA/SARIMAX, Prophet, PyMC A/B, DoWhy, XGBoost, NetworkX, spaCy) | Notebook "+ Recipe"; analysis panel "More (Python/R)" | Kernel templates (statsmodels BSD-3, Prophet MIT, PyMC Apache-2.0, DoWhy MIT, XGBoost Apache-2.0, NetworkX BSD-3, spaCy MIT) returning a table plus a viz spec; dependencies installed per project with `uv` | 3 | M |

**Deliberately not in the native backlog:** Bayesian MCMC, deep learning, synthetic control, VAR/IRF, SEM and factor rotation beyond varimax, survey-weighted inference, DOE. These are better served by kernel recipes (#22) or by plugins (H5) until demand shows up.

### 3.1 Cross-cutting requirements (apply to every item)

- **One output contract:** every analysis writes a result table plus optional `viz` spec plus a `provenance` record (inputs, parameters, seed, crate version, sample fraction). This gives SPSS-style reproducibility and lets the MCP narrate results.
- **GUI ↔ CLI parity:** each dialog shows the equivalent `kalq analyze …` command (SPSS "Paste" pattern).
- **Speed budget:** interactive overlays (trend, forecast, anomalies) must return in under 200 ms on 1M rows, which means aggregating in DuckDB first (forecasting runs on the bucketed series, not raw rows).
- **Golden tests** against statsmodels/scikit-learn/lifelines values computed in `example-projects/.venv`, as in the existing TDD practice.

## Sources

- SAS/STAT procedures: <https://documentation.sas.com/doc/en/statug/latest/titlepage.htm>
- Excel Analysis ToolPak: <https://support.microsoft.com/office/use-the-analysis-toolpak-to-perform-complex-data-analysis-6c67ccf0-f4a9-487c-8dec-bdb5a2cefab6>; Forecast Sheet: <https://support.microsoft.com/office/create-a-forecast-in-excel-for-windows-22c500da-6da7-45e5-bfdc-60a7062329fd>
- Power BI key influencers: <https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-influencers>; decomposition tree: <https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-decomposition-tree>; anomaly detection: <https://learn.microsoft.com/power-bi/visuals/power-bi-visualization-anomaly-detection>
- Tableau forecasting: <https://help.tableau.com/current/pro/desktop/en-us/forecast_how_it_works.htm>; clustering: <https://help.tableau.com/current/pro/desktop/en-us/clustering.htm>; Explain Data: <https://help.tableau.com/current/pro/desktop/en-us/explain_data.htm>
- JMP Fit Y by X: <https://www.jmp.com/support/help/en/18.0/#page/jmp/fit-y-by-x.shtml>
- CRAN Task Views: <https://cran.r-project.org/web/views/>
- augurs (MIT OR Apache-2.0): <https://github.com/grafana/augurs>, <https://docs.rs/crate/augurs/latest>
- linfa: <https://github.com/rust-ml/linfa>; HiGHS: <https://highs.dev>; `highs` crate: <https://crates.io/crates/highs>; OR-Tools: <https://developers.google.com/optimization>
- DuckDB community extensions (h3, signing): <https://duckdb.org/community_extensions/>, <https://duckdb.org/2024/07/05/community-extensions.html>; spatial: <https://duckdb.org/docs/stable/core_extensions/spatial/overview>
- PM4Py licence (AGPL-3.0): <https://pypi.org/project/pm4py/>, <https://github.com/process-intelligence-solutions/pm4py>
- statsmodels <https://www.statsmodels.org>, scikit-learn <https://scikit-learn.org>, Prophet <https://github.com/facebook/prophet>, PyMC <https://github.com/pymc-devs/pymc>, lifelines <https://github.com/CamDavidsonPilon/lifelines>, chainladder <https://github.com/casact/chainladder-python>, DoWhy <https://github.com/py-why/dowhy>, linearmodels <https://github.com/bashtage/linearmodels>
- Kalq internals read: `crates/analysis/src/*.rs`, `crates/cli/src/cli.rs` (`AnalyzeCmd`), `crates/server/src/clean_adapter.rs`, `docs/research/G-analysis-libraries.md`
