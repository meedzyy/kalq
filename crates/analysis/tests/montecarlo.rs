use kalq_analysis::montecarlo::*;
#[test]
fn thread_independent() {
    let d = [Distribution::Normal { mean: 0., std: 1. }];
    let run = |threads| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| simulate(&d, 140000, 42, |x| x[0]).unwrap().samples)
    };
    assert_eq!(run(1), run(3));
}
#[test]
fn lhs_strata() {
    let r = latin_hypercube(&[Distribution::Uniform { low: 0., high: 1. }], 20, 1).unwrap();
    let mut s: Vec<_> = r.draws.iter().map(|r| (r[0] * 20.) as usize).collect();
    s.sort();
    assert_eq!(s, (0..20).collect::<Vec<_>>());
}
#[test]
fn risk_reference() {
    let s = summary(&[1., 2., 3., 4., 5.], &[0.8]).unwrap();
    assert!((s.risk[0].var - 4.2).abs() < 1e-12);
    assert_eq!(s.risk[0].tvar, 5.);
}
#[test]
fn gbm_no_volatility() {
    let r = gbm_paths(100., 0.1, 0., 1., 10, 2, 1).unwrap();
    assert!((r.paths[0][10] - 100. * 0.1_f64.exp()).abs() < 1e-10);
}
#[test]
fn copula_correlation() {
    let d = [Distribution::Normal { mean: 0., std: 1. }; 2];
    let r = gaussian_copula(&d, &[vec![1., 0.7], vec![0.7, 1.]], 20000, 7).unwrap();
    let a: Vec<_> = r.draws.iter().map(|r| r[0]).collect();
    let b: Vec<_> = r.draws.iter().map(|r| r[1]).collect();
    assert!((kalq_analysis::stats::pearson(&a, &b).unwrap().value - 0.7).abs() < 0.02);
}
fn mean(d: Distribution, expected: f64, tol: f64) {
    let s = simulate(&[d], 30000, 421, |x| x[0]).unwrap();
    assert!(s.samples.iter().all(|v| v.is_finite()));
    let m = s.samples.iter().sum::<f64>() / s.samples.len() as f64;
    assert!((m - expected).abs() < tol, "{m} {expected}");
}
#[test]
fn normal_mean() {
    mean(Distribution::Normal { mean: 3., std: 2. }, 3., 0.05);
}
#[test]
fn lognormal_mean() {
    mean(
        Distribution::Lognormal { mu: 0., sigma: 0.5 },
        0.125_f64.exp(),
        0.025,
    );
}
#[test]
fn uniform_mean() {
    mean(Distribution::Uniform { low: 2., high: 4. }, 3., 0.02);
}
#[test]
fn triangular_mean() {
    mean(
        Distribution::Triangular {
            low: 0.,
            mode: 1.,
            high: 5.,
        },
        2.,
        0.03,
    );
}
#[test]
fn pert_mean() {
    mean(
        Distribution::Pert {
            low: 0.,
            mode: 1.,
            high: 5.,
            lambda: 4.,
        },
        1.5,
        0.03,
    );
}
#[test]
fn exponential_mean() {
    mean(Distribution::Exponential { rate: 2. }, 0.5, 0.015);
}
#[test]
fn gamma_mean() {
    mean(
        Distribution::Gamma {
            shape: 3.,
            scale: 2.,
        },
        6.,
        0.08,
    );
}
#[test]
fn beta_mean() {
    mean(
        Distribution::Beta {
            alpha: 2.,
            beta: 3.,
        },
        0.4,
        0.01,
    );
}
#[test]
fn poisson_mean() {
    mean(Distribution::Poisson { lambda: 4. }, 4., 0.06);
}
#[test]
fn binomial_mean() {
    mean(Distribution::Binomial { n: 10, p: 0.3 }, 3., 0.05);
}
#[test]
fn student_t_mean() {
    mean(Distribution::StudentT { df: 5. }, 0., 0.04);
}
#[test]
fn weibull_mean() {
    mean(
        Distribution::Weibull {
            scale: 2.,
            shape: 1.,
        },
        2.,
        0.06,
    );
}
#[test]
fn pareto_mean() {
    mean(
        Distribution::Pareto {
            scale: 1.,
            shape: 4.,
        },
        4. / 3.,
        0.025,
    );
}
#[test]
fn simulation_empty() {
    assert!(simulate(&[], 10, 0, |_| 0.).is_err());
}
#[test]
fn simulation_zero_n() {
    assert!(
        simulate(&[Distribution::Uniform { low: 0., high: 1. }], 0, 0, |x| x
            [0])
        .is_err()
    );
}
#[test]
fn simulation_bad_model() {
    assert!(simulate(
        &[Distribution::Uniform { low: 0., high: 1. }],
        10,
        0,
        |_| f64::NAN
    )
    .is_err());
}
#[test]
fn distribution_invalid_parameters() {
    let ds = [
        Distribution::Normal { mean: 0., std: 0. },
        Distribution::Lognormal { mu: 0., sigma: -1. },
        Distribution::Uniform { low: 1., high: 0. },
        Distribution::Triangular {
            low: 0.,
            mode: 3.,
            high: 1.,
        },
        Distribution::Pert {
            low: 0.,
            mode: 0.5,
            high: 1.,
            lambda: -1.,
        },
        Distribution::Exponential { rate: -1. },
        Distribution::Gamma {
            shape: -1.,
            scale: 1.,
        },
        Distribution::Beta {
            alpha: 0.,
            beta: 1.,
        },
        Distribution::Poisson { lambda: -1. },
        Distribution::Binomial { n: 1, p: 1.1 },
        Distribution::StudentT { df: 0. },
        Distribution::Weibull {
            scale: 0.,
            shape: 1.,
        },
        Distribution::Pareto {
            scale: 0.,
            shape: 1.,
        },
    ];
    for d in ds {
        assert!(simulate(&[d], 1, 0, |x| x[0]).is_err(), "{d:?}");
    }
}
#[test]
fn simulation_prefix_property() {
    let d = [Distribution::Normal { mean: 0., std: 1. }];
    let a = simulate(&d, 100, 1, |x| x[0]).unwrap();
    let b = simulate(&d, 140000, 1, |x| x[0]).unwrap();
    assert_eq!(a.samples, b.samples[..100]);
}
#[test]
fn different_seeds() {
    let d = [Distribution::Normal { mean: 0., std: 1. }];
    assert_ne!(
        simulate(&d, 10, 1, |x| x[0]).unwrap().samples,
        simulate(&d, 10, 2, |x| x[0]).unwrap().samples
    );
}
#[test]
fn summary_fractional_tail() {
    let r = summary(&[1., 2., 3., 4.], &[0.625]).unwrap();
    assert!((r.risk[0].tvar - 11. / 3.).abs() < 1e-12);
}
#[test]
fn summary_tied_tail() {
    let r = summary(&[0., 0., 0., 10.], &[0.5]).unwrap();
    assert_eq!(r.risk[0].tvar, 5.);
}
#[test]
fn summary_zero_level() {
    let r = summary(&[1., 2., 3.], &[0.]).unwrap();
    assert_eq!(r.risk[0].tvar, 2.);
}
#[test]
fn summary_invalid_level() {
    assert!(summary(&[1., 2.], &[1.]).is_err());
}
#[test]
fn lhs_seeded() {
    let d = [Distribution::Normal { mean: 0., std: 1. }];
    assert_eq!(
        latin_hypercube(&d, 20, 1).unwrap().draws,
        latin_hypercube(&d, 20, 1).unwrap().draws
    );
}
#[test]
fn lhs_all_distributions() {
    let ds = [
        Distribution::Normal { mean: 0., std: 1. },
        Distribution::Lognormal { mu: 0., sigma: 1. },
        Distribution::Uniform { low: 0., high: 1. },
        Distribution::Triangular {
            low: 0.,
            mode: 0.5,
            high: 1.,
        },
        Distribution::Pert {
            low: 0.,
            mode: 0.5,
            high: 1.,
            lambda: 4.,
        },
        Distribution::Exponential { rate: 1. },
        Distribution::Gamma {
            shape: 2.,
            scale: 3.,
        },
        Distribution::Beta {
            alpha: 2.,
            beta: 3.,
        },
        Distribution::Poisson { lambda: 2. },
        Distribution::Binomial { n: 10, p: 0.5 },
        Distribution::StudentT { df: 3. },
        Distribution::Weibull {
            scale: 1.,
            shape: 2.,
        },
        Distribution::Pareto {
            scale: 1.,
            shape: 3.,
        },
    ];
    let r = latin_hypercube(&ds, 100, 4).unwrap();
    assert!(r.draws.iter().flatten().all(|v| v.is_finite()));
}
#[test]
fn lhs_empty() {
    assert!(latin_hypercube(&[], 10, 0).is_err());
}
#[test]
fn copula_non_pd() {
    let d = [Distribution::Normal { mean: 0., std: 1. }; 2];
    assert!(gaussian_copula(&d, &[vec![1., 1.], vec![1., 1.]], 10, 0).is_err());
}
#[test]
fn copula_asymmetric() {
    let d = [Distribution::Normal { mean: 0., std: 1. }; 2];
    assert!(gaussian_copula(&d, &[vec![1., 0.5], vec![0.2, 1.]], 10, 0).is_err());
}
#[test]
fn copula_bad_diagonal() {
    let d = [Distribution::Normal { mean: 0., std: 1. }];
    assert!(gaussian_copula(&d, &[vec![2.]], 10, 0).is_err());
}
#[test]
fn gbm_positive() {
    let r = gbm_paths(10., 0.1, 0.3, 2., 20, 100, 42).unwrap();
    assert!(r.paths.iter().flatten().all(|x| *x > 0.));
    assert_eq!(r.times.len(), 21);
}
#[test]
fn gbm_seeded() {
    assert_eq!(
        gbm_paths(10., 0., 0.2, 1., 10, 3, 42).unwrap().paths,
        gbm_paths(10., 0., 0.2, 1., 10, 3, 42).unwrap().paths
    );
}
#[test]
fn gbm_bad_steps() {
    assert!(gbm_paths(10., 0., 0.2, 1., 0, 1, 0).is_err());
}
#[test]
fn mc_json() {
    let v = serde_json::to_value(
        simulate(&[Distribution::Uniform { low: 0., high: 1. }], 2, 0, |x| {
            x[0]
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(v["samples"].as_array().unwrap().len(), 2);
}
#[test]
fn rejects_zero_exponential_rate() {
    assert!(latin_hypercube(&[Distribution::Exponential { rate: 0. }], 10, 0).is_err());
}
#[test]
fn rejects_degenerate_triangular() {
    assert!(latin_hypercube(
        &[Distribution::Triangular {
            low: 1.,
            mode: 1.,
            high: 1.
        }],
        10,
        0
    )
    .is_err());
}
