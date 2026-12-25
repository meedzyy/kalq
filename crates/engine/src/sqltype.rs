//! A DuckDB column type, parsed and rebuilt before it is placed in SQL.
//!
//! Type text that DuckDB prints for a relation (`DESCRIBE`) can carry names and values that
//! come from a remote source: struct field names, enum labels, union members. Interpolating it
//! into `CREATE TABLE t (col <type>)` verbatim would let a hostile source close the statement.
//! [`checked_type`] accepts only the DuckDB type grammar below, and returns text rebuilt from
//! the parse (names through [`quote_ident`], labels through [`quote_lit`]), never the input.
//!
//! ```text
//! type   := base [ '(' args ')' ] { '[' [digits] ']' }
//! base   := one of the scalar names below | DECIMAL | NUMERIC | ENUM | STRUCT | UNION | MAP | LIST
//! field  := ( word | "quoted name" ) type
//! ```

use crate::{quote_ident, quote_lit};
use kalq_core::{Error, Result};

const MAX_LEN: usize = 8192;
const MAX_DEPTH: usize = 16;
const MAX_ITEMS: usize = 4096;

/// Scalar type names with no arguments, as DuckDB spells them (case-insensitive).
const SCALARS: &[&str] = &[
    "BOOLEAN",
    "BOOL",
    "TINYINT",
    "SMALLINT",
    "INTEGER",
    "INT",
    "BIGINT",
    "HUGEINT",
    "UTINYINT",
    "USMALLINT",
    "UINTEGER",
    "UBIGINT",
    "UHUGEINT",
    "FLOAT",
    "REAL",
    "DOUBLE",
    "DATE",
    "TIME",
    "TIMETZ",
    "TIMESTAMP",
    "TIMESTAMPTZ",
    "TIMESTAMP_S",
    "TIMESTAMP_MS",
    "TIMESTAMP_NS",
    "INTERVAL",
    "VARCHAR",
    "TEXT",
    "STRING",
    "BLOB",
    "BYTEA",
    "BIT",
    "BITSTRING",
    "UUID",
    "JSON",
    "VARINT",
];

#[derive(Debug, PartialEq)]
enum Tok {
    Word(String),
    Num(String),
    /// A `"quoted name"`, unescaped.
    Ident(String),
    /// A `'string literal'`, unescaped.
    Lit(String),
    Open,
    Close,
    Comma,
    LBracket,
    RBracket,
}

fn bad(why: &str) -> Error {
    Error::Invalid(format!("unsupported column type: {why}"))
}

fn lex(s: &str) -> Result<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = vec![];
    while i < c.len() {
        match c[i] {
            ch if ch.is_whitespace() => i += 1,
            '(' => {
                out.push(Tok::Open);
                i += 1;
            }
            ')' => {
                out.push(Tok::Close);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '[' => {
                out.push(Tok::LBracket);
                i += 1;
            }
            ']' => {
                out.push(Tok::RBracket);
                i += 1;
            }
            q @ ('"' | '\'') => {
                let mut text = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        None => return Err(bad("unterminated quote")),
                        Some(&x) if x == q => {
                            if c.get(i + 1) == Some(&q) {
                                text.push(q);
                                i += 2;
                            } else {
                                i += 1;
                                break;
                            }
                        }
                        Some(&x) => {
                            text.push(x);
                            i += 1;
                        }
                    }
                }
                // A NUL cannot be part of a SQL name or label, and `""` is not a name.
                if text.contains('\0') {
                    return Err(bad("NUL character in a quoted name or label"));
                }
                if q == '"' && text.is_empty() {
                    return Err(bad("empty quoted name"));
                }
                out.push(if q == '"' {
                    Tok::Ident(text)
                } else {
                    Tok::Lit(text)
                });
            }
            ch if ch.is_ascii_digit() => {
                let start = i;
                while c.get(i).is_some_and(|d| d.is_ascii_digit()) {
                    i += 1;
                }
                out.push(Tok::Num(c[start..i].iter().collect()));
            }
            ch if ch.is_ascii_alphabetic() || ch == '_' => {
                let start = i;
                while c
                    .get(i)
                    .is_some_and(|d| d.is_ascii_alphanumeric() || *d == '_')
                {
                    i += 1;
                }
                out.push(Tok::Word(c[start..i].iter().collect()));
            }
            other => return Err(bad(&format!("unexpected character {other:?}"))),
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
    items: usize,
    /// Nesting of the type `ty` returned last (a scalar is 0; every `LIST(..)`, `STRUCT(..)`,
    /// `MAP(..)` and postfix `[]` adds one level on top of its deepest part).
    nest: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == Some(t) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, t: Tok, what: &str) -> Result<()> {
        if self.eat(&t) {
            Ok(())
        } else {
            Err(bad(&format!("expected {what}")))
        }
    }

    fn word(&mut self) -> Result<String> {
        match self.toks.get(self.at) {
            Some(Tok::Word(w)) => {
                self.at += 1;
                Ok(w.to_ascii_uppercase())
            }
            _ => Err(bad("expected a type name")),
        }
    }

    fn num(&mut self) -> Result<String> {
        match self.toks.get(self.at) {
            Some(Tok::Num(n)) if n.len() <= 9 => {
                self.at += 1;
                Ok(n.clone())
            }
            _ => Err(bad("expected a number")),
        }
    }

    fn item(&mut self) -> Result<()> {
        self.items += 1;
        if self.items > MAX_ITEMS {
            return Err(bad("too many elements"));
        }
        Ok(())
    }

    fn word_is(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if x.eq_ignore_ascii_case(w))
    }

    fn ty(&mut self, depth: usize) -> Result<String> {
        if depth > MAX_DEPTH {
            return Err(bad("nested too deeply"));
        }
        let base = self.word()?;
        // Deepest nesting among the parts of this type (None for a type with no parts).
        let mut child: Option<usize> = None;
        let mut out = match base.as_str() {
            "TIME" | "TIMESTAMP" if self.word_is("WITH") => {
                self.word()?;
                if !(self.word_is("TIME") && {
                    self.word()?;
                    self.word_is("ZONE")
                }) {
                    return Err(bad("expected WITH TIME ZONE"));
                }
                self.word()?;
                format!("{base}TZ")
            }
            "DECIMAL" | "NUMERIC" => {
                let mut s = "DECIMAL".to_owned();
                if self.eat(&Tok::Open) {
                    s.push('(');
                    s.push_str(&self.num()?);
                    if self.eat(&Tok::Comma) {
                        s.push(',');
                        s.push_str(&self.num()?);
                    }
                    self.expect(Tok::Close, "`)`")?;
                    s.push(')');
                }
                s
            }
            "VARCHAR" if self.peek() == Some(&Tok::Open) => {
                self.eat(&Tok::Open);
                let n = self.num()?;
                self.expect(Tok::Close, "`)`")?;
                format!("VARCHAR({n})")
            }
            "ENUM" => {
                self.expect(Tok::Open, "`(`")?;
                let mut labels = vec![];
                loop {
                    self.item()?;
                    match self.toks.get(self.at) {
                        Some(Tok::Lit(l)) => {
                            labels.push(quote_lit(l));
                            self.at += 1;
                        }
                        _ => return Err(bad("expected an enum label")),
                    }
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::Close, "`)`")?;
                format!("ENUM({})", labels.join(", "))
            }
            "STRUCT" | "UNION" => {
                self.expect(Tok::Open, "`(`")?;
                let mut fields = vec![];
                loop {
                    self.item()?;
                    let name = match self.toks.get(self.at) {
                        Some(Tok::Ident(n)) => n.clone(),
                        Some(Tok::Word(n)) => n.clone(),
                        _ => return Err(bad("expected a field name")),
                    };
                    self.at += 1;
                    fields.push(format!("{} {}", quote_ident(&name), self.ty(depth + 1)?));
                    child = Some(child.unwrap_or(0).max(self.nest));
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::Close, "`)`")?;
                format!("{base}({})", fields.join(", "))
            }
            "MAP" => {
                self.expect(Tok::Open, "`(`")?;
                let k = self.ty(depth + 1)?;
                child = Some(child.unwrap_or(0).max(self.nest));
                self.expect(Tok::Comma, "`,`")?;
                let v = self.ty(depth + 1)?;
                child = Some(child.unwrap_or(0).max(self.nest));
                self.expect(Tok::Close, "`)`")?;
                format!("MAP({k}, {v})")
            }
            "LIST" => {
                self.expect(Tok::Open, "`(`")?;
                let t = self.ty(depth + 1)?;
                child = Some(self.nest);
                self.expect(Tok::Close, "`)`")?;
                format!("{t}[]")
            }
            b if SCALARS.contains(&b) => b.to_owned(),
            other => return Err(bad(&format!("unknown type name `{other}`"))),
        };
        // Each postfix `[]` / `[n]` is one more level of nesting: bounded like `LIST(...)`.
        let mut nest = child.map_or(0, |c| c + 1);
        while self.eat(&Tok::LBracket) {
            nest += 1;
            if nest > MAX_DEPTH {
                return Err(bad("nested too deeply"));
            }
            self.item()?;
            if let Some(Tok::Num(_)) = self.peek() {
                out.push_str(&format!("[{}]", self.num()?));
            } else {
                out.push_str("[]");
            }
            self.expect(Tok::RBracket, "`]`")?;
        }
        if nest > MAX_DEPTH {
            return Err(bad("nested too deeply"));
        }
        self.nest = nest;
        Ok(out)
    }
}

/// `ty` parsed against the DuckDB type grammar and rebuilt for use in SQL. Anything else
/// (extra statements, comments, unknown names, unbalanced quotes) is refused.
pub fn checked_type(ty: &str) -> Result<String> {
    if ty.len() > MAX_LEN {
        return Err(bad("too long"));
    }
    let mut p = Parser {
        toks: lex(ty)?,
        at: 0,
        items: 0,
        nest: 0,
    };
    let out = p.ty(0)?;
    if p.at != p.toks.len() {
        return Err(bad("trailing text after the type"));
    }
    Ok(out)
}

#[cfg(test)]
mod type_tests {
    use super::checked_type;

    #[test]
    fn accepts_what_duckdb_prints() {
        for (input, want) in [
            ("INTEGER", "INTEGER"),
            ("bigint", "BIGINT"),
            ("DECIMAL(18,3)", "DECIMAL(18,3)"),
            ("TIMESTAMP WITH TIME ZONE", "TIMESTAMPTZ"),
            ("TIME WITH TIME ZONE", "TIMETZ"),
            ("VARCHAR[]", "VARCHAR[]"),
            ("INTEGER[3]", "INTEGER[3]"),
            (
                "STRUCT(a INTEGER, \"b c\" VARCHAR[])",
                "STRUCT(\"A\" INTEGER, \"b c\" VARCHAR[])",
            ),
            ("MAP(VARCHAR, INTEGER)", "MAP(VARCHAR, INTEGER)"),
            ("ENUM('a', 'it''s')", "ENUM('a', 'it''s')"),
            (
                "UNION(n INTEGER, s VARCHAR)",
                "UNION(\"N\" INTEGER, \"S\" VARCHAR)",
            ),
        ] {
            let got = checked_type(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            // Field names keep their case: the rebuilt text must round-trip the name.
            assert!(
                got.eq_ignore_ascii_case(want),
                "{input}: got {got}, want {want}"
            );
        }
    }

    #[test]
    fn struct_field_names_keep_their_case() {
        assert_eq!(
            checked_type("STRUCT(Total INTEGER)").unwrap(),
            "STRUCT(\"Total\" INTEGER)"
        );
    }

    #[test]
    fn refuses_hostile_types() {
        for hostile in [
            "INTEGER); INSTALL httpfs; --",
            "INTEGER) ; DROP TABLE x",
            "INTEGER -- comment",
            "INTEGER /* c */",
            "VARCHAR; SELECT 1",
            "STRUCT(a INTEGER); INSTALL httpfs",
            "STRUCT(\"a\" INTEGER), b VARCHAR) ; --",
            "ENUM('x'); INSTALL httpfs; --')",
            "ENUM('unterminated)",
            "STRUCT(\"unterminated INTEGER)",
            "INTEGER UNKNOWN",
            "NOT_A_TYPE",
            "INTEGER, b VARCHAR",
            "LOAD httpfs",
            "",
            "STRUCT()",
            "DECIMAL(1;2)",
            "INTEGER[abc]",
            "STRUCT(\"\" INTEGER)",
            "STRUCT(\"a\0b\" INTEGER)",
            "ENUM('a\0b')",
        ] {
            assert!(checked_type(hostile).is_err(), "accepted: {hostile}");
        }
    }

    #[test]
    fn hostile_names_and_labels_are_requoted_not_trusted() {
        // Quotes inside a name or label are data: the rebuilt text escapes them.
        let t = checked_type("STRUCT(\"a\"\"); INSTALL httpfs; --\" INTEGER)").unwrap();
        assert_eq!(t, "STRUCT(\"a\"\"); INSTALL httpfs; --\" INTEGER)");
        let t = checked_type("ENUM('x''); INSTALL httpfs; --')").unwrap();
        assert_eq!(t, "ENUM('x''); INSTALL httpfs; --')");
    }

    #[test]
    fn depth_and_size_are_bounded() {
        let deep = format!("{}INTEGER{}", "LIST(".repeat(40), ")".repeat(40));
        assert!(checked_type(&deep).is_err());
        let long = format!("ENUM({})", vec!["'a'"; 5000].join(","));
        assert!(checked_type(&long).is_err());
        // Postfix list brackets count as depth too: 4000 of them fit
        // under MAX_LEN but must not reach DuckDB's parser.
        for dims in [super::MAX_DEPTH + 1, 40, 4000] {
            let postfix = format!("INTEGER{}", "[]".repeat(dims));
            assert!(checked_type(&postfix).is_err(), "{dims} dims accepted");
            let fixed = format!("INTEGER{}", "[2]".repeat(dims));
            assert!(checked_type(&fixed).is_err(), "{dims} fixed dims accepted");
        }
        // Mixed with LIST(...): the levels add up.
        let mixed = format!(
            "{}INTEGER{}{}",
            "LIST(".repeat(10),
            ")".repeat(10),
            "[]".repeat(10)
        );
        assert!(checked_type(&mixed).is_err());
        // Just inside the bound still parses.
        let ok = format!("INTEGER{}", "[]".repeat(super::MAX_DEPTH));
        assert_eq!(checked_type(&ok).unwrap(), ok);
    }
}
