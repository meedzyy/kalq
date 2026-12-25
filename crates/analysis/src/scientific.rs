//! Numerical methods with explicit convergence limits. Fits minimise original-scale
//! squared residuals; polynomial coefficients are in ascending power order.
use crate::{finite, require, scalar, Error, Result};
use argmin::{
    core::{CostFunction, Executor, State},
    solver::brent::BrentRoot,
};
use faer::{prelude::SolveLstsq, Mat};
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct Fit {
    pub params: Vec<f64>,
    pub r2: f64,
    pub iterations: usize,
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct FitOptions {
    pub tolerance: f64,
    pub max_iterations: usize,
}
impl Default for FitOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-10,
            max_iterations: 500,
        }
    }
}
fn xy(x: &[f64], y: &[f64], min: usize) -> Result<()> {
    finite(x, min)?;
    finite(y, min)?;
    require(x.len() == y.len(), "x/y length mismatch")
}
fn fit_result<F: Fn(f64, &[f64]) -> f64>(
    x: &[f64],
    y: &[f64],
    params: Vec<f64>,
    model: F,
    iterations: usize,
) -> Result<Fit> {
    let rss = x
        .iter()
        .zip(y)
        .map(|(&x, &y)| (y - model(x, &params)).powi(2))
        .sum::<f64>();
    let tss = crate::stats::moments(y).1;
    require(tss > 0., "R² undefined for constant response")?;
    let r2 = scalar(1. - rss / tss)?.value;
    Ok(Fit {
        params,
        r2,
        iterations,
    })
}
pub fn fit_linear(x: &[f64], y: &[f64]) -> Result<Fit> {
    fit_polynomial(x, y, 1)
}
pub fn fit_polynomial(x: &[f64], y: &[f64], degree: usize) -> Result<Fit> {
    require(degree < x.len(), "degree must be less than observations")?;
    xy(x, y, 2)?;
    let k = degree + 1;
    let a = Mat::from_fn(x.len(), k, |i, j| x[i].powf(j as f64));
    let qr = a.qr();
    let r = qr.R();
    let scale = (0..k).map(|j| r[(j, j)].abs()).fold(0., f64::max);
    require(
        scale.is_finite()
            && (0..k).all(|j| r[(j, j)].abs() > scale * f64::EPSILON * x.len() as f64),
        "rank-deficient polynomial design",
    )?;
    let b = Mat::from_fn(y.len(), 1, |i, _| y[i]);
    let solution = qr.solve_lstsq(&b);
    let params = (0..k).map(|j| solution[(j, 0)]).collect();
    fit_result(
        x,
        y,
        params,
        |x, p| p.iter().rev().fold(0., |a, v| a * x + v),
        1,
    )
}
/// Where one Levenberg–Marquardt descent ended. `cost` is the sum of squares measured in units
/// of the spread of y, so 1 is "no better than the mean", whatever the units of the data.
struct Descent {
    params: Vec<f64>,
    cost: f64,
    iterations: usize,
    at_minimum: bool,
}
/// How far a descent may step. Which of them finds the way depends on the curve and the start.
#[derive(Clone, Copy)]
enum Steps {
    /// Each parameter by its effect on the curve: large steps where it has hardly any.
    Bold,
    /// The same, but small steps where a parameter has hardly any effect.
    Careful,
    /// The same damping for all, in the units of the data.
    Plain,
}
/// One descent from `initial`, using central-difference Jacobians and augmented QR solves
/// (avoids normal equations).
fn descend<F: Fn(f64, &[f64]) -> f64>(
    x: &[f64],
    y: &[f64],
    initial: &[f64],
    model: &F,
    options: &FitOptions,
    steps: Steps,
) -> Result<Descent> {
    let n = x.len();
    let k = initial.len();
    let y_mean = y.iter().sum::<f64>() / n as f64;
    let unit = y.iter().map(|v| (v - y_mean).powi(2)).sum::<f64>().sqrt();
    require(unit > 0., "R² undefined for constant response")?;
    let y_norm = y.iter().map(|v| (v / unit).powi(2)).sum::<f64>().sqrt();
    let cost_at = |p: &[f64]| {
        x.iter()
            .zip(y)
            .map(|(&x, &y)| ((model(x, p) - y) / unit).powi(2))
            .sum::<f64>()
    };
    let mut p = initial.to_vec();
    let mut trial = p.clone();
    let mut jac = Mat::zeros(n + k, k);
    let mut rhs = Mat::zeros(n + k, 1);
    let mut residual = vec![0.; n];
    let mut candidate = vec![0.; n];
    let mut weight = vec![0f64; k];
    let mut lambda: f64 = 1e-3;
    // The last step changed nothing that counts: it was tiny, or within the rounding of the cost.
    let mut still = false;
    let mut cost = cost_at(&p);
    require(cost.is_finite(), "non-finite model at initial guess")?;
    let end = |params, cost, iterations, at_minimum| {
        Ok(Descent {
            params,
            cost,
            iterations,
            at_minimum,
        })
    };
    for iteration in 0..options.max_iterations {
        // The curve goes through the points, measured against their own spread.
        if cost <= options.tolerance.powi(2) {
            return end(p, cost, iteration, true);
        }
        for i in 0..n {
            residual[i] = (y[i] - model(x[i], &p)) / unit;
            rhs[(i, 0)] = residual[i];
        }
        // Each model value carries a rounding error of about its own size times EPSILON; this is
        // what that can change in the sum of squares.
        let rounding = 8. * f64::EPSILON * (cost.sqrt() * y_norm + n as f64 * cost);
        let mut gradient = 0f64;
        // A small gradient or a tiny step alone proves nothing: where the curve is flat (a bad
        // start) both are small far from any answer. At a minimum every parameter has an effect
        // and moving any one of them can win no more than the rounding.
        let mut at_minimum = true;
        for j in 0..k {
            let h = f64::EPSILON.cbrt() * (1. + p[j].abs());
            trial.copy_from_slice(&p);
            trial[j] += h;
            for i in 0..n {
                candidate[i] = model(x[i], &trial);
            }
            trial[j] = p[j] - h;
            for i in 0..n {
                jac[(i, j)] = (candidate[i] - model(x[i], &trial)) / (2. * h * unit);
                require(jac[(i, j)].is_finite(), "non-finite model Jacobian")?;
            }
            let effect = (0..n).map(|i| jac[(i, j)].powi(2)).sum::<f64>().sqrt();
            let along = (0..n).map(|i| jac[(i, j)] * residual[i]).sum::<f64>().abs();
            gradient = gradient.max(along);
            at_minimum &= effect * (1. + p[j].abs()) > 1e-6
                && ((along / effect).powi(2) <= 1e-12 * cost + rounding || cost <= 1e-16);
            // Damping by effect: otherwise a parameter of size 1e9 could never move.
            let by_effect = weight[j].max(effect).min(1.);
            weight[j] = match steps {
                Steps::Bold => by_effect,
                Steps::Careful => by_effect.max(1. / (1. + p[j].abs())),
                Steps::Plain => 1. / unit,
            };
            let damping = lambda.sqrt() * if weight[j] > 0. { weight[j] } else { 1. };
            for i in 0..k {
                jac[(n + i, j)] = if i == j { damping } else { 0. };
            }
        }
        if at_minimum && (still || gradient <= options.tolerance * (1. + cost.sqrt())) {
            return end(p, cost, iteration, true);
        }
        let delta = jac.qr().solve_lstsq(&rhs);
        for j in 0..k {
            trial[j] = p[j] + delta[(j, 0)];
        }
        let new_cost = cost_at(&trial);
        let step = (0..k).map(|j| delta[(j, 0)].powi(2)).sum::<f64>().sqrt();
        let size = 1. + p.iter().map(|p| p * p).sum::<f64>().sqrt();
        let within_rounding = (new_cost - cost).abs() <= rounding && step <= 1e-7 * size;
        if new_cost.is_finite() && new_cost < cost {
            still = within_rounding || step <= options.tolerance * size;
            p.copy_from_slice(&trial);
            cost = new_cost;
            lambda = (lambda / 3.).max(1e-15);
        } else {
            still = within_rounding;
            lambda *= 10.;
            if !lambda.is_finite() {
                break;
            }
        }
    }
    end(p, cost, options.max_iterations, false)
}
/// Least-squares fit of any curve by Levenberg–Marquardt. An initial parameter guess is mandatory.
///
/// An answer is given only if it stands at a minimum: it is nudged in several directions and
/// fitted again, and none of these fits may end lower. It can still be a minimum that is not the
/// best one there is; that depends on the initial guess. `max_iterations` holds for each descent.
pub fn curve_fit<F: Fn(f64, &[f64]) -> f64>(
    x: &[f64],
    y: &[f64],
    initial: &[f64],
    model: F,
    options: FitOptions,
) -> Result<Fit> {
    xy(x, y, 2)?;
    finite(initial, 1)?;
    require(
        initial.len() <= x.len()
            && options.tolerance > 0.
            && options.tolerance.is_finite()
            && options.max_iterations > 0,
        "invalid fit options",
    )?;
    // The lowest descent counts, even one that proves nothing: then there is no answer.
    let lowest = |start: &[f64], ways: &[Steps]| {
        let mut best: Result<Descent> = Err(Error::Numerical("no descent".into()));
        for &steps in ways {
            let next = descend(x, y, start, &model, &options, steps);
            best = match (best, next) {
                (Ok(best), Ok(next)) if next.cost < best.cost => Ok(next),
                (Ok(best), _) => Ok(best),
                (Err(_), next) => next,
            };
        }
        best
    };
    let mut best = lowest(initial, &[Steps::Careful, Steps::Bold, Steps::Plain])?;
    let mut iterations = best.iterations;
    'lower: while best.at_minimum && iterations < options.max_iterations {
        // Residuals of 1e-8 of the spread: the curve goes through the points, nothing to improve.
        if best.cost <= 1e-16 {
            return fit_result(x, y, best.params, &model, iterations);
        }
        // Small nudges of all parameters together, then each one alone halved and doubled.
        let k = initial.len();
        for nudge in 0..16 + 2 * k {
            let start: Vec<f64> = best
                .params
                .iter()
                .enumerate()
                .map(|(j, p)| {
                    if nudge >= 16 {
                        let factor = if nudge % 2 == 0 { 0.5 } else { 2. };
                        return if j == (nudge - 16) / 2 {
                            p * factor
                        } else {
                            *p
                        };
                    }
                    let sign = if (nudge % 2 == 1 && j % 2 == 1) != (nudge >= 8) {
                        -1.
                    } else {
                        1.
                    };
                    let far = if nudge % 8 < 4 { 1e-3 } else { 3e-2 };
                    let size = if nudge % 4 < 2 { p.abs() } else { 1. + p.abs() };
                    p + sign * far * size
                })
                .collect();
            // A nudge to where the model has no value says nothing about the answer.
            let Ok(other) = lowest(&start, &[Steps::Bold, Steps::Plain]) else {
                continue;
            };
            if other.cost < best.cost * (1. - 1e-6) {
                iterations += other.iterations.max(1);
                best = other;
                continue 'lower;
            }
        }
        return fit_result(x, y, best.params, &model, iterations);
    }
    Err(Error::Numerical(
        "Levenberg–Marquardt did not converge".into(),
    ))
}
pub fn fit_exponential(x: &[f64], y: &[f64]) -> Result<Fit> {
    xy(x, y, 2)?;
    require(
        y.iter().all(|v| *v > 0.),
        "exponential initialisation needs positive y",
    )?;
    let log_y: Vec<_> = y.iter().map(|v| v.ln()).collect();
    let init = fit_linear(x, &log_y)?;
    curve_fit(
        x,
        y,
        &[init.params[0].exp(), init.params[1]],
        |x, p| p[0] * (p[1] * x).exp(),
        FitOptions::default(),
    )
}
pub fn fit_power(x: &[f64], y: &[f64]) -> Result<Fit> {
    xy(x, y, 2)?;
    require(
        x.iter().chain(y).all(|v| *v > 0.),
        "power fit needs positive x and y",
    )?;
    let log_x: Vec<_> = x.iter().map(|v| v.ln()).collect();
    let log_y: Vec<_> = y.iter().map(|v| v.ln()).collect();
    let init = fit_linear(&log_x, &log_y)?;
    curve_fit(
        x,
        y,
        &[init.params[0].exp(), init.params[1]],
        |x, p| p[0] * x.powf(p[1]),
        FitOptions::default(),
    )
}
/// params = [carrying capacity, growth rate, midpoint].
pub fn fit_logistic(x: &[f64], y: &[f64], initial: [f64; 3]) -> Result<Fit> {
    curve_fit(
        x,
        y,
        &initial,
        |x, p| p[0] / (1. + (-p[1] * (x - p[2])).exp()),
        FitOptions::default(),
    )
}
#[derive(Debug, Clone, Serialize)]
pub struct Values {
    pub values: Vec<f64>,
}
fn interpolation_inputs(x: &[f64], y: &[f64], query: &[f64]) -> Result<()> {
    xy(x, y, 2)?;
    finite(query, 0)?;
    require(
        x.windows(2).all(|w| w[1] > w[0]),
        "knots must be strictly increasing",
    )?;
    require(
        query.iter().all(|q| *q >= x[0] && *q <= x[x.len() - 1]),
        "extrapolation is not supported",
    )
}
fn interval(x: &[f64], q: f64) -> usize {
    x.partition_point(|v| *v <= q)
        .saturating_sub(1)
        .min(x.len() - 2)
}
pub fn interpolate_linear(x: &[f64], y: &[f64], query: &[f64]) -> Result<Values> {
    interpolation_inputs(x, y, query)?;
    let values: Vec<f64> = query
        .iter()
        .map(|&q| {
            let j = interval(x, q);
            y[j] + (y[j + 1] - y[j]) * (q - x[j]) / (x[j + 1] - x[j])
        })
        .collect();
    finite(&values, 0)?;
    Ok(Values { values })
}
/// Natural cubic spline: second derivative is zero at both boundary knots.
pub fn interpolate_cubic(x: &[f64], y: &[f64], query: &[f64]) -> Result<Values> {
    interpolation_inputs(x, y, query)?;
    let n = x.len();
    let mut second = vec![0.; n];
    let mut upper = vec![0.; n];
    for i in 1..n - 1 {
        let a = x[i] - x[i - 1];
        let b = x[i + 1] - x[i];
        let diag = 2. * (a + b) - a * upper[i - 1];
        upper[i] = b / diag;
        second[i] =
            (6. * ((y[i + 1] - y[i]) / b - (y[i] - y[i - 1]) / a) - a * second[i - 1]) / diag;
    }
    for i in (1..n - 1).rev() {
        second[i] -= upper[i] * second[i + 1];
    }
    let values: Vec<f64> = query
        .iter()
        .map(|&q| {
            let i = interval(x, q);
            let h = x[i + 1] - x[i];
            let a = (x[i + 1] - q) / h;
            let b = (q - x[i]) / h;
            a * y[i]
                + b * y[i + 1]
                + ((a * a * a - a) * second[i] + (b * b * b - b) * second[i + 1]) * h * h / 6.
        })
        .collect();
    finite(&values, 0)?;
    Ok(Values { values })
}
#[derive(Debug, Clone, Serialize)]
pub struct Integral {
    pub value: f64,
    pub estimated_error: f64,
    pub evaluations: usize,
}
/// Adaptive Simpson with absolute tolerance, depth 30 and 1M evaluations.
pub fn integrate<F: Fn(f64) -> f64>(f: F, a: f64, b: f64, tolerance: f64) -> Result<Integral> {
    finite(&[a, b, tolerance], 3)?;
    require(tolerance > 0., "tolerance must be positive")?;
    if a == b {
        return Ok(Integral {
            value: 0.,
            estimated_error: 0.,
            evaluations: 0,
        });
    }
    let sign = if b > a { 1. } else { -1. };
    let (lo, hi) = (a.min(b), a.max(b));
    let mid = lo + (hi - lo) / 2.;
    let vals = [f(lo), f(mid), f(hi)];
    finite(&vals, 3)?;
    let whole = (hi - lo) * (vals[0] + 4. * vals[1] + vals[2]) / 6.;
    let mut stack = vec![(lo, hi, vals, whole, tolerance, 0)];
    let mut value = 0.;
    let mut error = 0.;
    let mut evaluations = 3;
    while let Some((a, b, v, s, tol, depth)) = stack.pop() {
        let m = a + (b - a) / 2.;
        let l = f(a + (m - a) / 2.);
        let r = f(m + (b - m) / 2.);
        finite(&[l, r], 2)?;
        evaluations += 2;
        let left = (m - a) * (v[0] + 4. * l + v[1]) / 6.;
        let right = (b - m) * (v[1] + 4. * r + v[2]) / 6.;
        let delta = left + right - s;
        if delta.abs() <= 15. * tol {
            value += left + right + delta / 15.;
            error += delta.abs() / 15.;
        } else {
            if depth >= 30 || evaluations > 1_000_000 || m == a || m == b {
                return Err(Error::Numerical("quadrature did not converge".into()));
            }
            stack.push((m, b, [v[1], r, v[2]], right, tol / 2., depth + 1));
            stack.push((a, m, [v[0], l, v[1]], left, tol / 2., depth + 1));
        }
    }
    Ok(Integral {
        value: scalar(sign * value)?.value,
        estimated_error: error,
        evaluations,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Root {
    pub root: f64,
    pub residual: f64,
    pub iterations: u64,
}
struct RootProblem<F>(F);
impl<F: Fn(f64) -> f64> CostFunction for RootProblem<F> {
    type Param = f64;
    type Output = f64;
    fn cost(&self, x: &f64) -> std::result::Result<f64, argmin::core::Error> {
        let value = (self.0)(*x);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(argmin::core::Error::msg("non-finite root function"))
        }
    }
}
pub fn brent<F: Fn(f64) -> f64>(f: F, a: f64, b: f64, tolerance: f64) -> Result<Root> {
    finite(&[a, b, tolerance], 3)?;
    require(a < b && tolerance > 0., "invalid bracket/tolerance")?;
    let fa = f(a);
    let fb = f(b);
    finite(&[fa, fb], 2)?;
    for (root, residual) in [(a, fa), (b, fb)] {
        if residual == 0. {
            return Ok(Root {
                root,
                residual,
                iterations: 0,
            });
        }
    }
    require(
        fa.is_sign_positive() != fb.is_sign_positive(),
        "root must be bracketed",
    )?;
    let result = Executor::new(RootProblem(&f), BrentRoot::new(a, b, tolerance))
        .configure(|s| s.max_iters(200))
        .run()
        .map_err(|e| Error::Numerical(e.to_string()))?;
    let state = result.state();
    require(state.get_iter() < 200, "Brent iteration limit")?;
    let root = *state
        .get_param()
        .ok_or_else(|| Error::Numerical("missing root".into()))?;
    Ok(Root {
        root,
        residual: scalar(f(root))?.value,
        iterations: state.get_iter(),
    })
}
#[derive(Debug, Clone, Copy, Serialize)]
pub struct OdeOptions {
    pub relative_tolerance: f64,
    pub absolute_tolerance: f64,
    pub initial_step: f64,
    pub max_steps: usize,
}
impl Default for OdeOptions {
    fn default() -> Self {
        Self {
            relative_tolerance: 1e-8,
            absolute_tolerance: 1e-10,
            initial_step: 0.01,
            max_steps: 100_000,
        }
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct OdeSolution {
    pub times: Vec<f64>,
    pub states: Vec<Vec<f64>>,
    pub accepted_steps: usize,
    pub rejected_steps: usize,
}
/// Adaptive Dormand–Prince 5(4) for non-stiff systems. Callback writes all
/// derivatives into its supplied buffer. Returns accepted mesh points, including
/// both endpoints; supports forward/backward time. No dense output or events.
pub fn rk45<F: Fn(f64, &[f64], &mut [f64])>(
    system: F,
    span: (f64, f64),
    initial: &[f64],
    options: OdeOptions,
) -> Result<OdeSolution> {
    finite(initial, 1)?;
    finite(
        &[
            span.0,
            span.1,
            options.relative_tolerance,
            options.absolute_tolerance,
            options.initial_step,
        ],
        5,
    )?;
    require(
        options.relative_tolerance > 0.
            && options.absolute_tolerance > 0.
            && options.initial_step > 0.
            && options.max_steps > 0,
        "invalid ODE options",
    )?;
    let n = initial.len();
    let mut t = span.0;
    let end = span.1;
    let direction = if end >= t { 1. } else { -1. };
    let mut h = options.initial_step * direction;
    let mut y = initial.to_vec();
    let mut stage = vec![0.; n];
    let mut next = vec![0.; n];
    let mut k = vec![vec![0.; n]; 7];
    let mut result = OdeSolution {
        times: vec![t],
        states: vec![y.clone()],
        accepted_steps: 0,
        rejected_steps: 0,
    };
    let a: [&[f64]; 7] = [
        &[],
        &[1. / 5.],
        &[3. / 40., 9. / 40.],
        &[44. / 45., -56. / 15., 32. / 9.],
        &[
            19372. / 6561.,
            -25360. / 2187.,
            64448. / 6561.,
            -212. / 729.,
        ],
        &[
            9017. / 3168.,
            -355. / 33.,
            46732. / 5247.,
            49. / 176.,
            -5103. / 18656.,
        ],
        &[
            35. / 384.,
            0.,
            500. / 1113.,
            125. / 192.,
            -2187. / 6784.,
            11. / 84.,
        ],
    ];
    let c = [0., 1. / 5., 3. / 10., 4. / 5., 8. / 9., 1., 1.];
    let fifth = [
        35. / 384.,
        0.,
        500. / 1113.,
        125. / 192.,
        -2187. / 6784.,
        11. / 84.,
        0.,
    ];
    let fourth = [
        5179. / 57600.,
        0.,
        7571. / 16695.,
        393. / 640.,
        -92097. / 339200.,
        187. / 2100.,
        1. / 40.,
    ];
    for _ in 0..options.max_steps {
        if t == end {
            return Ok(result);
        }
        if h.abs() > (end - t).abs() {
            h = end - t;
        }
        if t + h == t {
            return Err(Error::Numerical("ODE step underflow".into()));
        }
        for s in 0..7 {
            for j in 0..n {
                stage[j] = y[j]
                    + h * a[s]
                        .iter()
                        .enumerate()
                        .map(|(i, a)| a * k[i][j])
                        .sum::<f64>();
            }
            k[s].fill(f64::NAN);
            system(t + c[s] * h, &stage, &mut k[s]);
            finite(&k[s], n)?;
        }
        let mut error: f64 = 0.;
        for j in 0..n {
            next[j] = y[j] + h * (0..7).map(|s| fifth[s] * k[s][j]).sum::<f64>();
            let e = h
                * (0..7)
                    .map(|s| (fifth[s] - fourth[s]) * k[s][j])
                    .sum::<f64>();
            let scale = options.absolute_tolerance
                + options.relative_tolerance * y[j].abs().max(next[j].abs());
            error = error.max(e.abs() / scale);
        }
        finite(&next, n)?;
        if error <= 1. {
            t = if h == end - t { end } else { t + h };
            y.copy_from_slice(&next);
            result.times.push(t);
            result.states.push(y.clone());
            result.accepted_steps += 1;
        } else {
            result.rejected_steps += 1;
        }
        h *= if error == 0. {
            5.
        } else {
            (0.9 * error.powf(-0.2)).clamp(0.1, 5.)
        };
    }
    if t == end {
        Ok(result)
    } else {
        Err(Error::Numerical("ODE step limit".into()))
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Spectrum {
    pub frequency: Vec<f64>,
    /// One-sided power per bin; sum equals mean squared signal (no detrending).
    pub power: Vec<f64>,
}
pub fn power_spectrum(x: &[f64], sample_rate: f64) -> Result<Spectrum> {
    finite(x, 2)?;
    require(
        sample_rate > 0. && sample_rate.is_finite(),
        "invalid sample rate",
    )?;
    let n = x.len();
    let mut data: Vec<_> = x
        .iter()
        .map(|&re| rustfft::num_complex::Complex { re, im: 0. })
        .collect();
    rustfft::FftPlanner::new()
        .plan_fft_forward(n)
        .process(&mut data);
    let power: Vec<f64> = (0..=n / 2)
        .map(|i| {
            let factor = if i == 0 || (n & 1 == 0 && i == n / 2) {
                1.
            } else {
                2.
            };
            factor * data[i].norm_sqr() / (n as f64).powi(2)
        })
        .collect();
    finite(&power, 1)?;
    Ok(Spectrum {
        frequency: (0..=n / 2)
            .map(|i| (i as f64 / n as f64) * sample_rate)
            .collect(),
        power,
    })
}
/// Valid windows only: output length is n-window+1.
pub fn moving_average(x: &[f64], window: usize) -> Result<Values> {
    finite(x, 1)?;
    require(
        window > 0 && window <= x.len(),
        "invalid moving-average window",
    )?;
    let mut sum = x[..window].iter().sum::<f64>();
    let mut values = Vec::with_capacity(x.len() - window + 1);
    values.push(sum / window as f64);
    for i in window..x.len() {
        sum += x[i] - x[i - window];
        values.push(sum / window as f64);
    }
    finite(&values, 1)?;
    finite(&values, 0)?;
    Ok(Values { values })
}
/// Initial level is x[0]; alpha in (0,1].
pub fn exponential_smoothing(x: &[f64], alpha: f64) -> Result<Values> {
    finite(x, 1)?;
    require(alpha > 0. && alpha <= 1., "invalid smoothing alpha")?;
    let mut level = x[0];
    let values: Vec<f64> = x
        .iter()
        .map(|&v| {
            level = alpha * v + (1. - alpha) * level;
            level
        })
        .collect();
    finite(&values, 0)?;
    Ok(Values { values })
}
