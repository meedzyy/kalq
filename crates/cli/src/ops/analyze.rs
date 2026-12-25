//! Statistics, Monte Carlo, actuarial and curve fitting over table columns.
//! Columns are pulled through DuckDB (`CAST(col AS DOUBLE)`) and handed to `kalq_analysis`.

use super::Ctx;
use crate::error::{OpError, Result};
use kalq_analysis::{
    actuarial, inference, likelihood, linalg, montecarlo, quadrature, scientific, stats,
};
use kalq_engine::quote_ident;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorrMethod {
    #[default]
    Pearson,
    Spearman,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FitModel {
    #[default]
    Linear,
    Poly,
    Exp,
    Power,
    Logistic,
}

fn default_tolerance() -> f64 {
    1e-9
}
fn default_se() -> String {
    "ordinary".into()
}
fn default_radix() -> f64 {
    100_000.0
}
fn default_n() -> usize {
    100_000
}
fn default_seed() -> u64 {
    42
}
fn default_levels() -> Vec<f64> {
    vec![0.95, 0.99]
}

/// One distribution of a Monte Carlo model: `{name, dist, <params...>}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistSpec {
    #[serde(default)]
    pub name: Option<String>,
    pub dist: String,
    #[serde(flatten)]
    pub params: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McSpec {
    pub distributions: Vec<DistSpec>,
    /// Arithmetic over distribution names (`+ - * / ^`, `max min abs sqrt exp ln`). Default: sum.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_n")]
    pub n: usize,
    #[serde(default = "default_seed")]
    pub seed: u64,
    #[serde(default = "default_levels")]
    pub levels: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnalyzeSpec {
    Pca {
        table: String,
        cols: Vec<String>,
        #[serde(default)]
        k: Option<usize>,
    },
    Svd {
        table: String,
        cols: Vec<String>,
    },
    Leecarter {
        table: String,
        age: String,
        year: String,
        deaths: String,
        exposure: String,
        #[serde(default)]
        horizon: usize,
        #[serde(default)]
        refit: bool,
    },
    FitDist {
        table: String,
        column: String,
        distribution: String,
    },
    Omori {
        table: String,
        column: String,
        from: f64,
        to: f64,
    },
    Bvalue {
        table: String,
        column: String,
        mc: f64,
        #[serde(default)]
        bin_width: f64,
    },
    Bootstrap {
        table: String,
        column: String,
        #[serde(default)]
        column2: Option<String>,
        statistic: String,
        method: String,
        n: usize,
        confidence: f64,
        seed: u64,
    },
    Permutation {
        table: String,
        x: String,
        y: String,
        statistic: String,
        #[serde(default)]
        group: Option<String>,
        n: usize,
        seed: u64,
    },
    EmpiricalProduct {
        table: String,
        x: String,
        y: String,
        n: usize,
        draws: usize,
        seed: u64,
    },
    Integrate {
        expr: String,
        from: f64,
        to: f64,
        #[serde(default = "default_tolerance")]
        tolerance: f64,
    },
    Describe {
        table: String,
        column: String,
    },
    Corr {
        table: String,
        x: String,
        y: String,
        #[serde(default)]
        method: CorrMethod,
    },
    Regress {
        table: String,
        y: String,
        x: Vec<String>,
        #[serde(default)]
        no_intercept: bool,
        #[serde(default = "default_se")]
        se: String,
        #[serde(default)]
        huber: bool,
    },
    Ttest {
        table: String,
        column: String,
        #[serde(default)]
        mu: f64,
        #[serde(default)]
        column2: Option<String>,
        #[serde(default)]
        paired: bool,
    },
    Anova {
        table: String,
        value: String,
        group: String,
    },
    Montecarlo(McSpec),
    Lifetable {
        table: String,
        age: String,
        #[serde(default)]
        qx: Option<String>,
        #[serde(default)]
        deaths: Option<String>,
        #[serde(default)]
        exposure: Option<String>,
        #[serde(default = "default_radix")]
        radix: f64,
    },
    Chainladder {
        table: String,
        columns: Vec<String>,
    },
    Mack {
        table: String,
        columns: Vec<String>,
    },
    Bf {
        table: String,
        columns: Vec<String>,
        prior: String,
    },
    Capecod {
        table: String,
        columns: Vec<String>,
        premium: String,
    },
    Fit {
        table: String,
        x: String,
        y: String,
        #[serde(default)]
        model: FitModel,
        #[serde(default)]
        degree: Option<usize>,
    },
}

/// Columns-major numeric fetch; `drop_null` removes rows where any requested column is NULL.
fn fetch(ctx: &Ctx, table: &str, cols: &[&str], drop_null: bool) -> Result<Vec<Vec<Option<f64>>>> {
    let sel: Vec<String> = cols
        .iter()
        .map(|c| format!("TRY_CAST({} AS DOUBLE)", quote_ident(c)))
        .collect();
    let mut sql = format!(
        "SELECT {} FROM {}",
        sel.join(", "),
        ctx.table_ref(&ctx.display_table(table))
    );
    if drop_null {
        let w: Vec<String> = cols
            .iter()
            .map(|c| format!("TRY_CAST({} AS DOUBLE) IS NOT NULL", quote_ident(c)))
            .collect();
        sql.push_str(&format!(" WHERE {}", w.join(" AND ")));
    }
    let r = ctx.engine.query(&sql)?;
    let mut out = vec![Vec::with_capacity(r.rows.len()); cols.len()];
    for row in &r.rows {
        for (i, v) in row.iter().enumerate() {
            out[i].push(v.as_f64());
        }
    }
    Ok(out)
}

fn fetch_dense(ctx: &Ctx, table: &str, cols: &[&str]) -> Result<Vec<Vec<f64>>> {
    Ok(fetch(ctx, table, cols, true)?
        .into_iter()
        .map(|c| c.into_iter().map(|v| v.unwrap_or(f64::NAN)).collect())
        .collect())
}

/// Triangle from wide columns: one row per origin (oldest first), development columns left to
/// right; each row's observations end at its first NULL.
fn triangle(ctx: &Ctx, table: &str, columns: &[String]) -> Result<Vec<Vec<f64>>> {
    if columns.len() < 2 {
        return Err(OpError::usage("give at least two development columns"));
    }
    let refs: Vec<&str> = columns.iter().map(String::as_str).collect();
    let cols = fetch(ctx, table, &refs, false)?;
    let n = cols[0].len();
    let mut tri = vec![];
    for i in 0..n {
        let row: Vec<f64> = cols.iter().map_while(|c| c[i]).collect();
        if row.is_empty() {
            return Err(OpError::invalid(format!(
                "origin row {} has no observations",
                i + 1
            )));
        }
        tri.push(row);
    }
    Ok(tri)
}

fn ser<T: Serialize>(v: &T) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}

pub fn analyze(ctx: &Ctx, spec: &AnalyzeSpec) -> Result<Value> {
    match spec {
        AnalyzeSpec::Pca { table, cols, k } => {
            let refs: Vec<_> = cols.iter().map(String::as_str).collect();
            ser(&linalg::pca(&fetch_dense(ctx, table, &refs)?, *k)?)
        }
        AnalyzeSpec::Svd { table, cols } => {
            let refs: Vec<_> = cols.iter().map(String::as_str).collect();
            let c = fetch_dense(ctx, table, &refs)?;
            if c.is_empty() {
                return Err(OpError::usage("no columns"));
            }
            let rows: Vec<_> = (0..c[0].len())
                .map(|i| c.iter().map(|c| c[i]).collect())
                .collect();
            ser(&linalg::svd(&rows)?)
        }
        AnalyzeSpec::Leecarter {
            table,
            age,
            year,
            deaths,
            exposure,
            horizon,
            refit,
        } => {
            let c = fetch_dense(ctx, table, &[age, year, deaths, exposure])?;
            ser(&linalg::leecarter(
                &c[0], &c[1], &c[2], &c[3], *horizon, *refit,
            )?)
        }
        AnalyzeSpec::FitDist {
            table,
            column,
            distribution,
        } => {
            let c = fetch_dense(ctx, table, &[column])?;
            ser(&likelihood::fit_distribution(&c[0], distribution)?)
        }
        AnalyzeSpec::Omori {
            table,
            column,
            from,
            to,
        } => {
            let c = fetch_dense(ctx, table, &[column])?;
            ser(&likelihood::omori(&c[0], *from, *to)?)
        }
        AnalyzeSpec::Bvalue {
            table,
            column,
            mc,
            bin_width,
        } => {
            let c = fetch_dense(ctx, table, &[column])?;
            ser(&likelihood::b_value(&c[0], *mc, *bin_width)?)
        }
        AnalyzeSpec::Bootstrap {
            table,
            column,
            column2,
            statistic,
            method,
            n,
            confidence,
            seed,
        } => {
            let mut refs = vec![column.as_str()];
            if let Some(y) = column2 {
                refs.push(y);
            }
            let c = fetch_dense(ctx, table, &refs)?;
            ser(&inference::bootstrap(
                &c[0],
                c.get(1).map(Vec::as_slice),
                statistic,
                method,
                *n,
                *confidence,
                *seed,
            )?)
        }
        AnalyzeSpec::Permutation {
            table,
            x,
            y,
            group,
            statistic,
            n,
            seed,
        } => {
            let mut refs = vec![x.as_str(), y.as_str()];
            if let Some(g) = group {
                refs.push(g);
            }
            let c = fetch_dense(ctx, table, &refs)?;
            if let Some(g) = c.get(2) {
                if statistic != "slope" {
                    return Err(OpError::usage("--group requires --statistic slope"));
                }
                ser(&inference::permutation_slopes(&c[0], &c[1], g, *n, *seed)?)
            } else {
                ser(&inference::permutation(&c[0], &c[1], statistic, *n, *seed)?)
            }
        }
        AnalyzeSpec::EmpiricalProduct {
            table,
            x,
            y,
            n,
            draws,
            seed,
        } => {
            let c = fetch_dense(ctx, table, &[x, y])?;
            ser(&inference::empirical_product(
                &c[0], &c[1], *n, *draws, *seed,
            )?)
        }
        AnalyzeSpec::Integrate {
            expr,
            from,
            to,
            tolerance,
        } => ser(&quadrature::integrate(expr, *from, *to, *tolerance)?),
        AnalyzeSpec::Describe { table, column } => {
            let x = fetch_dense(ctx, table, &[column])?.remove(0);
            ser(&stats::describe(&x)?)
        }
        AnalyzeSpec::Corr {
            table,
            x,
            y,
            method,
        } => {
            let c = fetch_dense(ctx, table, &[x, y])?;
            let r = match method {
                CorrMethod::Pearson => stats::pearson(&c[0], &c[1])?,
                CorrMethod::Spearman => stats::spearman(&c[0], &c[1])?,
            };
            Ok(json!({"method": method, "n": c[0].len(), "r": r.value}))
        }
        AnalyzeSpec::Regress {
            table,
            y,
            x,
            no_intercept,
            se,
            huber,
        } => {
            let mut names: Vec<&str> = vec![y.as_str()];
            names.extend(x.iter().map(String::as_str));
            let mut cols = fetch_dense(ctx, table, &names)?;
            let yv = cols.remove(0);
            let n = yv.len();
            let reg = if *huber {
                stats::huber(&yv, &cols, !*no_intercept)?
            } else {
                stats::ols_covariance(&yv, &cols, !*no_intercept, se)?
            };
            let mut labels: Vec<String> = vec![];
            if !*no_intercept {
                labels.push("intercept".into());
            }
            labels.extend(x.iter().cloned());
            let coefficients: Vec<Value> = labels
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    json!({"term": l, "coef": reg.coefs[i], "se": reg.se[i],
                           "t": reg.t[i], "p": reg.p[i]})
                })
                .collect();
            Ok(json!({"n": n, "r2": reg.r2, "adj_r2": reg.adj_r2,
                      "residual_df": reg.residual_df, "coefficients": coefficients}))
        }
        AnalyzeSpec::Ttest {
            table,
            column,
            mu,
            column2,
            paired,
        } => match (column2, paired) {
            (None, false) => {
                let x = fetch_dense(ctx, table, &[column])?.remove(0);
                let r = stats::t_test_one_sample(&x, *mu)?;
                Ok(
                    json!({"test": "one-sample", "n": x.len(), "mu": mu, "statistic": r.statistic, "df": r.df, "p": r.p}),
                )
            }
            (Some(c2), false) => {
                let (x, y) = {
                    let mut a = fetch_dense(ctx, table, &[column])?.remove(0);
                    let mut b = fetch_dense(ctx, table, &[c2])?.remove(0);
                    (std::mem::take(&mut a), std::mem::take(&mut b))
                };
                let r = stats::t_test_welch(&x, &y)?;
                Ok(
                    json!({"test": "welch", "n1": x.len(), "n2": y.len(), "statistic": r.statistic, "df": r.df, "p": r.p}),
                )
            }
            (Some(c2), true) => {
                let c = fetch_dense(ctx, table, &[column, c2])?;
                let r = stats::t_test_paired(&c[0], &c[1])?;
                Ok(
                    json!({"test": "paired", "n": c[0].len(), "statistic": r.statistic, "df": r.df, "p": r.p}),
                )
            }
            (None, true) => Err(OpError::usage("--paired needs a second column")),
        },
        AnalyzeSpec::Anova {
            table,
            value,
            group,
        } => {
            let sql = format!(
                "SELECT CAST({g} AS VARCHAR), TRY_CAST({v} AS DOUBLE) FROM {t} WHERE {g} IS NOT NULL AND TRY_CAST({v} AS DOUBLE) IS NOT NULL",
                g = quote_ident(group),
                v = quote_ident(value),
                t = ctx.table_ref(&ctx.display_table(table))
            );
            let r = ctx.engine.query(&sql)?;
            let mut groups: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for row in &r.rows {
                if let (Some(g), Some(v)) = (row[0].as_str(), row[1].as_f64()) {
                    groups.entry(g.to_string()).or_default().push(v);
                }
            }
            let slices: Vec<&[f64]> = groups.values().map(|v| v.as_slice()).collect();
            let a = stats::anova(&slices)?;
            let sizes: BTreeMap<&String, usize> =
                groups.iter().map(|(k, v)| (k, v.len())).collect();
            Ok(
                json!({"groups": sizes, "statistic": a.statistic, "df_between": a.df_between,
                      "df_within": a.df_within, "p": a.p}),
            )
        }
        AnalyzeSpec::Montecarlo(m) => monte_carlo(m),
        AnalyzeSpec::Lifetable {
            table,
            age,
            qx,
            deaths,
            exposure,
            radix,
        } => {
            let lt = match (qx, deaths, exposure) {
                (Some(q), _, _) => {
                    let c = fetch_dense(ctx, table, &[age, q])?;
                    actuarial::life_table_qx(&c[0], &c[1], *radix)?
                }
                (None, Some(d), Some(e)) => {
                    let c = fetch_dense(ctx, table, &[age, d, e])?;
                    actuarial::life_table(&c[0], &c[1], &c[2], *radix)?
                }
                _ => {
                    return Err(OpError::usage(
                        "lifetable needs --qx, or both --deaths and --exposure",
                    ))
                }
            };
            ser(&lt)
        }
        AnalyzeSpec::Chainladder { table, columns } => {
            ser(&actuarial::chain_ladder(&triangle(ctx, table, columns)?)?)
        }
        AnalyzeSpec::Mack { table, columns } => {
            ser(&actuarial::mack(&triangle(ctx, table, columns)?)?)
        }
        AnalyzeSpec::Bf {
            table,
            columns,
            prior,
        } => {
            let tri = triangle(ctx, table, columns)?;
            let p = fetch(ctx, table, &[prior], false)?.remove(0);
            let p: Vec<f64> = p.into_iter().map(|v| v.unwrap_or(f64::NAN)).collect();
            ser(&actuarial::bornhuetter_ferguson(&tri, &p)?)
        }
        AnalyzeSpec::Capecod {
            table,
            columns,
            premium,
        } => {
            let tri = triangle(ctx, table, columns)?;
            let p = fetch(ctx, table, &[premium], false)?.remove(0);
            let p: Vec<f64> = p.into_iter().map(|v| v.unwrap_or(f64::NAN)).collect();
            ser(&actuarial::cape_cod(&tri, &p)?)
        }
        AnalyzeSpec::Fit {
            table,
            x,
            y,
            model,
            degree,
        } => {
            let c = fetch_dense(ctx, table, &[x, y])?;
            let (xv, yv) = (&c[0], &c[1]);
            let (names, fit): (Vec<String>, _) = match model {
                FitModel::Linear => (
                    vec!["intercept".into(), "slope".into()],
                    scientific::fit_linear(xv, yv)?,
                ),
                FitModel::Poly => {
                    let d = degree.unwrap_or(2);
                    (
                        (0..=d).map(|i| format!("c{i}")).collect(),
                        scientific::fit_polynomial(xv, yv, d)?,
                    )
                }
                FitModel::Exp => (
                    vec!["a".into(), "b".into()],
                    scientific::fit_exponential(xv, yv)?,
                ),
                FitModel::Power => (vec!["a".into(), "b".into()], scientific::fit_power(xv, yv)?),
                FitModel::Logistic => {
                    let ymax = yv.iter().cloned().fold(f64::MIN, f64::max);
                    let (xmin, xmax) = xv
                        .iter()
                        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
                    let init = [
                        ymax * 1.05,
                        4.0 / (xmax - xmin).max(1e-12),
                        (xmin + xmax) / 2.0,
                    ];
                    (
                        vec!["L".into(), "k".into(), "midpoint".into()],
                        scientific::fit_logistic(xv, yv, init)?,
                    )
                }
            };
            let params: Vec<Value> = names
                .iter()
                .zip(&fit.params)
                .map(|(n, v)| json!({"name": n, "value": v}))
                .collect();
            Ok(
                json!({"model": model, "n": xv.len(), "params": params, "r2": fit.r2, "iterations": fit.iterations}),
            )
        }
    }
}

// ------------------------------------------------------------ Monte Carlo

/// Positional parameter names per distribution (flag syntax `name=kind(a,b,..)`).
pub fn dist_params(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "normal" => &["mean", "std"],
        "lognormal" => &["mu", "sigma"],
        "uniform" => &["low", "high"],
        "triangular" => &["low", "mode", "high"],
        "pert" => &["low", "mode", "high", "lambda"],
        "exponential" => &["rate"],
        "gamma" => &["shape", "scale"],
        "beta" => &["alpha", "beta"],
        "poisson" => &["lambda"],
        "binomial" => &["n", "p"],
        "student_t" => &["df"],
        "weibull" => &["scale", "shape"],
        "pareto" => &["scale", "shape"],
        _ => return None,
    })
}

/// Parse `name=normal(100,15)` (name optional) into a [`DistSpec`].
pub fn parse_dist_flag(s: &str) -> Result<DistSpec> {
    let (name, rest) = match s.split_once('=') {
        Some((n, r)) => (Some(n.trim().to_string()), r.trim()),
        None => (None, s.trim()),
    };
    let open = rest.find('(').ok_or_else(|| {
        OpError::usage(format!("bad distribution '{s}', expected name=kind(a,b)"))
    })?;
    if !rest.ends_with(')') {
        return Err(OpError::usage(format!(
            "bad distribution '{s}': missing ')'"
        )));
    }
    let kind = rest[..open].trim().to_ascii_lowercase();
    let names = dist_params(&kind)
        .ok_or_else(|| OpError::usage(format!("unknown distribution '{kind}'")))?;
    let args: Vec<f64> = rest[open + 1..rest.len() - 1]
        .split(',')
        .filter(|a| !a.trim().is_empty())
        .map(|a| {
            a.trim()
                .parse::<f64>()
                .map_err(|_| OpError::usage(format!("bad number '{}' in '{s}'", a.trim())))
        })
        .collect::<Result<_>>()?;
    if args.len() > names.len() {
        return Err(OpError::usage(format!(
            "{kind} takes at most {} parameters",
            names.len()
        )));
    }
    let params = names
        .iter()
        .zip(args)
        .map(|(n, v)| (n.to_string(), v))
        .collect();
    Ok(DistSpec {
        name,
        dist: kind,
        params,
    })
}

fn to_distribution(d: &DistSpec) -> Result<montecarlo::Distribution> {
    use montecarlo::Distribution as D;
    let kind = d.dist.to_ascii_lowercase();
    let names = dist_params(&kind)
        .ok_or_else(|| OpError::usage(format!("unknown distribution '{}'", d.dist)))?;
    for k in d.params.keys() {
        if !names.contains(&k.as_str()) {
            return Err(OpError::usage(format!("{kind}: unknown parameter '{k}'")));
        }
    }
    let p = |n: &str| -> Result<f64> {
        d.params
            .get(n)
            .copied()
            .ok_or_else(|| OpError::usage(format!("{kind}: missing parameter '{n}'")))
    };
    Ok(match kind.as_str() {
        "normal" => D::Normal {
            mean: p("mean")?,
            std: p("std")?,
        },
        "lognormal" => D::Lognormal {
            mu: p("mu")?,
            sigma: p("sigma")?,
        },
        "uniform" => D::Uniform {
            low: p("low")?,
            high: p("high")?,
        },
        "triangular" => D::Triangular {
            low: p("low")?,
            mode: p("mode")?,
            high: p("high")?,
        },
        "pert" => D::Pert {
            low: p("low")?,
            mode: p("mode")?,
            high: p("high")?,
            lambda: d.params.get("lambda").copied().unwrap_or(4.0),
        },
        "exponential" => D::Exponential { rate: p("rate")? },
        "gamma" => D::Gamma {
            shape: p("shape")?,
            scale: p("scale")?,
        },
        "beta" => D::Beta {
            alpha: p("alpha")?,
            beta: p("beta")?,
        },
        "poisson" => D::Poisson {
            lambda: p("lambda")?,
        },
        "binomial" => D::Binomial {
            n: p("n")? as u64,
            p: p("p")?,
        },
        "student_t" => D::StudentT { df: p("df")? },
        "weibull" => D::Weibull {
            scale: p("scale")?,
            shape: p("shape")?,
        },
        "pareto" => D::Pareto {
            scale: p("scale")?,
            shape: p("shape")?,
        },
        _ => unreachable!(),
    })
}

use kalq_analysis::expression::parse_model;

pub fn monte_carlo(m: &McSpec) -> Result<Value> {
    if m.distributions.is_empty() {
        return Err(OpError::usage("montecarlo needs at least one distribution"));
    }
    let dists: Vec<montecarlo::Distribution> = m
        .distributions
        .iter()
        .map(to_distribution)
        .collect::<Result<_>>()?;
    let names: Vec<String> = m
        .distributions
        .iter()
        .enumerate()
        .map(|(i, d)| d.name.clone().unwrap_or_else(|| format!("x{}", i + 1)))
        .collect();
    let model_src = m.model.clone().unwrap_or_else(|| names.join(" + "));
    let ast = parse_model(&model_src, &names).map_err(|error| match error {
        kalq_analysis::Error::Invalid(message) => OpError::usage(message),
        error => error.into(),
    })?;
    let sim = montecarlo::simulate(&dists, m.n, m.seed, |v| ast.eval(v))?;
    let summary = montecarlo::summary(&sim.samples, &m.levels)?;
    let mut s = sim.samples.clone();
    s.sort_by(f64::total_cmp);
    let q = |p: f64| {
        let h = (s.len() - 1) as f64 * p;
        let i = h.floor() as usize;
        let j = (i + 1).min(s.len() - 1);
        s[i] + (h - i as f64) * (s[j] - s[i])
    };
    Ok(json!({
        "model": model_src, "n": m.n, "seed": m.seed,
        "mean": summary.mean, "std": summary.std, "standard_error": summary.standard_error,
        "min": s[0], "max": s[s.len() - 1],
        "quantiles": {"p5": q(0.05), "p25": q(0.25), "p50": q(0.5), "p75": q(0.75), "p95": q(0.95)},
        "risk": summary.risk,
    }))
}

/// Persist PCA score rows as a new table; never replace an existing project table.
pub fn save_pca_scores(ctx: &mut Ctx, name: &str, result: &Value) -> Result<()> {
    use kalq_engine::arrow::{
        array::{ArrayRef, Float64Array},
        datatypes::{DataType, Field, Schema},
        record_batch::RecordBatch,
    };
    use std::sync::Arc;
    ctx.ensure_writable("saving PCA scores")?;
    if ctx
        .project
        .tables
        .iter()
        .any(|t| t.name.eq_ignore_ascii_case(name))
    {
        return Err(OpError::invalid("output table already exists"));
    }
    let rows = result
        .get("scores")
        .and_then(Value::as_array)
        .ok_or_else(|| OpError::invalid("PCA scores required"))?;
    let k = rows.first().and_then(Value::as_array).map_or(0, Vec::len);
    if k == 0 {
        return Err(OpError::invalid("empty scores"));
    }
    let schema = Arc::new(Schema::new(
        (0..k)
            .map(|i| Field::new(format!("PC{}", i + 1), DataType::Float64, false))
            .collect::<Vec<_>>(),
    ));
    let arrays: Vec<ArrayRef> = (0..k)
        .map(|j| {
            let col = rows
                .iter()
                .map(|r| {
                    r.get(j)
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| OpError::invalid("invalid scores"))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Arc::new(Float64Array::from(col)) as ArrayRef)
        })
        .collect::<Result<_>>()?;
    let batch =
        RecordBatch::try_new(schema, arrays).map_err(|e| OpError::invalid(e.to_string()))?;
    super::run::save_table(ctx, name, &[batch])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_parser() {
        let names = vec!["a".to_string(), "b".to_string()];
        let ast = parse_model("a * 2 + max(b, 1) ^ 2 - -3", &names).unwrap();
        assert_eq!(ast.eval(&[3.0, 4.0]), 6.0 + 16.0 + 3.0);
        assert!(parse_model("a +", &names).is_err());
        assert!(parse_model("c", &names).is_err());
        assert!(parse_model("foo(a)", &names).is_err());
        assert!(parse_model("a b", &names).is_err());
    }

    #[test]
    fn model_depth_and_length_limits() {
        let names = vec!["a".to_string()];
        let deep = format!("{}1", "-".repeat(100_000));
        assert!(parse_model(&deep, &names).is_err());
        let nested = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert!(parse_model(&nested, &names).is_err());
        assert!(parse_model(&format!("{}1", "-".repeat(30)), &names).is_ok());
    }

    #[test]
    fn dist_flag() {
        let d = parse_dist_flag("sales=normal(100,15)").unwrap();
        assert_eq!(d.name.as_deref(), Some("sales"));
        assert_eq!(d.params["std"], 15.0);
        assert!(parse_dist_flag("normal(1,2,3)").is_err());
        assert!(parse_dist_flag("zzz(1)").is_err());
        assert!(parse_dist_flag("normal 1").is_err());
    }

    #[test]
    fn mc_deterministic() {
        let spec = McSpec {
            distributions: vec![parse_dist_flag("a=normal(10,1)").unwrap()],
            model: Some("a * 2".into()),
            n: 2000,
            seed: 7,
            levels: vec![0.95],
        };
        let a = monte_carlo(&spec).unwrap();
        let b = monte_carlo(&spec).unwrap();
        assert_eq!(a, b);
        let mean = a["mean"].as_f64().unwrap();
        assert!((mean - 20.0).abs() < 0.2);
    }
}
