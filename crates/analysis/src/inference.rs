//! Paired bootstrap and two-sided Monte Carlo permutation tests, serial seeded stream.
use crate::{
    finite, require,
    stats::{moments, sorted_quantile, ConfidenceInterval},
    Result,
};
use rand::{seq::SliceRandom, RngExt, SeedableRng};
use rand_xoshiro::Xoshiro256PlusPlus;
use serde::Serialize;
use statrs::distribution::{ContinuousCDF, Normal};
fn statistic(x: &[f64], y: Option<&[f64]>, kind: &str) -> Result<f64> {
    Ok(match kind {
        "mean" => moments(x).0,
        "median" => crate::stats::quantile(x, 0.5)?.value,
        "ratio" => {
            let y = y.ok_or_else(|| crate::Error::Invalid("ratio needs y".into()))?;
            let d = moments(y).0;
            require(d != 0., "zero denominator")?;
            moments(x).0 / d
        }
        "slope" => {
            let y = y.ok_or_else(|| crate::Error::Invalid("slope needs y".into()))?;
            let (mx, vx) = moments(x);
            let my = moments(y).0;
            require(vx > 0., "constant predictor")?;
            x.iter()
                .zip(y)
                .map(|(a, b)| (a - mx) * (b - my))
                .sum::<f64>()
                / vx
        }
        _ => return Err(crate::Error::Invalid("unknown statistic".into())),
    })
}
#[allow(clippy::too_many_arguments)]
pub fn bootstrap(
    x: &[f64],
    y: Option<&[f64]>,
    kind: &str,
    method: &str,
    replicates: usize,
    confidence: f64,
    seed: u64,
) -> Result<ConfidenceInterval> {
    finite(x, 3)?;
    if let Some(y) = y {
        finite(y, x.len())?;
        require(y.len() == x.len(), "paired lengths differ")?;
    }
    require(
        (2..=10_000_000).contains(&replicates) && confidence > 0. && confidence < 1.,
        "invalid bootstrap settings",
    )?;
    require(
        matches!(method, "percentile" | "bca"),
        "unknown interval method",
    )?;
    let estimate = statistic(x, y, kind)?;
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
    let mut bx = vec![0.; x.len()];
    let mut by = bx.clone();
    let mut samples = Vec::with_capacity(replicates);
    let mut attempts = 0;
    while samples.len() < replicates {
        attempts += 1;
        require(attempts <= replicates * 100, "too many undefined resamples")?;
        for j in 0..x.len() {
            let i = rng.random_range(0..x.len());
            bx[j] = x[i];
            if let Some(y) = y {
                by[j] = y[i];
            }
        }
        if let Ok(v) = statistic(&bx, y.map(|_| by.as_slice()), kind) {
            samples.push(v);
        }
    }
    finite(&samples, replicates)?;
    samples.sort_by(f64::total_cmp);
    let alpha = (1. - confidence) / 2.;
    let (mut lo, mut hi) = (alpha, 1. - alpha);
    if method == "bca" {
        let normal = Normal::new(0., 1.).unwrap();
        let less = samples.iter().filter(|v| **v < estimate).count() as f64;
        let ties = samples.iter().filter(|v| **v == estimate).count() as f64;
        let z0 = normal.inverse_cdf(
            ((less + ties / 2.) / replicates as f64)
                .clamp(0.5 / replicates as f64, 1. - 0.5 / replicates as f64),
        );
        let mut jack = Vec::with_capacity(x.len());
        for skip in 0..x.len() {
            for i in 0..x.len() - 1 {
                let j = i + usize::from(i >= skip);
                bx[i] = x[j];
                if let Some(y) = y {
                    by[i] = y[j];
                }
            }
            jack.push(statistic(
                &bx[..x.len() - 1],
                y.map(|_| &by[..x.len() - 1]),
                kind,
            )?);
        }
        let m = moments(&jack).0;
        let s2 = jack.iter().map(|v| (m - v).powi(2)).sum::<f64>();
        let acceleration = if s2 > 0. {
            jack.iter().map(|v| (m - v).powi(3)).sum::<f64>() / (6. * s2.powf(1.5))
        } else {
            0.
        };
        let adjust = |p| {
            let z = z0 + normal.inverse_cdf(p);
            normal.cdf(z0 + z / (1. - acceleration * z))
        };
        lo = adjust(lo);
        hi = adjust(hi);
    }
    Ok(ConfidenceInterval {
        estimate,
        lower: sorted_quantile(&samples, lo),
        upper: sorted_quantile(&samples, hi),
        confidence,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Permutation {
    pub statistic: f64,
    pub p: f64,
    pub replicates: usize,
    pub seed: u64,
}
pub fn permutation(
    x: &[f64],
    y: &[f64],
    kind: &str,
    replicates: usize,
    seed: u64,
) -> Result<Permutation> {
    finite(x, 2)?;
    finite(y, 2)?;
    require(
        replicates > 0 && replicates <= 10_000_000,
        "invalid replicate count",
    )?;
    let correlation = kind == "correlation";
    if correlation {
        require(x.len() == y.len(), "correlation requires paired data")?;
    }
    let eval = |a: &[f64], b: &[f64]| -> Result<f64> {
        if correlation {
            Ok(crate::stats::pearson(a, b)?.value)
        } else {
            Ok(statistic(a, None, kind)? - statistic(b, None, kind)?)
        }
    };
    let observed = eval(x, y)?;
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
    let mut pool = if correlation {
        y.to_vec()
    } else {
        x.iter().chain(y).copied().collect()
    };
    let mut extreme = 0;
    for _ in 0..replicates {
        pool.shuffle(&mut rng);
        let v = if correlation {
            eval(x, &pool)?
        } else {
            eval(&pool[..x.len()], &pool[x.len()..])?
        };
        if v.abs() >= observed.abs() - 1e-14 {
            extreme += 1;
        }
    }
    Ok(Permutation {
        statistic: observed,
        p: (extreme + 1) as f64 / (replicates + 1) as f64,
        replicates,
        seed,
    })
}

/// Permute binary group labels while preserving paired predictors/responses.
pub fn permutation_slopes(
    x: &[f64],
    y: &[f64],
    groups: &[f64],
    replicates: usize,
    seed: u64,
) -> Result<Permutation> {
    finite(x, 4)?;
    finite(y, x.len())?;
    finite(groups, x.len())?;
    require(
        y.len() == x.len()
            && groups.len() == x.len()
            && groups.iter().all(|v| *v == 0. || *v == 1.),
        "binary groups and equal paired lengths required",
    )?;
    require(
        (1..=10_000_000).contains(&replicates),
        "invalid replicate count",
    )?;
    let mut buffers = [
        Vec::with_capacity(x.len()),
        Vec::with_capacity(x.len()),
        Vec::with_capacity(x.len()),
        Vec::with_capacity(x.len()),
    ];
    let mut eval = |labels: &[f64]| -> Result<f64> {
        for b in &mut buffers {
            b.clear();
        }
        for i in 0..x.len() {
            let j = 2 * labels[i] as usize;
            buffers[j].push(x[i]);
            buffers[j + 1].push(y[i]);
        }
        require(
            buffers[0].len() >= 2 && buffers[2].len() >= 2,
            "each group needs two observations",
        )?;
        Ok(statistic(&buffers[2], Some(&buffers[3]), "slope")?
            - statistic(&buffers[0], Some(&buffers[1]), "slope")?)
    };
    let observed = eval(groups)?;
    let mut labels = groups.to_vec();
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
    let (mut extreme, mut accepted, mut attempts) = (0, 0, 0);
    while accepted < replicates {
        attempts += 1;
        require(
            attempts <= replicates * 100,
            "too many undefined permutations",
        )?;
        labels.shuffle(&mut rng);
        if let Ok(v) = eval(&labels) {
            accepted += 1;
            if v.abs() >= observed.abs() - 1e-14 {
                extreme += 1;
            }
        }
    }
    Ok(Permutation {
        statistic: observed,
        p: (extreme + 1) as f64 / (replicates + 1) as f64,
        replicates,
        seed,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct EmpiricalProduct {
    pub mean: f64,
    pub median: f64,
    pub lower: f64,
    pub upper: f64,
    pub bootstrap_replicates: usize,
    pub draws: usize,
    pub seed: u64,
}
/// Paired bootstrap slopes, followed by independent empirical slope × predictor draws.
pub fn empirical_product(
    x: &[f64],
    y: &[f64],
    replicates: usize,
    draws: usize,
    seed: u64,
) -> Result<EmpiricalProduct> {
    finite(x, 3)?;
    finite(y, x.len())?;
    require(x.len() == y.len(), "paired lengths differ")?;
    require(
        (2..=10_000_000).contains(&replicates) && (2..=10_000_000).contains(&draws),
        "invalid simulation size",
    )?;
    let mut rng = Xoshiro256PlusPlus::seed_from_u64(seed);
    let (mut bx, mut by) = (vec![0.; x.len()], vec![0.; x.len()]);
    let mut slopes = Vec::with_capacity(replicates);
    let mut attempts = 0;
    while slopes.len() < replicates {
        attempts += 1;
        require(attempts <= replicates * 100, "too many undefined resamples")?;
        for j in 0..x.len() {
            let i = rng.random_range(0..x.len());
            bx[j] = x[i];
            by[j] = y[i];
        }
        if let Ok(slope) = statistic(&bx, Some(&by), "slope") {
            slopes.push(slope);
        }
    }
    let mut products: Vec<_> = (0..draws)
        .map(|_| slopes[rng.random_range(0..replicates)] * x[rng.random_range(0..x.len())])
        .collect();
    finite(&products, draws)?;
    let mean = moments(&products).0;
    products.sort_by(f64::total_cmp);
    Ok(EmpiricalProduct {
        mean,
        median: sorted_quantile(&products, 0.5),
        lower: sorted_quantile(&products, 0.025),
        upper: sorted_quantile(&products, 0.975),
        bootstrap_replicates: replicates,
        draws,
        seed,
    })
}
