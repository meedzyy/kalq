use kalq_analysis::scientific::*;
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}
#[test]
fn polynomial_reference() {
    let r = fit_polynomial(&[0., 1., 2., 3.], &[1., 6., 17., 34.], 2).unwrap();
    for (a, b) in r.params.iter().zip([1., 2., 3.]) {
        near(*a, b);
    }
}
#[test]
fn exponential_reference() {
    let x = [0., 1., 2., 3., 4.];
    let y = x.map(|x: f64| 2. * (0.3 * x).exp());
    let r = fit_exponential(&x, &y).unwrap();
    near(r.params[0], 2.);
    near(r.params[1], 0.3);
}
#[test]
fn power_reference() {
    let x = [1., 2., 3., 4., 5.];
    let y = x.map(|x: f64| 3. * x.powf(1.5));
    let r = fit_power(&x, &y).unwrap();
    near(r.params[0], 3.);
    near(r.params[1], 1.5);
}
#[test]
fn logistic_reference() {
    let x = [-3., -2., -1., 0., 1., 2., 3.];
    let y = x.map(|x: f64| 10. / (1. + (-1.2 * (x - 0.3)).exp()));
    let r = fit_logistic(&x, &y, [9., 1., 0.]).unwrap();
    near(r.params[0], 10.);
    near(r.params[1], 1.2);
    near(r.params[2], 0.3);
}
#[test]
fn custom_fit() {
    let x = [0., 1., 2., 3.];
    let y = [2., 3., 6., 11.];
    let r = curve_fit(
        &x,
        &y,
        &[1., 1.],
        |x, p| p[0] + p[1] * x * x,
        FitOptions::default(),
    )
    .unwrap();
    near(r.params[0], 2.);
    near(r.params[1], 1.);
}
#[test]
fn linear_interp() {
    near(
        interpolate_linear(&[0., 1., 2.], &[0., 2., 4.], &[0.5])
            .unwrap()
            .values[0],
        1.,
    );
}
#[test]
fn spline_reference() {
    let r = interpolate_cubic(&[0., 1., 2.], &[0., 1., 0.], &[0.5, 1.5]).unwrap();
    near(r.values[0], 0.6875);
    near(r.values[1], 0.6875);
}
#[test]
fn integral_reference() {
    near(
        integrate(|x| x.sin(), 0., std::f64::consts::PI, 1e-10)
            .unwrap()
            .value,
        2.,
    );
}
#[test]
fn brent_reference() {
    near(
        brent(|x| x * x - 2., 0., 2., 1e-12).unwrap().root,
        2_f64.sqrt(),
    );
}
#[test]
fn ode_exponential() {
    let r = rk45(
        |_, y, dy| dy[0] = y[0],
        (0., 1.),
        &[1.],
        OdeOptions::default(),
    )
    .unwrap();
    near(r.states.last().unwrap()[0], std::f64::consts::E);
}
#[test]
fn ode_system() {
    let r = rk45(
        |_, y, dy| {
            dy[0] = y[1];
            dy[1] = -y[0];
        },
        (0., std::f64::consts::TAU),
        &[1., 0.],
        OdeOptions::default(),
    )
    .unwrap();
    near(r.states.last().unwrap()[0], 1.);
    near(r.states.last().unwrap()[1], 0.);
}
#[test]
fn fft_sine() {
    let x: Vec<_> = (0..64)
        .map(|i| (std::f64::consts::TAU * 4. * i as f64 / 64.).sin())
        .collect();
    let p = power_spectrum(&x, 64.).unwrap();
    near(p.frequency[4], 4.);
    near(p.power[4], 0.5);
    near(p.power.iter().sum(), 0.5);
}
#[test]
fn moving_reference() {
    assert_eq!(
        moving_average(&[1., 2., 3., 4.], 2).unwrap().values,
        vec![1.5, 2.5, 3.5]
    );
}
#[test]
fn smoothing_reference() {
    assert_eq!(
        exponential_smoothing(&[2., 4., 8.], 0.5).unwrap().values,
        vec![2., 3., 5.5]
    );
}
#[test]
fn linear_reference() {
    let r = fit_linear(&[0., 1., 2.], &[1., 3., 5.]).unwrap();
    near(r.params[0], 1.);
    near(r.params[1], 2.);
    near(r.r2, 1.);
}
#[test]
fn polynomial_exact_square() {
    let r = fit_polynomial(&[0., 1., 2.], &[1., 2., 5.], 2).unwrap();
    near(r.params[2], 1.);
}
#[test]
fn polynomial_bad_degree() {
    assert!(fit_polynomial(&[0., 1.], &[1., 2.], 2).is_err());
}
#[test]
fn polynomial_singular() {
    assert!(fit_polynomial(&[1.; 3], &[1., 2., 3.], 1).is_err());
}
#[test]
fn fit_bad_lengths() {
    assert!(fit_linear(&[1., 2.], &[1., 2., 3.]).is_err());
}
#[test]
fn fit_nonfinite_model() {
    assert!(curve_fit(
        &[0., 1.],
        &[1., 2.],
        &[1.],
        |_, _| f64::NAN,
        FitOptions::default()
    )
    .is_err());
}
/// The last digit of `powf` differs between systems (a power fit of this very table gave up on
/// Windows only). Whatever the last digit does, the fit must end with the same answer.
#[test]
fn fit_survives_the_last_digit() {
    let x = [1., 2., 3., 4., 5., 6.];
    let y = [2.1, 3.9, 6.2, 7.8, 10.1, 12.2];
    let reference = fit_power(&x, &y).unwrap();
    for seed in 1..=400u64 {
        let state = std::cell::Cell::new(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let last_digit = || {
            let mut s = state.get();
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            state.set(s);
            1. + ((s >> 32) % 3) as f64 * f64::EPSILON - f64::EPSILON
        };
        let r = curve_fit(
            &x,
            &y,
            &[2., 1.],
            |x, p| p[0] * x.powf(p[1]) * last_digit(),
            FitOptions::default(),
        )
        .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        near(r.params[0], reference.params[0]);
        near(r.params[1], reference.params[1]);
    }
}
/// From a start where the curve is flat, the search cannot move. That is not an answer.
#[test]
fn a_bad_start_is_not_called_an_answer() {
    let x: Vec<f64> = (0..14).map(f64::from).collect();
    let y = [
        0.663, 0.258, 1.328, -0.118, -0.600, 0.242, 0.153, 0.791, 2.876, 7.206, 8.179, 8.383,
        9.281, 8.047,
    ];
    // Three starts far away: too steep, everything on the flat top, everything on the flat foot.
    for start in [[69.35, 26.7, 2.44], [10., 0.8, -100.], [10., 0.8, 1000.]] {
        // Either it finds the real curve all the same, or it says that it found none.
        if let Ok(r) = fit_logistic(&x, &y, start) {
            assert!(
                r.r2 > 0.97 && (r.params[2] - 8.35).abs() < 0.3,
                "{start:?} gave {:?}, R² {}",
                r.params,
                r.r2
            );
        }
    }
    // From a sensible start the same data has its answer.
    let r = fit_logistic(&x, &y, [9., 1., 8.]).unwrap();
    assert!(
        r.r2 > 0.97 && (r.params[2] - 8.35).abs() < 0.3,
        "{:?}",
        r.params
    );
    // An exponential that is zero everywhere but at one point.
    let x = [0., 1., 2., 3., 4.];
    let y = x.map(|x: f64| 2. * (0.3 * x).exp());
    let model = |x: f64, p: &[f64]| p[0] * (p[1] * x).exp();
    assert!(curve_fit(&x, &y, &[2., -1000.], model, FitOptions::default()).is_err());
}
/// Two starts that led to a flat stretch or to nothing, although the curve is an ordinary one.
#[test]
fn fits_leave_the_flat_stretch() {
    let x = [
        0.3, 0.775, 1.761, 2.297, 2.768, 3.193, 5.774, 6.992, 6.582, 3.453, 10.794, 4.686, 10.832,
        13.309,
    ];
    let y = [
        0.794, 4.333, 18.93, 25.86, 44.09, 51.4, 161.2, 243., 199.1, 71.13, 487.7, 110.2, 469.8,
        611.2,
    ];
    let power = |x: f64, p: &[f64]| p[0] * x.powf(p[1]);
    for start in [[19.8143, -71.5729], [10., 1.6]] {
        if let Ok(r) = curve_fit(&x, &y, &start, power, FitOptions::default()) {
            assert!(r.r2 > 0.99, "{start:?}: {:?} R² {}", r.params, r.r2);
        }
    }
}
/// A curve with a pole: from a start far off, large steps end on the wrong side of it (K below
/// zero), small ones find the way.
#[test]
fn michaelis_menten_from_far_away() {
    let x: Vec<f64> = (0..12).map(|i| 0.2 + f64::from(i) * 0.7).collect();
    let model = |x: f64, p: &[f64]| p[0] * x / (p[1] + x);
    for (truth, start) in [
        ([9.76, 3.74], [0.041, 33.422]),
        ([5.88, 1.46], [0.027, 988.552]),
        ([6.67, 2.18], [0.009, 151.178]),
    ] {
        let y: Vec<f64> = x.iter().map(|&x| model(x, &truth)).collect();
        let r = curve_fit(&x, &y, &start, model, FitOptions::default())
            .unwrap_or_else(|e| panic!("{start:?}: {e}"));
        near(r.params[0], truth[0]);
        near(r.params[1], truth[1]);
    }
}
/// The answer must not depend on the units of the data.
#[test]
fn fits_work_at_every_size() {
    let x: Vec<f64> = (1..=6).map(f64::from).collect();
    let model = |x: f64, p: &[f64]| p[0] * x.powf(p[1]);
    for size in [1e-15, 1e-12, 1e-9, 1e-3, 1., 1e6, 1e9, 1e12] {
        for exact in [true, false] {
            let noise = [0.01, -0.02, 0.015, 0., -0.01, 0.005];
            let y: Vec<f64> = (0..6)
                .map(|i| 3. * size * x[i].powf(1.5) * if exact { 1. } else { 1. + noise[i] })
                .collect();
            for start in [[size, 0.5], [size, 3.], [2.5 * size, 1.2]] {
                let r = curve_fit(&x, &y, &start, model, FitOptions::default())
                    .unwrap_or_else(|e| panic!("size {size:e} start {start:?}: {e}"));
                assert!(
                    r.r2 > 0.999
                        && (r.params[0] / size - 3.).abs() < 0.1
                        && (r.params[1] - 1.5).abs() < 0.03,
                    "size {size:e} start {start:?}: {:?}",
                    r.params
                );
            }
        }
    }
}
/// Large values with small differences: the last digits are all rounding, the fit must still end.
#[test]
fn fit_ends_when_only_rounding_is_left() {
    let x: Vec<f64> = (0..10).map(|i| f64::from(i) * 0.1).collect();
    let noise = [0.3, -1.1, 0.8, 0.1, -0.4, 1.3, -0.9, 0.2, -0.6, 0.7];
    let y: Vec<f64> = (0..10)
        .map(|i| 1e6 * (1.5e-6 * x[i]).exp() + noise[i])
        .collect();
    let model = |x: f64, p: &[f64]| p[0] * (p[1] * x).exp();
    for start in [[0.99e6, 1e-6], [1e6, 2e-6], [1.01e6, 3e-6]] {
        let r = curve_fit(&x, &y, &start, model, FitOptions::default())
            .unwrap_or_else(|e| panic!("{start:?}: {e}"));
        assert!((r.params[0] - 1e6).abs() < 3., "{:?}", r.params);
    }
}
#[test]
fn fit_iteration_limit() {
    assert!(curve_fit(
        &[0., 1., 2.],
        &[2., 4., 8.],
        &[100., 10.],
        |x, p| p[0] * (p[1] * x).exp(),
        FitOptions {
            max_iterations: 1,
            ..Default::default()
        }
    )
    .is_err());
}
#[test]
fn exponential_bad_y() {
    assert!(fit_exponential(&[0., 1.], &[0., 1.]).is_err());
}
#[test]
fn power_bad_x() {
    assert!(fit_power(&[0., 1.], &[1., 2.]).is_err());
}
#[test]
fn interpolation_at_knots() {
    let x = [0., 1., 2., 3.];
    let y = [1., 4., 2., 8.];
    assert_eq!(interpolate_linear(&x, &y, &x).unwrap().values, y);
    for (a, b) in interpolate_cubic(&x, &y, &x).unwrap().values.iter().zip(y) {
        near(*a, b);
    }
}
#[test]
fn interpolation_rejects_duplicates() {
    assert!(interpolate_cubic(&[0., 0., 1.], &[1., 2., 3.], &[0.5]).is_err());
}
#[test]
fn interpolation_no_extrapolation() {
    assert!(interpolate_linear(&[0., 1.], &[1., 2.], &[2.]).is_err());
}
#[test]
fn spline_two_knots() {
    near(
        interpolate_cubic(&[0., 1.], &[1., 3.], &[0.5])
            .unwrap()
            .values[0],
        2.,
    );
}
#[test]
fn integral_polynomial() {
    near(integrate(|x| x.powi(4), 0., 1., 1e-10).unwrap().value, 0.2);
}
#[test]
fn integral_reversed() {
    near(integrate(|x| x * x, 1., 0., 1e-10).unwrap().value, -1. / 3.);
}
#[test]
fn integral_zero_interval() {
    near(integrate(|_| f64::NAN, 1., 1., 1e-10).unwrap().value, 0.);
}
#[test]
fn integral_nonfinite() {
    assert!(integrate(|_| f64::NAN, 0., 1., 1e-10).is_err());
}
#[test]
fn integral_bad_tolerance() {
    assert!(integrate(|x| x, 0., 1., 0.).is_err());
}
#[test]
fn brent_endpoint() {
    near(brent(|x| x, 0., 1., 1e-10).unwrap().root, 0.);
}
#[test]
fn brent_no_root() {
    assert!(brent(|x| x * x + 1., -1., 1., 1e-10).is_err());
}
#[test]
fn brent_nonfinite() {
    assert!(brent(|_| f64::NAN, 0., 1., 1e-10).is_err());
}
#[test]
fn ode_backward() {
    let r = rk45(
        |_, y, dy| dy[0] = y[0],
        (1., 0.),
        &[std::f64::consts::E],
        OdeOptions::default(),
    )
    .unwrap();
    near(r.states.last().unwrap()[0], 1.);
    assert_eq!(*r.times.last().unwrap(), 0.);
}
#[test]
fn ode_zero_span() {
    let r = rk45(
        |_, _, dy| dy[0] = 1.,
        (0., 0.),
        &[2.],
        OdeOptions::default(),
    )
    .unwrap();
    assert_eq!(r.states, vec![vec![2.]]);
}
#[test]
fn ode_rejects_steps() {
    let r = rk45(
        |_, y, dy| dy[0] = -10. * y[0],
        (0., 1.),
        &[1.],
        OdeOptions {
            initial_step: 1.,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(r.rejected_steps > 0);
    near(r.states.last().unwrap()[0], (-10_f64).exp());
}
#[test]
fn ode_unwritten_derivative() {
    assert!(rk45(|_, _, _| {}, (0., 1.), &[1.], OdeOptions::default()).is_err());
}
#[test]
fn ode_step_limit() {
    assert!(rk45(
        |_, y, dy| dy[0] = y[0],
        (0., 100.),
        &[1.],
        OdeOptions {
            max_steps: 1,
            ..Default::default()
        }
    )
    .is_err());
}
#[test]
fn fft_dc() {
    let p = power_spectrum(&[2.; 8], 8.).unwrap();
    near(p.power[0], 4.);
    near(p.power.iter().skip(1).sum(), 0.);
}
#[test]
fn fft_nyquist() {
    let p = power_spectrum(&[1., -1., 1., -1.], 4.).unwrap();
    near(p.power[2], 1.);
}
#[test]
fn fft_parseval_odd_property() {
    let x = [1., 2., -3., 4., -2.];
    let p = power_spectrum(&x, 10.).unwrap();
    near(
        p.power.iter().sum(),
        x.iter().map(|v| v * v).sum::<f64>() / 5.,
    );
}
#[test]
fn fft_bad_rate() {
    assert!(power_spectrum(&[1., 2.], 0.).is_err());
}
#[test]
fn moving_identity() {
    assert_eq!(
        moving_average(&[1., 2., 3.], 1).unwrap().values,
        vec![1., 2., 3.]
    );
}
#[test]
fn moving_full() {
    assert_eq!(moving_average(&[1., 2., 3.], 3).unwrap().values, vec![2.]);
}
#[test]
fn moving_bad_window() {
    assert!(moving_average(&[1., 2.], 0).is_err());
    assert!(moving_average(&[1., 2.], 3).is_err());
}
#[test]
fn smoothing_identity() {
    assert_eq!(
        exponential_smoothing(&[1., 2., 3.], 1.).unwrap().values,
        vec![1., 2., 3.]
    );
}
#[test]
fn smoothing_bad_alpha() {
    assert!(exponential_smoothing(&[1., 2.], 0.).is_err());
}
#[test]
fn scientific_json() {
    let r = serde_json::to_value(brent(|x| x * x - 2., 0., 2., 1e-10).unwrap()).unwrap();
    assert!(r["root"].is_number());
}
#[test]
fn interpolation_overflow_is_error() {
    assert!(interpolate_linear(&[0., 1.], &[-1e308, 1e308], &[0.5]).is_err());
    assert!(interpolate_cubic(&[0., 1., 2.], &[-1e308, 1e308, 0.], &[0.5]).is_err());
}
#[test]
fn spectrum_overflow_is_error() {
    assert!(power_spectrum(&[1e308, 1e308], 1.).is_err());
}
