//! References: example-projects/.venv scipy/statsmodels; absolute tolerance 1e-9 unless noted.
use kalq_analysis::interactive::{
    anomaly_scores, decomposition_sql, forecast, goal_seek, profile, trend,
};
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}
#[test]
fn trend_statsmodels_reference() {
    let x = [1., 2., 3., 4., 5., 6., 7., 8.];
    let y = [2., 4., 5., 4., 5., 7., 8., 9.];
    let t = trend(&x, &y, "linear").unwrap();
    near(t.coefficients[0], 1.4285714285714308);
    near(t.coefficients[1], 0.9047619047619043);
    near(t.r2, 0.9047619047619048);
    near(t.p_values[1].unwrap(), 0.0002801804615488685);
    near(t.residual_se, 0.7766431633476233);
    assert_eq!(t.points.len(), 101);
}
#[test]
fn transformed_trends_and_domains() {
    let x = [1., 2., 3., 4., 5., 6.];
    for kind in ["log", "exp", "power", "poly2"] {
        let y: Vec<_> = x
            .iter()
            .map(|v: &f64| match kind {
                "log" => 2. + 3. * v.ln(),
                "exp" => (1. + 0.2 * v).exp(),
                "power" => 2. * v.powf(1.5),
                _ => 1. + 2. * v + v * v,
            })
            .collect();
        near(trend(&x, &y, kind).unwrap().r2, 1.);
    }
    assert!(trend(&[0., 1., 2.], &[1., 2., 3.], "log").is_err());
    assert!(trend(&x, &[1.; 6], "linear").is_err());
}
#[test]
fn profile_scipy_reference() {
    let p = profile(&[1., 2., 2., 3., 4., 5., 7., 12.]).unwrap();
    near(p.normality_statistic, 1.9480610882487426);
    near(p.normality_p, 0.37755820221497005);
    near(p.description.skew.unwrap(), 1.4873956027272452);
    near(p.description.kurtosis.unwrap(), 2.227555555555555);
    assert_eq!(p.iqr_outliers, 1);
    assert_eq!(p.fits.len(), 5);
    assert!(p.fits.windows(2).all(|w| w[0].aic <= w[1].aic));
}
#[test]
fn forecast_intervals_and_seasonality() {
    let x: Vec<_> = (0..40).map(|i| i as f64).collect();
    let f = forecast(&x, 4, None).unwrap();
    for (i, p) in f.iter().enumerate() {
        assert!((p.yhat - (40 + i) as f64).abs() < 0.1);
        assert!(p.lo95 <= p.lo80 && p.lo80 <= p.yhat && p.yhat <= p.hi80 && p.hi80 <= p.hi95);
    }
    let seasonal: Vec<_> = (0..80)
        .map(|i| i as f64 + [0., 5., -2., -3.][i % 4])
        .collect();
    let f = forecast(&seasonal, 4, Some(4)).unwrap();
    for (i, p) in f.iter().enumerate() {
        assert!((p.yhat - (80 + i) as f64 - [0., 5., -2., -3.][i]).abs() < 0.5);
    }
    assert!(forecast(&x, 0, None).is_err());
}
#[test]
fn anomalies_and_brent() {
    assert_eq!(
        anomaly_scores(&[1., 1., 1., 1., 100.], "robust_z", None)
            .unwrap()
            .iter()
            .filter(|p| p.flagged)
            .count(),
        1
    );
    assert_eq!(
        anomaly_scores(&[1., 1., 1., 1., 100.], "iqr", None)
            .unwrap()
            .iter()
            .filter(|p| p.flagged)
            .count(),
        1
    );
    near(goal_seek("x^2", "x", 25., 0., 10.).unwrap().root, 5.);
    assert!(goal_seek("x", "x", 25., 0., 10.).is_err());
}
#[test]
fn decomposition_quotes_and_validates() {
    let q = decomposition_sql(
        "a\"b",
        "GDP",
        "sum",
        &["region".into(), "country".into()],
        &Default::default(),
    )
    .unwrap();
    assert!(q.contains("\"a\"\"b\""));
    assert!(q.contains("variance_explained"));
    assert!(decomposition_sql(
        "t",
        "v",
        "sum); DROP TABLE t",
        &["x".into()],
        &Default::default()
    )
    .is_err());
}
