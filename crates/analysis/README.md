# kalq-analysis

Pure-Rust analysis on borrowed numeric slices. No DuckDB, BLAS, native numerical
runtime, I/O, or global RNG state. Public calculations return `Result<T, Error>`;
all result types and errors derive `serde::Serialize`. Inputs must be finite.

```rust
use kalq_analysis::{montecarlo::{simulate, Distribution}, stats};
let description = stats::describe(&[1., 2., 3., 4.])?;
let model = [Distribution::Normal { mean: 100., std: 15. }];
let simulation = simulate(&model, 10_000, 42, |draws| draws[0] * 0.8)?;
let json = serde_json::to_string(&description)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

## API and conventions

- `stats` (12 functions): describe, type-7 quantile, Pearson and tie-aware
  Spearman correlation, multiple OLS, one-sample/Welch/paired t-tests,
  chi-square independence, one-way ANOVA, Freedman–Diaconis histogram,
  seeded percentile bootstrap for a supplied statistic.
  SD uses n−1. Skew and excess kurtosis are bias-corrected, matching Excel
  SKEW/KURT; undefined shape measures are `None`. Describe needs two samples.
  Hypothesis tests are two-sided, with no continuity correction. OLS accepts
  predictor columns, optionally prepends an intercept, uses faer QR, and rejects
  deficient rank. Undefined t/p at zero coefficient SE are `None`. R² is
  uncentred when no intercept is requested; constant centred responses error.
- `montecarlo` (5 functions, 13 distribution variants): closure-based simulation,
  summary with loss VaR/TVaR, Latin hypercube, Gaussian copula, GBM paths.
  Gamma uses shape/scale; exponential uses rate; lognormal uses underlying
  normal mu/sigma; PERT uses explicit lambda (4 is the usual choice).
  Fixed 65,536-observation blocks use Xoshiro256++ seeded by a SplitMix64
  avalanche of seed XOR block index. Rayon scheduling/thread count does not
  change draws. The closure must be pure. Reproducibility is within the same
  dependency versions/platform; dependency upgrades may change samplers.
  VaR uses type 7. TVaR integrates empirical quantiles over the upper tail,
  including fractional mass at the boundary; levels must be in [0,1).
  Copula correlations apply to latent normals, require positive definiteness,
  and are not silently repaired. Output rows are observations/paths.
- `actuarial` (14 functions): qx/deaths-exposure life tables, commutations,
  due/immediate annuities, whole/term insurance, discount/NPV/bracketed IRR,
  chain-ladder, Mack, Bornhuetter–Ferguson, Cape Cod, Kaplan–Meier.
  Life ages are consecutive annual ages. Deaths/exposure means initial annual
  exposure (qx), not central exposure (mx). Tables must end with qx=1.
  Lx assumes uniform deaths over the year; ex is complete life expectancy.
  Insurance pays at year-end. `None` term means whole life. NPV starts at t=0.
  Triangles are ragged square cumulative arrays, oldest origin first, positive
  cumulative observations, with negative increments permitted. Development is
  volume-weighted; there is no extra tail factor. Mack uses alpha=1, Mack's
  final sigma extrapolation, and aggregate inter-origin covariance; n>=4.
  BF accepts prior ultimate losses. Cape Cod accepts positive earned premiums.
  Survival handles right censoring and ties; errors use Greenwood's formula.
- `scientific` (14 functions): linear/polynomial/exponential/power/logistic and
  custom nonlinear fitting; linear/natural cubic interpolation; adaptive
  Simpson integration; argmin Brent roots; adaptive Dormand–Prince 5(4) ODEs;
  one-sided FFT power; valid-window moving averages; exponential smoothing.
  Polynomial coefficients have ascending powers. Exponential is a*exp(b*x),
  power is a*x^b, logistic is L/(1+exp(-k*(x-midpoint))). Exponential/power
  initialisation requires positive y (and power positive x); optimisation
  minimises residuals on the original scale. Custom fitting uses a damped,
  central-difference Levenberg–Marquardt solve via augmented faer QR, with a
  caller-supplied initial guess and convergence limits. Interpolation rejects
  extrapolation. FFT power sums to mean squared signal, includes DC, and does
  not detrend/window. Smoothing starts at the first observation.

## Validation and scope

Integration tests cover reference numbers, rejection paths and deterministic
property checks. RAA triangle and known per-origin ultimates/Mack SEs plus total
Mack SE are hard-coded from the [ChainLadder vignette](https://mages.github.io/ChainLadder/articles/ChainLadder.html),
`MackChainLadder(RAA, est.sigma="Mack")`, with 0.1% tolerance. Reference code is
not copied. ODEs are checked against exponential growth/decay and a harmonic
oscillator, including backward time and rejected steps. RNG reproducibility is
checked across Rayon pools and multiple blocks.

Monte Carlo accepts model closures; the shared safe `expression` parser is also
available for arithmetic models and adaptive Gauss–Kronrod quadrature. ODEs are
non-stiff only, returning the accepted mesh without events or dense output.
Least-squares fitting has no bounds or global optimum guarantee; Omori MLE
uses explicit c/p bounds. Life tables are closed,
annual, ultimate tables; survival does not implement left truncation. Numerical
methods reject invalid inputs/nonconvergence, but callers should scale extreme
magnitudes and poorly conditioned designs.

Dependencies: statrs 0.19 (MIT), faer 0.24 (MIT), argmin 0.11 (MIT OR Apache-2.0),
rand 0.10, rand_distr 0.6, rand_xoshiro 0.8, rayon 1.12, rustfft 6.4
(all MIT OR Apache-2.0). Existing serde/serde_json/thiserror are retained.
faer supplies QR/Cholesky without system BLAS; default features are disabled.
The small in-crate LM and RK45 implementations avoid adding nalgebra or a
heavy diffsol/JIT dependency. The arithmetic parser is in-crate; there is no database dependency.

Additional modules: `linalg` (thin SVD, centred PCA, Lee–Carter), `likelihood`
(argmin Nelder–Mead/L-BFGS, numeric Hessian, distribution/Omori/Aki fits),
`inference` (paired percentile/BCa bootstrap, permutation and empirical products),
and `quadrature`. `stats` also exposes HC0–HC3 OLS and Huber H1 inference.
The existing argmin-math 0.5 dependency now enables its lightweight Vec backend.
See [Numerical analysis](../../docs/guide/analysis.md) for conventions and CLI/MCP use.

From the repository root:

```sh
CARGO_BUILD_JOBS=4 cargo fmt -p kalq-analysis
CARGO_BUILD_JOBS=4 cargo clippy -p kalq-analysis --all-targets -- -D warnings
CARGO_BUILD_JOBS=4 cargo test -p kalq-analysis
```
