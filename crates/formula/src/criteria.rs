//! Excel `*IF(S)` criteria-string parsing (research §B.5.2).

use crate::ir::{CmpOp, CritOperand, Criteria};

/// Split a leading comparison operator off `s`.
pub fn split_op(s: &str) -> (Option<CmpOp>, &str) {
    for (p, op) in [
        (">=", CmpOp::Ge),
        ("<=", CmpOp::Le),
        ("<>", CmpOp::Ne),
        (">", CmpOp::Gt),
        ("<", CmpOp::Lt),
        ("=", CmpOp::Eq),
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            return (Some(op), rest);
        }
    }
    (None, s)
}

/// `Some(op)` when the whole string is exactly an operator (used for `">="&cell`).
pub fn is_pure_op(s: &str) -> Option<CmpOp> {
    match split_op(s) {
        (Some(op), "") => Some(op),
        _ => None,
    }
}

/// Days from 1899-12-30 for a proleptic Gregorian date.
pub fn excel_serial(y: i64, m: i64, d: i64) -> f64 {
    // days from civil (Howard Hinnant), epoch 1970-01-01
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    (days + 25569) as f64
}

fn parse_iso_date(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: i64 = s[5..7].parse().ok()?;
    let d: i64 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(excel_serial(y, m, d))
}

fn parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    let first = t.chars().next()?;
    if !(first.is_ascii_digit() || first == '.' || first == '-' || first == '+') {
        return None;
    }
    if let Some(d) = parse_iso_date(t) {
        return Some(d);
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Translate an Excel wildcard pattern into a LIKE pattern (`ESCAPE '\'`).
/// Returns `(like, has_wildcard, literal)`: `literal` is the text with `~` escapes resolved.
pub fn translate_wildcards(s: &str) -> (String, bool, String) {
    let mut like = String::new();
    let mut lit = String::new();
    let mut wild = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '~' => match it.peek() {
                Some(&n) if n == '*' || n == '?' || n == '~' => {
                    it.next();
                    lit.push(n);
                    if n == '~' {
                        like.push('~');
                    } else {
                        like.push(n);
                    }
                }
                _ => {
                    lit.push('~');
                    like.push('~');
                }
            },
            '*' => {
                wild = true;
                like.push('%');
                lit.push('*');
            }
            '?' => {
                wild = true;
                like.push('_');
                lit.push('?');
            }
            '%' | '_' | '\\' => {
                like.push('\\');
                like.push(c);
                lit.push(c);
            }
            c => {
                like.push(c);
                lit.push(c);
            }
        }
    }
    (like, wild, lit)
}

/// Validate the structured extensions before parsing; ordinary text remains literal.
pub fn validate_text(s: &str) -> bool {
    if s.contains('|') {
        return s.split('|').all(validate_text);
    }
    if let Some((lo, hi)) = s.split_once("..") {
        return matches!((parse_number(lo),parse_number(hi)), (Some(a),Some(b)) if a <= b);
    }
    if s.contains(',') && s.split(',').next().is_some_and(|p| split_op(p).0.is_some()) {
        return s.split(',').all(|p| {
            let (op, rest) = split_op(p.trim());
            op.is_some() && !rest.is_empty()
        });
    }
    let lower = s.to_lowercase();
    if lower.starts_with("last ") && lower.ends_with(" days") {
        return lower[5..lower.len() - 5]
            .parse::<u32>()
            .is_ok_and(|n| n > 0);
    }
    true
}

/// Parse a constant criteria string.
pub fn parse_text(s: &str) -> Criteria {
    if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(year) = s.parse::<i32>() {
            if (1000..=9999).contains(&year) {
                return Criteria::Year(year);
            }
        }
    }
    if s.contains('|') {
        return Criteria::Any(s.split('|').map(parse_text).collect());
    }
    if s.contains(',') && s.split(',').all(|p| split_op(p.trim()).0.is_some()) {
        return Criteria::All(s.split(',').map(|p| parse_text(p.trim())).collect());
    }
    if let Some((lo, hi)) = s.split_once("..") {
        if let (Some(lo), Some(hi)) = (parse_number(lo), parse_number(hi)) {
            return Criteria::All(vec![
                Criteria::Cmp {
                    op: CmpOp::Ge,
                    operand: CritOperand::Number(lo),
                },
                Criteria::Cmp {
                    op: CmpOp::Le,
                    operand: CritOperand::Number(hi),
                },
            ]);
        }
    }
    let lower = s.to_lowercase();
    if matches!(lower.as_str(), "this year" | "ytd")
        || lower
            .strip_prefix("last ")
            .and_then(|v| v.strip_suffix(" days"))
            .and_then(|v| v.parse::<u32>().ok())
            .is_some()
    {
        return Criteria::Relative(lower);
    }
    let (op, rest) = split_op(s);
    let op_or_eq = op.unwrap_or(CmpOp::Eq);
    if rest.is_empty() {
        return match op {
            None | Some(CmpOp::Eq) => Criteria::Blank,
            Some(CmpOp::Ne) => Criteria::NonBlank,
            Some(o) => Criteria::Cmp {
                op: o,
                operand: CritOperand::Text(String::new()),
            },
        };
    }
    if let Some(n) = parse_number(rest) {
        return Criteria::Cmp {
            op: op_or_eq,
            operand: CritOperand::Number(n),
        };
    }
    if rest.eq_ignore_ascii_case("true") {
        return Criteria::Cmp {
            op: op_or_eq,
            operand: CritOperand::Bool(true),
        };
    }
    if rest.eq_ignore_ascii_case("false") {
        return Criteria::Cmp {
            op: op_or_eq,
            operand: CritOperand::Bool(false),
        };
    }
    let (like, wild, lit) = translate_wildcards(rest);
    if wild && matches!(op_or_eq, CmpOp::Eq | CmpOp::Ne) {
        return Criteria::Pattern {
            like: like.to_lowercase(),
            negate: op_or_eq == CmpOp::Ne,
        };
    }
    Criteria::Cmp {
        op: op_or_eq,
        operand: CritOperand::Text(lit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmp(op: CmpOp, o: CritOperand) -> Criteria {
        Criteria::Cmp { op, operand: o }
    }

    #[test]
    fn plain_text_is_eq() {
        assert_eq!(
            parse_text("YES"),
            cmp(CmpOp::Eq, CritOperand::Text("YES".into()))
        );
    }
    #[test]
    fn ne_text() {
        assert_eq!(
            parse_text("<>YES"),
            cmp(CmpOp::Ne, CritOperand::Text("YES".into()))
        );
    }
    #[test]
    fn numeric_ops() {
        assert_eq!(
            parse_text(">=10"),
            cmp(CmpOp::Ge, CritOperand::Number(10.0))
        );
        assert_eq!(parse_text("<5.5"), cmp(CmpOp::Lt, CritOperand::Number(5.5)));
        assert_eq!(parse_text("=3"), cmp(CmpOp::Eq, CritOperand::Number(3.0)));
        assert_eq!(parse_text("7"), cmp(CmpOp::Eq, CritOperand::Number(7.0)));
        assert_eq!(parse_text("<>0"), cmp(CmpOp::Ne, CritOperand::Number(0.0)));
        assert_eq!(parse_text(">-2"), cmp(CmpOp::Gt, CritOperand::Number(-2.0)));
    }
    #[test]
    fn blank_and_nonblank() {
        assert_eq!(parse_text(""), Criteria::Blank);
        assert_eq!(parse_text("="), Criteria::Blank);
        assert_eq!(parse_text("<>"), Criteria::NonBlank);
    }
    #[test]
    fn bool_criteria() {
        assert_eq!(parse_text("TRUE"), cmp(CmpOp::Eq, CritOperand::Bool(true)));
        assert_eq!(
            parse_text("<>false"),
            cmp(CmpOp::Ne, CritOperand::Bool(false))
        );
    }
    #[test]
    fn wildcard_star() {
        assert_eq!(
            parse_text("A*"),
            Criteria::Pattern {
                like: "a%".into(),
                negate: false
            }
        );
    }
    #[test]
    fn wildcard_question() {
        assert_eq!(
            parse_text("?b"),
            Criteria::Pattern {
                like: "_b".into(),
                negate: false
            }
        );
    }
    #[test]
    fn wildcard_negated() {
        assert_eq!(
            parse_text("<>A*"),
            Criteria::Pattern {
                like: "a%".into(),
                negate: true
            }
        );
    }
    #[test]
    fn tilde_escapes_wildcards() {
        assert_eq!(
            parse_text("~*"),
            cmp(CmpOp::Eq, CritOperand::Text("*".into()))
        );
        assert_eq!(
            parse_text("a~?b"),
            cmp(CmpOp::Eq, CritOperand::Text("a?b".into()))
        );
        assert_eq!(
            parse_text("a~~b"),
            cmp(CmpOp::Eq, CritOperand::Text("a~b".into()))
        );
    }
    #[test]
    fn like_metacharacters_escaped() {
        assert_eq!(
            parse_text("A_b*"),
            Criteria::Pattern {
                like: "a\\_b%".into(),
                negate: false
            }
        );
        assert_eq!(
            parse_text("50%"),
            cmp(CmpOp::Eq, CritOperand::Text("50%".into()))
        );
    }
    #[test]
    fn wildcard_with_ordering_op_is_text() {
        assert_eq!(
            parse_text(">a*"),
            cmp(CmpOp::Gt, CritOperand::Text("a*".into()))
        );
    }
    #[test]
    fn iso_date_becomes_serial() {
        assert_eq!(
            parse_text(">=2026-01-01"),
            cmp(CmpOp::Ge, CritOperand::Number(46023.0))
        );
    }
    #[test]
    fn serial_known_values() {
        assert_eq!(excel_serial(1900, 3, 1), 61.0);
        assert_eq!(excel_serial(1970, 1, 1), 25569.0);
        assert_eq!(excel_serial(2026, 1, 1), 46023.0);
    }
    #[test]
    fn inf_and_nan_are_text() {
        assert_eq!(
            parse_text("inf"),
            cmp(CmpOp::Eq, CritOperand::Text("inf".into()))
        );
        assert_eq!(
            parse_text("nan"),
            cmp(CmpOp::Eq, CritOperand::Text("nan".into()))
        );
    }
    #[test]
    fn pure_op() {
        assert_eq!(is_pure_op(">="), Some(CmpOp::Ge));
        assert_eq!(is_pure_op(">=1"), None);
        assert_eq!(is_pure_op(""), None);
    }
}
