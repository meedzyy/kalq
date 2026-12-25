# Track G: Analysis libraries (stats, Monte Carlo, actuarial, scientific)

- **Date:** 2026-11-21
- **Status:** Research complete, feeds [ADR-0006](../adr/0006-analysis-libraries.md)
- **Scripts:**
  - `bench/g_crate_meta.py`: live crates.io metadata (version, licence, last release, downloads)
  - `bench/g_score.py`: per-domain MCDA
  - `bench/f_duckdb_udf.py`: DuckDB stats aggregate cost (measured)

## 1. Question

Which existing libraries should back the `analysis` crate? Which functions should simply be DuckDB SQL? What is the concrete MVP function list per domain?

## 2. Principles

1. **SQL first.** If DuckDB has it as a vectorised, parallel, out-of-core aggregate or window function, we expose that and write nothing. It scales to 100M+ rows for free.
2. **Rust crates second.** Use them for what SQL cannot express well: matrix algebra, iterative fitting, ODEs, seeded parallel simulation. Results go back into DuckDB as Arrow, and the functions are registered as DuckDB UDFs or table functions (ADR-0005).
3. **Own code where no maintained, permissively licensed crate exists** (actuarial). Validate against published test vectors and reference implementations, and **never copy GPL code**.
4. **Pure Rust preferred.** No system BLAS/LAPACK or Fortran, so `cargo build` works the same on macOS, Linux, Windows and wasm32.
5. Every dependency must pass `cargo-deny` (Apache-2.0 compatible licences only).

## 3. Crate landscape (crates.io, 2026-11-21, `bench/g_crate_meta.py`)

| Domain | Crate | Latest | Licence | Last release | 90-day downloads | Verdict |
|---|---|---|---|---|---:|---|
| Distributions / stats | **statrs** | 0.19.1 | MIT | 2026-08-11 | 13.0M | **Use**: pdf, cdf, inverse cdf for about 30 distributions, special functions, basic statistics |
| ML / regression | linfa (+ -linear, -logistic, -clustering, -reduction) | 0.8.1 | MIT/Apache-2.0 | 2025-12-23 | 591k | **Use selectively** (logistic, k-means, PCA) |
| ML | smartcore | 0.7.0 | Apache-2.0 | 2026-10-26 | 134k | Alternative to linfa; not needed |
| Dense linear algebra | **faer** | 0.24.4 | MIT | 2026-06-24 | 1.85M | **Use**: fastest pure-Rust large dense LA (LU, QR, Cholesky, SVD, eigen); sparse support |
| Linear algebra | nalgebra | 0.35.0 | Apache-2.0 | 2026-05-24 | 18.9M | Use only where a dependency needs it (`levenberg-marquardt`, small fixed-size) |
| N-d arrays | ndarray (+ ndarray-stats 0.7) | 0.17.2 | MIT/Apache-2.0 | 2026-01-10 | 37.9M | Interop only; `ndarray-linalg` 0.18 needs system LAPACK, so **avoid** |
| Optimisation | **argmin** (+ argmin-math, finitediff) | 0.11.0 | MIT/Apache-2.0 | 2025-09-28 | 1.59M | **Use**: Nelder-Mead, BFGS, L-BFGS, Newton-CG, trust region, Gauss-Newton, Brent, PSO, SA |
| Least squares | **levenberg-marquardt** | 0.15.0 | MIT | 2025-08-03 | 429k | **Use** for nonlinear curve fitting (MINPACK port) |
| LP / QP | clarabel 0.11 (Apache-2.0), highs 2.4 (MIT) | | | 2025-06 / 2026-07 | 744k / 288k | **Later**: constrained optimisation (highs bundles C++ HiGHS) |
| ODE | **diffsol** | 0.20.0 | MIT | 2026-11-13 | 49k | **Use**: BDF (stiff, DAE), SDIRK/ESDIRK, ERK (TSIT45), forward and adjoint sensitivities, events. **DiffSL** DSL JIT-compiled with Cranelift or LLVM, so users can type equations at runtime ([docs](https://docs.rs/crate/diffsol/latest)) |
| ODE | ode_solvers | 0.6.2 | Apache-2.0 | 2026-06-07 | 397k | Simpler non-stiff option (RK4, DOPRI5, DOP853); fallback |
| ODE | differential-equations 0.7, russell_ode 5.5 | | Apache-2.0 / MIT | 2026-10 / 2026-11 | 7k / 1k | Low adoption |
| RNG | **rand** 0.10.4, **rand_distr** 0.6.0, **rand_xoshiro** 0.8.2, rand_pcg 0.10.3 | | MIT/Apache-2.0 | 2026-02 to 2026-11 | 671M / 44M / 50M / 127M | **Use**: Xoshiro256++ with `jump()` / per-block seeding for reproducible parallel streams |
| Parallelism | **rayon** | 1.12.0 | MIT/Apache-2.0 | 2026-04-14 | 178M | **Use** |
| Quasi-random | sobol_burley | 0.5.0 | MIT/Apache-2.0 | 2023-07-05 | 38k | Optional (Sobol QMC) |
| Interpolation | splines 5.0 (BSD-3), interp 2.1, enterpolation 0.3 | | | 2025–2026 | 168k / 259k / 34k | Write linear/PCHIP/natural cubic ourselves (~300 LOC); `splines` for B-spline/Catmull-Rom |
| Integration | gauss-quad | 0.3.2 | MIT/Apache-2.0 | 2026-08-23 | 191k | **Use** (Gauss–Legendre/Kronrod etc.) |
| Root finding | roots 0.0.8 (BSD-2, 2022); argmin Brent | | | | 1.2M | Use argmin's Brent; `roots` is stale |
| Special functions | special 0.14, puruspe 0.4 | | Apache/MIT | 2026 | 508k / 273k | statrs covers most; `puruspe` for incomplete gamma/beta edge cases |
| FFT | **rustfft** 6.4.1, **realfft** 3.5.1 | | MIT/Apache, MIT | 2025-09 / 2026-10 | 12.0M / 5.8M | **Use** |
| Filters | biquad | 0.6.0 | MIT/Apache-2.0 | 2026-03-22 | 181k | **Use** for IIR (Butterworth etc.); Savitzky–Golay is our own code on faer |
| Time series | **augurs** (ets, mstl, changepoint, outlier, seasons, dtw, prophet) | 0.10.3 | MIT/Apache-2.0 | 2026-10-27 | 24k | **Use**: Grafana-org repo, actively released |
| Time series | changepoint | 0.15.0 | MIT | 2025-10-20 | 65k | Alternative (BOCPD) |
| Units | **numbat** (runtime unit-aware expression language) | 1.24.0 | MIT/Apache-2.0 | 2026-08-23 | 6k | **Use** for runtime units in formulas; `uom` 0.38 is compile-time only (internal use) |
| XML (XTbML mortality tables) | roxmltree | 0.21.2 | MIT/Apache-2.0 | 2026-10-24 | 44.8M | **Use** to parse SOA XTbML tables |
| Actuarial | rslife | 0.2.13 | MIT (crates.io) | 2026-05-23 | **27** | Reference only: one maintainer, pulls in polars 0.53, negligible adoption |
| Actuarial | chainladder / lifetables / actuarial / lifelines (crates) | n/a | | | | **Do not exist on crates.io** (404) |
| Hypothesis tests | hypors 0.4 | | "non-standard" licence | | 1k | **Avoid** (licence unclear) |
| Constrained optimisation | cobyla 1.0 | | "non-standard" licence | | 35k | **Avoid until the licence is clarified** |

**Reference implementations** (algorithms and test vectors only; we do not vendor them):

| Package | Version | Licence | What we take |
|---|---|---|---|
| Python `chainladder` | 0.10.1 | **MPL-2.0** (file-level copyleft) | Algorithms (Mack, BF, Benktander, Cape Cod, ODP bootstrap) and its bundled public sample triangles (RAA, GenIns, from Mack 1993 / Taylor–Ashe) as test vectors |
| R `ChainLadder` | CRAN | GPL | Cross-check numbers only ([vignette](https://cran.rstudio.com/web/packages/ChainLadder/vignettes/ChainLadder.html)) |
| Python `lifelines` | 0.30.3 | MIT | Kaplan–Meier, Nelson–Aalen and Cox algorithms plus test datasets |
| Python `pyliferisk` | 1.13.0 | **GPL-3.0-or-later**; last release 2017 | **Numbers only**, no code (check results for life-contingency functions) |
| R `lifecontingencies` | CRAN | GPL | Cross-check numbers only |
| SOA mortality tables (XTbML) | <https://mort.soa.org> | Free use | Source tables (e.g. 2012 IAM, SULT, ELT15); IFoA AM92 / PMA92 |
| SciPy 1.18.1 / statsmodels 0.15.0 | | BSD | Golden values for distributions, tests, regression and ETS |

## 4. What DuckDB already does (use SQL, write nothing)

DuckDB 2.0 aggregates, from the [docs](https://duckdb.org/docs/2.0/sql/functions/aggregates.html) (function list extracted 2026-11-21):

- **Descriptive:** `count`, `countif`, `sum`, `fsum`, `avg`, `favg`, `weighted_avg`, `geometric_mean`, `min/max(arg,n)`, `arg_min/arg_max`, `product`, `mode`, `median`, `quantile_cont`, `quantile_disc`, `approx_quantile`, `reservoir_quantile`, `mad`, `var_pop/var_samp`, `stddev_pop/stddev_samp`, `sem`, `skewness`, `kurtosis`, `kurtosis_pop`, `entropy`, `approx_count_distinct`, `approx_top_k`, `histogram`, `histogram_exact`, `histogram_values()` (table macro), and `lttb()` (new in 2.0)
- **Bivariate / simple OLS:** `corr`, `covar_pop`, `covar_samp`, `regr_slope`, `regr_intercept`, `regr_r2`, `regr_count`, `regr_avgx/avgy`, `regr_sxx/syy/sxy`
- **Shape operations:** `PIVOT` / `UNPIVOT`, `GROUPING SETS` / `ROLLUP` / `CUBE`, `FILTER (WHERE …)` (SUMIFS-style)
- **Windows / time series:** `lag`, `lead`, `first_value`, `rank`, `percent_rank`, `cume_dist`, `ntile`, framed moving aggregates (`ROWS/RANGE BETWEEN`), `time_bucket`, `date_trunc`, `ASOF JOIN`, `generate_series`
- **Measured** (`bench/f_duckdb_udf.py`, DuckDB 2.0.1, 10M rows, 3 groups, contended M3): avg + stddev + skewness + kurtosis + median + p95 + corr + regr_slope **in one pass: 2.46 s (4.1 Mrows/s)**. The exact quantiles dominate; use `approx_quantile` for interactive work.
- **Do not use DuckDB for Monte Carlo sampling.** `random()` / `setseed()` give no reproducible per-thread streams in parallel plans, and there are no distribution samplers. Simulation runs in Rust; summarising the simulation output is SQL.

## 5. Scoring (per domain; weighted, normalised, Pareto, ±30%)

Criteria: coverage of the MVP list 30, performance evidence 20, pure Rust 15, adoption (log10 of 90-day downloads, measured) 15, staleness (days since release, measured) 10, licence 10. From `bench/g_score.py`:

| Domain | Winner (score) | Runner-up | Pareto frontier | ±30% result |
|---|---|---|---|---|
| Dense LA | **faer 0.24 (90.2)** | nalgebra (48.1); ndarray-linalg (23.3, needs LAPACK) | {faer} | 12/12 |
| Stats / distributions | **statrs 0.19 (97.5)** | smartcore (65.0), linfa (54.9) | {statrs} | 12/12 |
| ODE | **diffsol 0.20 (77.3)** | differential-equations (47.9), ode_solvers (40.0) | {diffsol, ode_solvers} | 12/12 |
| Optimisation / fitting | **argmin 0.11 (84.9)** | peroxide (57.5), levenberg-marquardt (51.1) | {argmin, levenberg-marquardt} | 12/12 |
| PRNG | **rand_xoshiro Xoshiro256++ (85.0)** | Pcg64Mcg (53.8), ChaCha12 StdRng (40.0) | {xoshiro} | 12/12 |
| Time series | **DuckDB SQL windows (76.0)** for basics, **augurs (48.4)** for models | hand-rolled (38.6) | {DuckDB} | 12/12 |

**Performance evidence for faer.** At n=1024 on an i5-11400, faer's parallel matmul ran in 8.2 ms against OpenBLAS 9.6 ms, Eigen 8.3 ms and nalgebra 38.9 ms. Its thin SVD on 4096×32 took 1.2 ms against 3.1 ms for Eigen and about 5 ms for nalgebra/ndarray ([faer-core 0.9 benches](https://docs.rs/crate/faer-core/0.9.0)). nalgebra wins on tiny matrices ([numeris perf notes](https://docs.rs/crate/numeris/0.5.6/source/docs/performance.md)).

**Performance evidence for diffsol.** BDF performance is similar to SUNDIALS CVODE/IDA. It is 1.2–1.9× slower on Robertson and catches up on large sparse heat2d ([diffsol benchmarks](https://martinjrobins.github.io/diffsol/benchmarks/sundials.html)).

Where two crates sit on the frontier (diffsol/ode_solvers, argmin/levenberg-marquardt), **both are used for different jobs**. ode_solvers is a tiny non-stiff fallback for wasm builds (diffsol's JIT needs Cranelift or LLVM). levenberg-marquardt is the specialised least-squares solver; argmin covers general optimisation.

## 6. MVP function lists

Function names are as users see them (formula / CLI). "Backed by" is the implementation.

### 6.1 Descriptive, pivot and statistics (20)

| # | Function | Backed by |
|---:|---|---|
| 1 | `DESCRIBE(table)`: count, nulls, min, max, mean, sd, quartiles, distinct | DuckDB `SUMMARIZE` |
| 2 | `PIVOT` / `UNPIVOT` / subtotals (`ROLLUP`, `CUBE`) | DuckDB |
| 3 | `SUMIFS` / `COUNTIFS` / `AVERAGEIFS` / `MAXIFS` (conditional aggregates) | DuckDB `FILTER (WHERE …)` |
| 4 | `MEDIAN`, `PERCENTILE.INC/EXC`, `QUARTILE`, approximate quantiles | DuckDB `quantile_cont/disc`, `approx_quantile` |
| 5 | `VAR.S/P`, `STDEV.S/P`, `SKEW`, `KURT`, `MODE`, `MAD`, `SEM`, `GEOMEAN`, weighted mean | DuckDB |
| 6 | `CORREL`, `COVARIANCE.S/P`, correlation matrix | DuckDB `corr` (matrix generated as SQL) |
| 7 | `SLOPE`, `INTERCEPT`, `RSQ`, `FORECAST.LINEAR` (simple OLS) | DuckDB `regr_*` |
| 8 | `LINEST` / `regress(y ~ x1 + x2 + …)`: coefficients, SE, t, p, R², adj-R², F | **faer** QR + **statrs** StudentsT/FisherSnedecor |
| 9 | `logit(y ~ …)` logistic regression | **linfa-logistic** |
| 10 | `T.TEST` (one-sample, paired, Welch two-sample) | DuckDB moments + **statrs** StudentsT |
| 11 | `Z.TEST`, proportion test | DuckDB + statrs Normal |
| 12 | `CHISQ.TEST` (independence, goodness of fit) | DuckDB counts + statrs ChiSquared |
| 13 | One-way ANOVA (F test) | DuckDB group moments + statrs FisherSnedecor |
| 14 | Mann–Whitney U, Kolmogorov–Smirnov, Shapiro–Wilk | own code (~400 LOC) + statrs; golden values from SciPy |
| 15 | `NORM.DIST/INV`, `T.DIST/INV`, `BINOM.DIST`, `POISSON.DIST`, `GAMMA.DIST`, `BETA.DIST`, … (Excel distribution family) | **statrs**, registered as DuckDB scalar UDFs |
| 16 | `HISTOGRAM` / binning (equi-width, nice, quantile) | DuckDB `histogram_values`, `histogram` |
| 17 | `RANK`, `PERCENTRANK`, `NTILE`, running totals, moving average | DuckDB windows |
| 18 | Resample (`time_bucket`), lag/lead, rolling stats, ASOF join | DuckDB |
| 19 | ETS / Holt-Winters forecast, MSTL decomposition, changepoints, outliers | **augurs** |
| 20 | k-means, PCA | **linfa-clustering**; PCA via **faer** SVD |

### 6.2 Monte Carlo (15)

Design: a model is a DAG of named random inputs and formula outputs (the same expression IR as formulas). Simulation runs in blocks of 65,536 paths. Block *b* uses `Xoshiro256PlusPlus` seeded from `SplitMix64(master_seed ⊕ b)`, or derived by `jump()`. **Results are therefore bit-identical whatever the thread count** (rayon over blocks). Output streams to Arrow and then to DuckDB for summaries.

| # | Function | Backed by |
|---:|---|---|
| 1 | `mc.run(model, n, seed, threads)`: seeded, parallel, streaming to Arrow | **rayon** + **rand_xoshiro** |
| 2 | Continuous samplers: Normal, LogNormal, Uniform, Triangular, PERT, Beta, Gamma, Exponential, Weibull, Pareto, Gumbel, Student-t, Chi² | **rand_distr** |
| 3 | Discrete samplers: Bernoulli, Binomial, Poisson, NegBinomial, Geometric, Hypergeometric | rand_distr |
| 4 | Empirical / weighted discrete (alias method), resample from a column | rand `WeightedIndex` / rand_distr `WeightedAliasIndex` |
| 5 | Correlated inputs (Cholesky of a correlation matrix; nearest-PD repair) | **faer** |
| 6 | Gaussian and Student-t copulas | faer + statrs cdf/inverse cdf |
| 7 | Latin hypercube sampling | own (~50 LOC) on rand |
| 8 | Sobol quasi-Monte Carlo (optional) | sobol_burley |
| 9 | Antithetic variates / control variates | own |
| 10 | Stochastic paths: GBM, arithmetic Brownian motion, Ornstein–Uhlenbeck, compound Poisson | own on rand_distr |
| 11 | Bootstrap CI for any statistic (percentile, BCa) | rand + rayon |
| 12 | Summary: mean, SE, CI, quantiles, **VaR / TVaR (CTE)**, exceedance probability | DuckDB over the result table |
| 13 | Convergence diagnostics (running mean, SE vs n) | DuckDB windows |
| 14 | Scenario table and tornado / one-at-a-time sensitivity | own (core) |
| 15 | Distribution fitting (MLE) + goodness of fit (KS, AD, AIC) | statrs + **argmin** (Nelder-Mead / L-BFGS) |

### 6.3 Actuarial (18). Own module `analysis::actuarial`; no maintained crate exists.

| # | Function | Backed by / test vectors |
|---:|---|---|
| 1 | `life_table.load(...)`: SOA XTbML by table id, CSV, built-ins (AM92, PMA92/PFA92, ELT15, SULT); select and ultimate | own + **roxmltree**; tables from mort.soa.org / IFoA; cross-check with rslife |
| 2 | `lx, dx, qx, px, tpx, tqx, t\|uqx`, curtate and complete expectation `ex`, `e°x` | own (vectorised over Arrow) |
| 3 | Fractional ages: UDD, constant force, Balducci | own |
| 4 | Commutation columns `Dx, Nx, Sx, Cx, Mx, Rx` at interest i | own; golden values from AM92 published tables, cross-checked with pyliferisk/lifecontingencies numbers |
| 5 | Annuities: `äx, ax, äx:n, ax:n, n\|äx`, increasing, m-thly (UDD and Woolhouse) | own |
| 6 | Assurances: `Ax, A¹x:n, Ax:n` (endowment), `nEx`, `(IA)x`, continuous approximations | own |
| 7 | Net premiums and prospective reserves (`tV`), Thiele recursion option | own (Thiele through **diffsol** for continuous models) |
| 8 | Joint life / last survivor `axy`, `ax̄y` | own |
| 9 | Interest: `v^n`, NPV, IRR, annuity-certain, yield-curve discounting (spot/forward) | own; IRR through **argmin** Brent |
| 10 | Mortality laws: Gompertz, Makeham, Weibull; graduation fit to deaths/exposure (Poisson MLE) | own + **argmin** |
| 11 | `triangle(claims, origin, development, value, cumulative)`: build from transactional data | DuckDB `PIVOT` |
| 12 | Chain-ladder: age-to-age factors (volume-weighted, simple, regression), CDFs, ultimates, IBNR | own; RAA and GenIns test vectors (Mack 1993, via chainladder datasets) |
| 13 | Mack chain-ladder: process and parameter SE, total MSEP | own; match chainladder / R ChainLadder `MackChainLadder` on RAA and GenIns |
| 14 | Bornhuetter–Ferguson (a-priori loss ratio × exposure) | own; chainladder `BornhuetterFerguson` vectors |
| 15 | Benktander and Cape Cod | own; chainladder vectors |
| 16 | Tail factors: curve fit (exponential, inverse power, Sherman) | own + argmin / levenberg-marquardt |
| 17 | ODP bootstrap chain-ladder (residual resampling, process variance) | own + rand + rayon |
| 18 | Survival: Kaplan–Meier (Greenwood CI), Nelson–Aalen, actuarial life-table estimator | own; lifelines datasets and outputs (MIT) |

*Later via the Python kernel:* Cox PH and parametric AFT survival (lifelines), GLM reserving, stochastic mortality (Lee–Carter, CBD).

### 6.4 Scientific (16)

| # | Function | Backed by |
|---:|---|---|
| 1 | `polyfit(x, y, deg)` / linear least squares / weighted LS | **faer** QR |
| 2 | `curve_fit(f, x, y, p0, bounds)`: nonlinear least squares with covariance | **levenberg-marquardt** (fallback: argmin Gauss-Newton) |
| 3 | `interp1d` linear / nearest / natural cubic / PCHIP / Akima; `interp2d` bilinear | own (~300 LOC); **splines** for B-spline / Catmull-Rom |
| 4 | `integrate(f, a, b)`: adaptive Gauss–Kronrod; `trapz` / `simpson` on samples | **gauss-quad**; own for sample-based rules |
| 5 | `root(f, a, b)` (Brent), `fsolve` (Newton / trust region) | **argmin** |
| 6 | `minimize(f, x0, method=nelder-mead\|bfgs\|lbfgs\|pso\|sa)` | **argmin** (+ finitediff gradients) |
| 7 | `linprog` / `quadprog` (post-MVP) | clarabel (Apache-2.0) / highs (MIT) |
| 8 | `ode_solve(system, t_span, y0, method=auto\|bdf\|sdirk\|rk45)`, with events and sensitivities | **diffsol** (DiffSL text equations JIT through Cranelift); **ode_solvers** fallback |
| 9 | Linear algebra: `solve`, `inv`, `det`, `lstsq`, `eig`, `svd`, `chol`, `qr`, `pinv`, `MMULT` | **faer** |
| 10 | `fft`, `ifft`, `rfft`, `periodogram`, PSD (Welch) | **rustfft** / **realfft** |
| 11 | Filters: moving average, EMA (SQL windows), Butterworth low/high/band-pass, Savitzky–Golay | **biquad**; own SG on faer |
| 12 | Numerical differentiation / gradient / Jacobian | **finitediff** |
| 13 | `convert(value, "km/h", "m/s")`; unit-aware formulas | **numbat** |
| 14 | Special functions: gamma, lgamma, beta, erf, erfc, incomplete gamma/beta, Bessel (later) | **statrs** / **puruspe** |
| 15 | `cumtrapz`, `diff`, `cumsum`, `convolve`, `correlate` | DuckDB windows / own on rustfft |
| 16 | Peak finding, zero crossings | own |

## 7. Packaging and performance notes

- One crate `analysis` with feature-gated modules (`stats`, `mc`, `actuarial`, `sci`). Heavy optional dependencies are features: `diffsol-jit` (Cranelift), `augurs-prophet`.
- Every vectorised function is registered in DuckDB as a `VArrowScalar` or table function (ADR-0005), so formulas, SQL and the CLI share one implementation.
- **Conformance testing:**
  - Golden files generated once from SciPy/statsmodels (stats), chainladder/R ChainLadder (reserving), lifelines (survival) and published AM92/SOA values (life contingencies).
  - Stored as Parquet under `tests/golden/`, with tolerances of 1e-10 relative for closed forms and 1e-6 for iterative methods.
  - Property tests (proptest) for invariants, e.g. `äx = 1 + v·px·äx+1`, `Ax = 1 − d·äx`, and the Mack sum of variances.
- **Licence hygiene:** add `hypors`, `cobyla` (non-standard licences) and any GPL crate to the `cargo-deny` deny-list. Python reference packages under MPL/GPL (chainladder, pyliferisk) are **only used to generate numbers**, never vendored.

## Sources
- crates.io API (all versions, licences, dates, downloads above), queried 2026-11-21: <https://crates.io/api/v1/crates/>
- PyPI JSON (chainladder, lifelines, pyliferisk, scipy, statsmodels), 2026-11-21: <https://pypi.org/pypi/>
- DuckDB 2.0 aggregate functions: <https://duckdb.org/docs/2.0/sql/functions/aggregates.html>
- faer benchmarks: <https://docs.rs/crate/faer-core/0.9.0>; independent notes: <https://docs.rs/crate/numeris/0.5.6/source/docs/performance.md>; faer JOSS paper: <https://www.theoj.org/joss-papers/joss.06099/10.21105.joss.06099.pdf>
- diffsol: <https://docs.rs/crate/diffsol/latest>, benchmarks vs SUNDIALS: <https://martinjrobins.github.io/diffsol/benchmarks/sundials.html>
- argmin solvers: <https://docs.rs/crate/argmin/latest>
- augurs: <https://docs.rs/crate/augurs/latest>
- rslife: <https://docs.rs/crate/rslife/latest>
- R ChainLadder vignette (Mack, BF): <https://cran.rstudio.com/web/packages/ChainLadder/vignettes/ChainLadder.html>
- M4/LTTB references are in Track E.
