//! Hand-written lexer for the Excel-syntax frontend.

use crate::error::{ErrorCode, FormulaError, Result, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    /// Source qualifier (bare or quoted) including the trailing `!`.
    Source(String),
    /// Raw content of a `[...]` group (outer brackets removed, escapes intact).
    Bracket(String),
    ErrLit(ErrorCode),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Percent,
    LParen,
    RParen,
    Comma,
    Semicolon,
    Colon,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '\\'
}
fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.' || c == '\\'
}
fn is_src_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.' || c == '-'
}

pub fn lex(src: &str) -> Result<Vec<Token>> {
    let chars: Vec<(usize, char)> = src.char_indices().collect();
    let n = chars.len();
    let pos_of = |i: usize| if i < n { chars[i].0 } else { src.len() };
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let (start, c) = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let simple = |t: Tok, len: usize, out: &mut Vec<Token>, i: &mut usize| {
            out.push(Token {
                tok: t,
                span: Span::new(start, pos_of(*i + len)),
            });
            *i += len;
        };
        match c {
            '+' => simple(Tok::Plus, 1, &mut out, &mut i),
            '-' => simple(Tok::Minus, 1, &mut out, &mut i),
            '*' => simple(Tok::Star, 1, &mut out, &mut i),
            '/' => simple(Tok::Slash, 1, &mut out, &mut i),
            '^' => simple(Tok::Caret, 1, &mut out, &mut i),
            '&' => simple(Tok::Amp, 1, &mut out, &mut i),
            '%' => simple(Tok::Percent, 1, &mut out, &mut i),
            '(' => simple(Tok::LParen, 1, &mut out, &mut i),
            ')' => simple(Tok::RParen, 1, &mut out, &mut i),
            ',' => simple(Tok::Comma, 1, &mut out, &mut i),
            ';' => simple(Tok::Semicolon, 1, &mut out, &mut i),
            ':' => simple(Tok::Colon, 1, &mut out, &mut i),
            '=' => simple(Tok::Eq, 1, &mut out, &mut i),
            '<' => match chars.get(i + 1).map(|x| x.1) {
                Some('>') => simple(Tok::Ne, 2, &mut out, &mut i),
                Some('=') => simple(Tok::Le, 2, &mut out, &mut i),
                _ => simple(Tok::Lt, 1, &mut out, &mut i),
            },
            '>' => match chars.get(i + 1).map(|x| x.1) {
                Some('=') => simple(Tok::Ge, 2, &mut out, &mut i),
                _ => simple(Tok::Gt, 1, &mut out, &mut i),
            },
            '"' => {
                let mut s = String::new();
                let mut j = i + 1;
                loop {
                    if j >= n {
                        return Err(FormulaError::new(
                            ErrorCode::Value,
                            "unterminated string literal",
                            Span::new(start, src.len()),
                        ));
                    }
                    let ch = chars[j].1;
                    if ch == '"' {
                        if chars.get(j + 1).map(|x| x.1) == Some('"') {
                            s.push('"');
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    s.push(ch);
                    j += 1;
                }
                out.push(Token {
                    tok: Tok::Str(s),
                    span: Span::new(start, pos_of(j + 1)),
                });
                i = j + 1;
            }
            '\'' => {
                let mut s = String::new();
                let mut j = i + 1;
                loop {
                    if j >= n {
                        return Err(FormulaError::new(
                            ErrorCode::Value,
                            "unterminated quoted source name",
                            Span::new(start, src.len()),
                        ));
                    }
                    let ch = chars[j].1;
                    if ch == '\'' {
                        if chars.get(j + 1).map(|x| x.1) == Some('\'') {
                            s.push('\'');
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    s.push(ch);
                    j += 1;
                }
                if chars.get(j + 1).map(|x| x.1) != Some('!') {
                    return Err(FormulaError::new(
                        ErrorCode::Value,
                        "a quoted name must be followed by '!' (file-qualified table reference)",
                        Span::new(start, pos_of(j + 1)),
                    ));
                }
                out.push(Token {
                    tok: Tok::Source(s),
                    span: Span::new(start, pos_of(j + 2)),
                });
                i = j + 2;
            }
            '[' => {
                let mut depth = 0usize;
                let mut j = i;
                let mut s = String::new();
                loop {
                    if j >= n {
                        return Err(FormulaError::new(
                            ErrorCode::Value,
                            "unbalanced '[' in reference",
                            Span::new(start, src.len()),
                        ));
                    }
                    let ch = chars[j].1;
                    if ch == '\'' && j + 1 < n {
                        // escape: keep both chars raw
                        s.push(ch);
                        s.push(chars[j + 1].1);
                        j += 2;
                        continue;
                    }
                    if ch == '[' {
                        depth += 1;
                        if depth > 1 {
                            s.push(ch);
                        }
                    } else if ch == ']' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                        s.push(ch);
                    } else {
                        s.push(ch);
                    }
                    j += 1;
                }
                out.push(Token {
                    tok: Tok::Bracket(s),
                    span: Span::new(start, pos_of(j + 1)),
                });
                i = j + 1;
            }
            '#' => {
                let rest = &src[start..];
                let mut found = None;
                for code in ErrorCode::ALL {
                    let lit = code.literal();
                    if rest.len() >= lit.len()
                        && rest.is_char_boundary(lit.len())
                        && rest[..lit.len()].eq_ignore_ascii_case(lit)
                    {
                        found = Some(code);
                        break;
                    }
                }
                match found {
                    Some(code) => {
                        let len = code.literal().chars().count();
                        out.push(Token {
                            tok: Tok::ErrLit(code),
                            span: Span::new(start, pos_of(i + len)),
                        });
                        i += len;
                    }
                    None => {
                        return Err(FormulaError::new(
                            ErrorCode::Name,
                            "unknown error literal",
                            Span::new(start, start + 1),
                        ))
                    }
                }
            }
            c if c.is_ascii_digit()
                || (c == '.' && chars.get(i + 1).is_some_and(|x| x.1.is_ascii_digit())) =>
            {
                let mut j = i;
                while j < n && chars[j].1.is_ascii_digit() {
                    j += 1;
                }
                if j < n && chars[j].1 == '.' {
                    j += 1;
                    while j < n && chars[j].1.is_ascii_digit() {
                        j += 1;
                    }
                }
                if j < n && (chars[j].1 == 'e' || chars[j].1 == 'E') {
                    let mut k = j + 1;
                    if k < n && (chars[k].1 == '+' || chars[k].1 == '-') {
                        k += 1;
                    }
                    if k < n && chars[k].1.is_ascii_digit() {
                        while k < n && chars[k].1.is_ascii_digit() {
                            k += 1;
                        }
                        j = k;
                    }
                }
                let text = &src[start..pos_of(j)];
                let v: f64 = text.parse().map_err(|_| {
                    FormulaError::new(
                        ErrorCode::Value,
                        "invalid number",
                        Span::new(start, pos_of(j)),
                    )
                })?;
                out.push(Token {
                    tok: Tok::Num(v),
                    span: Span::new(start, pos_of(j)),
                });
                i = j;
            }
            c if is_ident_start(c) => {
                // bare source qualifier: run of src chars followed by '!'
                let mut j = i;
                while j < n && is_src_char(chars[j].1) {
                    j += 1;
                }
                if j < n && chars[j].1 == '!' && j > i {
                    out.push(Token {
                        tok: Tok::Source(src[start..pos_of(j)].to_string()),
                        span: Span::new(start, pos_of(j + 1)),
                    });
                    i = j + 1;
                    continue;
                }
                let mut j = i;
                while j < n && is_ident_char(chars[j].1) {
                    j += 1;
                }
                out.push(Token {
                    tok: Tok::Ident(src[start..pos_of(j)].to_string()),
                    span: Span::new(start, pos_of(j)),
                });
                i = j;
            }
            other => {
                return Err(FormulaError::new(
                    ErrorCode::Value,
                    format!("unexpected character '{other}'"),
                    Span::new(start, start + other.len_utf8()),
                ))
            }
        }
    }
    out.push(Token {
        tok: Tok::Eof,
        span: Span::new(src.len(), src.len()),
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        lex(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn numbers() {
        assert_eq!(toks("1.5e3"), vec![Tok::Num(1500.0), Tok::Eof]);
        assert_eq!(toks(".5"), vec![Tok::Num(0.5), Tok::Eof]);
        assert_eq!(
            toks("2E"),
            vec![Tok::Num(2.0), Tok::Ident("E".into()), Tok::Eof]
        );
    }
    #[test]
    fn strings_with_escaped_quotes() {
        assert_eq!(toks("\"a\"\"b\""), vec![Tok::Str("a\"b".into()), Tok::Eof]);
    }
    #[test]
    fn unterminated_string() {
        assert!(lex("\"abc").is_err());
    }
    #[test]
    fn operators() {
        assert_eq!(
            toks("<> <= >= < > = & ^ %"),
            vec![
                Tok::Ne,
                Tok::Le,
                Tok::Ge,
                Tok::Lt,
                Tok::Gt,
                Tok::Eq,
                Tok::Amp,
                Tok::Caret,
                Tok::Percent,
                Tok::Eof
            ]
        );
    }
    #[test]
    fn bracket_nested() {
        assert_eq!(
            toks("[@[Money Amount]]"),
            vec![Tok::Bracket("@[Money Amount]".into()), Tok::Eof]
        );
    }
    #[test]
    fn bracket_escape() {
        assert_eq!(toks("[a'[b]"), vec![Tok::Bracket("a'[b".into()), Tok::Eof]);
    }
    #[test]
    fn bare_source() {
        assert_eq!(
            toks("sales.parquet!Orders"),
            vec![
                Tok::Source("sales.parquet".into()),
                Tok::Ident("Orders".into()),
                Tok::Eof
            ]
        );
    }
    #[test]
    fn bare_source_with_dash() {
        assert_eq!(
            toks("my-file.csv!T"),
            vec![
                Tok::Source("my-file.csv".into()),
                Tok::Ident("T".into()),
                Tok::Eof
            ]
        );
    }
    #[test]
    fn minus_not_source() {
        assert_eq!(
            toks("a-b"),
            vec![
                Tok::Ident("a".into()),
                Tok::Minus,
                Tok::Ident("b".into()),
                Tok::Eof
            ]
        );
    }
    #[test]
    fn quoted_source() {
        assert_eq!(
            toks("'Q3 sales.xlsx'!Orders"),
            vec![
                Tok::Source("Q3 sales.xlsx".into()),
                Tok::Ident("Orders".into()),
                Tok::Eof
            ]
        );
    }
    #[test]
    fn quoted_source_escaped_quote() {
        assert_eq!(toks("'it''s'!T")[0], Tok::Source("it's".into()));
    }
    #[test]
    fn quoted_without_bang_fails() {
        assert!(lex("'abc' + 1").is_err());
    }
    #[test]
    fn error_literals() {
        assert_eq!(
            toks("#DIV/0!"),
            vec![Tok::ErrLit(ErrorCode::Div0), Tok::Eof]
        );
        assert_eq!(toks("#n/a"), vec![Tok::ErrLit(ErrorCode::Na), Tok::Eof]);
        assert!(lex("#FOO").is_err());
    }
    #[test]
    fn function_names_with_dots() {
        assert_eq!(toks("STDEV.S(")[0], Tok::Ident("STDEV.S".into()));
    }
    #[test]
    fn unicode_ident() {
        assert_eq!(toks("Größe")[0], Tok::Ident("Größe".into()));
    }
    #[test]
    fn bad_char() {
        assert!(lex("1 ? 2").is_err());
    }
    #[test]
    fn spans_are_byte_offsets() {
        let t = lex("é+1").unwrap();
        assert_eq!(t[1].span, Span::new(2, 3));
    }
}
