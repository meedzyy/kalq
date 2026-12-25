//! Pratt parser for the Excel-syntax frontend (grammar: research §B.9).

use crate::error::{ErrorCode, FormulaError, Result, Span};
use crate::lexer::{lex, Tok, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Plus,
    Percent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Column selection inside a structured reference.
#[derive(Clone, Debug, PartialEq)]
pub enum ColSel {
    /// No column: whole table (`Table1`, `Table1[#Data]`).
    None,
    One(String),
    Range(String, String),
}

/// Parsed `[...]` structured-reference specifier.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    /// `[@Col]` / `[[#This Row],[Col]]`
    pub this_row: bool,
    pub cols: ColSel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefNode {
    pub source: Option<String>,
    pub table: Option<String>,
    pub spec: Option<Spec>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Num(f64),
    Str(String),
    Bool(bool),
    Err(ErrorCode),
    Unary(UnOp, Box<Node>),
    Binary(BinOp, Box<Node>, Box<Node>),
    Call {
        name: String,
        args: Vec<Option<Node>>,
    },
    /// Bare identifier: LET variable or a whole-table reference.
    Name(String),
    Ref(RefNode),
}

fn err<T>(msg: impl Into<String>, span: Span) -> Result<T> {
    Err(FormulaError::new(ErrorCode::Value, msg, span))
}

/// Parse a formula (leading `=` optional).
pub fn parse(src: &str) -> Result<Node> {
    let tokens = lex(src)?;
    let mut p = Parser { tokens, pos: 0 };
    if p.peek() == &Tok::Eq && p.pos == 0 {
        p.pos += 1;
    }
    let node = p.expr(0)?;
    match p.peek() {
        Tok::Eof => Ok(node),
        Tok::Semicolon => err(
            "unexpected semicolon outside a function call (inside a call it separates arguments, e.g. =SUM(1;2)); remove any trailing semicolon",
            p.span(),
        ),
        _ => err("unexpected token after expression", p.span()),
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].tok
    }
    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }
    fn next(&mut self) -> Token {
        let t = self.tokens[self.pos].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn infix_bp(tok: &Tok) -> Option<(u8, u8, BinOp)> {
        Some(match tok {
            Tok::Eq => (1, 2, BinOp::Eq),
            Tok::Ne => (1, 2, BinOp::Ne),
            Tok::Lt => (1, 2, BinOp::Lt),
            Tok::Le => (1, 2, BinOp::Le),
            Tok::Gt => (1, 2, BinOp::Gt),
            Tok::Ge => (1, 2, BinOp::Ge),
            Tok::Amp => (2, 3, BinOp::Concat),
            Tok::Plus => (3, 4, BinOp::Add),
            Tok::Minus => (3, 4, BinOp::Sub),
            Tok::Star => (4, 5, BinOp::Mul),
            Tok::Slash => (4, 5, BinOp::Div),
            Tok::Caret => (5, 6, BinOp::Pow),
            _ => return None,
        })
    }

    fn expr(&mut self, min_bp: u8) -> Result<Node> {
        let mut lhs = self.prefix()?;
        loop {
            if let Tok::Bracket(raw) = self.peek().clone() {
                if let NodeKind::Call { name, args } = &lhs.kind {
                    if name.eq_ignore_ascii_case("RELATEDTABLE") {
                        let table = args
                            .first()
                            .and_then(Option::as_ref)
                            .and_then(|n| match &n.kind {
                                NodeKind::Name(t) => Some(t.clone()),
                                NodeKind::Ref(r) => r.table.clone(),
                                _ => None,
                            })
                            .ok_or_else(|| {
                                FormulaError::new(
                                    ErrorCode::Value,
                                    "RELATEDTABLE requires a table",
                                    lhs.span,
                                )
                            })?;
                        let end = self.next();
                        let spec = parse_spec(&raw, end.span)?;
                        let column = Node {
                            span: end.span,
                            kind: NodeKind::Ref(RefNode {
                                source: None,
                                table: Some(table),
                                spec: Some(spec),
                            }),
                        };
                        let span = lhs.span.join(end.span);
                        lhs = Node {
                            span,
                            kind: NodeKind::Call {
                                name: "__RELATEDCOLUMN".into(),
                                args: vec![Some(lhs), Some(column)],
                            },
                        };
                        continue;
                    }
                }
            }
            if self.peek() == &Tok::Percent {
                if 6 < min_bp {
                    break;
                }
                let t = self.next();
                let span = lhs.span.join(t.span);
                lhs = Node {
                    kind: NodeKind::Unary(UnOp::Percent, Box::new(lhs)),
                    span,
                };
                continue;
            }
            let Some((lbp, rbp, op)) = Self::infix_bp(self.peek()) else {
                break;
            };
            if lbp < min_bp {
                break;
            }
            self.next();
            let rhs = self.expr(rbp)?;
            let span = lhs.span.join(rhs.span);
            lhs = Node {
                kind: NodeKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                span,
            };
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Node> {
        let t = self.next();
        match t.tok {
            Tok::Minus | Tok::Plus => {
                let op = if t.tok == Tok::Minus {
                    UnOp::Neg
                } else {
                    UnOp::Plus
                };
                let arg = self.expr(7)?;
                let span = t.span.join(arg.span);
                Ok(Node {
                    kind: NodeKind::Unary(op, Box::new(arg)),
                    span,
                })
            }
            Tok::Num(v) => Ok(Node {
                kind: NodeKind::Num(v),
                span: t.span,
            }),
            Tok::Str(s) => Ok(Node {
                kind: NodeKind::Str(s),
                span: t.span,
            }),
            Tok::ErrLit(c) => Ok(Node {
                kind: NodeKind::Err(c),
                span: t.span,
            }),
            Tok::LParen => {
                let inner = self.expr(0)?;
                match self.peek() {
                    Tok::RParen => {
                        let end = self.next();
                        Ok(Node {
                            kind: inner.kind,
                            span: t.span.join(end.span),
                        })
                    }
                    _ => err("expected ')'", self.span()),
                }
            }
            Tok::Ident(name) => self.ident(name, t.span),
            Tok::Source(src) => {
                let source = Some(src);
                let tt = self.next();
                let Tok::Ident(table) = tt.tok else {
                    return err("expected a table name after the file qualifier", tt.span);
                };
                self.table_ref(source, table, t.span.join(tt.span))
            }
            Tok::Bracket(raw) => {
                // `[file]Table[Col]` accepted alias when immediately followed by an identifier
                if let Some(nxt) = self.tokens.get(self.pos) {
                    if nxt.span.start == t.span.end {
                        if let Tok::Ident(table) = &nxt.tok {
                            let table = table.clone();
                            let nspan = nxt.span;
                            self.next();
                            return self.table_ref(Some(unescape(&raw)), table, t.span.join(nspan));
                        }
                    }
                }
                let spec = parse_spec(&raw, t.span)?;
                Ok(Node {
                    kind: NodeKind::Ref(RefNode {
                        source: None,
                        table: None,
                        spec: Some(spec),
                    }),
                    span: t.span,
                })
            }
            Tok::Eof => err(
                "unexpected end of formula: the formula looks incomplete, check closing brackets and missing arguments",
                t.span,
            ),
            _ => err("unexpected token", t.span),
        }
    }

    fn table_ref(&mut self, source: Option<String>, table: String, span: Span) -> Result<Node> {
        let mut span = span;
        let mut spec = None;
        if let Tok::Bracket(raw) = self.peek().clone() {
            let bspan = self.span();
            if bspan.start == self.tokens[self.pos - 1].span.end {
                self.next();
                spec = Some(parse_spec(&raw, bspan)?);
                span = span.join(bspan);
            }
        }
        Ok(Node {
            kind: NodeKind::Ref(RefNode {
                source,
                table: Some(table),
                spec,
            }),
            span,
        })
    }

    fn ident(&mut self, name: String, span: Span) -> Result<Node> {
        if self.peek() == &Tok::LParen {
            self.next();
            let mut args: Vec<Option<Node>> = Vec::new();
            if self.peek() == &Tok::RParen {
                let end = self.next();
                return Ok(Node {
                    kind: NodeKind::Call {
                        name: strip_prefix(&name),
                        args,
                    },
                    span: span.join(end.span),
                });
            }
            loop {
                match self.peek() {
                    Tok::Comma | Tok::Semicolon | Tok::RParen => args.push(None),
                    _ => args.push(Some(self.expr(0)?)),
                }
                match self.peek() {
                    // `;` is the argument separator of locales that use `,` as decimal mark
                    Tok::Comma | Tok::Semicolon => {
                        self.next();
                    }
                    Tok::RParen => {
                        let end = self.next();
                        return Ok(Node {
                            kind: NodeKind::Call {
                                name: strip_prefix(&name),
                                args,
                            },
                            span: span.join(end.span),
                        });
                    }
                    _ => return err("expected ',' or ')' in argument list", self.span()),
                }
            }
        }
        if name.eq_ignore_ascii_case("TRUE") {
            return Ok(Node {
                kind: NodeKind::Bool(true),
                span,
            });
        }
        if name.eq_ignore_ascii_case("FALSE") {
            return Ok(Node {
                kind: NodeKind::Bool(false),
                span,
            });
        }
        if let Tok::Bracket(_) = self.peek() {
            if self.span().start == span.end {
                return self.table_ref(None, name, span);
            }
        }
        Ok(Node {
            kind: NodeKind::Name(name),
            span,
        })
    }
}

fn strip_prefix(name: &str) -> String {
    let low = name.to_ascii_lowercase();
    for p in ["_xlfn.", "_xlws."] {
        if low.starts_with(p) {
            return name[p.len()..].to_string();
        }
    }
    name.to_string()
}

/// Remove `'` escapes (`'[` -> `[`).
pub fn unescape(raw: &str) -> String {
    let mut out = String::new();
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c == '\'' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Split at top-level (bracket depth 0) occurrences of `sep`.
fn split_top(raw: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                cur.push(c);
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            '[' => {
                depth += 1;
                cur.push(c);
            }
            ']' => {
                depth = depth.saturating_sub(1);
                cur.push(c);
            }
            c if c == sep && depth == 0 => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    parts
}

fn strip_brackets(item: &str) -> Option<&str> {
    let t = item.trim();
    if t.starts_with('[') && t.ends_with(']') {
        Some(&t[1..t.len() - 1])
    } else {
        None
    }
}

/// Parse the raw text inside the outer brackets of a structured reference.
pub fn parse_spec(raw: &str, span: Span) -> Result<Spec> {
    let mut this_row = false;
    let mut rest = raw.trim();
    if let Some(r) = rest.strip_prefix('@') {
        this_row = true;
        rest = r.trim();
    }
    if rest.is_empty() {
        return if this_row {
            err(
                "[@] (whole current row) is not supported in column formulas",
                span,
            )
        } else {
            err("empty structured reference", span)
        };
    }
    if !rest.starts_with('[') {
        // single simple name, or a #-item
        if let Some(item) = rest.strip_prefix('#') {
            return special_item(item, span).map(|tr| Spec {
                this_row: tr,
                cols: ColSel::None,
            });
        }
        return Ok(Spec {
            this_row,
            cols: ColSel::One(unescape(rest)),
        });
    }
    let mut cols = ColSel::None;
    for item in split_top(rest, ',') {
        let ranges = split_top(&item, ':');
        if ranges.len() == 2 {
            let (Some(a), Some(b)) = (strip_brackets(&ranges[0]), strip_brackets(&ranges[1]))
            else {
                return err("malformed column range", span);
            };
            cols = ColSel::Range(unescape(a), unescape(b));
            continue;
        }
        let Some(inner) = strip_brackets(&item) else {
            return err("malformed structured reference item", span);
        };
        if let Some(special) = inner.strip_prefix('#') {
            if special_item(special, span)? {
                this_row = true;
            }
        } else {
            cols = ColSel::One(unescape(inner));
        }
    }
    Ok(Spec { this_row, cols })
}

/// Returns true for `#This Row`.
fn special_item(name: &str, span: Span) -> Result<bool> {
    match name.trim().to_ascii_lowercase().as_str() {
        "data" => Ok(false),
        "this row" => Ok(true),
        other => Err(FormulaError::new(
            ErrorCode::Ref,
            format!("[#{other}] is not supported in table formulas yet"),
            span,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Node {
        parse(s).unwrap()
    }
    fn shape(n: &Node) -> String {
        match &n.kind {
            NodeKind::Num(v) => format!("{v}"),
            NodeKind::Str(s) => format!("{s:?}"),
            NodeKind::Bool(b) => format!("{b}"),
            NodeKind::Err(e) => e.literal().to_string(),
            NodeKind::Unary(op, a) => format!("({op:?} {})", shape(a)),
            NodeKind::Binary(op, a, b) => format!("({op:?} {} {})", shape(a), shape(b)),
            NodeKind::Call { name, args } => format!(
                "{name}({})",
                args.iter()
                    .map(|a| a.as_ref().map(shape).unwrap_or_else(|| "_".into()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            NodeKind::Name(n) => format!("${n}"),
            NodeKind::Ref(r) => format!("{r:?}"),
        }
    }

    #[test]
    fn precedence_mul_over_add() {
        assert_eq!(shape(&p("=1+2*3")), "(Add 1 (Mul 2 3))");
    }
    #[test]
    fn pow_left_assoc() {
        assert_eq!(shape(&p("=2^3^2")), "(Pow (Pow 2 3) 2)");
    }
    #[test]
    fn unary_minus_binds_tighter_than_pow() {
        assert_eq!(shape(&p("=-2^2")), "(Pow (Neg 2) 2)");
    }
    #[test]
    fn percent_postfix() {
        assert_eq!(shape(&p("=50%")), "(Percent 50)");
        assert_eq!(shape(&p("=2^50%")), "(Pow 2 (Percent 50))");
    }
    #[test]
    fn concat_below_additive() {
        assert_eq!(shape(&p("=1+2&3")), "(Concat (Add 1 2) 3)");
    }
    #[test]
    fn comparison_lowest() {
        assert_eq!(shape(&p("=1&2=3")), "(Eq (Concat 1 2) 3)");
    }
    #[test]
    fn sub_left_assoc() {
        assert_eq!(shape(&p("=10-3-2")), "(Sub (Sub 10 3) 2)");
    }
    #[test]
    fn parens_override() {
        assert_eq!(shape(&p("=(1+2)*3")), "(Mul (Add 1 2) 3)");
    }
    #[test]
    fn leading_equals_optional() {
        assert_eq!(shape(&p("1+1")), shape(&p("=1+1")));
    }
    #[test]
    fn call_with_empty_arg() {
        assert_eq!(shape(&p("=XLOOKUP(1,2,3,,-1)")), "XLOOKUP(1,2,3,_,(Neg 1))");
    }
    #[test]
    fn call_no_args() {
        assert_eq!(shape(&p("=TODAY()")), "TODAY()");
    }
    #[test]
    fn xlfn_prefix_stripped() {
        assert_eq!(shape(&p("=_xlfn.IFS(TRUE,1)")), "IFS(true,1)");
    }
    #[test]
    fn bool_literals_case_insensitive() {
        assert_eq!(shape(&p("=true")), "true");
        assert_eq!(shape(&p("=False")), "false");
    }
    #[test]
    fn error_literal() {
        assert_eq!(shape(&p("=#N/A")), "#N/A");
    }
    #[test]
    fn this_row_ref() {
        let n = p("=[@Amount]");
        let NodeKind::Ref(r) = n.kind else { panic!() };
        assert_eq!(r.table, None);
        assert_eq!(
            r.spec,
            Some(Spec {
                this_row: true,
                cols: ColSel::One("Amount".into())
            })
        );
    }
    #[test]
    fn this_row_ref_spaced() {
        let NodeKind::Ref(r) = p("=[@[Money Amount]]").kind else {
            panic!()
        };
        assert_eq!(r.spec.unwrap().cols, ColSel::One("Money Amount".into()));
    }
    #[test]
    fn host_column_ref() {
        let NodeKind::Ref(r) = p("=[Amount]").kind else {
            panic!()
        };
        let s = r.spec.unwrap();
        assert!(!s.this_row);
        assert_eq!(s.cols, ColSel::One("Amount".into()));
    }
    #[test]
    fn table_column_ref() {
        let NodeKind::Ref(r) = p("=Table1[Money Amount]").kind else {
            panic!()
        };
        assert_eq!(r.table.as_deref(), Some("Table1"));
        assert_eq!(r.spec.unwrap().cols, ColSel::One("Money Amount".into()));
    }
    #[test]
    fn table_double_bracket_ref() {
        let NodeKind::Ref(r) = p("=Table1[[Col With Space]]").kind else {
            panic!()
        };
        assert_eq!(r.spec.unwrap().cols, ColSel::One("Col With Space".into()));
    }
    #[test]
    fn table_this_row_form() {
        let NodeKind::Ref(r) = p("=Table1[@Amount]").kind else {
            panic!()
        };
        assert!(r.spec.unwrap().this_row);
        let NodeKind::Ref(r) = p("=Table1[[#This Row],[Amount]]").kind else {
            panic!()
        };
        assert!(r.spec.unwrap().this_row);
    }
    #[test]
    fn table_column_range() {
        let NodeKind::Ref(r) = p("=Table1[[A]:[C]]").kind else {
            panic!()
        };
        assert_eq!(r.spec.unwrap().cols, ColSel::Range("A".into(), "C".into()));
    }
    #[test]
    fn table_data_item() {
        let NodeKind::Ref(r) = p("=Table1[#Data]").kind else {
            panic!()
        };
        assert_eq!(r.spec.unwrap().cols, ColSel::None);
    }
    #[test]
    fn unsupported_item_is_ref_error() {
        let e = parse("=Table1[#Headers]").unwrap_err();
        assert_eq!(e.code, ErrorCode::Ref);
    }
    #[test]
    fn whole_table_name() {
        let NodeKind::Name(n) = p("=Table1").kind else {
            panic!()
        };
        assert_eq!(n, "Table1");
    }
    #[test]
    fn file_qualified_bare() {
        let NodeKind::Ref(r) = p("=sales.parquet!Orders[Amount]").kind else {
            panic!()
        };
        assert_eq!(r.source.as_deref(), Some("sales.parquet"));
        assert_eq!(r.table.as_deref(), Some("Orders"));
    }
    #[test]
    fn file_qualified_quoted() {
        let NodeKind::Ref(r) = p("='Q3 sales.xlsx'!Orders[Amount]").kind else {
            panic!()
        };
        assert_eq!(r.source.as_deref(), Some("Q3 sales.xlsx"));
    }
    #[test]
    fn bracket_source_alias() {
        let NodeKind::Ref(r) = p("=[sales.parquet]Orders[Amount]").kind else {
            panic!()
        };
        assert_eq!(r.source.as_deref(), Some("sales.parquet"));
        assert_eq!(r.table.as_deref(), Some("Orders"));
        assert_eq!(r.spec.unwrap().cols, ColSel::One("Amount".into()));
    }
    #[test]
    fn column_name_escapes() {
        let NodeKind::Ref(r) = p("=T[[a'[b'#]]").kind else {
            panic!()
        };
        assert_eq!(r.spec.unwrap().cols, ColSel::One("a[b#".into()));
    }
    #[test]
    fn trailing_garbage() {
        assert!(parse("=1 2").is_err());
    }
    #[test]
    fn unclosed_paren() {
        assert!(parse("=(1+2").is_err());
        assert!(parse("=SUM(1,2").is_err());
    }
    #[test]
    fn empty_formula() {
        assert!(parse("=").is_err());
    }
    #[test]
    fn spans_cover_call() {
        let n = p("=SUM(1,2)");
        assert_eq!(n.span, Span::new(1, 9));
    }
    #[test]
    fn nested_calls() {
        assert_eq!(shape(&p("=IF(AND(1,2),SUM(3),4)")), "IF(AND(1,2),SUM(3),4)");
    }
    #[test]
    fn bare_at_rejected() {
        assert!(parse("=[@]").is_err());
    }
}
