use kalq_analysis::actuarial::*;
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8, "{a} != {b}");
}
// Numerical test vectors only, from the ChainLadder package vignette:
// https://mages.github.io/ChainLadder/articles/ChainLadder.html
// MackChainLadder(RAA, est.sigma="Mack"); no reference implementation copied.
fn raa() -> Vec<Vec<f64>> {
    vec![
        vec![
            5012., 8269., 10907., 11805., 13539., 16181., 18009., 18608., 18662., 18834.,
        ],
        vec![
            106., 4285., 5396., 10666., 13782., 15599., 15496., 16169., 16704.,
        ],
        vec![3410., 8992., 13873., 16141., 18735., 22214., 22863., 23466.],
        vec![5655., 11555., 15766., 21266., 23425., 26083., 27067.],
        vec![1092., 9565., 15836., 22169., 25955., 26180.],
        vec![1513., 6445., 11702., 12935., 15852.],
        vec![557., 4020., 10946., 12314.],
        vec![1351., 6947., 13112.],
        vec![3133., 5395.],
        vec![2063.],
    ]
}
#[test]
fn raa_ultimates() {
    let r = chain_ladder(&raa()).unwrap();
    for (a, b) in r.ultimate.iter().zip([
        18834., 16858., 24083., 28703., 28927., 19501., 17749., 24019., 16045., 18402.,
    ]) {
        assert!((a / b - 1.).abs() < 0.001, "{a} {b}");
    }
    assert!((r.ultimate.iter().sum::<f64>() / 213122.23 - 1.).abs() < 0.001);
}
#[test]
fn raa_mack_se() {
    let r = mack(&raa()).unwrap();
    near(r.standard_errors[0], 0.);
    for (a, b) in r.standard_errors[1..].iter().zip([
        206.2, 623.4, 747.2, 1469.5, 2001.9, 2209.2, 5357.9, 6333.2, 24566.3,
    ]) {
        assert!((a / b - 1.).abs() < 0.001, "{a} {b}");
    }
    assert!((r.total_standard_error / 26909.01 - 1.).abs() < 0.001);
}
#[test]
fn life_reference() {
    let t = life_table_qx(&[60., 61., 62.], &[0.1, 0.2, 1.], 100.).unwrap();
    near(t.rows[1].lx, 90.);
    near(t.rows[2].lx, 72.);
    near(t.rows[0].ex, 2.12);
}
#[test]
fn commutation_reference() {
    let t = life_table_qx(&[0., 1.], &[0.5, 1.], 100.).unwrap();
    let c = commutation(&t, 0.).unwrap();
    near(c.nx[0], 150.);
    near(c.mx[0], 100.);
}
#[test]
fn annuity_identity() {
    let t = life_table_qx(&[0., 1., 2.], &[0.1, 0.2, 1.], 100.).unwrap();
    let a = annuity_due(&t, 0, 3, 0.05).unwrap().value;
    let insurance = life_insurance(&t, 0, None, 0.05).unwrap().value;
    near(insurance, 1. - 0.05 / 1.05 * a);
}
#[test]
fn npv_reference() {
    near(
        npv(&[-100., 60., 60.], 0.1).unwrap().value,
        4.132231404958667,
    );
}
#[test]
fn irr_reference() {
    near(irr(&[-100., 110.], -0.5, 1., 1e-12).unwrap().value, 0.1);
}
#[test]
fn km_reference() {
    let s = kaplan_meier(&[1., 2., 2., 3.], &[true, true, false, true]).unwrap();
    near(s.rows[0].survival, 0.75);
    near(s.rows[1].survival, 0.5);
    near(s.rows[2].survival, 0.);
}
#[test]
fn bf_reference() {
    let r = bornhuetter_ferguson(
        &[vec![100., 200., 300.], vec![100., 200.], vec![100.]],
        &[300.; 3],
    )
    .unwrap();
    near(r.ibnr[1], 100.);
    near(r.ibnr[2], 200.);
}
#[test]
fn cape_cod_reference() {
    let r = cape_cod(
        &[vec![100., 200., 300.], vec![100., 200.], vec![100.]],
        &[500.; 3],
    )
    .unwrap();
    near(r.loss_ratio, 0.6);
}
#[test]
fn deaths_exposure_reference() {
    let t = life_table(&[0., 1.], &[10., 90.], &[100., 90.], 100.).unwrap();
    near(t.rows[1].lx, 90.);
}
#[test]
fn table_rejects_unclosed() {
    assert!(life_table_qx(&[0., 1.], &[0.1, 0.2], 100.).is_err());
}
#[test]
fn table_rejects_bad_ages() {
    assert!(life_table_qx(&[0., 2.], &[0.1, 1.], 100.).is_err());
}
#[test]
fn table_rejects_bad_qx() {
    assert!(life_table_qx(&[0., 1.], &[-0.1, 1.], 100.).is_err());
}
#[test]
fn table_rejects_early_extinction() {
    assert!(life_table_qx(&[0., 1.], &[1., 1.], 100.).is_err());
}
#[test]
fn table_rejects_bad_radix() {
    assert!(life_table_qx(&[0.], &[1.], 0.).is_err());
}
#[test]
fn table_rejects_zero_exposure() {
    assert!(life_table(&[0.], &[0.], &[0.], 100.).is_err());
}
#[test]
fn life_conservation_property() {
    for q in [0.01, 0.1, 0.5, 0.99] {
        let t = life_table_qx(&[0., 1., 2.], &[q, q, 1.], 1000.).unwrap();
        near(t.rows.iter().map(|r| r.dx).sum(), 1000.);
        for w in t.rows.windows(2) {
            near(w[0].lx - w[0].dx, w[1].lx);
            near(
                w[0].total_person_years,
                w[0].person_years + w[1].total_person_years,
            );
        }
    }
}
#[test]
fn commutation_annuity_property() {
    let t = life_table_qx(&[50., 51., 52.], &[0.1, 0.2, 1.], 1000.).unwrap();
    for i in [0., 0.03, 0.1] {
        let c = commutation(&t, i).unwrap();
        near(c.nx[0] / c.dx[0], annuity_due(&t, 0, 3, i).unwrap().value);
        near(
            c.mx[0] / c.dx[0],
            life_insurance(&t, 0, None, i).unwrap().value,
        );
    }
}
#[test]
fn due_immediate_difference() {
    let t = life_table_qx(&[0., 1., 2.], &[0.1, 0.2, 1.], 100.).unwrap();
    near(
        annuity_due(&t, 0, 3, 0.1).unwrap().value - annuity_immediate(&t, 0, 3, 0.1).unwrap().value,
        1.,
    );
}
#[test]
fn term_insurance_reference() {
    let t = life_table_qx(&[0., 1.], &[0.1, 1.], 100.).unwrap();
    near(
        life_insurance(&t, 0, Some(1), 0.1).unwrap().value,
        0.1 / 1.1,
    );
}
#[test]
fn zero_term() {
    let t = life_table_qx(&[0.], &[1.], 100.).unwrap();
    near(annuity_due(&t, 0, 0, 0.).unwrap().value, 0.);
    near(life_insurance(&t, 0, Some(0), 0.).unwrap().value, 0.);
}
#[test]
fn excessive_term() {
    let t = life_table_qx(&[0.], &[1.], 100.).unwrap();
    assert!(annuity_due(&t, 0, 2, 0.).is_err());
}
#[test]
fn discount_reference() {
    near(discount(0.1, 2.).unwrap().value, 1. / 1.21);
}
#[test]
fn discount_bad_rate() {
    assert!(discount(-1., 2.).is_err());
}
#[test]
fn npv_zero_rate() {
    near(npv(&[-100., 50., 60.], 0.).unwrap().value, 10.);
}
#[test]
fn irr_no_bracket() {
    assert!(irr(&[100., 110.], 0., 1., 1e-9).is_err());
}
#[test]
fn chain_constant_factors() {
    let r = chain_ladder(&[vec![10., 20., 40.], vec![20., 40.], vec![30.]]).unwrap();
    assert_eq!(r.factors, vec![2., 2.]);
    assert_eq!(r.ultimate, vec![40., 80., 120.]);
}
#[test]
fn chain_bad_shape() {
    assert!(chain_ladder(&[vec![10., 20.], vec![10., 20.]]).is_err());
}
#[test]
fn chain_zero_claims() {
    assert!(chain_ladder(&[vec![0., 20.], vec![10.]]).is_err());
}
#[test]
fn chain_scaling_property() {
    let t = raa();
    let a = chain_ladder(&t).unwrap();
    let scaled: Vec<Vec<_>> = t
        .iter()
        .map(|r| r.iter().map(|v| v * 10.).collect())
        .collect();
    let b = chain_ladder(&scaled).unwrap();
    for (x, y) in a.factors.iter().zip(&b.factors) {
        near(*x, *y);
    }
    for (x, y) in a.ultimate.iter().zip(&b.ultimate) {
        near(x * 10., *y);
    }
}
#[test]
fn mack_components() {
    let r = mack(&raa()).unwrap();
    for i in 0..10 {
        assert!(
            (r.standard_errors[i].powi(2) - r.process_variance[i] - r.parameter_variance[i]).abs()
                < 1e-6
        );
    }
    assert!(r.total_standard_error.powi(2) > r.standard_errors.iter().map(|s| s * s).sum());
}
#[test]
fn mack_small_triangle() {
    assert!(mack(&[vec![10., 20.], vec![10.]]).is_err());
}
#[test]
fn bf_zero_prior() {
    let r = bornhuetter_ferguson(&raa(), &[0.; 10]).unwrap();
    assert!(r.ibnr.iter().all(|v| *v == 0.));
}
#[test]
fn cape_bad_premium() {
    assert!(cape_cod(&raa(), &[0.; 10]).is_err());
}
#[test]
fn km_all_censored() {
    let r = kaplan_meier(&[1., 2., 3.], &[false; 3]).unwrap();
    assert!(r
        .rows
        .iter()
        .all(|r| r.survival == 1. && r.standard_error == 0.));
}
#[test]
fn km_tied_events() {
    let r = kaplan_meier(&[1., 1., 1., 2.], &[true, true, false, true]).unwrap();
    near(r.rows[0].survival, 0.5);
    assert_eq!(r.rows[0].at_risk, 4);
}
#[test]
fn km_greenwood() {
    let r = kaplan_meier(&[1., 2., 3., 4.], &[true; 4]).unwrap();
    near(r.rows[0].standard_error, (0.75_f64 * 0.25 / 4.).sqrt());
}
#[test]
fn km_invalid_lengths() {
    assert!(kaplan_meier(&[1., 2.], &[true]).is_err());
}
#[test]
fn actuarial_json() {
    let v = serde_json::to_value(mack(&raa()).unwrap()).unwrap();
    assert!(v["total_standard_error"].is_number());
}
