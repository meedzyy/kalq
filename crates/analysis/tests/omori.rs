use kalq_analysis::likelihood;
#[test]
fn poisson_process_mle_recovers_quantiles() {
    // Inverse integrated intensity for K=100,c=.1,p=1.2, window [0,10].
    let c = 0.1_f64;
    let p = 1.2;
    let integral = ((10. + c).powf(1. - p) - c.powf(1. - p)) / (1. - p);
    let n = (100. * integral).round() as usize;
    let times: Vec<_> = (0..n)
        .map(|i| {
            (c.powf(1. - p) + (1. - p) * integral * (i as f64 + 0.5) / n as f64).powf(1. / (1. - p))
                - c
        })
        .collect();
    let fit = likelihood::omori(&times, 0., 10.).unwrap();
    assert!((fit.params[0] - 100.).abs() < 1.);
    assert!((fit.params[1] - c).abs() < 0.003);
    assert!((fit.params[2] - p).abs() < 0.003);
}
