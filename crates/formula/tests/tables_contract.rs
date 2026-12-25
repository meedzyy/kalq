mod common;
use kalq_formula::Grain;
#[test]
fn table_operations_execute() {
    let db = common::db();
    for (formula, rows, cols) in [
        ("=FILTER(Orders,Orders[Amount]>30)", 2, 5),
        ("=SORT(Orders,3,-1)", 6, 5),
        ("=SORTBY(Orders,Orders[Amount],-1)", 6, 5),
        ("=UNIQUE(Orders[CustomerID])", 4, 1),
        ("=TAKE(Orders,2)", 2, 5),
        ("=DROP(Orders,2)", 4, 5),
        ("=CHOOSECOLS(Orders,1,3)", 6, 2),
        ("=VSTACK(TAKE(Orders,2),TAKE(Orders,2))", 4, 5),
        ("=HSTACK(Orders[id],Orders[Amount])", 6, 2),
        ("=TOPN(2,Orders,Orders[Amount])", 2, 5),
        ("=SEQUENCE(3,2,10,2)", 3, 2),
        ("=GROUPBY(Orders[CustomerID],Orders[Amount],SUM)", 6, 2),
        (
            "=PIVOTBY(Orders[CustomerID],Orders[Qty],Orders[Amount],SUM)",
            6,
            0,
        ),
    ] {
        let c = common::compile_with(formula, Some("Orders"))
            .unwrap_or_else(|e| panic!("{formula}: {e}"));
        assert_eq!(c.grain, Grain::Table);
        let mut stmt = db
            .prepare(&c.query_sql)
            .unwrap_or_else(|e| panic!("{formula}: {e}\n{}", c.query_sql));
        if cols > 0 {
            assert_eq!(stmt.column_count(), cols, "{formula}");
        }
        let mut results = stmt.query([]).unwrap();
        let mut count = 0;
        while results.next().unwrap().is_some() {
            count += 1;
        }
        assert_eq!(count, rows, "{formula}");
    }
}
#[test]
fn optional_array_arguments_and_totals() {
    let db = common::db();
    for (formula, expected) in [
        ("=FILTER(Orders[Amount],Orders[Amount]>999,0)", 1),
        ("=UNIQUE(Orders[CustomerID],FALSE,TRUE)", 2),
        ("=TAKE(Orders,2,2)", 2),
        ("=DROP(Orders,2,2)", 4),
        ("=GROUPBY(Orders[CustomerID],Orders[Amount],SUM,0,1)", 6),
        (
            "=GROUPBY(Orders[CustomerID],Orders[Amount],AVERAGE,0,0,-2,Orders[Amount]>20)",
            3,
        ),
        (
            "=PIVOTBY(Orders[CustomerID],Orders[Qty],Orders[Amount],SUM,0,0,1,0)",
            5,
        ),
    ] {
        let c = common::compile_with(formula, None).unwrap_or_else(|e| panic!("{formula}: {e}"));
        let mut stmt = db
            .prepare(&c.query_sql)
            .unwrap_or_else(|e| panic!("{formula}: {e}\n{}", c.query_sql));
        let mut rows = stmt.query([]).unwrap();
        let mut n = 0;
        while rows.next().unwrap().is_some() {
            n += 1;
        }
        assert_eq!(n, expected, "{formula}");
    }
}
#[test]
fn filter_and_sortby_use_unselected_columns() {
    let db = common::db();
    for (formula, expected) in [
        (
            "=FILTER(Orders[Amount],Orders[CustomerID]=\"C2\")",
            vec![20., 10.],
        ),
        (
            "=SORTBY(Orders[Amount],Orders[id],-1)",
            vec![10., 30., 0., 20., 50., 100.],
        ),
    ] {
        let c = common::compile_with(formula, None).unwrap();
        let mut s = db.prepare(&c.query_sql).unwrap();
        let mut rows = s.query([]).unwrap();
        let mut actual = vec![];
        while let Some(r) = rows.next().unwrap() {
            actual.push(r.get::<_, Option<f64>>(0).unwrap().unwrap_or(0.));
        }
        assert_eq!(actual, expected);
    }
}
#[test]
fn dynamic_arrays_feed_aggregates_and_let() {
    assert_num!("=SUM(FILTER(Orders[Amount],Orders[Amount]>30))", 150.);
    assert_num!("=MEDIAN(FILTER(Orders[Amount],Orders[Amount]>30))", 75.);
    assert_num!(
        "=LET(x,FILTER(Orders[Amount],Orders[Amount]>30),SUM(x))",
        150.
    );
    assert_num!("=SUM(SEQUENCE(3,2,1,1))", 21.);
}

#[test]
fn numeric_array_values_match_reference() {
    let db = common::db();
    for (formula, expected) in [
        (
            "=FILTER(Orders[Amount],Orders[Amount]>30)",
            vec![Some(100.), Some(50.)],
        ),
        (
            "=SORT(Orders[Amount],1,-1)",
            vec![Some(100.), Some(50.), Some(30.), Some(20.), Some(10.), None],
        ),
        (
            "=SORT(UNIQUE(Orders[Amount]))",
            vec![Some(10.), Some(20.), Some(30.), Some(50.), Some(100.), None],
        ),
        ("=TAKE(Orders[Amount],2)", vec![Some(100.), Some(50.)]),
        (
            "=DROP(Orders[Amount],2)",
            vec![Some(20.), None, Some(30.), Some(10.)],
        ),
        (
            "=CHOOSECOLS(Orders[[id]:[Amount]],3)",
            vec![Some(100.), Some(50.), Some(20.), None, Some(30.), Some(10.)],
        ),
        (
            "=VSTACK(TAKE(Orders[Amount],2),TAKE(Orders[Amount],2))",
            vec![Some(100.), Some(50.), Some(100.), Some(50.)],
        ),
        (
            "=TOPN(2,Orders[Amount],Orders[Amount])",
            vec![Some(100.), Some(50.)],
        ),
    ] {
        let c = common::compile_with(formula, None).unwrap();
        let mut s = db
            .prepare(&format!(
                "SELECT CAST(Amount AS DOUBLE) FROM ({})",
                c.query_sql
            ))
            .unwrap();
        let actual = s
            .query_map([], |r| r.get::<_, Option<f64>>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(actual, expected, "{formula}");
    }
    let c = common::compile_with("=SEQUENCE(3,2,10,2)", None).unwrap();
    let mut s = db.prepare(&c.query_sql).unwrap();
    let values = s
        .query_map([], |r| Ok(vec![r.get::<_, f64>(0)?, r.get::<_, f64>(1)?]))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(values, vec![vec![10., 12.], vec![14., 16.], vec![18., 20.]]);
    let c = common::compile_with("=HSTACK(Orders[id],Orders[Amount])", None).unwrap();
    let mut s = db.prepare(&c.query_sql).unwrap();
    let values = s
        .query_map([], |r| {
            Ok((r.get::<_, i32>(0)?, r.get::<_, Option<f64>>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        values,
        vec![
            (1, Some(100.)),
            (2, Some(50.)),
            (3, Some(20.)),
            (4, None),
            (5, Some(30.)),
            (6, Some(10.))
        ]
    );
}

#[test]
fn groupby_aggregate_reference_values_and_empty_sum() {
    let db = common::db();
    for (function, expected) in [
        ("SUM", 30.),
        ("AVERAGE", 15.),
        ("COUNT", 2.),
        ("MEDIAN", 15.),
        ("MIN", 10.),
        ("MAX", 20.),
    ] {
        let c = common::compile_with(
            &format!("=GROUPBY(Orders[CustomerID],Orders[Amount],{function})"),
            None,
        )
        .unwrap();
        let actual: f64 = db
            .query_row(
                &format!(
                    "SELECT CAST(Amount AS DOUBLE) FROM ({}) WHERE CustomerID='C2'",
                    c.query_sql
                ),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(actual, expected, "{function}");
    }
    let c = common::compile_with("=GROUPBY(Orders[CustomerID],Orders[Amount],SUM)", None).unwrap();
    let actual: Option<f64> = db
        .query_row(
            &format!(
                "SELECT CAST(Amount AS DOUBLE) FROM ({}) WHERE CustomerID IS NULL",
                c.query_sql
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(actual, Some(0.));
}

#[test]
fn pivotby_preserves_values_with_blank_column_fields() {
    let db = common::db();
    let c = common::compile_with(
        "=PIVOTBY(Orders[CustomerID],Orders[Qty],Orders[Amount],SUM)",
        None,
    )
    .unwrap();
    let mut s = db
        .prepare(&format!(
            "SELECT * FROM ({}) WHERE CustomerID='C2'",
            c.query_sql
        ))
        .unwrap();
    let mut rows = s.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    let width = row.as_ref().column_count();
    let mut nonzero = (1..width)
        .filter_map(|i| row.get::<_, Option<f64>>(i).unwrap())
        .filter(|v| *v != 0.)
        .collect::<Vec<_>>();
    nonzero.sort_by(f64::total_cmp);
    assert_eq!(nonzero, vec![10., 20., 30.]);
}

#[test]
fn filter_without_matches_requires_if_empty_like_excel() {
    let db = common::db();
    let c = common::compile_with("=FILTER(Orders[Amount],Orders[Amount]>999)", None).unwrap();
    let result = db.prepare(&c.query_sql).and_then(|mut statement| {
        let mut rows = statement.query([])?;
        rows.next().map(|_| ())
    });
    assert!(result.unwrap_err().to_string().contains("#CALC!"));
}

#[test]
fn grouped_functions_share_excel_aggregate_type_rules() {
    let db = common::db();
    for function in ["SUM", "COUNT", "MIN", "MAX"] {
        let c = common::compile_with(
            &format!("=GROUPBY(Table1[Category 1],Table1[Name],{function})"),
            None,
        )
        .unwrap();
        let value: f64 = db
            .query_row(
                &format!(
                    "SELECT CAST(Name AS DOUBLE) FROM ({}) WHERE \"Category 1\"='YES'",
                    c.query_sql
                ),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, 0., "{function} must ignore text references");
    }
    let c = common::compile_with("=GROUPBY(Table1[Category 1],Table1[Flag],COUNT)", None).unwrap();
    let value: f64 = db
        .query_row(
            &format!(
                "SELECT CAST(Flag AS DOUBLE) FROM ({}) WHERE \"Category 1\"='YES'",
                c.query_sql
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(value, 0.);
    let c = common::compile_with("=GROUPBY(Table1[Category 1],Table1[Date],SUM)", None).unwrap();
    let value: f64 = db
        .query_row(
            &format!(
                "SELECT CAST(Date AS DOUBLE) FROM ({}) WHERE \"Category 1\"='YES'",
                c.query_sql
            ),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(value, 92138.);
}
