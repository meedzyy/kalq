//! Deterministic fixed-block simulation. Loss VaR is type-7; TVaR integrates the
//! empirical upper tail with fractional mass at the cutoff (not a >=VaR average).
use crate::{finite, require, Error, Result};
use rand::{seq::SliceRandom, RngExt, SeedableRng};
use rand_distr::{self as rd, Distribution as Sample};
use rand_xoshiro::Xoshiro256PlusPlus;
use rayon::prelude::*;
use serde::Serialize;
use statrs::distribution::{self as sd, ContinuousCDF, DiscreteCDF};
const BLOCK: usize = 65_536;
#[derive(Debug, Clone, Copy, Serialize)]
pub enum Distribution {
    Normal {
        mean: f64,
        std: f64,
    },
    Lognormal {
        mu: f64,
        sigma: f64,
    },
    Uniform {
        low: f64,
        high: f64,
    },
    Triangular {
        low: f64,
        mode: f64,
        high: f64,
    },
    Pert {
        low: f64,
        mode: f64,
        high: f64,
        lambda: f64,
    },
    Exponential {
        rate: f64,
    },
    Gamma {
        shape: f64,
        scale: f64,
    },
    Beta {
        alpha: f64,
        beta: f64,
    },
    Poisson {
        lambda: f64,
    },
    Binomial {
        n: u64,
        p: f64,
    },
    StudentT {
        df: f64,
    },
    Weibull {
        scale: f64,
        shape: f64,
    },
    Pareto {
        scale: f64,
        shape: f64,
    },
}
fn err(e: impl std::fmt::Display) -> Error {
    Error::Invalid(e.to_string())
}
macro_rules! make {
    ($ctor:expr) => {
        $ctor.map_err(err)?
    };
}
enum Sampler {
    Normal(rd::Normal<f64>),
    Lognormal(rd::LogNormal<f64>),
    Uniform(f64, f64),
    Triangular(rd::Triangular<f64>),
    Pert(rd::Beta<f64>, f64, f64),
    Exponential(rd::Exp<f64>),
    Gamma(rd::Gamma<f64>),
    Beta(rd::Beta<f64>),
    Poisson(rd::Poisson<f64>),
    Binomial(rd::Binomial),
    StudentT(rd::StudentT<f64>),
    Weibull(rd::Weibull<f64>),
    Pareto(rd::Pareto<f64>),
}
impl Distribution {
    fn compile(self) -> Result<Sampler> {
        use Distribution::*;
        let values = match self {
            Normal { mean, std } => vec![mean, std],
            Lognormal { mu, sigma } => vec![mu, sigma],
            Uniform { low, high } => vec![low, high],
            Triangular { low, mode, high } => vec![low, mode, high],
            Pert {
                low,
                mode,
                high,
                lambda,
            } => vec![low, mode, high, lambda],
            Exponential { rate } => vec![rate],
            Gamma { shape, scale } | Weibull { shape, scale } | Pareto { shape, scale } => {
                vec![shape, scale]
            }
            Beta { alpha, beta } => vec![alpha, beta],
            Poisson { lambda } => vec![lambda],
            Binomial { p, .. } => vec![p],
            StudentT { df } => vec![df],
        };
        finite(&values, 1)?;
        Ok(match self {
            Normal { mean, std } => {
                require(std > 0., "std must be positive")?;
                Sampler::Normal(make!(rd::Normal::new(mean, std)))
            }
            Lognormal { mu, sigma } => {
                require(sigma > 0., "sigma must be positive")?;
                Sampler::Lognormal(make!(rd::LogNormal::new(mu, sigma)))
            }
            Uniform { low, high } => {
                require(low < high && (high - low).is_finite(), "uniform bounds")?;
                Sampler::Uniform(low, high)
            }
            Triangular { low, mode, high } => {
                require(low < high && (high - low).is_finite(), "triangular bounds")?;
                Sampler::Triangular(make!(rd::Triangular::new(low, high, mode)))
            }
            Pert {
                low,
                mode,
                high,
                lambda,
            } => {
                require(
                    low < high
                        && mode >= low
                        && mode <= high
                        && lambda >= 0.
                        && (high - low).is_finite(),
                    "PERT parameters",
                )?;
                Sampler::Pert(
                    make!(rd::Beta::new(
                        1. + lambda * ((mode - low) / (high - low)),
                        1. + lambda * ((high - mode) / (high - low))
                    )),
                    low,
                    high,
                )
            }
            Exponential { rate } => {
                require(rate > 0., "exponential rate must be positive")?;
                Sampler::Exponential(make!(rd::Exp::new(rate)))
            }
            Gamma { shape, scale } => Sampler::Gamma(make!(rd::Gamma::new(shape, scale))),
            Beta { alpha, beta } => Sampler::Beta(make!(rd::Beta::new(alpha, beta))),
            Poisson { lambda } => Sampler::Poisson(make!(rd::Poisson::new(lambda))),
            Binomial { n, p } => Sampler::Binomial(make!(rd::Binomial::new(n, p))),
            StudentT { df } => Sampler::StudentT(make!(rd::StudentT::new(df))),
            Weibull { scale, shape } => Sampler::Weibull(make!(rd::Weibull::new(scale, shape))),
            Pareto { scale, shape } => Sampler::Pareto(make!(rd::Pareto::new(scale, shape))),
        })
    }
    fn inverse(self, u: f64) -> f64 {
        use Distribution::*;
        match self {
            Normal { mean, std } => sd::Normal::new(mean, std).unwrap().inverse_cdf(u),
            Lognormal { mu, sigma } => sd::LogNormal::new(mu, sigma).unwrap().inverse_cdf(u),
            Uniform { low, high } => low + (high - low) * u,
            Triangular { low, mode, high } => {
                if u < (mode - low) / (high - low) {
                    low + (u * (high - low) * (mode - low)).sqrt()
                } else {
                    high - ((1. - u) * (high - low) * (high - mode)).sqrt()
                }
            }
            Pert {
                low,
                mode,
                high,
                lambda,
            } => {
                low + (high - low)
                    * sd::Beta::new(
                        1. + lambda * ((mode - low) / (high - low)),
                        1. + lambda * ((high - mode) / (high - low)),
                    )
                    .unwrap()
                    .inverse_cdf(u)
            }
            Exponential { rate } => -(-u).ln_1p() / rate,
            Gamma { shape, scale } => sd::Gamma::new(shape, 1. / scale).unwrap().inverse_cdf(u),
            Beta { alpha, beta } => sd::Beta::new(alpha, beta).unwrap().inverse_cdf(u),
            Poisson { lambda } => sd::Poisson::new(lambda).unwrap().inverse_cdf(u) as f64,
            Binomial { n, p } => sd::Binomial::new(p, n).unwrap().inverse_cdf(u) as f64,
            StudentT { df } => sd::StudentsT::new(0., 1., df).unwrap().inverse_cdf(u),
            Weibull { scale, shape } => scale * (-(-u).ln_1p()).powf(1. / shape),
            Pareto { scale, shape } => scale * (1. - u).powf(-1. / shape),
        }
    }
}
impl Sampler {
    fn draw(&self, r: &mut Xoshiro256PlusPlus) -> f64 {
        match self {
            Self::Normal(d) => d.sample(r),
            Self::Lognormal(d) => d.sample(r),
            Self::Uniform(a, b) => r.random_range(*a..*b),
            Self::Triangular(d) => d.sample(r),
            Self::Pert(d, a, b) => a + (b - a) * d.sample(r),
            Self::Exponential(d) => d.sample(r),
            Self::Gamma(d) => d.sample(r),
            Self::Beta(d) => d.sample(r),
            Self::Poisson(d) => d.sample(r),
            Self::Binomial(d) => d.sample(r) as f64,
            Self::StudentT(d) => d.sample(r),
            Self::Weibull(d) => d.sample(r),
            Self::Pareto(d) => d.sample(r),
        }
    }
}
fn rng(seed: u64, index: usize) -> Xoshiro256PlusPlus {
    // SplitMix64 avalanche of the block index.
    let mut z = (seed ^ (index as u64)).wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    Xoshiro256PlusPlus::seed_from_u64(z ^ (z >> 31))
}
#[derive(Debug, Clone, Serialize)]
pub struct Simulation {
    pub samples: Vec<f64>,
}
/// Closure receives one draw per distribution in input order. For reproducibility
/// it must be pure; mutable external state can invalidate the RNG guarantee.
pub fn simulate<F: Fn(&[f64]) -> f64 + Sync>(
    distributions: &[Distribution],
    n: usize,
    seed: u64,
    model: F,
) -> Result<Simulation> {
    require(n > 0 && !distributions.is_empty(), "empty simulation")?;
    let samplers: Vec<_> = distributions
        .iter()
        .map(|d| d.compile())
        .collect::<Result<_>>()?;
    let mut samples = vec![0.; n];
    samples
        .par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(b, out)| {
            let mut rng = rng(seed, b);
            let mut input = vec![0.; samplers.len()];
            for value in out {
                for (v, d) in input.iter_mut().zip(&samplers) {
                    *v = d.draw(&mut rng);
                }
                *value = model(&input);
            }
        });
    finite(&samples, n)?;
    Ok(Simulation { samples })
}
#[derive(Debug, Clone, Serialize)]
pub struct Risk {
    pub level: f64,
    pub var: f64,
    pub tvar: f64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub mean: f64,
    pub std: f64,
    pub standard_error: f64,
    pub risk: Vec<Risk>,
}
pub fn summary(samples: &[f64], levels: &[f64]) -> Result<Summary> {
    let d = crate::stats::describe(samples)?;
    require(
        levels.iter().all(|p| *p >= 0. && *p < 1.),
        "risk levels must be in [0,1)",
    )?;
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    let risk = levels
        .iter()
        .map(|&level| {
            let cutoff = level * s.len() as f64;
            let i = cutoff.floor() as usize;
            let tail = s[(i + 1)..].iter().sum::<f64>() + (1. - (cutoff - i as f64)) * s[i];
            Risk {
                level,
                var: crate::stats::sorted_quantile(&s, level),
                tvar: tail / (s.len() as f64 - cutoff),
            }
        })
        .collect();
    Ok(Summary {
        mean: d.mean,
        std: d.std,
        standard_error: d.std / (samples.len() as f64).sqrt(),
        risk,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Draws {
    /// Row-major observations.
    pub draws: Vec<Vec<f64>>,
}
fn open_unit(u: f64) -> f64 {
    u.clamp(f64::EPSILON, 1. - f64::EPSILON)
}
pub fn latin_hypercube(distributions: &[Distribution], n: usize, seed: u64) -> Result<Draws> {
    require(n > 0 && !distributions.is_empty(), "empty LHS")?;
    for d in distributions {
        d.compile()?;
    }
    let mut r = rng(seed, 0);
    let mut draws = vec![vec![0.; distributions.len()]; n];
    let mut permutation: Vec<_> = (0..n).collect();
    for (j, d) in distributions.iter().enumerate() {
        permutation.shuffle(&mut r);
        for (i, row) in draws.iter_mut().enumerate() {
            let u = (permutation[i] as f64 + r.random::<f64>()) / n as f64;
            row[j] = d.inverse(open_unit(u));
        }
    }
    for row in &draws {
        finite(row, distributions.len())?;
    }
    Ok(Draws { draws })
}
/// Correlation is for latent normal variables, not generally for the marginals.
/// Strictly positive-definite correlation matrices are required; no silent repair.
pub fn gaussian_copula(
    distributions: &[Distribution],
    correlation: &[Vec<f64>],
    n: usize,
    seed: u64,
) -> Result<Draws> {
    let d = distributions.len();
    require(
        d > 0 && n > 0 && correlation.len() == d,
        "copula dimensions",
    )?;
    for marginal in distributions {
        marginal.compile()?;
    }
    for (i, row) in correlation.iter().enumerate() {
        finite(row, d)?;
        require(
            row.len() == d && (row[i] - 1.).abs() < 1e-12,
            "correlation diagonal/dimensions",
        )?;
    }
    for (i, row) in correlation.iter().enumerate() {
        for (j, &value) in row.iter().enumerate() {
            require(
                (value - correlation[j][i]).abs() < 1e-12 && value.abs() <= 1.,
                "invalid correlation matrix",
            )?;
        }
    }
    let matrix = faer::Mat::from_fn(d, d, |i, j| correlation[i][j]);
    let chol = matrix.llt(faer::Side::Lower).map_err(err)?;
    let l = chol.L();
    let normal = sd::Normal::new(0., 1.).unwrap();
    let mut draws = vec![vec![0.; d]; n];
    draws
        .par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(b, rows)| {
            let mut rng = rng(seed, b);
            let mut z = vec![0.; d];
            for row in rows {
                for v in &mut z {
                    *v = rd::StandardNormal.sample(&mut rng);
                }
                for i in 0..d {
                    let latent = (0..=i).map(|j| l[(i, j)] * z[j]).sum::<f64>();
                    row[i] = distributions[i].inverse(open_unit(normal.cdf(latent)));
                }
            }
        });
    for row in &draws {
        finite(row, d)?;
    }
    Ok(Draws { draws })
}
#[derive(Debug, Clone, Serialize)]
pub struct Paths {
    pub times: Vec<f64>,
    pub paths: Vec<Vec<f64>>,
}
#[allow(clippy::too_many_arguments)]
pub fn gbm_paths(
    initial: f64,
    drift: f64,
    volatility: f64,
    horizon: f64,
    steps: usize,
    n: usize,
    seed: u64,
) -> Result<Paths> {
    finite(&[initial, drift, volatility, horizon], 4)?;
    require(
        initial > 0. && volatility >= 0. && horizon > 0. && steps > 0 && n > 0,
        "invalid GBM parameters",
    )?;
    let dt = horizon / steps as f64;
    let mut paths = vec![vec![initial; steps + 1]; n];
    paths
        .par_chunks_mut(BLOCK)
        .enumerate()
        .for_each(|(b, rows)| {
            let mut r = rng(seed, b);
            for row in rows {
                for j in 1..=steps {
                    let z: f64 = rd::StandardNormal.sample(&mut r);
                    row[j] = row[j - 1]
                        * ((drift - 0.5 * volatility * volatility) * dt
                            + volatility * dt.sqrt() * z)
                            .exp();
                }
            }
        });
    for row in &paths {
        finite(row, steps + 1)?;
    }
    Ok(Paths {
        times: (0..=steps).map(|i| i as f64 * dt).collect(),
        paths,
    })
}
