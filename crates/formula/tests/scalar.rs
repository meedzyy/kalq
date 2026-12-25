mod common;
use common::*;

// ---------------------------------------------------------------- math

#[test]
fn round_half_away_from_zero() {
    assert_num!("=ROUND(1.005, 2)", 1.01);
    assert_num!("=ROUND(0.285, 2)", 0.29);
    assert_num!("=ROUND(2.675, 2)", 2.68);
    assert_num!("=ROUND(-2.5, 0)", -3.0);
    assert_num!("=ROUND(2.5, 0)", 3.0);
    assert_num!("=ROUND(0.5, 0)", 1.0);
    assert_num!("=ROUND(-0.5, 0)", -1.0);
}
#[test]
fn round_negative_digits() {
    assert_num!("=ROUND(1234.5678, -2)", 1200.0);
    assert_num!("=ROUND(1250, -2)", 1300.0);
}
#[test]
fn round_with_dynamic_digits() {
    assert_num!("=ROUND(1.23456, 1+1)", 1.23);
}
#[test]
fn roundup_and_rounddown() {
    assert_num!("=ROUNDUP(3.2, 0)", 4.0);
    assert_num!("=ROUNDUP(-3.2, 0)", -4.0);
    assert_num!("=ROUNDUP(2.1234, 2)", 2.13);
    assert_num!("=ROUNDDOWN(2.999, 2)", 2.99);
    assert_num!("=ROUNDDOWN(-2.999, 2)", -2.99);
    assert_num!("=ROUNDUP(1234, -2)", 1300.0);
    assert_num!("=ROUNDDOWN(1299, -2)", 1200.0);
}
#[test]
fn roundup_ignores_float_noise() {
    assert_num!("=ROUNDUP(2.3*10, 0)", 23.0);
    assert_num!("=ROUNDUP(0.1+0.2, 1)", 0.3);
}
#[test]
fn roundup_dynamic_digits() {
    assert_num!("=ROUNDUP(2.1234, 1+1)", 2.13);
    assert_num!("=ROUNDDOWN(1299, 0-2)", 1200.0);
}
#[test]
fn int_and_abs() {
    assert_num!("=INT(-1.5)", -2.0);
    assert_num!("=INT(2.7)", 2.0);
    assert_num!("=ABS(-3)", 3.0);
}
#[test]
fn mod_has_sign_of_divisor() {
    assert_num!("=MOD(5, 3)", 2.0);
    assert_num!("=MOD(-5, 3)", 1.0);
    assert_num!("=MOD(5, -3)", -1.0);
    assert_num!("=MOD(-5, -3)", -2.0);
    assert_num!("=MOD(5.5, 2)", 1.5);
}
#[test]
fn mod_by_zero() {
    let c = scalar("=MOD(1, 0)");
    assert_eq!(c.err, Some(2));
    assert!(c.is_null());
}
#[test]
fn power_and_caret() {
    assert_num!("=POWER(2, 10)", 1024.0);
    assert_num!("=2^3^2", 64.0);
    assert_num!("=-2^2", 4.0);
    assert_num!("=2^-1", 0.5);
    assert_num!("=2^50%", 2f64.sqrt());
}
#[test]
fn power_domain_errors() {
    assert_eq!(err_code("=0^0"), Some(6));
    assert_eq!(err_code("=0^-1"), Some(2));
    assert_eq!(err_code("=(-8)^(1/3)"), Some(6));
    assert_eq!(err_code("=POWER(0, 0)"), Some(6));
}
#[test]
fn sqrt_exp_ln_log() {
    assert_num!("=SQRT(16)", 4.0);
    assert_num!("=EXP(0)", 1.0);
    assert_num!("=LN(1)", 0.0);
    assert_num!("=LOG10(1000)", 3.0);
}
#[test]
fn domain_errors_are_num() {
    assert_eq!(err_code("=SQRT(-1)"), Some(6));
    assert_eq!(err_code("=LN(0)"), Some(6));
    assert_eq!(err_code("=LN(-1)"), Some(6));
    assert_eq!(err_code("=LOG10(0)"), Some(6));
}
#[test]
fn sign() {
    assert_num!("=SIGN(-9)", -1.0);
    assert_num!("=SIGN(0)", 0.0);
    assert_num!("=SIGN(5)", 1.0);
}
#[test]
fn ceiling_floor() {
    assert_num!("=CEILING(2.1, 1)", 3.0);
    assert_num!("=CEILING(4.2, 0.1)", 4.2);
    assert_num!("=CEILING(-2.5, 2)", -2.0);
    assert_num!("=CEILING(5, 0)", 0.0);
    assert_num!("=CEILING(2.1)", 3.0);
    assert_num!("=FLOOR(2.9, 1)", 2.0);
    assert_num!("=FLOOR(7, 2)", 6.0);
    assert_num!("=FLOOR(-2.5, 2)", -4.0);
}
#[test]
fn ceiling_floor_errors() {
    assert_eq!(err_code("=FLOOR(5, 0)"), Some(2));
    assert_eq!(err_code("=FLOOR(5, -1)"), Some(6));
    assert_eq!(err_code("=CEILING(5, -1)"), Some(6));
}

// ---------------------------------------------------------------- operators

#[test]
fn division_by_zero_is_error_not_inf() {
    let c = scalar("=1/0");
    assert_eq!(c.err, Some(2));
    assert!(c.is_null());
    assert_eq!(err_code("=7/(3-3)"), Some(2));
}
#[test]
fn division() {
    assert_num!("=1/2", 0.5);
    assert_num!("=10/4", 2.5);
}
#[test]
fn arithmetic_precedence() {
    assert_num!("=2+3*4", 14.0);
    assert_num!("=(2+3)*4", 20.0);
    assert_num!("=10-3-2", 5.0);
}
#[test]
fn percent_operator() {
    assert_num!("=50%", 0.5);
    assert_num!("=200*10%", 20.0);
}
#[test]
fn concat_operator() {
    assert_eq!(text("=1&2"), "12");
    assert_eq!(text("=\"a\"&\"b\"&\"c\""), "abc");
    assert_eq!(text("=\"n=\"&(10/4)"), "n=2.5");
    assert_eq!(text("=\"n=\"&MAX(Table1[Money Amount])/8"), "n=2.5");
    assert_eq!(text("=\"n=\"&(MAX(Table1[Money Amount])/4)"), "n=5");
    assert_eq!(text("=\"n=\"&TRUE"), "n=TRUE");
}
#[test]
fn comparisons_numbers() {
    assert!(boolean("=1=1"));
    assert!(boolean("=1<2"));
    assert!(boolean("=2<=2"));
    assert!(boolean("=3>2"));
    assert!(!boolean("=3>=4"));
    assert!(boolean("=1<>2"));
}
#[test]
fn comparisons_text_case_insensitive() {
    assert!(boolean("=\"a\"=\"A\""));
    assert!(boolean("=\"a\"<>\"b\""));
    assert!(boolean("=\"abc\"<\"abd\""));
    assert!(boolean("=\"ABC\"<\"abd\""));
}
#[test]
fn comparisons_across_types_follow_excel_ordering() {
    assert!(!boolean("=1=\"1\""));
    assert!(boolean("=\"a\">1"));
    assert!(boolean("=TRUE>\"z\""));
    assert!(boolean("=1<>\"1\""));
}
#[test]
fn unary_minus() {
    assert_num!("=-(-3)", 3.0);
    assert_num!("=--3", 3.0);
    assert_num!("=-(2+3)", -5.0);
}
#[test]
fn error_literals() {
    assert_eq!(err_code("=#N/A"), Some(7));
    assert_eq!(err_code("=#DIV/0!"), Some(2));
    assert_eq!(err_code("=#VALUE!+1"), Some(3));
}
#[test]
fn text_in_arithmetic() {
    assert_num!("=\"5\"+1", 6.0);
    assert_eq!(err_code("=\"abc\"+1"), Some(3));
}

// ---------------------------------------------------------------- logic

#[test]
fn and_or_not_xor() {
    assert!(!boolean("=AND(TRUE,FALSE)"));
    assert!(boolean("=AND(TRUE,TRUE,1<2)"));
    assert!(boolean("=OR(FALSE,TRUE)"));
    assert!(!boolean("=OR(FALSE,0)"));
    assert!(boolean("=NOT(FALSE)"));
    assert!(boolean("=XOR(TRUE,TRUE,TRUE)"));
    assert!(!boolean("=XOR(TRUE,TRUE)"));
}
#[test]
fn if_basic() {
    assert_eq!(text("=IF(1>2,\"a\",\"b\")"), "b");
    assert_num!("=IF(TRUE,1)", 1.0);
    assert_num!("=IF(1,10,20)", 10.0);
    assert_num!("=IF(0,10,20)", 20.0);
}
#[test]
fn if_without_else() {
    assert!(scalar("=IF(FALSE,1)").is_null());
    assert!(!boolean("=IF(FALSE,TRUE)"));
}
#[test]
fn if_mixed_types_become_text() {
    assert_eq!(text("=IF(TRUE,\"a\",1)"), "a");
    assert_eq!(text("=IF(FALSE,\"a\",1)"), "1");
}
#[test]
fn ifs() {
    assert_eq!(text("=IFS(1>2,\"a\",2>1,\"b\")"), "b");
    assert_eq!(text("=IFS(FALSE,\"a\",FALSE,\"b\",TRUE,\"z\")"), "z");
    assert_eq!(err_code("=IFS(FALSE,1)"), Some(7));
}
#[test]
fn switch() {
    assert_eq!(text("=SWITCH(2,1,\"a\",2,\"b\",\"z\")"), "b");
    assert_eq!(text("=SWITCH(9,1,\"a\",\"z\")"), "z");
    assert_eq!(err_code("=SWITCH(9,1,\"a\")"), Some(7));
    assert_eq!(text("=SWITCH(\"X\",\"x\",\"low\",\"other\")"), "low");
}
#[test]
fn iferror_ifna() {
    assert_num!("=IFERROR(1/0, 7)", 7.0);
    assert_num!("=IFERROR(5, 7)", 5.0);
    assert_eq!(text("=IFERROR(NA(), \"x\")"), "x");
    assert_num!("=IFNA(NA(), 9)", 9.0);
    assert_eq!(err_code("=IFNA(1/0, 9)"), Some(2));
    assert_eq!(err_code("=IFERROR(1/0, 1/0)"), Some(2));
}
#[test]
fn error_in_untaken_branch_is_not_raised() {
    assert_num!("=IF(TRUE, 1, 1/0)", 1.0);
    assert_eq!(err_code("=IF(FALSE, 1, 1/0)"), Some(2));
}
#[test]
fn error_in_condition_propagates() {
    assert_eq!(err_code("=IF(1/0>1, 1, 2)"), Some(2));
}
#[test]
fn first_error_wins() {
    assert_eq!(err_code("=#N/A + 1/0"), Some(7));
    assert_eq!(err_code("=1/0 + #N/A"), Some(2));
}
#[test]
fn is_functions() {
    assert!(boolean("=ISERROR(1/0)"));
    assert!(!boolean("=ISERROR(1)"));
    assert!(boolean("=ISNA(NA())"));
    assert!(!boolean("=ISNA(1/0)"));
    assert!(boolean("=ISNUMBER(1)"));
    assert!(!boolean("=ISNUMBER(\"1\")"));
    assert!(boolean("=ISTEXT(\"a\")"));
    assert!(!boolean("=ISTEXT(1)"));
    assert!(!boolean("=ISBLANK(1)"));
}
#[test]
fn na_function() {
    let c = scalar("=NA()");
    assert_eq!(c.err, Some(7));
    assert!(c.is_null());
}
#[test]
fn let_basic() {
    assert_num!("=LET(x, 5, y, x*2, x+y)", 15.0);
    assert_num!("=LET(x, 5, LET(x, 7, x))", 7.0);
    assert_num!("=LET(X, 2, x*x)", 4.0);
}
#[test]
fn let_with_range() {
    assert_num!("=LET(a, Table1[Money Amount], SUM(a))", 46.0);
    assert_num!("=LET(t, Table1[Name], COUNTA(t))", 6.0);
}
#[test]
fn let_scope_ends() {
    assert!(compile_with("=LET(x,1,x)+x", None).is_err());
}

// ---------------------------------------------------------------- text

#[test]
fn len_left_right_mid() {
    assert_num!("=LEN(\"héllo\")", 5.0);
    assert_num!("=LEN(12345)", 5.0);
    assert_eq!(text("=LEFT(\"abcdef\",2)"), "ab");
    assert_eq!(text("=LEFT(\"abc\")"), "a");
    assert_eq!(text("=RIGHT(\"abcdef\",3)"), "def");
    assert_eq!(text("=RIGHT(\"abc\")"), "c");
    assert_eq!(text("=MID(\"abcdef\",2,3)"), "bcd");
    assert_eq!(text("=MID(\"abc\",5,2)"), "");
    assert_eq!(text("=LEFT(\"abc\",10)"), "abc");
}
#[test]
fn text_function_errors() {
    assert_eq!(err_code("=MID(\"abc\",0,1)"), Some(3));
    assert_eq!(err_code("=LEFT(\"abc\",-1)"), Some(3));
}
#[test]
fn upper_lower_trim() {
    assert_eq!(text("=UPPER(\"abC\")"), "ABC");
    assert_eq!(text("=LOWER(\"abC\")"), "abc");
    assert_eq!(text("=TRIM(\"  a   b  \")"), "a b");
}
#[test]
fn concat_function() {
    assert_eq!(text("=CONCAT(\"a\",\"b\",1)"), "ab1");
    assert_eq!(text("=CONCATENATE(\"x\",\"y\")"), "xy");
}
#[test]
fn substitute() {
    assert_eq!(text("=SUBSTITUTE(\"a-b-c\",\"-\",\"+\")"), "a+b+c");
    assert_eq!(text("=SUBSTITUTE(\"Aa\",\"a\",\"x\")"), "Ax");
}
#[test]
fn find_and_search() {
    assert_num!("=FIND(\"b\",\"abc\")", 2.0);
    assert_eq!(err_code("=FIND(\"B\",\"abc\")"), Some(3));
    assert_num!("=FIND(\"b\",\"abcb\",3)", 4.0);
    assert_num!("=SEARCH(\"B\",\"abc\")", 2.0);
    assert_eq!(err_code("=SEARCH(\"z\",\"abc\")"), Some(3));
}
#[test]
fn value_function() {
    assert_num!("=VALUE(\"12.5\")", 12.5);
    assert_num!("=VALUE(\" 3 \")", 3.0);
    assert_eq!(err_code("=VALUE(\"abc\")"), Some(3));
    assert_num!("=VALUE(7)", 7.0);
}
#[test]
fn text_number_formats() {
    assert_eq!(text("=TEXT(3.14159,\"0.00\")"), "3.14");
    assert_eq!(text("=TEXT(2.675,\"0.00\")"), "2.68");
    assert_eq!(text("=TEXT(1234567.891,\"#,##0\")"), "1,234,568");
    assert_eq!(text("=TEXT(1234.5,\"#,##0.00\")"), "1,234.50");
    assert_eq!(text("=TEXT(0.256,\"0.0%\")"), "25.6%");
    assert_eq!(text("=TEXT(0.5,\"0%\")"), "50%");
    assert_eq!(text("=TEXT(7,\"000\")"), "007");
    assert_eq!(text("=TEXT(5,\"$#,##0.00\")"), "$5.00");
    assert_eq!(text("=TEXT(-0.4,\"0\")"), "0");
}
#[test]
fn text_date_formats() {
    assert_eq!(text("=TEXT(DATE(2026,1,5),\"yyyy-mm-dd\")"), "2026-01-05");
    assert_eq!(text("=TEXT(DATE(2026,3,5),\"dd/mm/yyyy\")"), "05/03/2026");
    assert_eq!(
        text("=TEXT(DATE(2026,3,5),\"mmmm d, yyyy\")"),
        "March 5, 2026"
    );
    assert_eq!(text("=TEXT(DATE(2026,3,5),\"ddd\")"), "Thu");
    assert_eq!(text("=TEXT(DATE(2026,3,5),\"dddd\")"), "Thursday");
    assert_eq!(text("=TEXT(46023,\"yyyy-mm-dd\")"), "2026-01-01");
    assert_eq!(text("=TEXT(DATE(2026,3,5),\"mmm-yy\")"), "Mar-26");
}
#[test]
fn text_unsupported_format_is_compile_error() {
    assert!(compile_with("=TEXT(1,\"General\")", None).is_err());
    assert!(compile_with("=TEXT(1,\"0.0#\")", None).is_err());
}

// ---------------------------------------------------------------- dates

#[test]
fn date_function() {
    let c = scalar("=DATE(2026,1,1)");
    assert_eq!(c.ty, "DATE");
    assert_eq!(c.text(), "2026-01-01");
    assert_eq!(text("=DATE(2026,14,1)"), "2027-02-01");
    assert_eq!(text("=DATE(2026,3,0)"), "2026-02-28");
    assert_eq!(text("=DATE(2026,1,31)"), "2026-01-31");
}
#[test]
fn year_month_day() {
    assert_num!("=YEAR(DATE(2026,5,17))", 2026.0);
    assert_num!("=MONTH(DATE(2026,5,17))", 5.0);
    assert_num!("=DAY(DATE(2026,5,17))", 17.0);
    assert_num!("=YEAR(46023)", 2026.0);
}
#[test]
fn eomonth_edate() {
    assert_eq!(text("=EOMONTH(DATE(2026,1,15),1)"), "2026-02-28");
    assert_eq!(text("=EOMONTH(DATE(2026,1,31),0)"), "2026-01-31");
    assert_eq!(text("=EOMONTH(DATE(2026,3,10),-1)"), "2026-02-28");
    assert_eq!(text("=EDATE(DATE(2026,1,31),1)"), "2026-02-28");
    assert_eq!(text("=EDATE(DATE(2026,3,15),-2)"), "2026-01-15");
}
#[test]
fn datedif_units() {
    assert_num!("=DATEDIF(DATE(2020,1,15),DATE(2026,3,10),\"Y\")", 6.0);
    assert_num!("=DATEDIF(DATE(2020,1,15),DATE(2026,3,10),\"M\")", 73.0);
    assert_num!("=DATEDIF(DATE(2026,1,1),DATE(2026,3,1),\"D\")", 59.0);
    assert_num!("=DATEDIF(DATE(2020,1,15),DATE(2026,3,10),\"YM\")", 1.0);
    assert_num!("=DATEDIF(DATE(2020,1,15),DATE(2026,3,10),\"MD\")", 23.0);
    assert_num!("=DATEDIF(DATE(2020,6,1),DATE(2026,3,10),\"YD\")", 282.0);
}
#[test]
fn datedif_reversed_is_num_error() {
    assert_eq!(
        err_code("=DATEDIF(DATE(2026,3,1),DATE(2026,1,1),\"D\")"),
        Some(6)
    );
}
#[test]
fn datedif_bad_unit_is_compile_error() {
    assert!(compile_with("=DATEDIF(1,2,\"Q\")", None).is_err());
}
#[test]
fn weekday_types() {
    assert_num!("=WEEKDAY(DATE(2026,1,1))", 5.0);
    assert_num!("=WEEKDAY(DATE(2026,1,1),2)", 4.0);
    assert_num!("=WEEKDAY(DATE(2026,1,1),3)", 3.0);
    assert_num!("=WEEKDAY(DATE(2026,1,4))", 1.0);
    assert_num!("=WEEKDAY(DATE(2026,1,4),2)", 7.0);
}
#[test]
fn today_is_a_date() {
    assert!(boolean("=TODAY()>DATE(2020,1,1)"));
    assert_eq!(scalar("=TODAY()").ty, "DATE");
}
#[test]
fn date_arithmetic() {
    let c = scalar("=DATE(2026,1,1)+30");
    assert_eq!(c.ty, "DATE");
    assert_eq!(c.text(), "2026-01-31");
    assert_num!("=DATE(2026,3,1)-DATE(2026,1,1)", 59.0);
    assert_eq!(text("=DATE(2026,1,31)-1"), "2026-01-30");
    assert_eq!(text("=1+DATE(2026,1,1)"), "2026-01-02");
}
#[test]
fn date_comparison_and_serial() {
    assert!(boolean("=DATE(2026,1,1)<DATE(2026,1,2)"));
    assert!(boolean("=DATE(2026,1,1)=46023"));
    assert_num!("=DATE(2026,1,1)*1", 46023.0);
    assert!(boolean("=DATE(2026,1,1)&\"\"=\"46023\""));
}

#[test]
fn review_extreme_digits() {
    assert!(std::panic::catch_unwind(|| compile_with("=ROUNDUP(1,-1e19)", None)).is_ok());
    assert_eq!(err_code("=ROUNDUP(1,-1e19)"), Some(6));
    assert_eq!(err_code("=ROUNDDOWN(1,0-1e19)"), Some(6));
}
#[test]
fn review_round_small() {
    assert!((num("=ROUND(1e-13,13)") - 1e-13).abs() < 1e-25);
}
#[test]
fn review_directed_round() {
    assert_eq!(num("=ROUNDUP(1e-10,0)"), 1.0);
    assert_eq!(num("=ROUNDDOWN(0.9999999999,0)"), 0.0);
}
#[test]
fn review_date_year() {
    assert_eq!(num("=YEAR(DATE(26,1,1))"), 1926.0);
}
#[test]
fn review_early_serial() {
    assert_eq!(num("=YEAR(1)"), 1900.0);
    assert_eq!(num("=DAY(60)"), 29.0);
    assert_eq!(num("=MONTH(60)"), 2.0);
}
#[test]
fn review_fractional_day() {
    assert_eq!(text("=TEXT(0.5,\"hh:mm\")"), "12:00");
}
#[test]
fn review_search_wildcards() {
    assert_eq!(num("=SEARCH(\"a?c\",\"abc\")"), 1.0);
    assert_eq!(num("=SEARCH(\"a~*c\",\"xa*c\")"), 2.0);
}
