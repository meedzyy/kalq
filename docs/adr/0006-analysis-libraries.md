# ADR 0006: Analysis libraries: DuckDB SQL first, then faer/statrs/argmin/diffsol/rand, with an own actuarial module

- **Status:** Accepted (2026-11-21, provisional)
- **Date:** 2026-11-21
- **Research:** `docs/research/G-analysis-libraries.md`

## Context
The wider MVP (spec §4.4) covers four areas:
- Descriptive stats, pivots, regression, tests and time series.
- Seeded multithreaded Monte Carlo.
- Actuarial: life tables, commutation functions, annuities, chain-ladder, Bornhuetter–Ferguson.
- Scientific: fitting, ODEs, optimisation, signal processing, units.

Existing libraries should be reused wherever possible, all Apache-2.0 compatible, and everything must scale to 100M+ rows.

## Options considered
- Dense LA: faer, nalgebra, ndarray(-linalg).
- Stats/ML: statrs, linfa, smartcore.
- ODE: diffsol, ode_solvers, differential-equations, russell_ode.
- Optimisation: argmin, levenberg-marquardt, peroxide (plus clarabel/highs later).
- RNG: rand + rand_distr with Xoshiro256++, PCG64 or ChaCha12.
- Time series: DuckDB windows, augurs, hand-rolled.
- Actuarial: rslife (crate) or an own module validated against chainladder (MPL-2.0), lifelines (MIT) and pyliferisk (GPL, numbers only).
- For every domain: DuckDB SQL built-ins as the "no code" option.

## Decision method
- **Criteria and weights:** coverage of the MVP function list 30, performance evidence 20, pure Rust (no system BLAS/LAPACK, wasm-buildable) 15, adoption (log10 of 90-day crates.io downloads, **measured**) 15, staleness (days since last release, **measured**) 10, licence 10.
- **Measurement:** crates.io metadata via `bench/g_crate_meta.py`. DuckDB 2.0.1 runs an 8-aggregate stats bundle over 10M rows in 2.46 s on a contended M3 (`bench/f_duckdb_udf.py`).
- **Normalisation:** min-max, weighted sum (`bench/g_score.py`).
- **Results:**

| Domain | Winner (score) | Others |
|---|---|---|
| Dense LA | faer 90.2 | nalgebra 48.1, ndarray-linalg 23.3 |
| Stats | statrs 97.5 | smartcore 65.0, linfa 54.9 |
| ODE | diffsol 77.3 | differential-equations 47.9, ode_solvers 40.0 |
| Optimisation | argmin 84.9 | peroxide 57.5, levenberg-marquardt 51.1 |
| RNG | Xoshiro256++ 85.0 | PCG 53.8, ChaCha12 40.0 |
| Time series (basics) | DuckDB SQL 76.0 | augurs 48.4 |

- **Pareto:** diffsol and ode_solvers are both on the frontier, so ode_solvers is kept as a non-stiff wasm fallback. argmin and levenberg-marquardt are both on the frontier, so levenberg-marquardt is used for curve fitting.
- **±30% sensitivity:** every domain winner holds in 12 of 12 perturbations.

## Decision
1. **DuckDB SQL is the first implementation** for everything it already covers:
   - descriptive stats, quantiles, skewness and kurtosis, correlation, simple OLS (`regr_*`)
   - pivots and subtotals, conditional aggregates
   - histograms, `lttb`, windows, time bucketing, ASOF joins
   - summaries of simulation output
2. **Rust crates** (pure Rust, MIT/Apache, registered as DuckDB UDFs or table functions):

| Area | Crates |
|---|---|
| Linear algebra | faer 0.24 (nalgebra only where a dependency needs it) |
| Distributions, special functions | statrs 0.19 |
| Logistic regression, k-means | linfa 0.8 |
| Optimisation, root finding | argmin 0.11 (+ finitediff) |
| Curve fitting | levenberg-marquardt 0.15 |
| ODEs | diffsol 0.20 (DiffSL JIT through Cranelift; ode_solvers fallback) |
| Monte Carlo | rand 0.10 + rand_distr 0.6 + rand_xoshiro 0.8 + rayon 1.12 |
| FFT | rustfft / realfft |
| Filters | biquad |
| Quadrature | gauss-quad |
| Time-series models | augurs 0.10 |
| Runtime units | numbat 1.24 |
| XTbML mortality tables | roxmltree |

3. **Monte Carlo reproducibility:** fixed 65,536-path blocks. Each block uses Xoshiro256++ seeded from SplitMix64(seed ⊕ block), scheduled with rayon. Results are bit-identical for any thread count.
4. **Actuarial is an own module** (`analysis::actuarial`), because no maintained Apache-compatible crate exists (rslife has 27 downloads in 90 days and pulls in polars). It is validated against:
   - Mack 1993 RAA/GenIns triangles
   - published AM92/SOA values
   - chainladder, lifelines and pyliferisk outputs, stored as golden Parquet files

   No MPL/GPL code is copied.
5. **MVP function list:**
   - 20 descriptive/pivot/stats functions
   - 15 Monte Carlo functions
   - 18 actuarial functions
   - 16 scientific functions

   The tables in research §6 name the backing crate for each.
6. **Deny-list:** `hypors` and `cobyla` (non-standard licences), plus any GPL crate. LP/QP (clarabel/highs) is deferred until after the MVP.

## Consequences
- **Positive:**
  - Most of the stats surface is free and out-of-core through DuckDB.
  - Pure-Rust dependencies keep cross-platform and wasm builds simple.
  - One implementation serves formulas, SQL, CLI and MCP.
  - Seeded MC is reproducible, which the reproducible bundle needs.
- **Negative:**
  - We own and maintain the actuarial code (about 2–3 kLOC) and the conformance suites.
  - diffsol is young (49k downloads in 90 days), and its JIT pulls in Cranelift. ode_solvers is kept as a fallback.
  - Two LA crates (faer and nalgebra, the latter via levenberg-marquardt) add compile time.
  - argmin's last release was 2025-09. We are watching it, but it is not a blocker.
- **Follow-ups:**
  - Generate golden files (SciPy 1.18, statsmodels 0.15, chainladder 0.10.1, lifelines 0.30.3) in M3.
  - Benchmark faer vs nalgebra on our real regression sizes.
  - Measure MC throughput (paths/s) once the `analysis` crate exists, and add CI thresholds.
