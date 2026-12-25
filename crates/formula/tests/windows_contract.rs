mod common;
use common::*;
#[test]
fn ordered_windows() {
    assert_eq!(
        nums("=RUNNINGSUM(Orders[Amount],Orders[id])", "Orders"),
        vec![100., 150., 170., 170., 200., 210.]
    );
    assert_eq!(
        nums("=CUMSUM(Orders[Amount],Orders[id])", "Orders"),
        vec![100., 150., 170., 170., 200., 210.]
    );
    let moving = column("=MOVINGAVG(Orders[Amount],2,Orders[id])", "Orders");
    assert_eq!(
        moving.iter().map(Cell::num).collect::<Vec<_>>(),
        vec![100., 75., 35., 20., 30., 20.]
    );
    let lag = column("=LAG(Orders[Amount],1,Orders[id])", "Orders");
    assert!(lag[0].is_null());
    assert_eq!(lag[1].num(), 100.);
    let lead = column("=LEAD(Orders[Amount],1,Orders[id])", "Orders");
    assert_eq!(lead[0].num(), 50.);
    assert!(lead[5].is_null());
    assert!(approx(
        column("=PCTOFTOTAL(Orders[Amount])", "Orders")[0].num(),
        100. / 210.
    ));
}
#[test]
fn rank_windows() {
    assert_eq!(
        column("=RANK.EQ([@Amount],Orders[Amount])", "Orders")[0].num(),
        1.
    );
    assert_eq!(
        column("=RANK.AVG([@Amount],Orders[Amount])", "Orders")[0].num(),
        1.
    );
    assert_eq!(
        column("=PERCENTRANK(Orders[Amount],[@Amount])", "Orders")[0].num(),
        1.
    );
}
#[test]
fn yoy_and_rank_edges() {
    let db = db();
    db.execute_batch("INSERT INTO Orders VALUES (7,'C3',60,1,DATE '2026-12-01')")
        .unwrap();
    let c = compile_with("=YOY(Orders[Amount],Orders[Date])", Some("Orders")).unwrap();
    let values = exec(&db, &c);
    assert!(values[0].is_null());
    assert_eq!(values[6].num(), 1.);
    let rank = column("=PERCENTRANK(Orders[Amount],25,3)", "Orders");
    assert_eq!(rank[0].num(), 0.375);
    assert!(compile_with("=MOVINGAVG(Orders[Amount],0)", Some("Orders")).is_err());
}
#[test]
fn rank_excel_order_and_error_semantics() {
    assert_eq!(
        column("=RANK.EQ([@Amount],Orders[Amount],2)", "Orders")[0].num(),
        5.
    );
    assert_eq!(
        column("=RANK.AVG(999,Orders[Amount])", "Orders")[0].err,
        Some(7)
    );
    let error = compile_with("=PERCENTRANK(Orders[Amount],25,0)", Some("Orders")).unwrap_err();
    assert_eq!(error.code, kalq_formula::ErrorCode::Num);
    assert_eq!(
        column("=PERCENTRANK(Orders[Amount],999)", "Orders")[0].err,
        Some(7)
    );
}

#[test]
fn ranking_current_column_uses_one_scan_and_preserves_blank_zero_ties() {
    for formula in [
        "=RANK.EQ([@Amount],Orders[Amount])",
        "=RANK.AVG([@Amount],Orders[Amount])",
        "=PERCENTRANK(Orders[Amount],[@Amount])",
    ] {
        let c = compile_with(formula, Some("Orders")).unwrap();
        assert_eq!(
            c.query_sql.matches("FROM \"Orders\"").count(),
            1,
            "ranking must use one scan: {}",
            c.query_sql
        );
    }
    let db = db();
    db.execute_batch(
        "INSERT INTO Orders VALUES (7,'C4',0,1,DATE '2026-01-01'),(8,'C5',20,1,DATE '2026-01-01')",
    )
    .unwrap();
    let c = compile_with("=RANK.AVG([@Amount],Orders[Amount])", Some("Orders")).unwrap();
    let ranks = exec(&db, &c);
    assert_eq!(ranks[2].num(), 4.5);
    assert_eq!(ranks[3].num(), 7.);
    assert_eq!(ranks[6].num(), 7.);
    let c = compile_with("=PERCENTRANK(Orders[Amount],[@Amount])", Some("Orders")).unwrap();
    let ranks = exec(&db, &c);
    assert_eq!(ranks[2].num(), 0.333);
    assert_eq!(ranks[3].num(), 0.);
    assert_eq!(ranks[6].num(), 0.);
    db.execute_batch(
        "DELETE FROM Orders WHERE id=7; INSERT INTO Orders VALUES (9,'C6',-10,1,DATE '2026-01-01')",
    )
    .unwrap();
    let ranks = exec(&db, &c);
    assert_eq!(ranks[3].num(), 0.083);
    let c = compile_with("=RANK.EQ([@Amount],Orders[Amount])", Some("Orders")).unwrap();
    assert_eq!(exec(&db, &c)[3].err, Some(7));
}

#[test]
fn rank_functions_also_support_scalar_excel_calls() {
    assert_num!("=RANK.EQ(100,Orders[Amount])", 1.);
    assert_num!("=RANK.AVG(100,Orders[Amount])", 1.);
    assert_num!("=PERCENTRANK(Orders[Amount],25)", 0.375);
    assert_num!("=RANK.EQ(SUM(Rates[MinAmt])/3,Orders[Amount],1)", 4.);
}

#[test]
fn lag_and_lead_preserve_text_and_date_types() {
    let lag = column("=LAG(Orders[CustomerID],1,Orders[id])", "Orders");
    assert_eq!(
        lag.iter().map(|c| c.s.as_deref()).collect::<Vec<_>>(),
        vec![None, Some("C1"), Some("c1"), Some("C2"), None, Some("C3")]
    );
    let lead = column("=LEAD(Orders[Date],1,Orders[id])", "Orders");
    assert_eq!(lead[0].text(), "2026-02-05");
    assert!(lead[5].is_null());
    assert_eq!(
        compile_with("=LEAD(Orders[Date],1,Orders[id])", Some("Orders"))
            .unwrap()
            .ty,
        kalq_formula::ScalarType::Date
    );
}
