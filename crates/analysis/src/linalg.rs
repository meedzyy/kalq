//! Thin SVD and centred, unscaled PCA. Matrices are rows by columns.
use crate::{finite, require, Error, Result};
use faer::Mat;
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct Svd {
    pub u: Vec<Vec<f64>>,
    pub singular_values: Vec<f64>,
    pub vt: Vec<Vec<f64>>,
}
pub fn svd(rows: &[Vec<f64>]) -> Result<Svd> {
    require(!rows.is_empty() && !rows[0].is_empty(), "empty matrix")?;
    let (n, p) = (rows.len(), rows[0].len());
    for row in rows {
        finite(row, p)?;
        require(row.len() == p, "ragged matrix")?;
    }
    let a = Mat::from_fn(n, p, |i, j| rows[i][j]);
    let s = a
        .thin_svd()
        .map_err(|e| Error::Numerical(format!("SVD: {e:?}")))?;
    let k = n.min(p);
    let mut u: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..k).map(|j| s.U()[(i, j)]).collect())
        .collect();
    let mut vt: Vec<Vec<f64>> = (0..k)
        .map(|i| (0..p).map(|j| s.V()[(j, i)]).collect())
        .collect();
    // Fix sign indeterminacy using the largest absolute loading.
    for j in 0..k {
        let pivot = (0..p)
            .max_by(|&a, &b| vt[j][a].abs().total_cmp(&vt[j][b].abs()))
            .unwrap();
        if vt[j][pivot] < 0. {
            for x in &mut vt[j] {
                *x = -*x;
            }
            for row in &mut u {
                row[j] = -row[j];
            }
        }
    }
    Ok(Svd {
        u,
        vt,
        singular_values: (0..k).map(|i| s.S()[i]).collect(),
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Pca {
    pub means: Vec<f64>,
    pub loadings: Vec<Vec<f64>>,
    pub explained_variance: Vec<f64>,
    pub explained_variance_ratio: Vec<f64>,
    pub scores: Vec<Vec<f64>>,
}
/// Input is columns-major; loadings are components by input columns.
pub fn pca(columns: &[Vec<f64>], k: Option<usize>) -> Result<Pca> {
    require(!columns.is_empty(), "no columns")?;
    let n = columns[0].len();
    require(n >= 2, "PCA needs two observations")?;
    for c in columns {
        finite(c, n)?;
        require(c.len() == n, "length mismatch")?;
    }
    let k = k.unwrap_or(n.min(columns.len()));
    require(
        k > 0 && k <= n.min(columns.len()),
        "invalid component count",
    )?;
    let means: Vec<_> = columns.iter().map(|c| crate::stats::moments(c).0).collect();
    let rows: Vec<_> = (0..n)
        .map(|i| columns.iter().zip(&means).map(|(c, m)| c[i] - m).collect())
        .collect();
    let s = svd(&rows)?;
    let variance: Vec<_> = s
        .singular_values
        .iter()
        .map(|v| v * v / (n - 1) as f64)
        .collect();
    let total: f64 = variance.iter().sum();
    require(total > 0., "constant matrix")?;
    Ok(Pca {
        means,
        loadings: s.vt[..k].to_vec(),
        explained_variance: variance[..k].to_vec(),
        explained_variance_ratio: variance[..k].iter().map(|v| v / total).collect(),
        scores: s
            .u
            .iter()
            .map(|r| (0..k).map(|j| r[j] * s.singular_values[j]).collect())
            .collect(),
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Forecast {
    pub year: f64,
    pub kt: f64,
    pub lower: f64,
    pub upper: f64,
    pub rates: Vec<f64>,
}
#[derive(Debug, Clone, Serialize)]
pub struct LeeCarter {
    pub ages: Vec<f64>,
    pub years: Vec<f64>,
    pub ax: Vec<f64>,
    pub bx: Vec<f64>,
    pub kt: Vec<f64>,
    pub drift: f64,
    pub sigma: f64,
    pub forecast: Vec<Forecast>,
}
/// Complete rectangular panels only, positive deaths/exposure; no implicit zero imputation.
pub fn leecarter(
    age: &[f64],
    year: &[f64],
    deaths: &[f64],
    exposure: &[f64],
    horizon: usize,
    refit: bool,
) -> Result<LeeCarter> {
    finite(age, 6)?;
    let n = age.len();
    for c in [year, deaths, exposure] {
        finite(c, n)?;
        require(c.len() == n, "length mismatch")?;
    }
    require(horizon <= 10000, "forecast horizon too large")?;
    let mut ages = age.to_vec();
    ages.sort_by(f64::total_cmp);
    ages.dedup();
    let mut years = year.to_vec();
    years.sort_by(f64::total_cmp);
    years.dedup();
    let (a, t) = (ages.len(), years.len());
    require(
        a >= 2 && t >= 3 && a * t == n,
        "complete age/year panel required",
    )?;
    require(
        years.windows(2).all(|w| (w[1] - w[0] - 1.).abs() < 1e-8),
        "years must be consecutive",
    )?;
    let mut logs = vec![vec![f64::NAN; t]; a];
    let mut ds = vec![vec![0.; t]; a];
    let mut es = ds.clone();
    for i in 0..n {
        require(
            deaths[i] > 0. && exposure[i] > 0.,
            "positive deaths and exposure required",
        )?;
        let x = ages.binary_search_by(|v| v.total_cmp(&age[i])).unwrap();
        let y = years.binary_search_by(|v| v.total_cmp(&year[i])).unwrap();
        require(logs[x][y].is_nan(), "duplicate age/year cell")?;
        logs[x][y] = (deaths[i] / exposure[i]).ln();
        ds[x][y] = deaths[i];
        es[x][y] = exposure[i];
    }
    let mut ax: Vec<_> = logs.iter().map(|r| crate::stats::moments(r).0).collect();
    for (r, m) in logs.iter_mut().zip(&ax) {
        for v in r {
            *v -= m;
        }
    }
    let s = svd(&logs)?;
    let sum: f64 = s.u.iter().map(|r| r[0]).sum();
    require(
        sum.abs() > 1e-12 && s.singular_values[0] > 1e-12,
        "unidentifiable mortality trend",
    )?;
    let bx: Vec<_> = s.u.iter().map(|r| r[0] / sum).collect();
    let mut kt: Vec<_> = s.vt[0]
        .iter()
        .map(|v| v * s.singular_values[0] * sum)
        .collect();
    if refit {
        for (j, k) in kt.iter_mut().enumerate() {
            let target: f64 = ds.iter().map(|r| r[j]).sum();
            for _ in 0..100 {
                let mut value = 0.;
                let mut deriv = 0.;
                for i in 0..a {
                    let d = es[i][j] * (ax[i] + bx[i] * *k).exp();
                    value += d;
                    deriv += bx[i] * d;
                }
                require(deriv.abs() > 1e-14, "deaths matching derivative vanishes")?;
                let step = ((value - target) / deriv).clamp(-10., 10.);
                *k -= step;
                if step.abs() < 1e-10 {
                    break;
                }
            }
        }
    }
    let mean = crate::stats::moments(&kt).0;
    for k in &mut kt {
        *k -= mean;
    }
    for i in 0..a {
        ax[i] += bx[i] * mean;
    }
    let drift = (kt[t - 1] - kt[0]) / (t - 1) as f64;
    let sigma = (kt
        .windows(2)
        .map(|w| (w[1] - w[0] - drift).powi(2))
        .sum::<f64>()
        / (t - 2) as f64)
        .sqrt();
    let forecast = (1..=horizon)
        .map(|h| {
            let h = h as f64;
            let k = kt[t - 1] + drift * h;
            let width = 1.959963984540054 * sigma * (h + h * h / (t - 1) as f64).sqrt();
            Forecast {
                year: years[t - 1] + h,
                kt: k,
                lower: k - width,
                upper: k + width,
                rates: (0..a).map(|i| (ax[i] + bx[i] * k).exp()).collect(),
            }
        })
        .collect();
    Ok(LeeCarter {
        ages,
        years,
        ax,
        bx,
        kt,
        drift,
        sigma,
        forecast,
    })
}
