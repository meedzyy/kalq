mod common;

#[test]
fn xmatch_modes() {
    assert_num!("=XMATCH(50,Orders[Amount])", 2.);
    assert_num!("=XMATCH(40,Orders[Amount],-1)", 5.);
    assert_num!("=XMATCH(40,Orders[Amount],1)", 2.);
    assert_num!("=XMATCH(\"C2\",Orders[CustomerID],0,-1)", 6.);
    assert_num!("=XMATCH(\"C?\",Orders[CustomerID],2)", 1.);
    assert_num!(
        "=XLOOKUP(\"C?\",Orders[CustomerID],Orders[Amount],,2)",
        100.
    );
    assert_num!("=XMATCH(50,Rates[MinAmt],0,2)", 2.);
}
#[test]
fn match_wildcards_and_index_array_forms() {
    assert_num!("=MATCH(\"C?\",Orders[CustomerID],0)", 1.);
    let db = common::db();
    for (formula, expected_rows, expected_cols) in
        [("=INDEX(Orders,0,3)", 6, 1), ("=INDEX(Orders,2,0)", 1, 5)]
    {
        let c = common::compile_with(formula, None).unwrap();
        assert_eq!(c.grain, kalq_formula::Grain::Table);
        let mut s = db.prepare(&c.query_sql).unwrap();
        assert_eq!(s.column_count(), expected_cols);
        let mut rows = s.query([]).unwrap();
        let mut count = 0;
        while rows.next().unwrap().is_some() {
            count += 1;
        }
        assert_eq!(count, expected_rows);
    }
}
