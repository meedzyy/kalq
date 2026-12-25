mod common;

#[test]
fn conditional_statistics_contract() {
    for (name, expected) in [
        ("MEANIFS", 7.5),
        ("MEDIANIFS", 7.5),
        ("STDEVIFS", 3.5355339059327378),
        ("STDEV.S.IFS", 3.5355339059327378),
        ("VARIFS", 12.5),
        ("COUNTUNIQUEIFS", 2.0),
    ] {
        assert_num!(
            &format!("={name}(Table1[Money Amount],Table1[Category 1],\"YES\")"),
            expected
        );
    }
    assert_num!(
        "=MEDIANIF(Table1[Category 1],\"YES\",Table1[Money Amount])",
        7.5
    );
    assert_num!(
        "=PERCENTILEIFS(Table1[Money Amount],0.25,Table1[Category 1],\"YES\")",
        6.25
    );
    assert_num!(
        "=QUARTILEIFS(Table1[Money Amount],1,Table1[Category 1],\"YES\")",
        6.25
    );
    assert_num!(
        "=SUMPRODUCTIFS(Table1[Money Amount],Table1[Qty],Table1[Category 1],\"YES\")",
        265.0
    );
    assert_eq!(
        common::err_code("=MODEIFS(Orders[Qty],Orders[Amount],\">0\")"),
        Some(7)
    );
}

#[test]
fn compound_criteria_contract() {
    assert_num!("=COUNTIF(Table1[Money Amount],\"5..10\")", 3.0);
    assert_num!("=COUNTIF(Table1[Money Amount],\">=5,<10\")", 2.0);
    assert_num!("=COUNTIF(Table1[Category 1],\"YES|NO\")", 4.0);
    assert_num!("=COUNTIF(Table1[Date],\"2026\")", 5.0);
    assert_num!("=COUNTIF(Table1[Date],2026)", 0.0);
    for literal in ["O'Brien", "北方", "x'); DROP TABLE Table1; --"] {
        assert_num!(&format!("=COUNTIF(Table1[Name],\"{literal}\")"), 0.0);
    }
}

#[test]
fn invalid_criteria_and_edge_cases() {
    for criteria in ["10..oops", ">=10,<", "last -2 days"] {
        let err = common::compile_with(
            &format!("=COUNTIF(Table1[Money Amount],\"{criteria}\")"),
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, kalq_formula::ErrorCode::Value);
        assert!(err.to_string().contains("criteria"));
    }
    assert_eq!(
        common::err_code("=STDEVIFS(Table1[Money Amount],Table1[id],1)"),
        Some(2)
    );
    assert_eq!(
        common::err_code("=PERCENTILEIFS(Table1[Money Amount],2,Table1[id],\">0\")"),
        Some(6)
    );
    assert_num!("=COUNTIF(Table1[Name],\"a~*b\")", 1.);
    assert_num!("=COUNTIF(Table1[Category 1],\"\")", 1.);
    assert_num!("=COUNTIF(Table1[Category 1],\"<>\")", 6.);
}
#[test]
fn distinct_text_and_repeated_mode() {
    assert_num!(
        "=COUNTUNIQUEIFS(Orders[CustomerID],Orders[Amount],\">0\")",
        3.
    );
    let db = common::db();
    db.execute_batch("INSERT INTO Orders VALUES (7,'C1',100,4,DATE '2026-01-01')")
        .unwrap();
    let c = common::compile_with("=MODEIFS(Orders[Qty],Orders[Amount],\">0\")", None).unwrap();
    assert_eq!(common::exec(&db, &c)[0].num(), 4.);
}
#[test]
fn unicode_quotes_and_relative_date_criteria_execute_safely() {
    let db = common::db();
    for (i, value) in [
        "O'Brien",
        "北方",
        "He said \"Hi\"",
        "x'); DROP TABLE Table1; --",
    ]
    .iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO Table1(id,Name) VALUES (?,?)",
            duckdb::params![100 + i as i32, value],
        )
        .unwrap();
        let formula = format!("=COUNTIF(Table1[Name],\"{}\")", value.replace('"', "\"\""));
        let c = common::compile_with(&formula, None).unwrap();
        assert_eq!(common::exec(&db, &c)[0].num(), 1.);
    }
    db.execute_batch("INSERT INTO Table1(id,Date) VALUES (200,current_date),(201,current_date-INTERVAL '5 days'),(202,current_date-INTERVAL '2 years')").unwrap();
    for (criteria, predicate) in [
        (
            "last 30 days",
            "Date >= current_date-INTERVAL '30 days' AND Date < current_date+INTERVAL '1 day'",
        ),
        ("this year", "year(Date)=year(current_date)"),
        (
            "ytd",
            "Date>=date_trunc('year',current_date) AND Date<current_date+INTERVAL '1 day'",
        ),
    ] {
        let c =
            common::compile_with(&format!("=COUNTIF(Table1[Date],\"{criteria}\")"), None).unwrap();
        let expected: f64 = db
            .query_row(
                &format!("SELECT count(*)::DOUBLE FROM Table1 WHERE {predicate}"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(common::exec(&db, &c)[0].num(), expected);
    }
}
