//! Annual life contingencies (UDD within each year), deterministic reserving,
//! Mack (1993) variance and Kaplan–Meier survival. No tail factor is assumed.
use crate::{finite, require, scalar, Result, Scalar};
use serde::Serialize;
#[derive(Debug, Clone, Serialize)]
pub struct LifeRow {
    pub age: f64,
    pub lx: f64,
    pub dx: f64,
    pub qx: f64,
    pub px: f64,
    #[serde(rename = "Lx")]
    pub person_years: f64,
    #[serde(rename = "Tx")]
    pub total_person_years: f64,
    pub ex: f64,
}
#[derive(Debug, Clone, Serialize)]
pub struct LifeTable {
    pub rows: Vec<LifeRow>,
}
/// qx covers consecutive annual ages and must close with qx=1. This avoids
/// silently treating truncated life expectancy as complete life expectancy.
pub fn life_table_qx(ages: &[f64], qx: &[f64], radix: f64) -> Result<LifeTable> {
    finite(ages, 1)?;
    finite(qx, 1)?;
    require(
        ages.len() == qx.len() && radix > 0. && radix.is_finite(),
        "life table dimensions/radix",
    )?;
    require(
        ages.iter().all(|a| *a >= 0.) && ages.windows(2).all(|w| (w[1] - w[0] - 1.).abs() < 1e-10),
        "ages must be consecutive years",
    )?;
    require(
        qx.iter().all(|q| *q >= 0. && *q <= 1.) && qx.last() == Some(&1.),
        "qx must be in [0,1] and end at 1",
    )?;
    let mut lx = radix;
    let mut rows = Vec::with_capacity(qx.len());
    for (&age, &q) in ages.iter().zip(qx) {
        require(lx > 0., "qx=1 before final age")?;
        let dx = lx * q;
        rows.push(LifeRow {
            age,
            lx,
            dx,
            qx: q,
            px: 1. - q,
            person_years: lx - dx / 2.,
            total_person_years: 0.,
            ex: 0.,
        });
        lx -= dx;
    }
    let mut tx = 0.;
    for row in rows.iter_mut().rev() {
        tx += row.person_years;
        row.total_person_years = tx;
        row.ex = tx / row.lx;
    }
    Ok(LifeTable { rows })
}
/// Deaths/exposure are annual death probabilities (initial exposure), not
/// central death rates. The final death probability must close the table.
pub fn life_table(ages: &[f64], deaths: &[f64], exposure: &[f64], radix: f64) -> Result<LifeTable> {
    finite(deaths, 1)?;
    finite(exposure, 1)?;
    require(
        deaths.len() == exposure.len()
            && deaths
                .iter()
                .zip(exposure)
                .all(|(d, e)| *e > 0. && *d >= 0. && d <= e),
        "invalid deaths/exposure",
    )?;
    let q: Vec<_> = deaths.iter().zip(exposure).map(|(d, e)| d / e).collect();
    life_table_qx(ages, &q, radix)
}
fn valid_table(t: &LifeTable) -> Result<()> {
    require(
        !t.rows.is_empty()
            && t.rows.iter().all(|r| {
                r.lx > 0.
                    && r.lx.is_finite()
                    && r.qx >= 0.
                    && r.qx <= 1.
                    && r.age.is_finite()
                    && r.dx.is_finite()
            }),
        "invalid life table",
    )
}
fn interest(i: f64) -> Result<()> {
    require(i.is_finite() && i > -1., "interest must exceed -1")
}
#[derive(Debug, Clone, Serialize)]
pub struct Commutation {
    pub dx: Vec<f64>,
    pub nx: Vec<f64>,
    pub cx: Vec<f64>,
    pub mx: Vec<f64>,
}
pub fn commutation(table: &LifeTable, i: f64) -> Result<Commutation> {
    valid_table(table)?;
    interest(i)?;
    let v = 1. / (1. + i);
    let dx: Vec<_> = table.rows.iter().map(|r| r.lx * v.powf(r.age)).collect();
    let cx: Vec<_> = table
        .rows
        .iter()
        .map(|r| r.dx * v.powf(r.age + 1.))
        .collect();
    finite(&dx, 1)?;
    finite(&cx, 1)?;
    fn suffix(x: &[f64]) -> Vec<f64> {
        let mut out = x.to_vec();
        let mut s = 0.;
        for v in out.iter_mut().rev() {
            s += *v;
            *v = s;
        }
        out
    }
    Ok(Commutation {
        nx: suffix(&dx),
        mx: suffix(&cx),
        dx,
        cx,
    })
}
fn contingency(table: &LifeTable, index: usize, term: usize, i: f64) -> Result<()> {
    valid_table(table)?;
    interest(i)?;
    require(
        index < table.rows.len() && term <= table.rows.len() - index,
        "age index or term outside table",
    )
}
pub fn annuity_due(table: &LifeTable, index: usize, term: usize, i: f64) -> Result<Scalar> {
    contingency(table, index, term, i)?;
    let l = table.rows[index].lx;
    scalar(
        (0..term)
            .map(|k| table.rows[index + k].lx / l * (1. + i).powf(-(k as f64)))
            .sum(),
    )
}
/// Payments at years 1..=term conditional on survival; no payment after closing age.
pub fn annuity_immediate(table: &LifeTable, index: usize, term: usize, i: f64) -> Result<Scalar> {
    contingency(table, index, term, i)?;
    let l = table.rows[index].lx;
    scalar(
        (1..=term)
            .map(|k| {
                table
                    .rows
                    .get(index + k)
                    .map_or(0., |r| r.lx / l * (1. + i).powf(-(k as f64)))
            })
            .sum(),
    )
}
/// Unit death benefit at year-end. None means whole life; Some(n) means term life.
pub fn life_insurance(
    table: &LifeTable,
    index: usize,
    term: Option<usize>,
    i: f64,
) -> Result<Scalar> {
    require(index < table.rows.len(), "invalid age index")?;
    let term = term.unwrap_or(table.rows.len() - index);
    contingency(table, index, term, i)?;
    let l = table.rows[index].lx;
    scalar(
        (0..term)
            .map(|k| table.rows[index + k].dx / l * (1. + i).powf(-((k + 1) as f64)))
            .sum(),
    )
}
pub fn discount(i: f64, time: f64) -> Result<Scalar> {
    interest(i)?;
    require(time.is_finite() && time >= 0., "invalid time")?;
    scalar((1. + i).powf(-time))
}
/// Includes cashflows[0] at time zero; each subsequent flow is one period later.
pub fn npv(cashflows: &[f64], i: f64) -> Result<Scalar> {
    finite(cashflows, 1)?;
    interest(i)?;
    scalar(cashflows.iter().rev().fold(0., |acc, v| acc / (1. + i) + v))
}
/// Caller supplies a bracket: multiple IRRs are possible for non-conventional flows.
pub fn irr(cashflows: &[f64], lower: f64, upper: f64, tolerance: f64) -> Result<Scalar> {
    finite(cashflows, 2)?;
    interest(lower)?;
    interest(upper)?;
    crate::scientific::brent(
        |i| cashflows.iter().rev().fold(0., |a, v| a / (1. + i) + v),
        lower,
        upper,
        tolerance,
    )
    .map(|r| Scalar { value: r.root })
}
#[derive(Debug, Clone, Serialize)]
pub struct ChainLadder {
    pub factors: Vec<f64>,
    pub cumulative_factors: Vec<f64>,
    pub ultimate: Vec<f64>,
    pub ibnr: Vec<f64>,
    pub projected: Vec<Vec<f64>>,
}
/// Ragged square cumulative triangle: row i contains n-i observations.
/// Negative increments are allowed; cumulative observations must be positive.
pub fn chain_ladder(triangle: &[Vec<f64>]) -> Result<ChainLadder> {
    let n = triangle.len();
    require(n >= 2, "triangle must have at least two origins")?;
    for (i, row) in triangle.iter().enumerate() {
        finite(row, n - i)?;
        require(
            row.len() == n - i && row.iter().all(|v| *v > 0.),
            "triangle shape or nonpositive cumulative claims",
        )?;
    }
    let mut factors = Vec::with_capacity(n - 1);
    for j in 0..n - 1 {
        let a = triangle.iter().take(n - j - 1).map(|r| r[j]).sum::<f64>();
        let b = triangle
            .iter()
            .take(n - j - 1)
            .map(|r| r[j + 1])
            .sum::<f64>();
        factors.push(b / a);
    }
    finite(&factors, n - 1)?;
    let mut cumulative_factors = vec![1.; n];
    for j in (0..n - 1).rev() {
        cumulative_factors[j] = cumulative_factors[j + 1] * factors[j];
    }
    let mut projected = triangle.to_vec();
    let mut ultimate = Vec::with_capacity(n);
    let mut ibnr = Vec::with_capacity(n);
    for row in &mut projected {
        let latest = *row.last().unwrap();
        row.reserve(n - row.len());
        for j in row.len() - 1..n - 1 {
            row.push(row[j] * factors[j]);
        }
        ultimate.push(row[n - 1]);
        ibnr.push(row[n - 1] - latest);
        finite(row, n)?;
    }
    Ok(ChainLadder {
        factors,
        cumulative_factors,
        ultimate,
        ibnr,
        projected,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct Mack {
    pub chain_ladder: ChainLadder,
    pub sigma_squared: Vec<f64>,
    pub process_variance: Vec<f64>,
    pub parameter_variance: Vec<f64>,
    pub standard_errors: Vec<f64>,
    pub total_standard_error: f64,
}
/// Mack alpha=1; final sigma² uses min(sigma²[k-1]^2/sigma²[k-2],
/// sigma²[k-1], sigma²[k-2]). Aggregate SE includes inter-origin covariance.
pub fn mack(triangle: &[Vec<f64>]) -> Result<Mack> {
    let c = chain_ladder(triangle)?;
    let n = triangle.len();
    require(
        n >= 4,
        "Mack sigma extrapolation needs at least four origins",
    )?;
    let mut sigma = vec![0.; n - 1];
    let sums: Vec<f64> = (0..n - 1)
        .map(|j| triangle.iter().take(n - j - 1).map(|r| r[j]).sum())
        .collect();
    for j in 0..n - 2 {
        let count = n - j - 1;
        sigma[j] = triangle
            .iter()
            .take(count)
            .map(|r| r[j] * (r[j + 1] / r[j] - c.factors[j]).powi(2))
            .sum::<f64>()
            / (count - 1) as f64;
    }
    let a = sigma[n - 3];
    let b = sigma[n - 4];
    sigma[n - 2] = if b > 0. {
        (a * a / b).min(a).min(b)
    } else {
        0.
    };
    let mut process = vec![0.; n];
    let mut parameter = vec![0.; n];
    for i in 1..n {
        for (j, &sum) in sums.iter().enumerate().skip(n - i - 1) {
            let term = sigma[j] / c.factors[j].powi(2);
            process[i] += term / c.projected[i][j];
            parameter[i] += term / sum;
        }
        process[i] *= c.ultimate[i].powi(2);
        parameter[i] *= c.ultimate[i].powi(2);
    }
    let standard_errors: Vec<f64> = process
        .iter()
        .zip(&parameter)
        .map(|(p, e)| (p + e).sqrt())
        .collect();
    let mut total = standard_errors.iter().map(|s| s * s).sum::<f64>();
    for i in 1..n {
        for j in i + 1..n {
            let cov = (n - i - 1..n - 1)
                .map(|k| sigma[k] / (c.factors[k].powi(2) * sums[k]))
                .sum::<f64>();
            total += 2. * c.ultimate[i] * c.ultimate[j] * cov;
        }
    }
    Ok(Mack {
        chain_ladder: c,
        sigma_squared: sigma,
        process_variance: process,
        parameter_variance: parameter,
        standard_errors,
        total_standard_error: total.sqrt(),
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct ReserveEstimate {
    pub ultimate: Vec<f64>,
    pub ibnr: Vec<f64>,
}
/// prior_ultimate is the a priori expected ultimate for each origin.
pub fn bornhuetter_ferguson(
    triangle: &[Vec<f64>],
    prior_ultimate: &[f64],
) -> Result<ReserveEstimate> {
    let c = chain_ladder(triangle)?;
    finite(prior_ultimate, triangle.len())?;
    require(
        prior_ultimate.len() == triangle.len() && prior_ultimate.iter().all(|v| *v >= 0.),
        "invalid prior ultimates",
    )?;
    require(
        c.cumulative_factors.iter().all(|v| *v >= 1.),
        "BF requires developed proportions in (0,1]",
    )?;
    let ibnr: Vec<_> = triangle
        .iter()
        .zip(prior_ultimate)
        .map(|(r, p)| p * (1. - 1. / c.cumulative_factors[r.len() - 1]))
        .collect();
    let ultimate = triangle
        .iter()
        .zip(&ibnr)
        .map(|(r, b)| r.last().unwrap() + b)
        .collect();
    Ok(ReserveEstimate { ultimate, ibnr })
}
#[derive(Debug, Clone, Serialize)]
pub struct CapeCod {
    pub loss_ratio: f64,
    pub reserves: ReserveEstimate,
}
pub fn cape_cod(triangle: &[Vec<f64>], premiums: &[f64]) -> Result<CapeCod> {
    let c = chain_ladder(triangle)?;
    finite(premiums, triangle.len())?;
    require(
        premiums.len() == triangle.len() && premiums.iter().all(|p| *p > 0.),
        "invalid premiums",
    )?;
    let loss_ratio = triangle.iter().map(|r| r.last().unwrap()).sum::<f64>()
        / triangle
            .iter()
            .zip(premiums)
            .map(|(r, p)| p / c.cumulative_factors[r.len() - 1])
            .sum::<f64>();
    let prior: Vec<_> = premiums.iter().map(|p| p * loss_ratio).collect();
    Ok(CapeCod {
        loss_ratio,
        reserves: bornhuetter_ferguson(triangle, &prior)?,
    })
}
#[derive(Debug, Clone, Serialize)]
pub struct SurvivalRow {
    pub time: f64,
    pub at_risk: usize,
    pub events: usize,
    pub censored: usize,
    pub survival: f64,
    pub standard_error: f64,
}
#[derive(Debug, Clone, Serialize)]
pub struct Survival {
    pub rows: Vec<SurvivalRow>,
}
/// Right censoring; tied events are processed before censored removals.
/// Standard errors use Greenwood's formula, with zero at complete extinction.
pub fn kaplan_meier(times: &[f64], events: &[bool]) -> Result<Survival> {
    finite(times, 1)?;
    require(
        times.len() == events.len() && times.iter().all(|t| *t >= 0.),
        "invalid survival inputs",
    )?;
    let mut order: Vec<_> = (0..times.len()).collect();
    order.sort_by(|&a, &b| times[a].total_cmp(&times[b]));
    let mut i = 0;
    let mut risk = times.len();
    let mut survival = 1.;
    let mut greenwood = 0.;
    let mut rows = Vec::new();
    while i < times.len() {
        let mut j = i;
        let time = times[order[i]];
        let mut deaths = 0;
        while j < times.len() && times[order[j]] == time {
            deaths += usize::from(events[order[j]]);
            j += 1;
        }
        survival *= 1. - deaths as f64 / risk as f64;
        if deaths < risk {
            greenwood += deaths as f64 / (risk * (risk - deaths)) as f64;
        }
        rows.push(SurvivalRow {
            time,
            at_risk: risk,
            events: deaths,
            censored: j - i - deaths,
            survival,
            standard_error: survival * greenwood.sqrt(),
        });
        risk -= j - i;
        i = j;
    }
    Ok(Survival { rows })
}
