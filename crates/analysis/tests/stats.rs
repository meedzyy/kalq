use kalq_analysis::stats::*;
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} != {b}");
}
#[test]
fn describe_reference() {
    let d = describe(&[1., 2., 3., 4., 5.]).unwrap();
    near(d.mean, 3.);
    near(d.std, 2.5_f64.sqrt());
    near(d.skew.unwrap(), 0.);
    near(d.kurtosis.unwrap(), -1.2);
}
#[test]
fn quantile_excel() {
    near(
        quantile(&[15., 20., 35., 40., 50.], 0.3).unwrap().value,
        23.,
    );
}
#[test]
fn pearson_reference() {
    near(pearson(&[1., 2., 3.], &[2., 4., 6.]).unwrap().value, 1.);
}
#[test]
fn spearman_ties() {
    near(
        spearman(&[1., 2., 2., 4.], &[4., 2., 2., 1.])
            .unwrap()
            .value,
        -1.,
    );
}
#[test]
fn ols_reference() {
    let r = ols(&[1., 2., 2., 4., 4.], &[vec![0., 1., 2., 3., 4.]], true).unwrap();
    near(r.coefs[0], 1.);
    near(r.coefs[1], 0.8);
    near(r.r2, 0.8888888888888888);
}
#[test]
fn one_sample_reference() {
    let r = t_test_one_sample(&[1., 2., 3., 4., 5.], 0.).unwrap();
    near(r.statistic, 4.242640687119285);
    near(r.p, 0.0132355995636827);
}
#[test]
fn welch_reference() {
    let r = t_test_welch(&[1., 2., 3.], &[2., 3., 4.]).unwrap();
    near(r.statistic, -1.224744871391589);
    near(r.df, 4.);
}
#[test]
fn paired_reference() {
    let r = t_test_paired(&[2., 4., 6.], &[1., 2., 3.]).unwrap();
    near(r.statistic, 3.464101615137755);
}
#[test]
fn chi_reference() {
    let r = chi_square(&[vec![10., 20.], vec![20., 10.]]).unwrap();
    near(r.statistic, 6.666666666666667);
}
#[test]
fn anova_reference() {
    near(
        anova(&[&[1., 2., 3.], &[4., 5., 6.], &[7., 8., 9.]])
            .unwrap()
            .statistic,
        27.,
    );
}
#[test]
fn histogram_conserves() {
    assert_eq!(
        histogram(&[1., 2., 3., 4., 5.])
            .unwrap()
            .counts
            .iter()
            .sum::<usize>(),
        5
    );
}
#[test]
fn bootstrap_seeded() {
    let a = bootstrap_ci(&[1., 2., 3., 4.], 100, 0.95, 42, |x| {
        x.iter().sum::<f64>() / x.len() as f64
    })
    .unwrap();
    let b = bootstrap_ci(&[1., 2., 3., 4.], 100, 0.95, 42, |x| {
        x.iter().sum::<f64>() / x.len() as f64
    })
    .unwrap();
    assert_eq!(a.lower, b.lower);
    assert!(a.lower <= 2.5 && a.upper >= 2.5);
}
#[test]
fn quantile_endpoints() {
    for (p, v) in [(0., 1.), (1., 9.), (0.5, 5.)] {
        near(quantile(&[9., 1., 5.], p).unwrap().value, v);
    }
}
#[test]
fn quantile_singleton() {
    near(quantile(&[7.], 0.3).unwrap().value, 7.);
}
#[test]
fn quantile_empty() {
    assert!(quantile(&[], 0.5).is_err());
}
#[test]
fn quantile_invalid_probability() {
    for p in [-0.1, 1.1, f64::NAN] {
        assert!(quantile(&[1., 2.], p).is_err());
    }
}
#[test]
fn quantile_nonfinite() {
    assert!(quantile(&[1., f64::INFINITY], 0.5).is_err());
}
#[test]
fn quantile_monotone_property() {
    let x: Vec<_> = (0..101).map(|i| ((i * 37) % 101) as f64).collect();
    let mut previous = -1.;
    for i in 0..=100 {
        let q = quantile(&x, i as f64 / 100.).unwrap().value;
        assert!(q >= previous);
        previous = q;
    }
}
#[test]
fn describe_constant() {
    let d = describe(&[3.; 5]).unwrap();
    near(d.std, 0.);
    assert!(d.skew.is_none() && d.kurtosis.is_none());
}
#[test]
fn describe_small() {
    let d = describe(&[1., 3.]).unwrap();
    near(d.std, 2_f64.sqrt());
    assert!(d.skew.is_none() && d.kurtosis.is_none());
}
#[test]
fn describe_empty() {
    assert!(describe(&[]).is_err());
}
#[test]
fn describe_singleton() {
    assert!(describe(&[1.]).is_err());
}
#[test]
fn describe_shift_property() {
    let x = [1., 3., 8., 9., 11.];
    let y = x.map(|v| v + 1000.);
    let a = describe(&x).unwrap();
    let b = describe(&y).unwrap();
    near(a.std, b.std);
    near(a.skew.unwrap(), b.skew.unwrap());
    near(a.kurtosis.unwrap(), b.kurtosis.unwrap());
}
#[test]
fn pearson_constant() {
    assert!(pearson(&[1.; 3], &[1., 2., 3.]).is_err());
}
#[test]
fn pearson_lengths() {
    assert!(pearson(&[1., 2.], &[1., 2., 3.]).is_err());
}
#[test]
fn pearson_symmetry_property() {
    let x = [1., 3., 2., 8.];
    let y = [9., 1., 3., 4.];
    near(
        pearson(&x, &y).unwrap().value,
        pearson(&y, &x).unwrap().value,
    );
}
#[test]
fn spearman_monotone_property() {
    let x = [1., 4., 2., 3., 5.];
    let y = x.map(|v: f64| v.exp());
    near(spearman(&x, &y).unwrap().value, 1.);
}
#[test]
fn spearman_nan() {
    assert!(spearman(&[1., f64::NAN], &[1., 2.]).is_err());
}
#[test]
fn ols_multiple_predictors() {
    let x1 = vec![0., 1., 2., 3., 4., 5.];
    let x2 = vec![1., 0., 2., 0., 1., 3.];
    let y: Vec<_> = x1
        .iter()
        .zip(&x2)
        .map(|(a, b)| 2. + 3. * a - 4. * b)
        .collect();
    let r = ols(&y, &[x1, x2], true).unwrap();
    for (a, b) in r.coefs.iter().zip([2., 3., -4.]) {
        near(*a, b);
    }
    near(r.r2, 1.);
}
#[test]
fn ols_no_intercept() {
    let r = ols(&[2., 4., 6., 8.], &[vec![1., 2., 3., 4.]], false).unwrap();
    near(r.coefs[0], 2.);
}
#[test]
fn ols_singular() {
    assert!(ols(&[1., 2., 3., 4.], &[vec![1.; 4]], true).is_err());
}
#[test]
fn ols_no_df() {
    assert!(ols(&[1., 2.], &[vec![1., 2.]], true).is_err());
}
#[test]
fn ols_bad_column() {
    assert!(ols(&[1., 2., 3.], &[vec![1., 2.]], true).is_err());
}
#[test]
fn ols_standard_errors() {
    let r = ols(&[1., 2., 2., 4., 4.], &[vec![0., 1., 2., 3., 4.]], true).unwrap();
    near(r.se[0], 0.4);
    near(r.se[1], (0.8_f64 / 30.).sqrt());
    near(r.adj_r2, 0.8518518518518519);
}
#[test]
fn t_zero_variance() {
    assert!(t_test_one_sample(&[2.; 3], 0.).is_err());
}
#[test]
fn t_null_mean() {
    near(t_test_one_sample(&[1., 2., 3.], 2.).unwrap().p, 1.);
}
#[test]
fn welch_symmetry() {
    let a = t_test_welch(&[1., 2., 3.], &[2., 4., 8., 9.]).unwrap();
    let b = t_test_welch(&[2., 4., 8., 9.], &[1., 2., 3.]).unwrap();
    near(a.statistic, -b.statistic);
    near(a.p, b.p);
}
#[test]
fn paired_bad_lengths() {
    assert!(t_test_paired(&[1., 2.], &[1., 2., 3.]).is_err());
}
#[test]
fn chi_independent() {
    near(chi_square(&[vec![10., 10.], vec![20., 20.]]).unwrap().p, 1.);
}
#[test]
fn chi_zero_margin() {
    assert!(chi_square(&[vec![0., 10.], vec![0., 20.]]).is_err());
}
#[test]
fn chi_negative() {
    assert!(chi_square(&[vec![-1., 10.], vec![2., 20.]]).is_err());
}
#[test]
fn chi_ragged() {
    assert!(chi_square(&[vec![1., 2.], vec![3.]]).is_err());
}
#[test]
fn anova_equal_means() {
    near(anova(&[&[1., 2., 3.], &[0., 2., 4.]]).unwrap().p, 1.);
}
#[test]
fn anova_empty_group() {
    assert!(anova(&[&[1., 2.], &[]]).is_err());
}
#[test]
fn anova_one_group() {
    assert!(anova(&[&[1., 2.]]).is_err());
}
#[test]
fn histogram_constant() {
    let h = histogram(&[5.; 4]).unwrap();
    assert_eq!(h.counts, vec![4]);
    assert_eq!(h.edges, vec![5., 5.]);
}
#[test]
fn histogram_zero_iqr() {
    let h = histogram(&[0., 0., 0., 0., 0., 10.]).unwrap();
    assert_eq!(h.counts.iter().sum::<usize>(), 6);
    assert_eq!(h.counts.len(), 3);
}
#[test]
fn bootstrap_constant() {
    let c = bootstrap_ci(&[2.; 4], 10, 0.9, 1, |x| x[0]).unwrap();
    near(c.lower, 2.);
    near(c.upper, 2.);
}
#[test]
fn bootstrap_bad_confidence() {
    assert!(bootstrap_ci(&[1., 2.], 10, 1., 1, |x| x[0]).is_err());
}
#[test]
fn bootstrap_bad_statistic() {
    assert!(bootstrap_ci(&[1., 2.], 10, 0.9, 1, |_| f64::NAN).is_err());
}
#[test]
fn stats_json() {
    let v = serde_json::to_value(describe(&[1., 2., 3., 4.]).unwrap()).unwrap();
    assert_eq!(v["count"], 4);
    assert!(v["mean"].is_number());
}
