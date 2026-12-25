# Numerical analysis

Kalq's analysis commands run in pure Rust over numeric table columns. Use `--json`
for the existing `{ok,data}` envelope. Missing or nonnumeric cells are dropped
jointly across the selected columns; infinite values are errors. Filter, group,
pivot, winsorise or encode categorical predictors with SQL before analysis.
The shared `kalq_cli::ops::AnalyzeSpec` is also accepted by MCP `kalq_analyze`.
Existing analysis result fields retain their meanings.

```sh
kalq analyze pca --table observations --cols a,b,c --k 2 --scores-table components
kalq analyze svd --table observations --cols a,b,c
kalq analyze actuarial leecarter --table mortality --age age --year year --deaths deaths --exposure exposure --horizon 5
kalq analyze fit-dist --table observations --column a --distribution gamma
kalq analyze omori --table events --column days --from 1 --to 365
kalq analyze bvalue --table events --column magnitude --mc 4.7 --bin-width 0.1
kalq analyze stats regress observations --y response --x a,b --se hc3
kalq analyze stats regress observations --y response --x a,b --huber
kalq analyze bootstrap --table observations --column a --statistic median --method bca --n 10000 --seed 42
kalq analyze permutation --table observations --x a --y b --statistic correlation --n 10000 --seed 42
kalq analyze integrate --expr '1/ln(x)' --from 2 --to 1e6
```

## Matrix methods and mortality

SVD returns thin `u`, `singular_values`, and `vt` for the uncentred matrix. PCA
centres each column without scaling. It returns `means`, component-by-variable
`loadings`, sample `explained_variance` (divisor n−1), `explained_variance_ratio`
and observation-by-component `scores`. Largest absolute loadings are positive to
fix SVD sign ambiguity. `--scores-table` writes PC1, PC2, … to a new Parquet-backed
project table; existing tables are protected. Score row order follows the numeric
input rows, so include an explicit ordering when preparing data for alignment.

Lee–Carter requires a complete rectangular panel with unique age/year cells,
consecutive years, at least three years, and positive deaths/exposures. Handle
zero deaths explicitly before fitting (the mortality showcase uses a 0.5 floor).
It fits log(deaths/exposure), normalises sum(bx)=1 and sum(kt)=0, and optionally
re-estimates training kt to match yearly total deaths with `--refit`. Forecasts
use a random walk with drift, with innovation SD estimated from differences
using n−2 degrees of freedom. The 95% normal interval includes drift estimation
uncertainty: sigma²(h+h²/(n−1)). Rates use fitted ax+bx*kt; a Lee–Miller observed
jump-off, life-table propagation, and country aggregation are separate operations.

## Likelihood and regression

`fit-dist` supports normal, exponential, gamma, Weibull and lognormal. Positive
families fix location at zero. Parameter order is normal/lognormal `(mu,sigma)`,
exponential `(scale)`, gamma/Weibull `(shape,scale)`. Lognormal mu is on the log
scale. Results include `params`, observed numeric-Hessian `standard_errors`,
`log_likelihood`, `aic`, `bic` and `iterations`. Optimisation uses argmin
Nelder–Mead, with positive parameters in log coordinates and SEs transformed back.
The library also exposes generic `mle` and `mle_lbfgs` functions; closures return
negative log likelihoods and unconstrained parameters. Nonconvergence or undefined
Hessian errors are reported explicitly.

Omori fits the Poisson-process intensity K/(t+c)^p on the supplied observation
window, including its integrated intensity. Events must lie inside the window.
K is profiled analytically; c is bounded to [0.0001,10] days and p to [0.2,3].
Parameter order is `(K,c,p)`. The K SE is conditional Poisson uncertainty;
c and p use the joint profile Hessian. Boundary SEs need care. Aki b-value uses
log10(e)/(mean(magnitude)−Mc+bin_width/2) after filtering magnitude ≥ Mc.

OLS `--se ordinary|hc0|hc1|hc2|hc3` retains the coefficient/result JSON schema.
Classical inference uses Student t; HC estimators use normal tails, matching
statsmodels' default robust inference. Huber uses tuning constant 1.345, MAD
scale and H1 covariance with normal tails. Singular designs are rejected.

## Resampling and quadrature

Bootstrap statistics are `mean`, `median`, `ratio` (mean(x)/mean(y)) and `slope`
(y on x). Supply paired y with `--column2`. `--method percentile|bca` returns
`estimate`, `lower`, `upper`, `confidence`; BCa uses leave-one-out acceleration
and midrank bias correction for ties. Undefined resamples are redrawn, with a
bounded attempt count. Use enough observations for regression resampling.

Permutation statistics are two-sample `mean`/`median` differences and paired
`correlation`. Tests are two-sided with (extreme+1)/(replicates+1) p-values.
The two samples currently come from numeric columns of one table. Both commands
use a serial Xoshiro256++ seeded stream, reproducible across Rayon thread counts;
they do not reproduce NumPy PCG64's individual draws.

Integration uses an embedded Gauss 7 / Kronrod 15 rule, adaptive subdivision,
finite bounds, and a bounded evaluation budget. `--tolerance` defaults to 1e−9;
the total error estimate must satisfy tolerance*(1+abs(value)). The shared
Monte Carlo expression parser supports `+ - * / ^`, `min max abs`, `ln log`
(natural log), `exp sqrt sin cos`, and `pow(x,y)`. Limits are 2000 characters
and 64 parser nesting levels. Non-finite integrands fail; this is not a
principal-value or improper-integral solver. Integration is CLI/MCP only.

MCP examples use kinds `pca`, `svd`, `leecarter`, `fit_dist`, `omori`, `bvalue`,
`bootstrap`, `permutation`, `integrate`, or existing `regress`. Field names mirror
flags, except CLI `--x a,b` becomes an array for regression. Defaults for bootstrap
and permutation should be supplied explicitly (`n`, `seed`, `statistic`, plus
`method` and `confidence` for bootstrap). For PCA persistence pass `scores_table`
as a sibling of `spec`; this requires write access.

The economics showcase also uses `permutation --statistic slope --group group`:
the group column must contain 0/1, and only the group labels are shuffled while
x/y pairs stay together. The result statistic is slope(group=1)−slope(group=0).
`kalq analyze empirical-product --table observations --x shock --y response
--n 2000 --draws 20000 --seed 42` bootstraps paired regression slopes, then
independently samples those slopes and empirical shocks and reports their product's
mean, median and 95% percentile range. Its MCP kind is `empirical_product`.

Showcase composition is explicit in the replay preparation scripts. The mortality
reference compresses missing training years into observation periods; replay
encodes those periods before fitting. Observed 2019 jump-off rates, out-of-sample
deaths matching, life tables and the binomial sign test are vectorised DuckDB SQL.
The prediction-interval check propagates analytic normal kt endpoints, compared
with the reference's Monte Carlo coverage metric. Country bootstrap inputs sum
both sexes within country before resampling. No golden values enter preparation.
Stochastic replay tolerances account for Xoshiro versus NumPy PCG64 sampling;
deterministic fitted values retain tight numerical/rounding tolerances.
