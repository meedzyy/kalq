//! Adaptive embedded Gauss 7 / Kronrod 15 integration with bounded work.
use crate::{expression::parse_model, require, Error, Result};
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct Integral {
    pub value: f64,
    pub absolute_error: f64,
    pub evaluations: usize,
}
pub fn integrate(expr: &str, from: f64, to: f64, tolerance: f64) -> Result<Integral> {
    require(
        from.is_finite() && to.is_finite() && tolerance.is_finite() && tolerance > 0.,
        "invalid integration bounds/tolerance",
    )?;
    let ast = parse_model(expr, &["x".into()])?;
    let (lo, hi, sign) = if from <= to {
        (from, to, 1.)
    } else {
        (to, from, -1.)
    };
    let mut stack = vec![(lo, hi, tolerance, 0)];
    let (mut value, mut error, mut evaluations) = (0., 0., 0);
    const X: [f64; 8] = [
        0.9914553711208126,
        0.9491079123427585,
        0.8648644233597691,
        0.7415311855993945,
        0.5860872354676911,
        0.4058451513773972,
        0.2077849550078985,
        0.,
    ];
    const W: [f64; 8] = [
        0.02293532201052922,
        0.06309209262997855,
        0.1047900103222502,
        0.1406532597155259,
        0.1690047266392679,
        0.1903505780647854,
        0.2044329400752989,
        0.2094821410847278,
    ];
    const G: [f64; 4] = [
        0.1294849661688697,
        0.2797053914892767,
        0.3818300505051189,
        0.4179591836734694,
    ];
    while let Some((a, b, tol, depth)) = stack.pop() {
        let mid = a + (b - a) / 2.;
        let half = (b - a) / 2.;
        let center = ast.eval(&[mid]);
        let mut k = W[7] * center;
        let mut g = G[3] * center;
        for j in 0..7 {
            let v = ast.eval(&[mid - half * X[j]]) + ast.eval(&[mid + half * X[j]]);
            k += W[j] * v;
            if j % 2 == 1 {
                g += G[j / 2] * v;
            }
        }
        evaluations += 15;
        require(k.is_finite() && g.is_finite(), "non-finite integrand")?;
        k *= half;
        g *= half;
        let e = (k - g).abs();
        if e <= (tol * (1. + k.abs())).max(50. * f64::EPSILON * k.abs()) {
            value += k;
            error += e;
        } else {
            if depth >= 40 || evaluations > 1_000_000 {
                return Err(Error::Numerical("quadrature did not converge".into()));
            }
            stack.push((mid, b, tol / 2., depth + 1));
            stack.push((a, mid, tol / 2., depth + 1));
        }
    }
    require(
        error <= tolerance * (1. + value.abs()),
        "requested tolerance below quadrature error",
    )?;
    Ok(Integral {
        value: value * sign,
        absolute_error: error,
        evaluations,
    })
}
