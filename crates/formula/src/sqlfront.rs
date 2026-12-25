//! `Syntax::Sql`: passthrough validation/wrapping of a DuckDB SQL expression or query.

use crate::error::{ErrorCode, FormulaError, Result, Span};

#[derive(Debug, PartialEq, Eq)]
pub enum SqlKind {
    Expression,
    Query,
}

/// Validate balanced quotes/parentheses and reject statement separators.
/// Returns the trimmed text (trailing `;` removed) and whether it is a query.
pub fn check(src: &str) -> Result<(String, SqlKind)> {
    let mut text = src.trim();
    if let Some(r) = text.strip_prefix("sql:") {
        text = r.trim();
    }
    let text = text.trim_end_matches(';').trim();
    if text.is_empty() {
        return Err(FormulaError::new(
            ErrorCode::Value,
            "empty SQL expression",
            Span::new(0, src.len()),
        ));
    }
    let bytes: Vec<char> = text.chars().collect();
    let mut depth: i64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            '\'' | '"' => {
                let q = c;
                i += 1;
                loop {
                    if i >= bytes.len() {
                        return Err(FormulaError::new(
                            ErrorCode::Value,
                            "unterminated quote in SQL",
                            Span::new(0, src.len()),
                        ));
                    }
                    if bytes[i] == q {
                        if i + 1 < bytes.len() && bytes[i + 1] == q {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(FormulaError::new(
                        ErrorCode::Value,
                        "unbalanced ')' in SQL",
                        Span::new(0, src.len()),
                    ));
                }
            }
            ';' => {
                return Err(FormulaError::new(
                    ErrorCode::Value,
                    "multiple SQL statements are not allowed",
                    Span::new(0, src.len()),
                ))
            }
            '-' if bytes.get(i + 1) == Some(&'-') => {
                return Err(FormulaError::new(
                    ErrorCode::Value,
                    "SQL comments are not allowed",
                    Span::new(0, src.len()),
                ))
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return Err(FormulaError::new(
            ErrorCode::Value,
            "unbalanced '(' in SQL",
            Span::new(0, src.len()),
        ));
    }
    let first = text
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = if first == "select" || first == "with" {
        SqlKind::Query
    } else {
        const FORBIDDEN: [&str; 8] = [
            "insert", "update", "delete", "drop", "create", "alter", "attach", "copy",
        ];
        if FORBIDDEN.contains(&first.as_str()) {
            return Err(FormulaError::new(
                ErrorCode::Value,
                format!("only SELECT queries or expressions are allowed, found {first}"),
                Span::new(0, src.len()),
            ));
        }
        SqlKind::Expression
    };
    Ok((text.to_string(), kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_ok() {
        let (t, k) = check("sql: amount * 2 ;").unwrap();
        assert_eq!(t, "amount * 2");
        assert_eq!(k, SqlKind::Expression);
    }
    #[test]
    fn query_detected() {
        assert_eq!(check("SELECT 1").unwrap().1, SqlKind::Query);
        assert_eq!(
            check("with x as (select 1) select * from x").unwrap().1,
            SqlKind::Query
        );
    }
    #[test]
    fn rejects_multi_statement() {
        assert!(check("select 1; drop table t").is_err());
    }
    #[test]
    fn semicolon_in_string_is_fine() {
        assert!(check("'a;b' || x").is_ok());
        assert!(check("\"a;b\" + 1").is_ok());
    }
    #[test]
    fn rejects_unbalanced() {
        assert!(check("(1 + 2").is_err());
        assert!(check("1 + 2)").is_err());
        assert!(check("'abc").is_err());
    }
    #[test]
    fn rejects_ddl() {
        assert!(check("drop table x").is_err());
        assert!(check("DELETE FROM t").is_err());
    }
    #[test]
    fn rejects_empty() {
        assert!(check("  ;").is_err());
    }
    #[test]
    fn rejects_comments() {
        assert!(check("1 -- hi").is_err());
    }
}
