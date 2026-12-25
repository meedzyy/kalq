//! Sample SD; bias-corrected skew and excess kurtosis; two-sided hypothesis tests.
//! Undefined shape statistics are `None`. Missing/non-finite observations are rejected.
use crate::{finite, require, scalar, Error, Result, Scalar};
use faer::{prelude::SolveLstsq, Mat};
use rand::{RngExt, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use serde::Serialize;
use statrs::distribution::{ChiSquared, ContinuousCDF, FisherSnedecor, StudentsT};
#[derive(Debug, Clone, Serialize)]
pub struct Description {
    pub count: usize,
    pub mean: f64,
    pub std: f64,
    pub min: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub max: f64,
    pub skew: Option<f64>,
    pub kurtosis: Option<f64>,
}
pub(crate) fn moments(x: &[f64]) -> (f64, f64) {
    let mut mean = 0.;
    let mut m2 = 0.;
    for (i, &v) in x.iter().enumerate() {
        let d = v - mean;
        mean += d / (i + 1) as f64;
        m2 += d * (v - mean);
    }
    (mean, m2)
}
pub(crate) fn sorted_quantile(x: &[f64], p: f64) -> f64 {
    let h = (x.len() - 1) as f64 * p;
    let i = h.floor() as usize;
    let j = (i + 1).min(x.len() - 1);
    x[i] + (h - i as f64) * (x[j] - x[i])
}
pub fn quantile(x: &[f64], p: f64) -> Result<Scalar> {
    finite(x, 1)?;
    require(
        (0. ..=1.).contains(&p),
        "quantile probability must be in [0,1]",
    )?;
    let mut s = x.to_vec();
    s.sort_by(f64::total_cmp);
    scalar(sorted_quantile(&s, p))
}
pub fn describe(x: &[f64]) -> Result<Description> {
    finite(x, 2)?;
    let n = x.len() as f64;
    let (mean, m2) = moments(x);
    let std = (m2 / (n - 1.)).sqrt();
    let mut s = x.to_vec();
    s.sort_by(f64::total_cmp);
    let m3 = x.iter().map(|v| (v - mean).powi(3)).sum::<f64>();
    let m4 = x.iter().map(|v| (v - mean).powi(4)).sum::<f64>();
    require(
        mean.is_finite() && std.is_finite() && m4.is_finite(),
        "moments overflow",
    )?;
    Ok(Description {
        count: x.len(),
        mean,
        std,
        min: s[0],
        q1: sorted_quantile(&s, 0.25),
        median: sorted_quantile(&s, 0.5),
        q3: sorted_quantile(&s, 0.75),
        max: s[x.len() - 1],
        skew: if n > 2. && std > 0. {
            Some(n * m3 / ((n - 1.) * (n - 2.) * std.powi(3)))
        } else {
            None
        },
        kurtosis: if n > 3. && std > 0. {
            Some(
                n * (n + 1.) * m4 / ((n - 1.) * (n - 2.) * (n - 3.) * std.powi(4))
                    - 3. * (n - 1.).powi(2) / ((n - 2.) * (n - 3.)),
            )
        } else {
            None
        },
    })
}
pub fn pearson(x: &[f64], y: &[f64]) -> Result<Scalar> {
    finite(x, 2)?;
    finite(y, 2)?;
    require(x.len() == y.len(), "length mismatch")?;
    let (mx, vx) = moments(x);
    let (my, vy) = moments(y);
    require(vx > 0. && vy > 0., "constant series")?;
    scalar(
        (x.iter()
            .zip(y)
            .map(|(a, b)| (a - mx) * (b - my))
            .sum::<f64>()
            / (vx.sqrt() * vy.sqrt()))
        .clamp(-1., 1.),
    )
}
fn ranks(x: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..x.len()).collect();
    idx.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    let mut r = vec![0.; x.len()];
    let mut i = 0;
    while i < x.len() {
        let mut j = i + 1;
        while j < x.len() && x[idx[j]] == x[idx[i]] {
            j += 1;
        }
        for k in i..j {
            r[idx[k]] = (i + j - 1) as f64 / 2. + 1.;
        }
        i = j;
    }
    r
}
pub fn spearman(x: &[f64], y: &[f64]) -> Result<Scalar> {
    finite(x, 2)?;
    finite(y, 2)?;
    pearson(&ranks(x), &ranks(y))
}
#[derive(Debug, Clone, Serialize)]
pub struct Regression {
    pub coefs: Vec<f64>,
    pub se: Vec<f64>,
    pub t: Vec<Option<f64>>,
    pub p: Vec<Option<f64>>,
    pub r2: f64,
    pub adj_r2: f64,
    pub residual_df: usize,
}
/// Predictors are columns. The intercept, if requested, is the first coefficient.
pub fn ols(y: &[f64], columns: &[Vec<f64>], intercept: bool) -> Result<Regression> {
    finite(y, 2)?;
    let n = y.len();
    let k = columns.len() + usize::from(intercept);
    require(k > 0 && n > k, "OLS requires residual degrees of freedom")?;
    for c in columns {
        finite(c, n)?;
        require(c.len() == n, "predictor length mismatch")?;
    }
    let a = Mat::from_fn(n, k, |i, j| {
        if intercept && j == 0 {
            1.
        } else {
            columns[j - usize::from(intercept)][i]
        }
    });
    let qr = a.qr();
    let r = qr.R();
    let scale = (0..k).map(|j| r[(j, j)].abs()).fold(0., f64::max);
    require(
        (0..k).all(|j| r[(j, j)].abs() > scale * f64::EPSILON * n as f64),
        "rank-deficient design",
    )?;
    let b = Mat::from_fn(n, 1, |i, _| y[i]);
    let coef = qr.solve_lstsq(&b);
    let coefs: Vec<_> = (0..k).map(|j| coef[(j, 0)]).collect();
    let rss = (0..n)
        .map(|i| (y[i] - (0..k).map(|j| a[(i, j)] * coefs[j]).sum::<f64>()).powi(2))
        .sum::<f64>();
    let df = n - k;
    let sigma = rss / df as f64;
    // Invert triangular R using back substitution; covariance = sigma² R⁻¹R⁻ᵀ.
    let mut inv = Mat::zeros(k, k);
    for col in 0..k {
        for i in (0..k).rev() {
            let sum = ((i + 1)..k).map(|j| r[(i, j)] * inv[(j, col)]).sum::<f64>();
            inv[(i, col)] = (f64::from(i == col) - sum) / r[(i, i)];
        }
    }
    let se: Vec<_> = (0..k)
        .map(|i| (sigma * (0..k).map(|j| inv[(i, j)].powi(2)).sum::<f64>()).sqrt())
        .collect();
    let dist = StudentsT::new(0., 1., df as f64).map_err(|e| Error::Numerical(e.to_string()))?;
    let t: Vec<_> = coefs
        .iter()
        .zip(&se)
        .map(|(b, s)| if *s > 0. { Some(b / s) } else { None })
        .collect();
    let p = t.iter().map(|t| t.map(|t| 2. * dist.sf(t.abs()))).collect();
    let tss = if intercept {
        moments(y).1
    } else {
        y.iter().map(|v| v * v).sum()
    };
    require(tss > 0., "constant response has undefined R²")?;
    let r2 = scalar(1. - rss / tss)?.value;
    finite(&coefs, k)?;
    finite(&se, k)?;
    Ok(Regression {
        coefs,
        se,
        t,
        p,
        r2,
        adj_r2: 1. - (1. - r2) * (n - usize::from(intercept)) as f64 / df as f64,
        residual_df: df,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct TestResult {
    pub statistic: f64,
    pub df: f64,
    pub p: f64,
}
fn t_result(t: f64, df: f64) -> Result<TestResult> {
    require(
        t.is_finite() && df > 0. && df.is_finite(),
        "undefined t statistic",
    )?;
    let d = StudentsT::new(0., 1., df).map_err(|e| Error::Numerical(e.to_string()))?;
    Ok(TestResult {
        statistic: t,
        df,
        p: 2. * d.sf(t.abs()),
    })
}
pub fn t_test_one_sample(x: &[f64], mu: f64) -> Result<TestResult> {
    finite(x, 2)?;
    require(mu.is_finite(), "non-finite mean")?;
    let (m, v) = moments(x);
    t_result(
        (m - mu) / (v / ((x.len() - 1) * x.len()) as f64).sqrt(),
        (x.len() - 1) as f64,
    )
}
pub fn t_test_welch(x: &[f64], y: &[f64]) -> Result<TestResult> {
    finite(x, 2)?;
    finite(y, 2)?;
    let (a, va) = moments(x);
    let (b, vb) = moments(y);
    let va = va / ((x.len() - 1) * x.len()) as f64;
    let vb = vb / ((y.len() - 1) * y.len()) as f64;
    t_result(
        (a - b) / (va + vb).sqrt(),
        (va + vb).powi(2) / (va * va / (x.len() - 1) as f64 + vb * vb / (y.len() - 1) as f64),
    )
}
pub fn t_test_paired(x: &[f64], y: &[f64]) -> Result<TestResult> {
    require(x.len() == y.len(), "length mismatch")?;
    finite(x, 2)?;
    finite(y, 2)?;
    t_test_one_sample(&x.iter().zip(y).map(|(a, b)| a - b).collect::<Vec<_>>(), 0.)
}
pub fn chi_square(table: &[Vec<f64>]) -> Result<TestResult> {
    require(
        table.len() >= 2 && table[0].len() >= 2,
        "table must be at least 2x2",
    )?;
    let cols = table[0].len();
    for row in table {
        finite(row, cols)?;
        require(
            row.len() == cols && row.iter().all(|v| *v >= 0.),
            "invalid count table",
        )?;
    }
    let rows: Vec<f64> = table.iter().map(|r| r.iter().sum()).collect();
    let sums: Vec<f64> = (0..cols)
        .map(|j| table.iter().map(|r| r[j]).sum())
        .collect();
    let total = rows.iter().sum::<f64>();
    require(
        rows.iter().chain(&sums).all(|v| *v > 0.) && total.is_finite(),
        "zero margin or overflowing total",
    )?;
    let mut statistic = 0.;
    for (i, row) in table.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            let e = rows[i] * (sums[j] / total);
            statistic += (v - e).powi(2) / e;
        }
    }
    let statistic = scalar(statistic)?.value;
    let df = ((table.len() - 1) * (cols - 1)) as f64;
    Ok(TestResult {
        statistic,
        df,
        p: ChiSquared::new(df).unwrap().sf(statistic),
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct AnovaResult {
    pub statistic: f64,
    pub df_between: usize,
    pub df_within: usize,
    pub p: f64,
}
pub fn anova(groups: &[&[f64]]) -> Result<AnovaResult> {
    require(groups.len() >= 2, "need two groups")?;
    for g in groups {
        finite(g, 1)?;
    }
    let n = groups.iter().map(|g| g.len()).sum::<usize>();
    require(n > groups.len(), "no residual degrees of freedom")?;
    let mean = groups.iter().flat_map(|g| g.iter()).sum::<f64>() / n as f64;
    let mut between = 0.;
    let mut within = 0.;
    for g in groups {
        let (m, v) = moments(g);
        between += g.len() as f64 * (m - mean).powi(2);
        within += v;
    }
    require(within > 0., "zero within-group variance")?;
    let a = groups.len() - 1;
    let b = n - groups.len();
    let statistic = scalar((between / a as f64) / (within / b as f64))?.value;
    Ok(AnovaResult {
        statistic,
        df_between: a,
        df_within: b,
        p: FisherSnedecor::new(a as f64, b as f64)
            .unwrap()
            .sf(statistic),
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Histogram {
    pub edges: Vec<f64>,
    pub counts: Vec<usize>,
}
/// Freedman–Diaconis widths; sqrt(n) bins when IQR is zero; one bin for constants.
pub fn histogram(x: &[f64]) -> Result<Histogram> {
    finite(x, 1)?;
    let mut s = x.to_vec();
    s.sort_by(f64::total_cmp);
    let lo = s[0];
    let hi = s[s.len() - 1];
    if lo == hi {
        return Ok(Histogram {
            edges: vec![lo, hi],
            counts: vec![x.len()],
        });
    }
    let width =
        2. * (sorted_quantile(&s, 0.75) - sorted_quantile(&s, 0.25)) / (x.len() as f64).cbrt();
    let bins = if width > 0. {
        ((hi - lo) / width).ceil() as usize
    } else {
        (x.len() as f64).sqrt().ceil() as usize
    }
    .clamp(1, x.len());
    let step = (hi - lo) / bins as f64;
    require(step.is_finite() && step > 0., "histogram range overflow")?;
    let mut counts = vec![0; bins];
    for v in x {
        counts[(((v - lo) / step) as usize).min(bins - 1)] += 1;
    }
    Ok(Histogram {
        edges: (0..=bins)
            .map(|i| if i == bins { hi } else { lo + i as f64 * step })
            .collect(),
        counts,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct ConfidenceInterval {
    pub estimate: f64,
    pub lower: f64,
    pub upper: f64,
    pub confidence: f64,
}
/// Seeded percentile bootstrap. Reuses a single resampling buffer.
pub fn bootstrap_ci<F: Fn(&[f64]) -> f64>(
    x: &[f64],
    replicates: usize,
    confidence: f64,
    seed: u64,
    statistic: F,
) -> Result<ConfidenceInterval> {
    finite(x, 2)?;
    require(
        replicates >= 2 && confidence > 0. && confidence < 1.,
        "invalid bootstrap settings",
    )?;
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
    let mut buffer = vec![0.; x.len()];
    let mut estimates = Vec::with_capacity(replicates);
    for _ in 0..replicates {
        for v in &mut buffer {
            *v = x[rng.random_range(0..x.len())];
        }
        estimates.push(statistic(&buffer));
    }
    finite(&estimates, replicates)?;
    estimates.sort_by(f64::total_cmp);
    let estimate = scalar(statistic(x))?.value;
    let alpha = (1. - confidence) / 2.;
    Ok(ConfidenceInterval {
        estimate,
        lower: sorted_quantile(&estimates, alpha),
        upper: sorted_quantile(&estimates, 1. - alpha),
        confidence,
    })
}

/// OLS with classical or HC0–HC3 sandwich covariance. Robust p-values use normal tails.
pub fn ols_covariance(
    y: &[f64],
    columns: &[Vec<f64>],
    intercept: bool,
    kind: &str,
) -> Result<Regression> {
    let mut result = ols(y, columns, intercept)?;
    if kind == "ordinary" {
        return Ok(result);
    }
    require(
        matches!(kind, "hc0" | "hc1" | "hc2" | "hc3"),
        "unknown covariance estimator",
    )?;
    let (n, k) = (y.len(), result.coefs.len());
    let a = Mat::from_fn(n, k, |i, j| {
        if intercept && j == 0 {
            1.
        } else {
            columns[j - usize::from(intercept)][i]
        }
    });
    let qr = a.qr();
    let r = qr.R();
    let mut inverse = Mat::zeros(k, k);
    for col in 0..k {
        for i in (0..k).rev() {
            inverse[(i, col)] = (f64::from(i == col)
                - ((i + 1)..k)
                    .map(|j| r[(i, j)] * inverse[(j, col)])
                    .sum::<f64>())
                / r[(i, i)];
        }
    }
    let gram = Mat::from_fn(k, k, |i, j| {
        (0..k)
            .map(|l| inverse[(i, l)] * inverse[(j, l)])
            .sum::<f64>()
    });
    let pinv = Mat::from_fn(k, n, |j, i| {
        (0..k).map(|l| gram[(j, l)] * a[(i, l)]).sum::<f64>()
    });
    let mut variances = vec![0.; k];
    for i in 0..n {
        let residual = y[i] - (0..k).map(|j| a[(i, j)] * result.coefs[j]).sum::<f64>();
        let h = (0..k).map(|j| a[(i, j)] * pinv[(j, i)]).sum::<f64>();
        let weight = match kind {
            "hc1" => n as f64 / (n - k) as f64,
            "hc2" => 1. / (1. - h),
            "hc3" => 1. / (1. - h).powi(2),
            _ => 1.,
        };
        require(weight.is_finite(), "unit leverage")?;
        for j in 0..k {
            variances[j] += residual.powi(2) * weight * pinv[(j, i)].powi(2);
        }
    }
    result.se = variances.iter().map(|v| v.sqrt()).collect();
    let normal = statrs::distribution::Normal::new(0., 1.).unwrap();
    result.t = result
        .coefs
        .iter()
        .zip(&result.se)
        .map(|(b, s)| if *s > 0. { Some(b / s) } else { None })
        .collect();
    result.p = result
        .t
        .iter()
        .map(|t| t.map(|v| 2. * normal.sf(v.abs())))
        .collect();
    Ok(result)
}
/// Huber T (1.345), MAD scale, iteratively reweighted least squares.
pub fn huber(y: &[f64], columns: &[Vec<f64>], intercept: bool) -> Result<Regression> {
    let mut result = ols(y, columns, intercept)?;
    let (n, k) = (y.len(), result.coefs.len());
    let original_sigma = (1. - result.r2) * moments(y).1 / (n - k) as f64;
    let a = Mat::from_fn(n, k, |i, j| {
        if intercept && j == 0 {
            1.
        } else {
            columns[j - usize::from(intercept)][i]
        }
    });
    for _ in 0..500 {
        let residual: Vec<_> = (0..n)
            .map(|i| y[i] - (0..k).map(|j| a[(i, j)] * result.coefs[j]).sum::<f64>())
            .collect();
        let abs: Vec<_> = residual.iter().map(|r| r.abs()).collect();
        let scale = quantile(&abs, 0.5)?.value / 0.6744897501960817;
        if scale < 1e-14 {
            break;
        }
        let weights: Vec<_> = residual
            .iter()
            .map(|r| (1.345 * scale / r.abs()).min(1.).sqrt())
            .collect();
        let aw = Mat::from_fn(n, k, |i, j| a[(i, j)] * weights[i]);
        let yw = Mat::from_fn(n, 1, |i, _| y[i] * weights[i]);
        let b = aw.qr().solve_lstsq(yw);
        let delta = (0..k)
            .map(|j| (b[(j, 0)] - result.coefs[j]).abs())
            .fold(0., f64::max);
        for j in 0..k {
            result.coefs[j] = b[(j, 0)];
        }
        if delta < 1e-10 {
            break;
        }
    }
    // Huber H1 covariance, including the finite-sample psi-derivative correction.
    let residual: Vec<_> = (0..n)
        .map(|i| y[i] - (0..k).map(|j| a[(i, j)] * result.coefs[j]).sum::<f64>())
        .collect();
    let abs: Vec<_> = residual.iter().map(|r| r.abs()).collect();
    let scale = quantile(&abs, 0.5)?.value / 0.6744897501960817;
    if scale > 1e-14 && original_sigma > 0. {
        let psi2 = residual
            .iter()
            .map(|r| (r / scale).clamp(-1.345, 1.345).powi(2))
            .sum::<f64>();
        let m = residual
            .iter()
            .filter(|r| (**r / scale).abs() <= 1.345)
            .count() as f64
            / n as f64;
        require(m > 0., "Huber covariance undefined")?;
        let correction = 1. + k as f64 / n as f64 * (m - m * m) / (m * m);
        let factor = correction.powi(2) * psi2 * scale * scale / ((n - k) as f64 * m * m);
        for se in &mut result.se {
            *se *= (factor / original_sigma).sqrt();
        }
    } else {
        result.se = vec![0.; k];
    }
    let normal = statrs::distribution::Normal::new(0., 1.).unwrap();
    result.t = result
        .coefs
        .iter()
        .zip(&result.se)
        .map(|(b, s)| if *s > 0. { Some(b / s) } else { None })
        .collect();
    result.p = result
        .t
        .iter()
        .map(|t| t.map(|v| 2. * normal.sf(v.abs())))
        .collect();
    let rss = (0..n)
        .map(|i| (y[i] - (0..k).map(|j| a[(i, j)] * result.coefs[j]).sum::<f64>()).powi(2))
        .sum::<f64>();
    result.r2 = 1. - rss / moments(y).1;
    result.adj_r2 = 1. - (1. - result.r2) * (n - usize::from(intercept)) as f64 / (n - k) as f64;
    Ok(result)
}
