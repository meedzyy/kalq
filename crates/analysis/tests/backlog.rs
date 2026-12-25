//! References computed using example-projects/.venv NumPy/SciPy/statsmodels.
use kalq_analysis::{inference, likelihood, linalg, quadrature, stats};
fn near(a: f64, b: f64, t: f64) {
    assert!((a - b).abs() < t, "{a} != {b}");
}
#[test]
fn numpy_pca() {
    let c = vec![
        vec![1., 2., 3., 4., 5.],
        vec![2., 1., 5., 3., 6.],
        vec![3., 4., 2., 6., 5.],
    ];
    let r = linalg::pca(&c, Some(3)).unwrap();
    for (a, b) in r
        .explained_variance
        .iter()
        .zip([6.26978541, 2.94491335, 0.08530124])
    {
        near(*a, b, 1e-8);
    }
    assert_eq!(r.scores.len(), 5);
    assert!(linalg::pca(&c, Some(4)).is_err());
}
#[test]
fn statsmodels_hc() {
    let x = vec![(1..=8).map(f64::from).collect()];
    let y = [1., 2., 2., 4., 4., 8., 7., 12.];
    for (kind, expected) in [
        ("hc0", [0.82419676, 0.21663489]),
        ("hc1", [0.95170044, 0.25014843]),
        ("hc2", [1.04419336, 0.27557090]),
        ("hc3", [1.33194918, 0.35237764]),
    ] {
        let r = stats::ols_covariance(&y, &x, true, kind).unwrap();
        for (a, b) in r.se.iter().zip(expected) {
            near(*a, b, 1e-8);
        }
    }
    let r = stats::huber(&y, &x, true).unwrap();
    near(r.coefs[0], -1.37292501, 1e-5);
    near(r.coefs[1], 1.41002262, 1e-5);
    near(r.se[0], 1.272670595357226, 1e-5);
    near(r.se[1], 0.252026332602324, 1e-5);
}
#[test]
fn scipy_distributions() {
    let x: Vec<_> = (1..=8).map(f64::from).collect();
    for (dist, ll) in [
        ("normal", -17.984420572051512),
        ("exponential", -20.032619174210193),
        ("gamma", -18.066674545012056),
        ("weibull", -17.75436245509345),
        ("lognormal", -18.607289753973134),
    ] {
        let r = likelihood::fit_distribution(&x, dist).unwrap();
        near(r.log_likelihood, ll, 1e-7);
        assert!(r.standard_errors.iter().all(|s| s.is_finite() && *s > 0.));
    }
    near(
        likelihood::b_value(&[3., 3.2, 3.4, 3.6], 3., 0.)
            .unwrap()
            .value,
        1.447648273010839,
        1e-12,
    );
}
#[test]
fn scipy_quadrature() {
    near(
        quadrature::integrate("1/ln(x)", 2., 1e6, 1e-9)
            .unwrap()
            .value,
        78626.5039956323,
        1e-5,
    );
    near(
        quadrature::integrate("exp(-pow(x,2))", 0., 3., 1e-10)
            .unwrap()
            .value,
        0.8862073482595214,
        1e-10,
    );
    assert!(quadrature::integrate("1/x", -1., 1., 1e-9).is_err());
    assert!(quadrature::integrate(
        &format!("{}x{}", "(".repeat(100), ")".repeat(100)),
        0.,
        1.,
        1e-8
    )
    .is_err());
}
#[test]
fn seeded_resampling() {
    let x = [1., 2., 3., 4., 5.];
    let y = [2., 4., 6., 8., 10.];
    for statistic in ["mean", "median", "ratio", "slope"] {
        for method in ["percentile", "bca"] {
            let a = inference::bootstrap(&x, Some(&y), statistic, method, 1000, 0.95, 42).unwrap();
            let b = inference::bootstrap(&x, Some(&y), statistic, method, 1000, 0.95, 42).unwrap();
            near(a.lower, b.lower, 1e-15);
            assert!(a.lower <= a.estimate && a.upper >= a.estimate);
        }
    }
    let r = inference::permutation(&x, &y, "mean", 1000, 42).unwrap();
    assert!(r.p > 0. && r.p <= 1.);
}
#[test]
fn leecarter_rank_one() {
    let ax = [-4.0_f64, -3., -2.];
    let bx = [0.2, 0.3, 0.5];
    let kt = [2., 1., 0., -1., -2.];
    let mut a = vec![];
    let mut t = vec![];
    let mut d = vec![];
    let mut e = vec![];
    for i in 0..3 {
        for (j, k) in kt.iter().enumerate() {
            a.push(i as f64);
            t.push(2000. + j as f64);
            e.push(1e5);
            d.push(1e5 * (ax[i] + bx[i] * k).exp());
        }
    }
    let r = linalg::leecarter(&a, &t, &d, &e, 2, true).unwrap();
    for i in 0..3 {
        near(r.ax[i], ax[i], 1e-10);
        near(r.bx[i], bx[i], 1e-10);
    }
    near(r.drift, -1., 1e-10);
    near(r.forecast[0].kt, -3., 1e-10);
}

#[test]
fn generic_lbfgs_mle() {
    let r = likelihood::mle_lbfgs(&[0., 0.], 100, |p| {
        (p[0] - 2.).powi(2) + 2. * (p[1] + 3.).powi(2)
    })
    .unwrap();
    near(r.params[0], 2., 1e-5);
    near(r.params[1], -3., 1e-5);
    near(r.standard_errors[0], 1. / 2_f64.sqrt(), 1e-5);
}

#[test]
fn scipy_bca_mean_and_thread_invariance() {
    let x: Vec<_> = (1..=8).map(f64::from).collect();
    let run = || inference::bootstrap(&x, None, "mean", "bca", 100000, 0.95, 42).unwrap();
    let a = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(run);
    let b = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap()
        .install(run);
    near(a.lower, 2.875, 0.13);
    near(a.upper, 6.125, 0.13);
    assert_eq!(a.lower, b.lower);
    assert_eq!(a.upper, b.upper);
}

#[test]
fn scipy_large_interval_quadrature() {
    let r = quadrature::integrate("2*0.6601618158468696/ln(x)^2", 2., 1e9, 1e-12).unwrap();
    near(r.value, 3425308.1557430862, 1e-6);
    assert!(r.absolute_error < 1e-5);
}

#[test]
fn numpy_leecarter_intervals_and_deaths_matching() {
    let logm = [
        [-4.0_f64, -4.2, -4.1, -4.4, -4.5],
        [-3., -3.1, -3.2, -3.15, -3.4],
        [-2., -2.2, -2.3, -2.25, -2.4],
    ];
    let (mut age, mut year, mut deaths, mut exposure) = (vec![], vec![], vec![], vec![]);
    for (i, row) in logm.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            age.push(i as f64);
            year.push(2000. + j as f64);
            exposure.push(100000.);
            deaths.push(100000. * v.exp());
        }
    }
    let r = linalg::leecarter(&age, &year, &deaths, &exposure, 3, false).unwrap();
    near(r.drift, -0.32131093135285027, 1e-12);
    near(r.sigma, 0.2053118717652204, 1e-12);
    near(r.forecast[0].kt, -0.9762835493193514, 1e-12);
    near(
        r.forecast[0].upper - r.forecast[0].kt,
        0.44990120862546074,
        1e-12,
    );
    let r = linalg::leecarter(&age, &year, &deaths, &exposure, 0, true).unwrap();
    near(r.bx.iter().sum(), 1., 1e-12);
    near(r.kt.iter().sum(), 0., 1e-12);
    for j in 0..5 {
        let actual = (0..3).map(|i| deaths[i * 5 + j]).sum::<f64>();
        let fitted = (0..3)
            .map(|i| 100000. * (r.ax[i] + r.bx[i] * r.kt[j]).exp())
            .sum::<f64>();
        near(actual, fitted, 1e-7);
    }
}
#[test]
fn numpy_svd_reconstructs() {
    let rows = vec![vec![1., 2., 3.], vec![4., 5., 6.]];
    let r = linalg::svd(&rows).unwrap();
    for (i, row) in rows.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            near(
                (0..2)
                    .map(|k| r.u[i][k] * r.singular_values[k] * r.vt[k][j])
                    .sum(),
                *v,
                1e-12,
            );
        }
    }
    assert!(linalg::svd(&[vec![1.], vec![1., 2.]]).is_err());
}

#[test]
fn numpy_group_slope_permutation_and_empirical() {
    let x = [1., 2., 3., 4., 5., 6., 7., 8.];
    let y = [1., 1., 2., 4., 4., 5., 7., 11.];
    let g = [0., 0., 0., 0., 1., 1., 1., 1.];
    let r = inference::permutation_slopes(&x, &y, &g, 100000, 42).unwrap();
    near(r.statistic, 1.3, 1e-12);
    near(r.p, 0.02857142857142857, 0.01);
    let r = inference::empirical_product(&x, &y, 2000, 20000, 42).unwrap();
    assert!(r.median.is_finite());
}

#[test]
fn scipy_exponential_support_and_constant_sample() {
    // scipy.stats.expon.fit([0,1,2,3],floc=0) => (0,1.5).
    let r = likelihood::fit_distribution(&[0., 1., 2., 3.], "exponential").unwrap();
    near(r.params[0], 1.5, 1e-6);
    let r = likelihood::fit_distribution(&[2., 2.], "exponential").unwrap();
    near(r.params[0], 2., 1e-6);
    assert!(likelihood::fit_distribution(&[0., 0.], "exponential").is_err());
}
