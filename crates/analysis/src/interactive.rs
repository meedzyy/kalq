//! Interactive analyses. Numerical operations and SQL planners have no runtime state.
use crate::{expression, finite, likelihood, require, scientific, stats, Error, Result};
use augurs_core::prelude::*;
use serde::Serialize;
use statrs::distribution::{ChiSquared, ContinuousCDF};
use std::collections::BTreeMap;

fn numerical(e: impl std::fmt::Display) -> Error {
    Error::Numerical(e.to_string())
}
#[derive(Debug, Serialize)]
pub struct ForecastPoint {
    pub yhat: f64,
    pub lo80: f64,
    pub hi80: f64,
    pub lo95: f64,
    pub hi95: f64,
}
/// AutoETS for nonseasonal data; MSTL + AutoETS for an explicit seasonal period.
/// Callers must supply equally spaced observations without missing buckets.
pub fn forecast(y: &[f64], horizon: usize, season: Option<usize>) -> Result<Vec<ForecastPoint>> {
    finite(y, 8)?;
    require((1..=10000).contains(&horizon), "horizon must be 1..10000")?;
    let (a, b) = if let Some(period) = season.filter(|p| *p > 1) {
        require(
            period <= y.len() / 2,
            "season requires at least two complete cycles",
        )?;
        let model = augurs_mstl::MSTLModel::new(
            vec![period],
            augurs_ets::trend::AutoETSTrendModel::from(augurs_ets::AutoETS::non_seasonal()),
        );
        let fit = model.fit(y).map_err(numerical)?;
        (
            fit.predict(horizon, 0.8).map_err(numerical)?,
            fit.predict(horizon, 0.95).map_err(numerical)?,
        )
    } else {
        let fit = augurs_ets::AutoETS::non_seasonal()
            .fit(y)
            .map_err(numerical)?;
        (
            fit.predict(horizon, 0.8).map_err(numerical)?,
            fit.predict(horizon, 0.95).map_err(numerical)?,
        )
    };
    let ai = a
        .intervals
        .ok_or_else(|| numerical("missing 80% intervals"))?;
    let bi = b
        .intervals
        .ok_or_else(|| numerical("missing 95% intervals"))?;
    let mut out = Vec::with_capacity(horizon);
    for i in 0..horizon {
        finite(
            &[
                a.point[i],
                ai.lower[i],
                ai.upper[i],
                bi.lower[i],
                bi.upper[i],
            ],
            5,
        )?;
        out.push(ForecastPoint {
            yhat: a.point[i],
            lo80: ai.lower[i],
            hi80: ai.upper[i],
            lo95: bi.lower[i],
            hi95: bi.upper[i],
        });
    }
    Ok(out)
}
#[derive(Debug, Serialize)]
pub struct Trend {
    pub equation: String,
    pub coefficients: Vec<f64>,
    pub r2: f64,
    pub p_values: Vec<Option<f64>>,
    pub residual_se: f64,
    pub inference_scale: String,
    pub points: Vec<[f64; 2]>,
}
pub fn trend(x: &[f64], y: &[f64], kind: &str) -> Result<Trend> {
    finite(x, 3)?;
    finite(y, 3)?;
    require(x.len() == y.len(), "x/y length mismatch")?;
    require(
        matches!(kind, "linear" | "log" | "exp" | "poly2" | "power"),
        "unknown trend kind",
    )?;
    if matches!(kind, "log" | "power") {
        require(x.iter().all(|v| *v > 0.), "positive x required")?;
    }
    if matches!(kind, "exp" | "power") {
        require(y.iter().all(|v| *v > 0.), "positive y required")?;
    }
    let tx: Vec<_> = x
        .iter()
        .map(|v| {
            if matches!(kind, "log" | "power") {
                v.ln()
            } else {
                *v
            }
        })
        .collect();
    let ty: Vec<_> = y
        .iter()
        .map(|v| {
            if matches!(kind, "exp" | "power") {
                v.ln()
            } else {
                *v
            }
        })
        .collect();
    let mut columns = vec![tx];
    if kind == "poly2" {
        columns.push(x.iter().map(|v| v * v).collect());
    }
    let fit = stats::ols(&ty, &columns, true)?;
    let c = fit.coefs.clone();
    let predict = |v: f64| match kind {
        "log" => c[0] + c[1] * v.ln(),
        "exp" => (c[0] + c[1] * v).exp(),
        "power" => (c[0] + c[1] * v.ln()).exp(),
        "poly2" => c[0] + c[1] * v + c[2] * v * v,
        _ => c[0] + c[1] * v,
    };
    let rss = x
        .iter()
        .zip(y)
        .map(|(x, y)| (y - predict(*x)).powi(2))
        .sum::<f64>();
    let tss = stats::moments(y).1;
    require(tss > 0., "constant response")?;
    let min = x.iter().copied().fold(f64::INFINITY, f64::min);
    let max = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let points = (0..=100)
        .map(|i| {
            let x = min + (max - min) * i as f64 / 100.;
            [x, predict(x)]
        })
        .collect();
    let equation = match kind {
        "log" => format!("y = {} + {} ln(x)", c[0], c[1]),
        "exp" => format!("y = exp({} + {} x)", c[0], c[1]),
        "power" => format!("y = exp({}) x^{}", c[0], c[1]),
        "poly2" => format!("y = {} + {} x + {} x²", c[0], c[1], c[2]),
        _ => format!("y = {} + {} x", c[0], c[1]),
    };
    Ok(Trend {
        equation,
        coefficients: c,
        r2: 1. - rss / tss,
        p_values: fit.p,
        residual_se: (rss / fit.residual_df as f64).sqrt(),
        inference_scale: if matches!(kind, "exp" | "power") {
            "log(y)"
        } else {
            "y"
        }
        .into(),
        points,
    })
}
#[derive(Debug, Serialize)]
pub struct DistributionFit {
    pub distribution: String,
    pub aic: f64,
    pub parameters: Vec<f64>,
}
#[derive(Debug, Serialize)]
pub struct Profile {
    pub description: stats::Description,
    pub histogram: stats::Histogram,
    pub normality_test: String,
    pub normality_statistic: f64,
    pub normality_p: f64,
    pub iqr_outliers: usize,
    pub robust_z_outliers: usize,
    pub outlier_sample: Vec<f64>,
    pub fits: Vec<DistributionFit>,
}
pub fn profile(y: &[f64]) -> Result<Profile> {
    finite(y, 4)?;
    let description = stats::describe(y)?;
    require(description.std > 0., "profile requires nonconstant values")?;
    let n = y.len() as f64;
    let mean = description.mean;
    let m2 = y.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let skew = y.iter().map(|v| (v - mean).powi(3)).sum::<f64>() / n / m2.powf(1.5);
    let kurt = y.iter().map(|v| (v - mean).powi(4)).sum::<f64>() / n / m2.powi(2) - 3.;
    let jb = n / 6. * (skew * skew + kurt * kurt / 4.);
    let iqr = anomaly_scores(y, "iqr", None)?;
    let rz = anomaly_scores(y, "robust_z", None)?;
    let mut fits = Vec::new();
    for kind in ["normal", "lognormal", "exponential", "gamma", "weibull"] {
        if let Ok(f) = likelihood::fit_distribution(y, kind) {
            fits.push(DistributionFit {
                distribution: kind.into(),
                aic: f.aic,
                parameters: f.params,
            });
        }
    }
    fits.sort_by(|a, b| a.aic.total_cmp(&b.aic));
    Ok(Profile {
        description,
        histogram: stats::histogram(y)?,
        normality_test: "Jarque-Bera (asymptotic)".into(),
        normality_statistic: jb,
        normality_p: ChiSquared::new(2.).map_err(numerical)?.sf(jb),
        iqr_outliers: iqr.iter().filter(|p| p.flagged).count(),
        robust_z_outliers: rz.iter().filter(|p| p.flagged).count(),
        outlier_sample: y
            .iter()
            .zip(&iqr)
            .zip(&rz)
            .filter(|((_, a), b)| a.flagged || b.flagged)
            .take(20)
            .map(|((v, _), _)| *v)
            .collect(),
        fits,
    })
}
#[derive(Debug, Serialize)]
pub struct Anomaly {
    pub score: f64,
    pub flagged: bool,
}
/// Zero dispersion: equal observations score zero; any deviation has score f64::MAX.
pub fn anomaly_scores(y: &[f64], method: &str, season: Option<usize>) -> Result<Vec<Anomaly>> {
    finite(y, 4)?;
    let residuals;
    let values = if method == "stl_resid" {
        let p = season.ok_or_else(|| Error::Invalid("stl_resid requires season".into()))?;
        require(p >= 2 && p <= y.len() / 2, "invalid STL period")?;
        let fit = augurs_mstl::stlrs::Mstl::params()
            .fit(y, &[p])
            .map_err(numerical)?;
        residuals = fit.remainder().to_vec();
        &residuals[..]
    } else {
        y
    };
    require(
        matches!(method, "robust_z" | "iqr" | "stl_resid"),
        "unknown anomaly method",
    )?;
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let med = stats::sorted_quantile(&sorted, 0.5);
    let (center, scale, threshold) = if method == "iqr" {
        let q1 = stats::sorted_quantile(&sorted, 0.25);
        let q3 = stats::sorted_quantile(&sorted, 0.75);
        ((q1 + q3) / 2., q3 - q1, 2.)
    } else {
        let mut dev: Vec<_> = values.iter().map(|v| (v - med).abs()).collect();
        dev.sort_by(f64::total_cmp);
        (
            med,
            stats::sorted_quantile(&dev, 0.5) / 0.6744897501960817,
            3.5,
        )
    };
    Ok(values
        .iter()
        .map(|v| {
            let d = (v - center).abs();
            let score = if scale > 0. {
                d / scale
            } else if d == 0. {
                0.
            } else {
                f64::MAX
            };
            Anomaly {
                score,
                flagged: score > threshold,
            }
        })
        .collect())
}
pub fn goal_seek(
    formula: &str,
    variable: &str,
    target: f64,
    lower: f64,
    upper: f64,
) -> Result<scientific::Root> {
    finite(&[target], 1)?;
    let ast = expression::parse_model(formula, &[variable.into()])?;
    scientific::brent(|x| ast.eval(&[x]) - target, lower, upper, 1e-10)
}
fn qi(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
fn ql(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}
/// SQL-only decomposition: between-group sum of squares / total sum of squares.
/// Filtered dimensions are excluded from the next candidate splits.
pub fn decomposition_sql(
    table: &str,
    measure: &str,
    agg: &str,
    dims: &[String],
    filters: &BTreeMap<String, Option<String>>,
) -> Result<String> {
    decomposition_sql_from(&qi(table), measure, agg, dims, filters)
}

/// Like [`decomposition_sql`], but accepts a pre-quoted SQL relation (e.g. `"schema"."table"`).
pub fn decomposition_sql_from(
    relation_sql: &str,
    measure: &str,
    agg: &str,
    dims: &[String],
    filters: &BTreeMap<String, Option<String>>,
) -> Result<String> {
    require(
        matches!(agg, "sum" | "avg" | "count" | "min" | "max"),
        "unsupported aggregate",
    )?;
    require(
        !dims.is_empty() && dims.len() <= 32,
        "need 1..32 dimensions",
    )?;
    let predicate = filters
        .iter()
        .map(|(k, v)| match v {
            Some(v) => format!("CAST({} AS VARCHAR) = {}", qi(k), ql(v)),
            None => format!("{} IS NULL", qi(k)),
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    let predicate = if predicate.is_empty() {
        "TRUE".into()
    } else {
        predicate
    };
    let splits:Vec<_>=dims.iter().filter(|d|!filters.contains_key(*d)).map(|d|format!("SELECT {} dimension,CAST({} AS VARCHAR) member,{}(v) contribution,count(*) n,avg(v) mean FROM base GROUP BY {}",ql(d),qi(d),agg,qi(d))).collect();
    require(!splits.is_empty(), "all dimensions already filtered")?;
    Ok(format!("WITH base AS MATERIALIZED (SELECT *,TRY_CAST({} AS DOUBLE) v FROM {} WHERE {} AND isfinite(TRY_CAST({} AS DOUBLE))), total AS (SELECT {}(v) total,avg(v) mean,var_pop(v)*count(*) ss FROM base), splits AS ({}), scored AS (SELECT s.*,t.total,contribution/nullif(t.total,0) share,sum(n*pow(s.mean-t.mean,2)) OVER (PARTITION BY dimension)/nullif(t.ss,0) variance_explained FROM splits s CROSS JOIN total t) SELECT dimension,member,contribution,share,variance_explained,first_value(dimension) OVER (ORDER BY variance_explained DESC NULLS LAST,dimension) next_best_split FROM scored ORDER BY variance_explained DESC NULLS LAST,dimension,contribution DESC,member",qi(measure),relation_sql,predicate,qi(measure),agg,splits.join(" UNION ALL ")))
}
/// Compile only the existing safe arithmetic AST; never interpolate arbitrary SQL.
pub fn formula_sql(formula: &str, names: &[String]) -> Result<String> {
    fn emit(a: &expression::Ast, n: &[String]) -> Result<String> {
        Ok(match a {
            expression::Ast::Num(v) => {
                finite(&[*v], 1)?;
                format!("{v:e}")
            }
            expression::Ast::Var(i) => qi(&n[*i]),
            expression::Ast::Neg(a) => format!("(-{})", emit(a, n)?),
            expression::Ast::Bin(op, a, b) => {
                let (a, b) = (emit(a, n)?, emit(b, n)?);
                if *op == '^' {
                    format!("pow({a},{b})")
                } else {
                    format!("({a}{op}{b})")
                }
            }
            expression::Ast::Call(f, args) => {
                let f = match f.as_str() {
                    "min" => "least",
                    "max" => "greatest",
                    "log" => "ln",
                    f => f,
                };
                format!(
                    "{}({})",
                    f,
                    args.iter()
                        .map(|a| emit(a, n))
                        .collect::<Result<Vec<_>>>()?
                        .join(",")
                )
            }
        })
    }
    emit(&expression::parse_model(formula, names)?, names)
}
