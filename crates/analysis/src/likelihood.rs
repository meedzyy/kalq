//! Maximum likelihood with argmin Nelder–Mead and observed numeric Hessian.
use crate::{finite, require, scalar, Error, Result, Scalar};
use argmin::{
    core::{CostFunction, Executor, Gradient, State},
    solver::neldermead::NelderMead,
};
use faer::{prelude::Solve, Mat};
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct Mle {
    pub params: Vec<f64>,
    pub standard_errors: Vec<f64>,
    pub log_likelihood: f64,
    pub aic: f64,
    pub bic: f64,
    pub iterations: u64,
}
struct Objective<F>(F);
impl<F: Fn(&[f64]) -> f64> CostFunction for Objective<F> {
    type Param = Vec<f64>;
    type Output = f64;
    fn cost(&self, p: &Vec<f64>) -> std::result::Result<f64, argmin::core::Error> {
        let v = (self.0)(p);
        Ok(if v.is_finite() { v } else { f64::MAX / 100. })
    }
}
impl<F: Fn(&[f64]) -> f64> Gradient for Objective<F> {
    type Param = Vec<f64>;
    type Gradient = Vec<f64>;
    fn gradient(&self, p: &Vec<f64>) -> std::result::Result<Vec<f64>, argmin::core::Error> {
        Ok((0..p.len())
            .map(|i| {
                let h = 1e-6 * (1. + p[i].abs());
                let mut v = p.clone();
                v[i] += h;
                let plus = (self.0)(&v);
                v[i] -= 2. * h;
                (plus - (self.0)(&v)) / (2. * h)
            })
            .collect())
    }
}
/// L-BFGS with central-difference gradients and More–Thuente line search.
pub fn mle_lbfgs<F: Fn(&[f64]) -> f64>(initial: &[f64], n: usize, nll: F) -> Result<Mle> {
    use argmin::solver::{linesearch::MoreThuenteLineSearch, quasinewton::LBFGS};
    finite(initial, 1)?;
    require(n > 0, "empty sample")?;
    let solver = LBFGS::new(MoreThuenteLineSearch::new(), 7)
        .with_tolerance_grad(1e-8)
        .map_err(|e| Error::Numerical(e.to_string()))?;
    let run = Executor::new(Objective(&nll), solver)
        .configure(|s| s.param(initial.to_vec()).max_iters(5000))
        .run()
        .map_err(|e| Error::Numerical(e.to_string()))?;
    let state = run.state();
    let params = state
        .get_best_param()
        .ok_or_else(|| Error::Numerical("MLE found no parameters".into()))?
        .clone();
    finish(params, n, &nll, state.get_iter())
}
/// Minimise a negative log likelihood in unconstrained coordinates. SEs are on those coordinates.
pub fn mle<F: Fn(&[f64]) -> f64>(initial: &[f64], n: usize, nll: F) -> Result<Mle> {
    finite(initial, 1)?;
    require(n > 0, "empty sample")?;
    let mut simplex = vec![initial.to_vec()];
    for j in 0..initial.len() {
        let mut p = initial.to_vec();
        p[j] += 0.1 * (1. + p[j].abs());
        simplex.push(p);
    }
    let solver = NelderMead::new(simplex)
        .with_sd_tolerance(1e-11)
        .map_err(|e| Error::Numerical(e.to_string()))?;
    let run = Executor::new(Objective(&nll), solver)
        .configure(|s| s.max_iters(5000))
        .run()
        .map_err(|e| Error::Numerical(e.to_string()))?;
    let state = run.state();
    let params = state
        .get_best_param()
        .ok_or_else(|| Error::Numerical("MLE found no parameters".into()))?
        .clone();
    finish(params, n, &nll, state.get_iter())
}
fn finish<F: Fn(&[f64]) -> f64>(
    params: Vec<f64>,
    n: usize,
    nll: F,
    iterations: u64,
) -> Result<Mle> {
    let cost = nll(&params);
    require(cost.is_finite(), "non-finite likelihood")?;
    if iterations >= 5000 {
        return Err(Error::Numerical("MLE did not converge".into()));
    }
    let k = params.len();
    let steps: Vec<_> = params.iter().map(|v| 1e-4 * (1. + v.abs())).collect();
    let hessian = Mat::from_fn(k, k, |i, j| {
        let (mut pp, mut pm, mut mp, mut mm) = (
            params.clone(),
            params.clone(),
            params.clone(),
            params.clone(),
        );
        pp[i] += steps[i];
        pp[j] += steps[j];
        pm[i] += steps[i];
        pm[j] -= steps[j];
        mp[i] -= steps[i];
        mp[j] += steps[j];
        mm[i] -= steps[i];
        mm[j] -= steps[j];
        (nll(&pp) - nll(&pm) - nll(&mp) + nll(&mm)) / (4. * steps[i] * steps[j])
    });
    let inv = hessian.full_piv_lu().solve(Mat::identity(k, k));
    let standard_errors: Vec<_> = (0..k).map(|i| inv[(i, i)].sqrt()).collect();
    finite(&standard_errors, k)?;
    Ok(Mle {
        params,
        standard_errors,
        log_likelihood: -cost,
        aic: 2. * k as f64 + 2. * cost,
        bic: (n as f64).ln() * k as f64 + 2. * cost,
        iterations,
    })
}
/// Fits normal (mu,sigma), exponential (scale), gamma/Weibull (shape,scale), lognormal (mu,sigma).
/// Positive parameters are optimised in log coordinates, location fixed at zero except normal.
pub fn fit_distribution(x: &[f64], kind: &str) -> Result<Mle> {
    finite(x, if kind == "exponential" { 1 } else { 2 })?;
    let n = x.len() as f64;
    let (mean, var) = crate::stats::moments(x);
    let sigma = (var / n).sqrt();
    require(
        sigma > 0. || (kind == "exponential" && mean > 0.),
        "degenerate sample",
    )?;
    if kind == "exponential" {
        require(
            x.iter().all(|v| *v >= 0.),
            "nonnegative observations required",
        )?;
    } else if kind != "normal" {
        require(x.iter().all(|v| *v > 0.), "positive observations required")?;
    }
    let logmean = x.iter().map(|v| v.ln()).sum::<f64>() / n;
    let initial = match kind {
        "normal" => vec![mean, sigma.ln()],
        "exponential" => vec![mean.ln()],
        "gamma" => vec![(mean * mean / (var / n)).ln(), ((var / n) / mean).ln()],
        "weibull" => vec![0., mean.ln()],
        "lognormal" => vec![
            logmean,
            (x.iter().map(|v| (v.ln() - logmean).powi(2)).sum::<f64>() / n)
                .sqrt()
                .ln(),
        ],
        _ => return Err(Error::Invalid("unknown distribution".into())),
    };
    let nll = |p: &[f64]| {
        let a = p[0];
        let b = if p.len() > 1 { p[1].exp() } else { 0. };
        x.iter()
            .map(|v| match kind {
                "normal" => {
                    b.ln() + 0.5 * (2. * std::f64::consts::PI).ln() + 0.5 * ((v - a) / b).powi(2)
                }
                "exponential" => a + v / a.exp(),
                "gamma" => {
                    let shape = a.exp();
                    statrs::function::gamma::ln_gamma(shape) + shape * b.ln()
                        - (shape - 1.) * v.ln()
                        + v / b
                }
                "weibull" => {
                    let shape = a.exp();
                    -shape.ln() + b.ln() - (shape - 1.) * (v / b).ln() + (v / b).powf(shape)
                }
                _ => {
                    v.ln()
                        + b.ln()
                        + 0.5 * (2. * std::f64::consts::PI).ln()
                        + 0.5 * ((v.ln() - a) / b).powi(2)
                }
            })
            .sum()
    };
    let mut fit = mle(&initial, x.len(), nll)?;
    for i in 0..fit.params.len() {
        if i == 1 || matches!(kind, "gamma" | "weibull" | "exponential") {
            fit.params[i] = fit.params[i].exp();
            fit.standard_errors[i] *= fit.params[i];
        }
    }
    Ok(fit)
}
/// Aki maximum likelihood with optional magnitude bin-width correction.
pub fn b_value(magnitudes: &[f64], mc: f64, bin_width: f64) -> Result<Scalar> {
    finite(magnitudes, 2)?;
    require(
        mc.is_finite() && bin_width.is_finite() && bin_width >= 0.,
        "invalid completeness/bin width",
    )?;
    let selected: Vec<_> = magnitudes.iter().copied().filter(|v| *v >= mc).collect();
    finite(&selected, 2)?;
    let denominator = crate::stats::moments(&selected).0 - mc + bin_width / 2.;
    require(denominator > 0., "undefined b-value")?;
    scalar(std::f64::consts::LOG10_E / denominator)
}
fn omori_integral(c: f64, p: f64, from: f64, to: f64) -> f64 {
    if (p - 1.).abs() < 1e-7 {
        ((to + c) / (from + c)).ln()
    } else {
        let q = 1. - p;
        (from + c).powf(q) * ((q * ((to + c) / (from + c)).ln()).exp_m1()) / q
    }
}
/// Poisson-process Omori–Utsu fit on [from,to]; c in [1e-4,10], p in [.2,3].
pub fn omori(times: &[f64], from: f64, to: f64) -> Result<Mle> {
    finite(times, 3)?;
    require(
        from >= 0. && to > from && to.is_finite() && times.iter().all(|v| *v >= from && *v <= to),
        "events outside observation window",
    )?;
    let n = times.len() as f64;
    let nll = |v: &[f64]| {
        let (c, p) = (v[0].exp(), v[1]);
        if !(1e-4..=10.).contains(&c) || !(0.2..=3.).contains(&p) {
            return 1e100;
        }
        let k = n / omori_integral(c, p, from, to);
        -n * k.ln() + p * times.iter().map(|t| (t + c).ln()).sum::<f64>() + n
    };
    let mut best: Option<Mle> = None;
    for c in [0.01_f64, 0.1, 1.] {
        for p in [0.8, 1.1] {
            if let Ok(fit) = mle(&[c.ln(), p], times.len(), nll) {
                if best
                    .as_ref()
                    .is_none_or(|b| fit.log_likelihood > b.log_likelihood)
                {
                    best = Some(fit);
                }
            }
        }
    }
    let mut fit = best.ok_or_else(|| Error::Numerical("Omori fit failed".into()))?;
    let (c, p) = (fit.params[0].exp(), fit.params[1]);
    let k = n / omori_integral(c, p, from, to);
    fit.params = vec![k, c, p];
    fit.standard_errors = vec![
        k / n.sqrt(),
        fit.standard_errors[0] * c,
        fit.standard_errors[1],
    ];
    fit.aic = 6. - 2. * fit.log_likelihood;
    fit.bic = 3. * n.ln() - 2. * fit.log_likelihood;
    Ok(fit)
}
