//! Shared typed expression IR (research §B.2–B.3, simplified).
//!
//! Frontends (Excel, SQL) produce this IR; `sql.rs` lowers it to DuckDB SQL.

use crate::error::ErrorCode;
pub use crate::parser::{BinOp, UnOp};

/// Semantic scalar type (Excel has one number type; physical repr is the catalog's business).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScalarType {
    Number,
    Text,
    Bool,
    Date,
    DateTime,
    Time,
    Duration,
    /// Type of the literal blank / an empty argument.
    Blank,
    /// Unknown.
    Any,
}

/// Bitmask of possible error codes (bit = `ErrorCode::bit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ErrMask(pub u16);

impl ErrMask {
    pub const NONE: ErrMask = ErrMask(0);
    pub fn of(c: ErrorCode) -> ErrMask {
        ErrMask(c.bit())
    }
    pub fn union(self, o: ErrMask) -> ErrMask {
        ErrMask(self.0 | o.0)
    }
    pub fn contains(self, c: ErrorCode) -> bool {
        self.0 & c.bit() != 0
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub fn codes(self) -> Vec<ErrorCode> {
        ErrorCode::ALL
            .iter()
            .copied()
            .filter(|c| self.contains(*c))
            .collect()
    }
}

/// Public result grain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grain {
    Table,
    Scalar,
    Row { table: String },
}

/// Type information attached to every IR node.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeInfo {
    pub scalar: ScalarType,
    pub nullable: bool,
    pub may_error: ErrMask,
    /// `Some(table sql_name)` while the value is still a whole column of that table
    /// (must be consumed by an aggregate/lookup).
    pub range: Option<String>,
    /// `Some(table sql_name)` when the value depends on the current row of that table.
    pub row: Option<String>,
}

impl TypeInfo {
    pub fn scalar(t: ScalarType) -> Self {
        TypeInfo {
            scalar: t,
            nullable: false,
            may_error: ErrMask::NONE,
            range: None,
            row: None,
        }
    }
    pub fn grain(&self) -> Grain {
        match &self.row {
            Some(t) => Grain::Row { table: t.clone() },
            None => Grain::Scalar,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Number(f64),
    Text(String),
    Bool(bool),
    Blank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColCtx {
    /// `[@Col]`: the current row of the host table.
    Current,
    /// `T[Col]`: the whole column (only valid as aggregate/lookup input).
    Range,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AggFunc {
    Sum,
    Average,
    Min,
    Max,
    Count,
    CountA,
    CountBlank,
    /// `COUNTIFS` with no value argument: `count(*)` over filtered rows.
    CountRows,
    Median,
    Mode,
    CountUnique,
    SumProduct,
    StdevS,
    StdevP,
    VarS,
    VarP,
    PercentileInc,
    QuartileInc,
    Correl,
    And,
    Or,
    StringAgg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CritOperand {
    Number(f64),
    Text(String),
    Bool(bool),
}

/// Parsed `*IFS` criterion.
#[derive(Clone, Debug, PartialEq)]
pub enum Criteria {
    All(Vec<Criteria>),
    Any(Vec<Criteria>),
    Year(i32),
    Relative(String),
    Blank,
    NonBlank,
    Cmp {
        op: CmpOp,
        operand: CritOperand,
    },
    /// LIKE pattern (already translated, `ESCAPE '\'`); `negate` for `<>`.
    Pattern {
        like: String,
        negate: bool,
    },
    /// Criterion known only at run time (cell/column reference); equality or a constant operator prefix.
    Dynamic {
        op: CmpOp,
        expr: Box<Expr>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Predicate {
    pub subject: Expr,
    pub crit: Criteria,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aggregate {
    pub func: AggFunc,
    /// SQL relation of the aggregated table.
    pub table: String,
    pub arg: Option<Expr>,
    /// Second column (CORREL).
    pub arg2: Option<Expr>,
    /// Scalar parameter (percentile k, quartile, string-agg delimiter).
    pub param: Option<Expr>,
    pub filter: Vec<Predicate>,
    /// TEXTJOIN ignore_empty.
    pub ignore_empty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupKind {
    /// XLOOKUP/VLOOKUP: returns `ret` for the matching row.
    Find,
    /// MATCH: 1-based position.
    Match,
    /// INDEX: `ret` at 1-based position `key`.
    Index,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    pub kind: LookupKind,
    pub table: String,
    /// Lookup value (Find/Match) or row number (Index).
    pub key: Expr,
    pub key_col: Option<Expr>,
    pub ret: Option<Expr>,
    pub not_found: Option<Expr>,
    /// 0 exact, -1 exact-or-next-smaller, 1 exact-or-next-larger.
    pub match_mode: i8,
    /// 1 first-to-last, -1 last-to-first (exact only).
    pub search_mode: i8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: TypeInfo,
    /// Byte span `(start, end)` in the formula source, populated during binding.
    pub span: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Literal(Literal),
    /// Column of a catalog table; `table` is the SQL relation, `column` the real (catalog-cased) name.
    Col {
        table: String,
        column: String,
        ctx: ColCtx,
    },
    Error(ErrorCode),
    Unary {
        op: UnOp,
        arg: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// Scalar function (upper-case Excel name).
    Call {
        func: String,
        args: Vec<Expr>,
    },
    /// IF / IFS / SWITCH. Without `otherwise`: NULL, or `#N/A` when `na_if_none`.
    Cond {
        branches: Vec<(Expr, Expr)>,
        otherwise: Option<Box<Expr>>,
        na_if_none: bool,
    },
    /// IFERROR (`na_only = false`) / IFNA (`na_only = true`).
    Catch {
        expr: Box<Expr>,
        fallback: Box<Expr>,
        na_only: bool,
    },
    /// Correlated many-to-one lookup; `current` selects host alias vs aggregate range alias.
    Related {
        column: String,
        path: Vec<crate::RelationshipJoin>,
        current: bool,
    },
    /// Correlated aggregate over related rows (evaluated entirely by DuckDB).
    RelatedAggregate {
        value: Option<Box<Expr>>,
        path: Vec<crate::RelationshipJoin>,
    },
    Aggregate(Box<Aggregate>),
    Lookup(Box<Lookup>),
    /// Pass-through SQL (Syntax::Sql).
    Sql(String),
}

impl Expr {
    pub fn new(kind: ExprKind, ty: TypeInfo) -> Expr {
        Expr {
            kind,
            ty,
            span: None,
        }
    }

    pub fn with_span(mut self, span: crate::error::Span) -> Expr {
        self.span = Some((span.start, span.end));
        self
    }

    pub fn with_opt_span(mut self, span: Option<(usize, usize)>) -> Expr {
        self.span = span;
        self
    }

    /// Recursively assign the same source span to this expression and all descendants.
    /// Used when inlining a referenced measure so spans stay valid byte offsets in the outer formula.
    pub fn set_span_recursive(&mut self, span: Option<(usize, usize)>) {
        self.span = span;
        match &mut self.kind {
            ExprKind::Literal(_)
            | ExprKind::Col { .. }
            | ExprKind::Error(_)
            | ExprKind::Sql(_)
            | ExprKind::Related { .. } => {}
            ExprKind::RelatedAggregate { value, .. } => {
                if let Some(v) = value {
                    v.set_span_recursive(span);
                }
            }
            ExprKind::Unary { arg, .. } => arg.set_span_recursive(span),
            ExprKind::Binary { lhs, rhs, .. } => {
                lhs.set_span_recursive(span);
                rhs.set_span_recursive(span);
            }
            ExprKind::Call { args, .. } => {
                for a in args {
                    a.set_span_recursive(span);
                }
            }
            ExprKind::Cond {
                branches,
                otherwise,
                ..
            } => {
                for (c, r) in branches {
                    c.set_span_recursive(span);
                    r.set_span_recursive(span);
                }
                if let Some(o) = otherwise {
                    o.set_span_recursive(span);
                }
            }
            ExprKind::Catch { expr, fallback, .. } => {
                expr.set_span_recursive(span);
                fallback.set_span_recursive(span);
            }
            ExprKind::Aggregate(a) => {
                if let Some(x) = &mut a.arg {
                    x.set_span_recursive(span);
                }
                if let Some(x) = &mut a.arg2 {
                    x.set_span_recursive(span);
                }
                if let Some(x) = &mut a.param {
                    x.set_span_recursive(span);
                }
                for p in &mut a.filter {
                    p.subject.set_span_recursive(span);
                    if let Criteria::Dynamic { expr, .. } = &mut p.crit {
                        expr.set_span_recursive(span);
                    }
                }
            }
            ExprKind::Lookup(l) => {
                l.key.set_span_recursive(span);
                if let Some(x) = &mut l.key_col {
                    x.set_span_recursive(span);
                }
                if let Some(x) = &mut l.ret {
                    x.set_span_recursive(span);
                }
                if let Some(x) = &mut l.not_found {
                    x.set_span_recursive(span);
                }
            }
        }
    }

    /// Visit direct children.
    pub fn children(&self) -> Vec<&Expr> {
        let mut v: Vec<&Expr> = Vec::new();
        match &self.kind {
            ExprKind::Literal(_)
            | ExprKind::Col { .. }
            | ExprKind::Error(_)
            | ExprKind::Sql(_)
            | ExprKind::Related { .. } => {}
            ExprKind::RelatedAggregate { value, .. } => v.extend(value.iter().map(Box::as_ref)),
            ExprKind::Unary { arg, .. } => v.push(arg),
            ExprKind::Binary { lhs, rhs, .. } => {
                v.push(lhs);
                v.push(rhs);
            }
            ExprKind::Call { args, .. } => v.extend(args.iter()),
            ExprKind::Cond {
                branches,
                otherwise,
                ..
            } => {
                for (c, r) in branches {
                    v.push(c);
                    v.push(r);
                }
                if let Some(o) = otherwise {
                    v.push(o);
                }
            }
            ExprKind::Catch { expr, fallback, .. } => {
                v.push(expr);
                v.push(fallback);
            }
            ExprKind::Aggregate(a) => {
                v.extend(a.arg.iter());
                v.extend(a.arg2.iter());
                v.extend(a.param.iter());
                for p in &a.filter {
                    v.push(&p.subject);
                    if let Criteria::Dynamic { expr, .. } = &p.crit {
                        v.push(expr);
                    }
                }
            }
            ExprKind::Lookup(l) => {
                v.push(&l.key);
                v.extend(l.key_col.iter());
                v.extend(l.ret.iter());
                v.extend(l.not_found.iter());
            }
        }
        v
    }

    /// Pre-order walk.
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Expr)) {
        f(self);
        for c in self.children() {
            c.walk(f);
        }
    }
}
