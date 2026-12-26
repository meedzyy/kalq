//! DuckDB SQL lowering of the IR.
//!
//! Every IR node lowers to a value expression plus an optional *error expression*
//! (`UTINYINT`-compatible `ERROR.TYPE` code or NULL). The value is NULL when the error is set.
//! Helpers are inlined (no macros need installing).

use std::collections::BTreeSet;

use crate::criteria::excel_serial;
use crate::error::{ErrorCode, FormulaError, Result, Span};
use crate::ir::*;
use crate::textfmt::{self, TextFmt};
use crate::util::{quote_ident, quote_str, sql_num};

const EPOCH: &str = "DATE '1899-12-30'";

#[derive(Clone, Debug)]
pub struct Sql {
    pub v: String,
    pub e: Option<String>,
}

impl Sql {
    fn new(v: impl Into<String>) -> Sql {
        Sql {
            v: v.into(),
            e: None,
        }
    }
}

/// `COALESCE` of the present error expressions (first error wins).
fn join_err(parts: &[&Option<String>]) -> Option<String> {
    let v: Vec<&str> = parts.iter().filter_map(|p| p.as_deref()).collect();
    match v.len() {
        0 => None,
        1 => Some(v[0].to_string()),
        _ => Some(format!("COALESCE({})", v.join(", "))),
    }
}

fn mk(v: String, es: &[&Option<String>], extra: Option<String>) -> Sql {
    let mut all: Vec<&Option<String>> = es.to_vec();
    let ex = extra;
    all.push(&ex);
    Sql {
        v,
        e: join_err(&all),
    }
}

/// Rank a current column with windows, including Excel's blank-as-zero lookup rule.
fn current_rank_window(
    name: &str,
    x: &str,
    asc: bool,
    precision: u32,
    input_error: &Option<String>,
) -> Sql {
    let count = format!("count({x}) OVER ()");
    let zeros = format!("count(*) FILTER (WHERE {x}=0) OVER ()");
    let op = if asc { "<" } else { ">" };
    let before_zero = format!("count(*) FILTER (WHERE {x} {op} 0) OVER ()");
    let rank = format!(
        "rank() OVER (ORDER BY {x} {} NULLS LAST)",
        if asc { "ASC" } else { "DESC" }
    );
    let (normal, zero, error) = match name {
        "RANK.EQ" => (
            rank,
            format!("{before_zero}+1"),
            format!("CASE WHEN {x} IS NULL AND {zeros}=0 THEN 7 END"),
        ),
        "RANK.AVG" => (
            format!("{rank}+(count(*) OVER (PARTITION BY {x})-1)/2.0"),
            format!("{before_zero}+({zeros}+1)/2.0"),
            format!("CASE WHEN {x} IS NULL AND {zeros}=0 THEN 7 END"),
        ),
        _ => {
            let lo = format!("max({x}) FILTER (WHERE {x}<0) OVER ()");
            let hi = format!("min({x}) FILTER (WHERE {x}>0) OVER ()");
            let zero=format!("({before_zero}+CASE WHEN {zeros}>0 THEN 0 ELSE -1+(0.0-{lo})/nullif({hi}-{lo},0) END)/nullif({count}-1,0)");
            let error=format!("CASE WHEN {count}<2 THEN 6 WHEN {x} IS NULL AND (0<min({x}) OVER () OR 0>max({x}) OVER ()) THEN 7 END");
            (format!("({rank}-1.0)/nullif({count}-1,0)"), zero, error)
        }
    };
    let value = format!("CASE WHEN {x} IS NULL THEN {zero} ELSE {normal} END");
    let value = if name == "PERCENTRANK" {
        format!("trunc(({value})*power(10,{precision}))/power(10,{precision})")
    } else {
        value
    };
    let error = join_err(&[input_error, &Some(error)]);
    let value = if let Some(e) = &error {
        format!("CASE WHEN ({e}) IS NOT NULL THEN NULL ELSE {value} END")
    } else {
        value
    };
    Sql { v: value, e: error }
}

fn unsupported<T>(msg: impl Into<String>) -> Result<T> {
    Err(FormulaError::new(ErrorCode::Value, msg, Span::default()))
}

pub struct GenOut {
    pub value: String,
    pub err: Option<String>,
    /// Set when aggregates were emitted inline (scalar grain over one table): `"T" AS t`.
    pub inline_from: Option<String>,
}

struct Info {
    tables: BTreeSet<String>,
    lookup: bool,
    nested: bool,
}

fn analyze(e: &Expr, in_agg: bool, info: &mut Info) {
    match &e.kind {
        ExprKind::Aggregate(a) => {
            if in_agg {
                info.nested = true;
            }
            info.tables.insert(a.table.clone());
            for c in e.children() {
                analyze(c, true, info);
            }
        }
        ExprKind::Call { func, .. }
            if func.starts_with("WINDOW:RANK.") || func == "WINDOW:PERCENTRANK" =>
        {
            info.lookup = true;
            for c in e.children() {
                analyze(c, in_agg, info);
            }
        }
        ExprKind::Lookup(_) => {
            info.lookup = true;
            for c in e.children() {
                analyze(c, in_agg, info);
            }
        }
        _ => {
            for c in e.children() {
                analyze(c, in_agg, info);
            }
        }
    }
}

pub fn generate(expr: &Expr) -> Result<GenOut> {
    let row = expr.ty.row.clone();
    let mut g = Gen {
        counter: 0,
        inline: false,
        host: row.clone(),
        measure_home: None,
        in_agg: false,
    };
    let mut from = None;
    if row.is_none() {
        let mut info = Info {
            tables: BTreeSet::new(),
            lookup: false,
            nested: false,
        };
        analyze(expr, false, &mut info);
        if info.tables.len() == 1 && !info.lookup && !info.nested {
            g.inline = true;
            // Constant error folding can erase every aggregate from the projection.
            // HAVING retains one aggregate group, including for an empty input.
            from = Some(format!(
                "{} AS t{}",
                info.tables.iter().next().unwrap(),
                if matches!(expr.kind, ExprKind::Aggregate(_)) {
                    ""
                } else {
                    " HAVING count(*) >= 0"
                }
            ));
        }
    }
    let s = g.gen(expr, "t")?;
    Ok(GenOut {
        value: s.v,
        err: s.e,
        inline_from: from,
    })
}

/// Lower a scalar aggregate IR expression into a grouped DuckDB SQL aggregate expression
/// anchored at `home_sql_name` (without a `SELECT ... FROM ...` wrapper and without a `t.` alias).
pub fn generate_measure(expr: &Expr, home_sql_name: &str) -> Result<String> {
    let mut g = Gen {
        counter: 0,
        inline: false,
        host: None,
        measure_home: Some(home_sql_name.to_string()),
        in_agg: false,
    };
    Ok(g.gen(expr, "")?.v)
}

struct Gen {
    counter: u32,
    inline: bool,
    host: Option<String>,
    measure_home: Option<String>,
    in_agg: bool,
}

fn need_arg(a: &Aggregate) -> Result<&Expr> {
    a.arg.as_ref().ok_or_else(|| {
        FormulaError::new(
            ErrorCode::Value,
            "aggregate without argument",
            Span::default(),
        )
    })
}

fn op_sql(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "=",
        CmpOp::Ne => "<>",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
    }
}

fn bin_to_cmp(op: BinOp) -> Option<CmpOp> {
    Some(match op {
        BinOp::Eq => CmpOp::Eq,
        BinOp::Ne => CmpOp::Ne,
        BinOp::Lt => CmpOp::Lt,
        BinOp::Le => CmpOp::Le,
        BinOp::Gt => CmpOp::Gt,
        BinOp::Ge => CmpOp::Ge,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Num,
    Text,
    Bool,
    Blank,
}

fn class_of(t: ScalarType) -> Class {
    match t {
        ScalarType::Text => Class::Text,
        ScalarType::Bool => Class::Bool,
        ScalarType::Blank => Class::Blank,
        _ => Class::Num,
    }
}

fn rank(c: Class) -> i32 {
    match c {
        Class::Num | Class::Blank => 0,
        Class::Text => 1,
        Class::Bool => 2,
    }
}

/// Excel-style rounding of an SQL numeric expression to `n` digits (half away from zero).
fn xl_round(x: &str, n: &str) -> String {
    format!(
        "CASE WHEN abs({x}) >= 1e26 OR ({n}) > 12 THEN round({x}, {n}) ELSE CAST(round(CAST({x} AS DECIMAL(38,12)), {n}) AS DOUBLE) END"
    )
}

/// Translate Excel wildcard tokens at execution time, preserving tilde escapes.
fn wildcard_regex(s: &str) -> String {
    format!("array_to_string(list_transform(regexp_extract_all({s}, '~[*?~]|.', 0, 's'), lambda c: CASE WHEN c = '*' THEN '.*' WHEN c = '?' THEN '.' WHEN starts_with(c, '~') AND length(c) = 2 THEN regexp_escape(substr(c, 2)) ELSE regexp_escape(c) END), '')")
}

fn search_pos(needle: &str, hay: &str) -> String {
    let pattern = wildcard_regex(needle);
    format!("CASE WHEN regexp_matches({hay}, {pattern}, 'is') THEN length(regexp_extract({hay}, '^(.*?)(' || {pattern} || ')', 1, 'is')) + 1 ELSE 0 END")
}

impl Gen {
    fn new_alias(&mut self) -> String {
        self.counter += 1;
        format!("a{}", self.counter)
    }

    // ------------------------------------------------------------ coercions

    fn to_num(&self, s: Sql, from: ScalarType, nullable: bool) -> Sql {
        match from {
            ScalarType::Number | ScalarType::Any | ScalarType::Time | ScalarType::Duration => {
                if nullable {
                    Sql {
                        v: format!("COALESCE({}, 0)", s.v),
                        e: s.e,
                    }
                } else {
                    s
                }
            }
            ScalarType::Blank => Sql {
                v: "0".into(),
                e: s.e,
            },
            ScalarType::Bool => Sql {
                v: format!("CASE WHEN COALESCE({}, FALSE) THEN 1 ELSE 0 END", s.v),
                e: s.e,
            },
            ScalarType::Date => Sql {
                v: format!("CAST((COALESCE({}, {EPOCH}) - {EPOCH}) AS DOUBLE)", s.v),
                e: s.e,
            },
            ScalarType::DateTime => Sql {
                v: format!("COALESCE(epoch({}) / 86400.0 + 25569, 0)", s.v),
                e: s.e,
            },
            ScalarType::Text => {
                let t = format!("NULLIF(trim({}), '')", s.v);
                let extra = format!(
                    "CASE WHEN {t} IS NOT NULL AND TRY_CAST({t} AS DOUBLE) IS NULL THEN 3 END"
                );
                mk(
                    format!("COALESCE(TRY_CAST({t} AS DOUBLE), 0)"),
                    &[&s.e],
                    Some(extra),
                )
            }
        }
    }

    fn to_txt(&self, s: Sql, from: ScalarType, nullable: bool) -> Sql {
        match from {
            ScalarType::Text => {
                if nullable {
                    Sql {
                        v: format!("COALESCE({}, '')", s.v),
                        e: s.e,
                    }
                } else {
                    s
                }
            }
            ScalarType::Blank => Sql {
                v: "''".into(),
                e: s.e,
            },
            ScalarType::Bool => Sql {
                v: format!(
                    "CASE WHEN COALESCE({}, FALSE) THEN 'TRUE' ELSE 'FALSE' END",
                    s.v
                ),
                e: s.e,
            },
            ScalarType::Date => {
                let n = self.to_num(s, from, nullable);
                Sql {
                    v: format!("CAST(CAST({} AS BIGINT) AS VARCHAR)", n.v),
                    e: n.e,
                }
            }
            ScalarType::Number | ScalarType::Any => {
                let n = self.to_num(s, from, nullable);
                let x = &n.v;
                Sql {
                    v: format!("CASE WHEN {x} = floor({x}) AND abs({x}) < 1e15 THEN CAST(CAST({x} AS BIGINT) AS VARCHAR) ELSE CAST({x} AS VARCHAR) END"),
                    e: n.e,
                }
            }
            _ => Sql {
                v: format!("COALESCE(CAST({} AS VARCHAR), '')", s.v),
                e: s.e,
            },
        }
    }

    fn to_bool(&self, s: Sql, from: ScalarType, nullable: bool) -> Sql {
        match from {
            ScalarType::Bool => {
                if nullable {
                    Sql {
                        v: format!("COALESCE({}, FALSE)", s.v),
                        e: s.e,
                    }
                } else {
                    s
                }
            }
            ScalarType::Blank => Sql {
                v: "FALSE".into(),
                e: s.e,
            },
            ScalarType::Text => {
                let t = format!("COALESCE({}, '')", s.v);
                let extra = format!("CASE WHEN lower({t}) NOT IN ('true', 'false') THEN 3 END");
                mk(format!("(lower({t}) = 'true')"), &[&s.e], Some(extra))
            }
            _ => {
                let n = self.to_num(s, from, nullable);
                Sql {
                    v: format!("({} <> 0)", n.v),
                    e: n.e,
                }
            }
        }
    }

    fn to_date(&self, s: Sql, from: ScalarType, nullable: bool) -> Sql {
        match from {
            ScalarType::Date => {
                if nullable {
                    Sql {
                        v: format!("COALESCE({}, {EPOCH})", s.v),
                        e: s.e,
                    }
                } else {
                    s
                }
            }
            ScalarType::DateTime => Sql {
                v: format!("COALESCE(CAST({} AS DATE), {EPOCH})", s.v),
                e: s.e,
            },
            ScalarType::Text => {
                let extra = format!(
                    "CASE WHEN NULLIF(trim({0}), '') IS NOT NULL AND TRY_CAST(trim({0}) AS DATE) IS NULL THEN 3 END",
                    s.v
                );
                mk(
                    format!("COALESCE(TRY_CAST(trim({}) AS DATE), {EPOCH})", s.v),
                    &[&s.e],
                    Some(extra),
                )
            }
            _ => {
                let n = self.to_num(s, from, nullable);
                Sql {
                    v: format!("({EPOCH} + CAST(floor({0}) AS INTEGER) + CASE WHEN {0} < 60 THEN 1 ELSE 0 END)", n.v),
                    e: n.e,
                }
            }
        }
    }

    fn coerce(&self, s: Sql, from: ScalarType, nullable: bool, to: ScalarType) -> Sql {
        if from == to && !nullable {
            return s;
        }
        match to {
            ScalarType::Number => self.to_num(s, from, nullable),
            ScalarType::Text => self.to_txt(s, from, nullable),
            ScalarType::Bool => self.to_bool(s, from, nullable),
            ScalarType::Date => self.to_date(s, from, nullable),
            _ => s,
        }
    }

    fn num(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        let s = self.gen(e, rng)?;
        Ok(self.to_num(s, e.ty.scalar, e.ty.nullable))
    }
    fn txt(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        let s = self.gen(e, rng)?;
        Ok(self.to_txt(s, e.ty.scalar, e.ty.nullable))
    }
    fn boolean(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        let s = self.gen(e, rng)?;
        Ok(self.to_bool(s, e.ty.scalar, e.ty.nullable))
    }
    fn date(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        let s = self.gen(e, rng)?;
        Ok(self.to_date(s, e.ty.scalar, e.ty.nullable))
    }
    fn gen_as(&mut self, e: &Expr, rng: &str, to: ScalarType) -> Result<Sql> {
        let s = self.gen(e, rng)?;
        Ok(self.coerce(s, e.ty.scalar, e.ty.nullable, to))
    }

    // ------------------------------------------------------------ main dispatch

    fn gen(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        match &e.kind {
            ExprKind::Literal(l) => Ok(Sql::new(match l {
                Literal::Number(v) => sql_num(*v),
                Literal::Text(s) => quote_str(s),
                Literal::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
                Literal::Blank => "NULL".to_string(),
            })),
            ExprKind::Col { column, ctx, .. } => {
                let alias = match ctx {
                    ColCtx::Current => "t",
                    ColCtx::Range => rng,
                };
                if alias.is_empty() {
                    Ok(Sql::new(quote_ident(column)))
                } else {
                    Ok(Sql::new(format!("{alias}.{}", quote_ident(column))))
                }
            }
            ExprKind::Error(c) => Ok(Sql {
                v: "NULL".into(),
                e: Some(c.code().to_string()),
            }),
            ExprKind::Unary { op, arg } => {
                let a = self.num(arg, rng)?;
                Ok(match op {
                    UnOp::Neg => Sql {
                        v: format!("(-{})", a.v),
                        e: a.e,
                    },
                    UnOp::Percent => Sql {
                        v: format!("({} / 100)", a.v),
                        e: a.e,
                    },
                    UnOp::Plus => a,
                })
            }
            ExprKind::Binary { op, lhs, rhs } => self.gen_binary(*op, lhs, rhs, rng),
            ExprKind::Call { func, args } => self.gen_call(func, args, rng),
            ExprKind::Cond {
                branches,
                otherwise,
                na_if_none,
            } => {
                let target = e.ty.scalar;
                let mut v = String::from("CASE");
                let mut ev = String::from("CASE");
                let mut any_err = false;
                for (c, r) in branches {
                    let cs = self.boolean(c, rng)?;
                    let rs = self.gen_as(r, rng, target)?;
                    if let Some(ce) = &cs.e {
                        ev.push_str(&format!(" WHEN {ce} IS NOT NULL THEN {ce}"));
                        any_err = true;
                    }
                    v.push_str(&format!(" WHEN {} THEN {}", cs.v, rs.v));
                    if rs.e.is_some() {
                        any_err = true;
                    }
                    ev.push_str(&format!(
                        " WHEN {} THEN {}",
                        cs.v,
                        rs.e.as_deref().unwrap_or("NULL")
                    ));
                }
                if let Some(o) = otherwise {
                    let os = self.gen_as(o, rng, target)?;
                    v.push_str(&format!(" ELSE {} END", os.v));
                    if let Some(oe) = os.e {
                        ev.push_str(&format!(" ELSE {oe}"));
                        any_err = true;
                    }
                } else {
                    v.push_str(" END");
                    if *na_if_none {
                        ev.push_str(" ELSE 7");
                        any_err = true;
                    }
                }
                ev.push_str(" END");
                Ok(Sql {
                    v,
                    e: if any_err { Some(ev) } else { None },
                })
            }
            ExprKind::Catch {
                expr,
                fallback,
                na_only,
            } => {
                let target = e.ty.scalar;
                let inner = self.gen_as(expr, rng, target)?;
                let fb = self.gen_as(fallback, rng, target)?;
                let Some(ie) = inner.e.clone() else {
                    return Ok(inner);
                };
                let cond = if *na_only {
                    format!("{ie} = 7")
                } else {
                    format!("{ie} IS NOT NULL")
                };
                let v = format!("CASE WHEN {cond} THEN {} ELSE {} END", fb.v, inner.v);
                let e = if *na_only {
                    Some(format!(
                        "CASE WHEN {ie} = 7 THEN {} ELSE {ie} END",
                        fb.e.as_deref().unwrap_or("NULL")
                    ))
                } else {
                    fb.e.map(|f| format!("CASE WHEN {ie} IS NOT NULL THEN {f} END"))
                };
                Ok(Sql { v, e })
            }
            ExprKind::Aggregate(a) => self.gen_aggregate(a, &e.ty),
            ExprKind::Lookup(l) => self.gen_lookup(l, &e.ty),
            ExprKind::Related {
                column,
                path,
                current,
            } => {
                let root = if *current {
                    "t".to_string()
                } else if rng.is_empty() {
                    self.measure_home.clone().unwrap_or_else(|| "t".to_string())
                } else {
                    rng.to_string()
                };
                let (from, condition, last) = self.relationship_from(path, &root, true)?;
                Ok(Sql::new(format!(
                    "(SELECT {last}.{} FROM {from} WHERE {condition})",
                    quote_ident(column)
                )))
            }
            ExprKind::RelatedAggregate { value, path } => {
                let (from, condition, last) = self.relationship_from(path, "t", false)?;
                let aggregate = if let Some(value) = value {
                    format!("COALESCE(sum({}),0)", self.gen(value, &last)?.v)
                } else {
                    "count(*)".into()
                };
                Ok(Sql::new(format!(
                    "(SELECT {aggregate} FROM {from} WHERE {condition})"
                )))
            }
            ExprKind::Sql(s) => Ok(Sql::new(format!("({s})"))),
        }
    }

    fn lower_of(&mut self, e: &Expr, rng: &str) -> Result<Sql> {
        // case-insensitive text operand (literals are lowered at compile time)
        if let ExprKind::Literal(Literal::Text(s)) = &e.kind {
            return Ok(Sql::new(quote_str(&s.to_lowercase())));
        }
        let t = self.txt(e, rng)?;
        Ok(Sql {
            v: format!("lower({})", t.v),
            e: t.e,
        })
    }

    fn gen_binary(&mut self, op: BinOp, l: &Expr, r: &Expr, rng: &str) -> Result<Sql> {
        let (lt, rt) = (l.ty.scalar, r.ty.scalar);
        match op {
            BinOp::Add | BinOp::Sub => {
                let sym = if op == BinOp::Add { "+" } else { "-" };
                if lt == ScalarType::Date && rt == ScalarType::Date && op == BinOp::Sub {
                    let a = self.date(l, rng)?;
                    let b = self.date(r, rng)?;
                    return Ok(mk(format!("({} - {})", a.v, b.v), &[&a.e, &b.e], None));
                }
                if lt == ScalarType::Date {
                    let a = self.date(l, rng)?;
                    let b = self.num(r, rng)?;
                    return Ok(mk(
                        format!("({} {sym} CAST(floor({}) AS INTEGER))", a.v, b.v),
                        &[&a.e, &b.e],
                        None,
                    ));
                }
                if rt == ScalarType::Date && op == BinOp::Add {
                    let a = self.num(l, rng)?;
                    let b = self.date(r, rng)?;
                    return Ok(mk(
                        format!("({} + CAST(floor({}) AS INTEGER))", b.v, a.v),
                        &[&a.e, &b.e],
                        None,
                    ));
                }
                let a = self.num(l, rng)?;
                let b = self.num(r, rng)?;
                Ok(mk(format!("({} {sym} {})", a.v, b.v), &[&a.e, &b.e], None))
            }
            BinOp::Mul => {
                let a = self.num(l, rng)?;
                let b = self.num(r, rng)?;
                Ok(mk(format!("({} * {})", a.v, b.v), &[&a.e, &b.e], None))
            }
            BinOp::Div => {
                let a = self.num(l, rng)?;
                let b = self.num(r, rng)?;
                if let ExprKind::Literal(Literal::Number(d)) = &r.kind {
                    if *d != 0.0 {
                        return Ok(mk(format!("({} / {})", a.v, b.v), &[&a.e, &b.e], None));
                    }
                    return Ok(mk("NULL".into(), &[&a.e, &b.e], Some("2".into())));
                }
                Ok(mk(
                    format!("({} / NULLIF({}, 0))", a.v, b.v),
                    &[&a.e, &b.e],
                    Some(format!("CASE WHEN {} = 0 THEN 2 END", b.v)),
                ))
            }
            BinOp::Pow => {
                let a = self.num(l, rng)?;
                let b = self.num(r, rng)?;
                Ok(self.pow(a, b))
            }
            BinOp::Concat => {
                let a = self.txt(l, rng)?;
                let b = self.txt(r, rng)?;
                Ok(mk(format!("({} || {})", a.v, b.v), &[&a.e, &b.e], None))
            }
            _ => {
                let cop = bin_to_cmp(op).unwrap();
                self.gen_cmp(cop, l, r, rng)
            }
        }
    }

    fn pow(&self, a: Sql, b: Sql) -> Sql {
        let (x, y) = (&a.v, &b.v);
        let bad = format!("({x} = 0 AND {y} <= 0) OR ({x} < 0 AND {y} <> floor({y}))");
        let extra = format!(
            "CASE WHEN {x} = 0 AND {y} = 0 THEN 6 WHEN {x} = 0 AND {y} < 0 THEN 2 WHEN {x} < 0 AND {y} <> floor({y}) THEN 6 END"
        );
        mk(
            format!("CASE WHEN {bad} THEN NULL ELSE pow({x}, {y}) END"),
            &[&a.e, &b.e],
            Some(extra),
        )
    }

    fn gen_cmp(&mut self, op: CmpOp, l: &Expr, r: &Expr, rng: &str) -> Result<Sql> {
        let (mut cl, mut cr) = (class_of(l.ty.scalar), class_of(r.ty.scalar));
        if cl == Class::Blank {
            cl = if cr == Class::Blank { Class::Num } else { cr };
        }
        if cr == Class::Blank {
            cr = cl;
        }
        let sym = op_sql(op);
        if cl != cr {
            // Excel ordering across types: numbers < text < booleans
            let (a, b) = (self.gen(l, rng)?, self.gen(r, rng)?);
            let (rl, rr) = (rank(cl), rank(cr));
            let res = match op {
                CmpOp::Eq => false,
                CmpOp::Ne => true,
                CmpOp::Lt | CmpOp::Le => rl < rr,
                CmpOp::Gt | CmpOp::Ge => rl > rr,
            };
            return Ok(mk(
                if res { "TRUE" } else { "FALSE" }.into(),
                &[&a.e, &b.e],
                None,
            ));
        }
        match cl {
            Class::Text => {
                let a = self.lower_of(l, rng)?;
                let b = self.lower_of(r, rng)?;
                Ok(mk(format!("({} {sym} {})", a.v, b.v), &[&a.e, &b.e], None))
            }
            Class::Bool => {
                let a = self.boolean(l, rng)?;
                let b = self.boolean(r, rng)?;
                Ok(mk(format!("({} {sym} {})", a.v, b.v), &[&a.e, &b.e], None))
            }
            _ => {
                if l.ty.scalar == ScalarType::Date && r.ty.scalar == ScalarType::Date {
                    let a = self.date(l, rng)?;
                    let b = self.date(r, rng)?;
                    return Ok(mk(format!("({} {sym} {})", a.v, b.v), &[&a.e, &b.e], None));
                }
                let a = self.num(l, rng)?;
                let b = self.num(r, rng)?;
                Ok(mk(format!("({} {sym} {})", a.v, b.v), &[&a.e, &b.e], None))
            }
        }
    }

    // ------------------------------------------------------------ scalar functions

    fn gen_call(&mut self, func: &str, args: &[Expr], rng: &str) -> Result<Sql> {
        if let Some(name) = func.strip_prefix("WINDOW:") {
            let ri = if matches!(name, "RANK.EQ" | "RANK.AVG") {
                1
            } else {
                0
            };
            let ExprKind::Col { table, column, .. } = &args[ri].kind else {
                return unsupported("window requires a direct column reference");
            };
            let x = format!("{rng}.{}", quote_ident(column));
            let col = |e: &Expr| -> Result<String> {
                match &e.kind {
                    ExprKind::Col { column, .. } => Ok(format!("{rng}.{}", quote_ident(column))),
                    _ => unsupported("window ordering/grouping requires a column"),
                }
            };
            if name == "YOY" {
                let date = col(&args[1])?;
                let ExprKind::Col {
                    column: date_col, ..
                } = &args[1].kind
                else {
                    return unsupported("YOY requires a date column");
                };
                let prior = format!(
                    "(SELECT sum(w.{}) FROM {table} AS w WHERE w.{} = {date} - INTERVAL '1 year')",
                    quote_ident(column),
                    quote_ident(date_col)
                );
                return Ok(Sql::new(format!("({x} / nullif({prior},0)) - 1")));
            }
            if matches!(name, "RANK.EQ" | "RANK.AVG" | "PERCENTRANK") {
                let input = self.num(&args[1 - ri], rng)?;
                let value = input.v;
                let y = format!("w.{}", quote_ident(column));
                let asc = name == "PERCENTRANK"
                    || args.get(2).is_some_and(
                        |e| matches!(e.kind,ExprKind::Literal(Literal::Number(n)) if n!=0.),
                    );
                if matches!(&args[1-ri].kind,ExprKind::Col{table:value_table,column:value_column,ctx:ColCtx::Current} if value_table==table && value_column==column)
                {
                    let precision = if name == "PERCENTRANK" {
                        args.get(2)
                            .and_then(|e| match e.kind {
                                ExprKind::Literal(Literal::Number(n)) => Some(n as u32),
                                _ => None,
                            })
                            .unwrap_or(3)
                    } else {
                        0
                    };
                    return Ok(current_rank_window(name, &x, asc, precision, &input.e));
                }
                let op = if asc { "<" } else { ">" };
                let rank = format!("count(*) FILTER (WHERE {y} {op} {value})");
                let ties = format!("count(*) FILTER (WHERE {y} = {value})");
                let expr = match name {
                    "RANK.AVG" => format!("{rank} + ({ties} + 1) / 2.0"),
                    "PERCENTRANK" => format!("CASE WHEN {value} < min({y}) OR {value} > max({y}) THEN NULL ELSE (count(*) FILTER (WHERE {y} < {value}) - CASE WHEN {ties} = 0 THEN 1 ELSE 0 END + CASE WHEN {ties} = 0 THEN ({value} - max({y}) FILTER (WHERE {y} < {value})) / nullif(min({y}) FILTER (WHERE {y} > {value}) - max({y}) FILTER (WHERE {y} < {value}), 0) ELSE 0 END) / nullif(count({y}) - 1, 0) END"),
                    _ => format!("{rank} + 1"),
                };
                let expr = if name == "PERCENTRANK" {
                    let precision = args
                        .get(2)
                        .and_then(|e| match e.kind {
                            ExprKind::Literal(Literal::Number(n)) => Some(n as u32),
                            _ => None,
                        })
                        .unwrap_or(3);
                    format!("trunc(({expr}) * power(10,{precision})) / power(10,{precision})")
                } else {
                    expr
                };
                let error = if name == "PERCENTRANK" {
                    format!("CASE WHEN count({y}) < 2 THEN 6 WHEN {value} < min({y}) OR {value} > max({y}) THEN 7 END")
                } else {
                    format!("CASE WHEN {ties}=0 THEN 7 END")
                };
                let error = format!("(SELECT {error} FROM {table} AS w)");
                let error = join_err(&[&input.e, &Some(error)]);
                let value = format!("(SELECT {expr} FROM {table} AS w)");
                let value = if let Some(e) = &error {
                    format!("CASE WHEN {e} IS NOT NULL THEN NULL ELSE {value} END")
                } else {
                    value
                };
                return Ok(Sql { v: value, e: error });
            }
            let offset = matches!(name, "MOVINGAVG" | "LAG" | "LEAD");
            let oi = if offset { 2 } else { 1 };
            let order = match args.get(oi) {
                Some(e) => format!("ORDER BY {}", col(e)?),
                None => String::new(),
            };
            let n = args
                .get(1)
                .and_then(|e| match e.kind {
                    ExprKind::Literal(Literal::Number(n)) => Some(n as i64),
                    _ => None,
                })
                .unwrap_or(1);
            let sql = match name {
                "RUNNINGSUM" | "CUMSUM" => format!(
                    "sum({x}) OVER ({order} ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW)"
                ),
                "MOVINGAVG" => format!(
                    "avg({x}) OVER ({order} ROWS BETWEEN {} PRECEDING AND CURRENT ROW)",
                    n - 1
                ),
                "LAG" | "LEAD" => format!("{name}({x}, {n}) OVER ({order})"),
                "PCTOFTOTAL" => {
                    let partition = match args.get(1) {
                        Some(e) => format!("PARTITION BY {}", col(e)?),
                        None => String::new(),
                    };
                    format!("{x} / nullif(sum({x}) OVER ({partition}), 0)")
                }
                _ => return unsupported("unknown window helper"),
            };
            return Ok(Sql::new(sql));
        }
        macro_rules! n {
            ($i:expr) => {
                self.num(&args[$i], rng)?
            };
        }
        macro_rules! t {
            ($i:expr) => {
                self.txt(&args[$i], rng)?
            };
        }
        let lit_int = |e: &Expr| -> Option<i64> {
            match &e.kind {
                ExprKind::Literal(Literal::Number(v))
                    if v.fract() == 0.0 && *v >= i64::MIN as f64 && *v < i64::MAX as f64 =>
                {
                    Some(*v as i64)
                }
                _ => None,
            }
        };
        let to_int = |s: &str| format!("CAST(floor({s}) AS INTEGER)");
        if let Some(name) = func.strip_prefix("UDF:") {
            let mut vals = Vec::new();
            let mut errs = Vec::new();
            for a in args {
                let x = self.num(a, rng)?;
                vals.push(x.v);
                errs.push(x.e);
            }
            let refs: Vec<&Option<String>> = errs.iter().collect();
            return Ok(mk(
                format!("{}({})", quote_ident(name), vals.join(", ")),
                &refs,
                None,
            ));
        }
        match func {
            "ABS" => {
                let a = n!(0);
                Ok(Sql {
                    v: format!("abs({})", a.v),
                    e: a.e,
                })
            }
            "INT" => {
                let a = n!(0);
                Ok(Sql {
                    v: format!("floor({})", a.v),
                    e: a.e,
                })
            }
            "SIGN" => {
                let a = n!(0);
                Ok(Sql {
                    v: format!("CAST(sign({}) AS INTEGER)", a.v),
                    e: a.e,
                })
            }
            "EXP" => {
                let a = n!(0);
                Ok(Sql {
                    v: format!("exp({})", a.v),
                    e: a.e,
                })
            }
            "SQRT" => {
                let a = n!(0);
                let x = a.v.clone();
                Ok(mk(
                    format!("CASE WHEN {x} < 0 THEN NULL ELSE sqrt({x}) END"),
                    &[&a.e],
                    Some(format!("CASE WHEN {x} < 0 THEN 6 END")),
                ))
            }
            "LN" | "LOG10" => {
                let a = n!(0);
                let x = a.v.clone();
                let f = if func == "LN" { "ln" } else { "log10" };
                Ok(mk(
                    format!("CASE WHEN {x} <= 0 THEN NULL ELSE {f}({x}) END"),
                    &[&a.e],
                    Some(format!("CASE WHEN {x} <= 0 THEN 6 END")),
                ))
            }
            "ROUND" => {
                let (x, d) = (n!(0), n!(1));
                let digits = match lit_int(&args[1]) {
                    Some(k) => k.to_string(),
                    None => format!("CAST(trunc({}) AS INTEGER)", d.v),
                };
                Ok(mk(xl_round(&x.v, &digits), &[&x.e, &d.e], None))
            }
            "ROUNDUP" | "ROUNDDOWN" => {
                let (x, d) = (n!(0), n!(1));
                let f = if func == "ROUNDUP" { "ceil" } else { "floor" };
                let xv = &x.v;
                // Preserve meaningful digits while snapping floating-point noise
                // within one relative epsilon of an integer boundary.
                let snap = |z: String| {
                    format!("CASE WHEN abs(({z}) - round(({z}), 0)) <= abs({z}) * {} THEN round(({z}), 0) ELSE ({z}) END", f64::EPSILON)
                };
                let pos = |k: &str| {
                    let scaled = snap(format!("abs({xv}) * pow(10, {k})"));
                    format!("sign({xv}) * {f}({scaled}) / pow(10, {k})")
                };
                let neg = |k: &str| {
                    let scaled = snap(format!("abs({xv}) / pow(10, {k})"));
                    format!("sign({xv}) * {f}({scaled}) * pow(10, {k})")
                };
                let v = match lit_int(&args[1]) {
                    Some(k) if k >= 0 => format!("({})", pos(&k.to_string())),
                    Some(k) => format!(
                        "({})",
                        neg(&k.checked_neg().unwrap_or(i64::MAX).to_string())
                    ),
                    None => {
                        let k = format!("trunc({})", d.v);
                        format!(
                            "(CASE WHEN {k} >= 0 THEN {} ELSE {} END)",
                            pos(&k),
                            neg(&format!("(-{k})"))
                        )
                    }
                };
                Ok(mk(
                    format!("CASE WHEN abs({}) > 308 THEN NULL ELSE {v} END", d.v),
                    &[&x.e, &d.e],
                    Some(format!("CASE WHEN abs({}) > 308 THEN 6 END", d.v)),
                ))
            }
            "MOD" => {
                let (a, b) = (n!(0), n!(1));
                Ok(mk(
                    format!("({} - {} * floor({} / NULLIF({}, 0)))", a.v, b.v, a.v, b.v),
                    &[&a.e, &b.e],
                    Some(format!("CASE WHEN {} = 0 THEN 2 END", b.v)),
                ))
            }
            "POWER" => {
                let (a, b) = (n!(0), n!(1));
                Ok(self.pow(a, b))
            }
            "CEILING" | "FLOOR" => {
                let x = n!(0);
                let (s, se) = if args.len() > 1 {
                    let s = n!(1);
                    (s.v, s.e)
                } else {
                    ("1".to_string(), None)
                };
                let xv = &x.v;
                if func == "CEILING" {
                    let v = format!(
                        "CASE WHEN {s} = 0 THEN 0 ELSE ceil(round({xv} / {s}, 9)) * {s} END"
                    );
                    Ok(mk(
                        v,
                        &[&x.e, &se],
                        Some(format!("CASE WHEN {xv} > 0 AND {s} < 0 THEN 6 END")),
                    ))
                } else {
                    let v = format!(
                        "CASE WHEN {s} = 0 THEN NULL ELSE floor(round({xv} / {s}, 9)) * {s} END"
                    );
                    Ok(mk(
                        v,
                        &[&x.e, &se],
                        Some(format!(
                            "CASE WHEN {s} = 0 THEN 2 WHEN {xv} > 0 AND {s} < 0 THEN 6 END"
                        )),
                    ))
                }
            }
            "LEN" => {
                let a = t!(0);
                Ok(Sql {
                    v: format!("length({})", a.v),
                    e: a.e,
                })
            }
            "UPPER" | "LOWER" => {
                let a = t!(0);
                Ok(Sql {
                    v: format!("{}({})", func.to_lowercase(), a.v),
                    e: a.e,
                })
            }
            "TRIM" => {
                let a = t!(0);
                Ok(Sql {
                    v: format!("regexp_replace(trim({}), ' +', ' ', 'g')", a.v),
                    e: a.e,
                })
            }
            "LEFT" | "RIGHT" => {
                let a = t!(0);
                let f = func.to_lowercase();
                if args.len() < 2 {
                    return Ok(Sql {
                        v: format!("{f}({}, 1)", a.v),
                        e: a.e,
                    });
                }
                let k = n!(1);
                let extra = match lit_int(&args[1]) {
                    Some(v) if v >= 0 => None,
                    _ => Some(format!("CASE WHEN {} < 0 THEN 3 END", k.v)),
                };
                Ok(mk(
                    format!("{f}({}, greatest({}, 0))", a.v, to_int(&k.v)),
                    &[&a.e, &k.e],
                    extra,
                ))
            }
            "MID" => {
                let (a, s, k) = (t!(0), n!(1), n!(2));
                Ok(mk(
                    format!(
                        "substr({}, greatest({}, 1), greatest({}, 0))",
                        a.v,
                        to_int(&s.v),
                        to_int(&k.v)
                    ),
                    &[&a.e, &s.e, &k.e],
                    Some(format!("CASE WHEN {} < 1 OR {} < 0 THEN 3 END", s.v, k.v)),
                ))
            }
            "SUBSTITUTE" => {
                let (a, o, nw) = (t!(0), t!(1), t!(2));
                Ok(mk(
                    format!("replace({}, {}, {})", a.v, o.v, nw.v),
                    &[&a.e, &o.e, &nw.e],
                    None,
                ))
            }
            "FIND" | "SEARCH" => {
                let (needle, hay) = (t!(0), t!(1));
                let (nv, hv) = if func == "SEARCH" {
                    (format!("lower({})", needle.v), format!("lower({})", hay.v))
                } else {
                    (needle.v.clone(), hay.v.clone())
                };
                if args.len() == 3 {
                    let s = n!(2);
                    let sv = to_int(&s.v);
                    let p = if func == "SEARCH" {
                        search_pos(&nv, &format!("substr({hv}, {sv})"))
                    } else {
                        format!("instr(substr({hv}, {sv}), {nv})")
                    };
                    let bad = format!("{sv} < 1 OR {sv} > length({hv}) OR {p} = 0");
                    Ok(mk(
                        format!("CASE WHEN {bad} THEN NULL ELSE {p} + {sv} - 1 END"),
                        &[&needle.e, &hay.e, &s.e],
                        Some(format!("CASE WHEN {bad} THEN 3 END")),
                    ))
                } else {
                    let p = if func == "SEARCH" {
                        search_pos(&nv, &hv)
                    } else {
                        format!("instr({hv}, {nv})")
                    };
                    Ok(mk(
                        format!("NULLIF({p}, 0)"),
                        &[&needle.e, &hay.e],
                        Some(format!("CASE WHEN {p} = 0 THEN 3 END")),
                    ))
                }
            }
            "TEXT" => {
                let ExprKind::Literal(Literal::Text(fm)) = &args[1].kind else {
                    return unsupported("TEXT needs a constant format string");
                };
                let Some(parsed) = textfmt::parse(fm) else {
                    return unsupported(format!("TEXT format \"{fm}\" is not supported yet"));
                };
                match parsed {
                    TextFmt::Date { strftime } => {
                        let s = self.gen(&args[0], rng)?;
                        let ts = match args[0].ty.scalar {
                            ScalarType::Number => {
                                let n = self.num(&args[0], rng)?;
                                format!("CAST({EPOCH} AS TIMESTAMP) + ({} + CASE WHEN {} < 60 THEN 1 ELSE 0 END) * INTERVAL 1 DAY", n.v, n.v)
                            }
                            ScalarType::DateTime => {
                                format!("COALESCE({}, TIMESTAMP '1899-12-30 00:00:00')", s.v)
                            }
                            _ => {
                                let d =
                                    self.to_date(s.clone(), args[0].ty.scalar, args[0].ty.nullable);
                                format!("CAST({} AS TIMESTAMP)", d.v)
                            }
                        };
                        let e = if args[0].ty.scalar == ScalarType::Text
                            || args[0].ty.scalar == ScalarType::Number
                        {
                            // conversion errors flow through to_date
                            self.to_date(s.clone(), args[0].ty.scalar, args[0].ty.nullable)
                                .e
                        } else {
                            s.e
                        };
                        Ok(Sql {
                            v: format!("strftime({ts}, {})", quote_str(&strftime)),
                            e,
                        })
                    }
                    TextFmt::Num {
                        decimals,
                        thousands,
                        percent,
                        min_int_digits,
                        prefix,
                        suffix,
                    } => {
                        let x = n!(0);
                        let scaled = if percent {
                            format!("({} * 100)", x.v)
                        } else {
                            x.v.clone()
                        };
                        let r = format!("({} + 0.0)", xl_round(&scaled, &decimals.to_string()));
                        let body = if thousands {
                            format!("format('{{:,.{decimals}f}}', {r})")
                        } else if min_int_digits > 1 {
                            let width =
                                min_int_digits + if decimals > 0 { decimals + 1 } else { 0 };
                            format!("lpad(printf('%.{decimals}f', {r}), {width}, '0')")
                        } else {
                            format!("printf('%.{decimals}f', {r})")
                        };
                        let mut parts = Vec::new();
                        if !prefix.is_empty() {
                            parts.push(quote_str(&prefix));
                        }
                        parts.push(body);
                        if !suffix.is_empty() {
                            parts.push(quote_str(&suffix));
                        }
                        let v = if parts.len() == 1 {
                            parts.pop().unwrap()
                        } else {
                            format!("concat({})", parts.join(", "))
                        };
                        Ok(Sql { v, e: x.e })
                    }
                }
            }
            "VALUE" => {
                if args[0].ty.scalar == ScalarType::Text {
                    let a = t!(0);
                    let c = format!("TRY_CAST(trim({}) AS DOUBLE)", a.v);
                    Ok(mk(
                        c.clone(),
                        &[&a.e],
                        Some(format!("CASE WHEN {c} IS NULL THEN 3 END")),
                    ))
                } else {
                    let a = n!(0);
                    Ok(a)
                }
            }
            "DATE" => {
                let (y, m, d) = (n!(0), n!(1), n!(2));
                let year = format!("CASE WHEN trunc({0}) BETWEEN 0 AND 1899 THEN CAST(trunc({0}) AS INTEGER) + 1900 ELSE CAST(trunc({0}) AS INTEGER) END", y.v);
                Ok(mk(
                    format!(
                        "CAST(make_date({}, 1, 1) + to_months({} - 1) + to_days({} - 1) AS DATE)",
                        year,
                        to_int(&m.v),
                        to_int(&d.v)
                    ),
                    &[&y.e, &m.e, &d.e],
                    None,
                ))
            }
            "YEAR" | "MONTH" | "DAY" => {
                let d = self.date(&args[0], rng)?;
                Ok(Sql {
                    v: if args[0].ty.scalar == ScalarType::Number {
                        let n = self.num(&args[0], rng)?;
                        let leap = match func {
                            "YEAR" => 1900,
                            "MONTH" => 2,
                            _ => 29,
                        };
                        format!(
                            "CASE WHEN floor({}) = 60 THEN {leap} ELSE {}({}) END",
                            n.v,
                            func.to_lowercase(),
                            d.v
                        )
                    } else {
                        format!("{}({})", func.to_lowercase(), d.v)
                    },
                    e: d.e,
                })
            }
            "TODAY" => Ok(Sql::new("current_date")),
            "EOMONTH" | "EDATE" => {
                let (d, m) = (self.date(&args[0], rng)?, n!(1));
                let shifted = format!("CAST({} + to_months({}) AS DATE)", d.v, to_int(&m.v));
                let v = if func == "EOMONTH" {
                    format!("last_day({shifted})")
                } else {
                    shifted
                };
                Ok(mk(v, &[&d.e, &m.e], None))
            }
            "DATEDIF" => {
                let (s, e) = (self.date(&args[0], rng)?, self.date(&args[1], rng)?);
                let ExprKind::Literal(Literal::Text(u)) = &args[2].kind else {
                    return unsupported("DATEDIF unit must be a constant");
                };
                let (sv, ev) = (&s.v, &e.v);
                let v = match u.to_ascii_uppercase().as_str() {
                    "D" => format!("({ev} - {sv})"),
                    "M" => format!("date_sub('month', {sv}, {ev})"),
                    "Y" => format!("date_sub('year', {sv}, {ev})"),
                    "YM" => format!("(date_sub('month', {sv}, {ev}) % 12)"),
                    "YD" => format!(
                        "({ev} - CAST({sv} + to_years(CAST(date_sub('year', {sv}, {ev}) AS INTEGER)) AS DATE))"
                    ),
                    "MD" => format!(
                        "({ev} - CAST({sv} + to_months(CAST(date_sub('month', {sv}, {ev}) AS INTEGER)) AS DATE))"
                    ),
                    other => return unsupported(format!("DATEDIF unit {other}")),
                };
                Ok(mk(
                    v,
                    &[&s.e, &e.e],
                    Some(format!("CASE WHEN {sv} > {ev} THEN 6 END")),
                ))
            }
            "WEEKDAY" => {
                let d = self.date(&args[0], rng)?;
                let kind = args.get(1).and_then(lit_int).unwrap_or(1);
                let v = match kind {
                    2 => format!("isodow({})", d.v),
                    3 => format!("(isodow({}) - 1)", d.v),
                    _ => format!("(dayofweek({}) + 1)", d.v),
                };
                Ok(Sql { v, e: d.e })
            }
            "ISBLANK" => {
                let s = self.gen(&args[0], rng)?;
                if args[0].ty.nullable && s.e.is_none() {
                    Ok(Sql::new(format!("({} IS NULL)", s.v)))
                } else {
                    Ok(Sql::new("FALSE"))
                }
            }
            "ISNUMBER" | "ISTEXT" => {
                let s = self.gen(&args[0], rng)?;
                let t = args[0].ty.scalar;
                let matches_type = if func == "ISNUMBER" {
                    matches!(
                        t,
                        ScalarType::Number
                            | ScalarType::Date
                            | ScalarType::DateTime
                            | ScalarType::Any
                    )
                } else {
                    t == ScalarType::Text
                };
                let base = if !matches_type {
                    "FALSE".to_string()
                } else if args[0].ty.nullable {
                    format!("({} IS NOT NULL)", s.v)
                } else {
                    "TRUE".to_string()
                };
                Ok(Sql::new(match &s.e {
                    Some(e) => format!("CASE WHEN {e} IS NOT NULL THEN FALSE ELSE {base} END"),
                    None => base,
                }))
            }
            "ISERROR" | "ISNA" => {
                let s = self.gen(&args[0], rng)?;
                Ok(Sql::new(match (&s.e, func) {
                    (None, _) => "FALSE".to_string(),
                    (Some(e), "ISERROR") => format!("({e} IS NOT NULL)"),
                    (Some(e), _) => format!("COALESCE({e} = 7, FALSE)"),
                }))
            }
            "NA" => Ok(Sql {
                v: "NULL".into(),
                e: Some("7".into()),
            }),
            "NOT" => {
                let b = self.boolean(&args[0], rng)?;
                Ok(Sql {
                    v: format!("(NOT {})", b.v),
                    e: b.e,
                })
            }
            "AND" | "OR" => {
                let mut vs = Vec::new();
                let mut es = Vec::new();
                for a in args {
                    let b = self.boolean(a, rng)?;
                    vs.push(b.v);
                    es.push(b.e);
                }
                let refs: Vec<&Option<String>> = es.iter().collect();
                Ok(Sql {
                    v: format!(
                        "({})",
                        vs.join(if func == "AND" { " AND " } else { " OR " })
                    ),
                    e: join_err(&refs),
                })
            }
            "XOR" => {
                let mut vs = Vec::new();
                let mut es = Vec::new();
                for a in args {
                    let b = self.boolean(a, rng)?;
                    vs.push(format!("CASE WHEN {} THEN 1 ELSE 0 END", b.v));
                    es.push(b.e);
                }
                let refs: Vec<&Option<String>> = es.iter().collect();
                Ok(Sql {
                    v: format!("(({}) % 2 = 1)", vs.join(" + ")),
                    e: join_err(&refs),
                })
            }
            "LEAST" | "GREATEST" => {
                let mut vs = Vec::new();
                let mut es = Vec::new();
                for a in args {
                    let b = self.num(a, rng)?;
                    vs.push(b.v);
                    es.push(b.e);
                }
                let refs: Vec<&Option<String>> = es.iter().collect();
                Ok(Sql {
                    v: format!("{}({})", func.to_lowercase(), vs.join(", ")),
                    e: join_err(&refs),
                })
            }
            "CONCAT" => {
                let mut vs = Vec::new();
                let mut es = Vec::new();
                for a in args {
                    let b = self.txt(a, rng)?;
                    vs.push(b.v);
                    es.push(b.e);
                }
                let refs: Vec<&Option<String>> = es.iter().collect();
                Ok(Sql {
                    v: format!("concat({})", vs.join(", ")),
                    e: join_err(&refs),
                })
            }
            "TEXTJOIN" => {
                let delim = t!(0);
                let ignore = matches!(&args[1].kind, ExprKind::Literal(Literal::Bool(true)))
                    || matches!(&args[1].kind, ExprKind::Literal(Literal::Number(v)) if *v != 0.0);
                let mut vs = Vec::new();
                let mut es = vec![delim.e.clone()];
                for a in &args[2..] {
                    let b = self.txt(a, rng)?;
                    vs.push(if ignore {
                        format!("NULLIF({}, '')", b.v)
                    } else {
                        b.v
                    });
                    es.push(b.e);
                }
                let refs: Vec<&Option<String>> = es.iter().collect();
                Ok(Sql {
                    v: format!("concat_ws({}, {})", delim.v, vs.join(", ")),
                    e: join_err(&refs),
                })
            }
            other => unsupported(format!("function {other} has no SQL lowering")),
        }
    }

    // ------------------------------------------------------------ predicates (criteria)

    fn subject_sql(&mut self, p: &Predicate, alias: &str) -> Result<String> {
        Ok(self.gen(&p.subject, alias)?.v)
    }

    fn num_of_subject(&self, s: &str, st: ScalarType) -> Option<String> {
        match st {
            ScalarType::Number
            | ScalarType::Any
            | ScalarType::Time
            | ScalarType::Duration
            | ScalarType::Blank => Some(s.to_string()),
            ScalarType::Date => Some(format!("({s} - {EPOCH})")),
            ScalarType::DateTime => Some(format!("(epoch({s}) / 86400.0 + 25569)")),
            ScalarType::Text => Some(format!("TRY_CAST({s} AS DOUBLE)")),
            ScalarType::Bool => None,
        }
    }

    /// `operand` is an SQL expression already normalised by class.
    fn cmp_pred(&self, st: ScalarType, op: CmpOp, class: Class, operand: &str, s: &str) -> String {
        let sym = op_sql(op);
        let konst = |eq_like: bool| -> String {
            // constant result when types are incompatible
            match op {
                CmpOp::Ne => "TRUE".to_string(),
                CmpOp::Eq => "FALSE".to_string(),
                _ => {
                    let _ = eq_like;
                    "FALSE".to_string()
                }
            }
        };
        match class {
            Class::Num | Class::Blank => match self.num_of_subject(s, st) {
                Some(sv) => match op {
                    CmpOp::Ne => format!("({sv} IS DISTINCT FROM {operand})"),
                    _ => format!("({sv} {sym} {operand})"),
                },
                None => konst(false),
            },
            Class::Text => {
                if st == ScalarType::Text {
                    match op {
                        CmpOp::Ne => format!("(lower({s}) IS DISTINCT FROM {operand})"),
                        _ => format!("(lower({s}) {sym} {operand})"),
                    }
                } else {
                    konst(false)
                }
            }
            Class::Bool => {
                if st == ScalarType::Bool {
                    match op {
                        CmpOp::Ne => format!("({s} IS DISTINCT FROM {operand})"),
                        _ => format!("({s} {sym} {operand})"),
                    }
                } else {
                    konst(false)
                }
            }
        }
    }

    fn gen_predicate(&mut self, p: &Predicate, alias: &str) -> Result<String> {
        let s = self.subject_sql(p, alias)?;
        let st = p.subject.ty.scalar;
        Ok(match &p.crit {
            Criteria::All(parts) | Criteria::Any(parts) => {
                let join = if matches!(p.crit, Criteria::All(_)) {
                    " AND "
                } else {
                    " OR "
                };
                let terms = parts
                    .iter()
                    .map(|crit| {
                        self.gen_predicate(
                            &Predicate {
                                subject: p.subject.clone(),
                                crit: crit.clone(),
                            },
                            alias,
                        )
                    })
                    .collect::<Result<Vec<_>>>()?;
                format!("({})", terms.join(join))
            }
            Criteria::Year(year) => {
                if matches!(st, ScalarType::Date | ScalarType::DateTime) {
                    format!("year({s}) = {year}")
                } else {
                    self.cmp_pred(st, CmpOp::Eq, Class::Num, &year.to_string(), &s)
                }
            }
            Criteria::Relative(relative) => {
                if !matches!(st, ScalarType::Date | ScalarType::DateTime) {
                    return unsupported("relative date criteria require a date column");
                }
                let start = if let Some(n) = relative
                    .strip_prefix("last ")
                    .and_then(|v| v.strip_suffix(" days"))
                {
                    format!("current_date - INTERVAL '{n} days'")
                } else {
                    "date_trunc('year', current_date)".into()
                };
                let end = if relative == "this year" {
                    "date_trunc('year', current_date) + INTERVAL '1 year'"
                } else {
                    "current_date + INTERVAL '1 day'"
                };
                format!("({s} >= {start} AND {s} < {end})")
            }
            Criteria::Blank => {
                if st == ScalarType::Text {
                    format!("({s} IS NULL OR {s} = '')")
                } else {
                    format!("({s} IS NULL)")
                }
            }
            Criteria::NonBlank => {
                if st == ScalarType::Text {
                    format!("({s} IS NOT NULL AND {s} <> '')")
                } else {
                    format!("({s} IS NOT NULL)")
                }
            }
            Criteria::Cmp { op, operand } => match operand {
                CritOperand::Number(n) => self.cmp_pred(st, *op, Class::Num, &sql_num(*n), &s),
                CritOperand::Text(t) => {
                    self.cmp_pred(st, *op, Class::Text, &quote_str(&t.to_lowercase()), &s)
                }
                CritOperand::Bool(b) => {
                    self.cmp_pred(st, *op, Class::Bool, if *b { "TRUE" } else { "FALSE" }, &s)
                }
            },
            Criteria::Pattern { like, negate } => {
                if st != ScalarType::Text {
                    return Ok(if *negate { "TRUE" } else { "FALSE" }.into());
                }
                let sv = s.clone();
                let base = format!(
                    "COALESCE({sv} ILIKE {} ESCAPE '\\', FALSE)",
                    quote_str(like)
                );
                if *negate {
                    format!("(NOT {base})")
                } else {
                    base
                }
            }
            Criteria::Dynamic { op, expr } => {
                let et = expr.ty.scalar;
                match class_of(et) {
                    Class::Text => {
                        let t = self.gen_as(expr, alias, ScalarType::Text)?;
                        let tv = &t.v;
                        let operator = format!("regexp_extract({tv}, '^(>=|<=|<>|>|<|=)', 1)");
                        let operand = format!("regexp_replace({tv}, '^(>=|<=|<>|>|<|=)', '')");
                        let number = format!("TRY_CAST({operand} AS DOUBLE)");
                        let mut branches = Vec::new();
                        for (symbol, cmp) in [
                            ("=", CmpOp::Eq),
                            ("<>", CmpOp::Ne),
                            (">", CmpOp::Gt),
                            ("<", CmpOp::Lt),
                            (">=", CmpOp::Ge),
                            ("<=", CmpOp::Le),
                        ] {
                            let numeric = self.cmp_pred(st, cmp, Class::Num, &number, &s);
                            let boolean = self.cmp_pred(
                                st,
                                cmp,
                                Class::Bool,
                                &format!("TRY_CAST({operand} AS BOOLEAN)"),
                                &s,
                            );
                            let text = if matches!(cmp, CmpOp::Eq | CmpOp::Ne) {
                                let base = if st == ScalarType::Text {
                                    format!(
                                        "COALESCE(regexp_full_match({s}, {}, 'i'), FALSE)",
                                        wildcard_regex(&operand)
                                    )
                                } else {
                                    "FALSE".into()
                                };
                                let pattern = if cmp == CmpOp::Ne {
                                    format!("NOT ({base})")
                                } else {
                                    base
                                };
                                let blank = if st == ScalarType::Text {
                                    format!("({s} IS NULL OR {s} = '')")
                                } else {
                                    format!("{s} IS NULL")
                                };
                                let blank = if cmp == CmpOp::Ne {
                                    format!("NOT ({blank})")
                                } else {
                                    blank
                                };
                                format!("CASE WHEN {operand} = '' THEN {blank} ELSE {pattern} END")
                            } else {
                                self.cmp_pred(
                                    st,
                                    cmp,
                                    Class::Text,
                                    &format!("lower({operand})"),
                                    &s,
                                )
                            };
                            let when = if cmp == *op {
                                format!("({operator} = '' OR {operator} = '{symbol}')")
                            } else {
                                format!("{operator} = '{symbol}'")
                            };
                            branches.push(format!("WHEN {when} THEN CASE WHEN {number} IS NOT NULL THEN {numeric} WHEN lower({operand}) IN ('true', 'false') THEN {boolean} ELSE {text} END"));
                        }
                        format!("CASE {} ELSE FALSE END", branches.join(" "))
                    }
                    Class::Bool => {
                        let b = self.gen_as(expr, alias, ScalarType::Bool)?;
                        self.cmp_pred(st, *op, Class::Bool, &b.v, &s)
                    }
                    _ => {
                        let n = self.gen_as(expr, alias, ScalarType::Number)?;
                        self.cmp_pred(st, *op, Class::Num, &n.v, &s)
                    }
                }
            }
        })
    }

    // ------------------------------------------------------------ aggregates

    fn relationship_from(
        &mut self,
        path: &[crate::RelationshipJoin],
        root: &str,
        left: bool,
    ) -> Result<(String, String, String)> {
        let Some(first) = path.first() else {
            return unsupported("empty relationship path");
        };
        let alias = self.new_alias();
        let mut from = format!("{} AS {alias}", first.table);
        let condition = format!(
            "{root}.{} = {alias}.{}",
            quote_ident(&first.from_column),
            quote_ident(&first.to_column)
        );
        let mut previous = alias;
        for hop in path.iter().skip(1) {
            let alias = self.new_alias();
            from.push_str(&format!(
                " {}JOIN {} AS {alias} ON {previous}.{} = {alias}.{}",
                if left { "LEFT " } else { "" },
                hop.table,
                quote_ident(&hop.from_column),
                quote_ident(&hop.to_column)
            ));
            previous = alias;
        }
        Ok((from, condition, previous))
    }

    fn range_value(&mut self, arg: &Expr, alias: &str, keep_date: bool) -> Result<String> {
        let t = arg.ty.scalar;
        let numeric_ok = matches!(
            t,
            ScalarType::Number
                | ScalarType::Date
                | ScalarType::DateTime
                | ScalarType::Any
                | ScalarType::Time
                | ScalarType::Duration
        );
        if !numeric_ok {
            return Ok("CAST(NULL AS DOUBLE)".into());
        }
        let is_col = matches!(arg.kind, ExprKind::Col { .. });
        let raw = self.gen(arg, alias)?;
        if is_col {
            return Ok(match t {
                ScalarType::Date if !keep_date => format!("({} - {EPOCH})", raw.v),
                ScalarType::DateTime if !keep_date => {
                    format!("(epoch({}) / 86400.0 + 25569)", raw.v)
                }
                _ => raw.v,
            });
        }
        if keep_date && matches!(t, ScalarType::Date | ScalarType::DateTime) {
            return Ok(raw.v);
        }
        Ok(self.to_num(raw, t, arg.ty.nullable).v)
    }

    fn render_agg(
        &mut self,
        a: &Aggregate,
        alias: &str,
        extra: &[String],
        over: Option<&str>,
        preds: &[&Predicate],
    ) -> Result<Sql> {
        let mut conds: Vec<String> = Vec::new();
        for p in preds {
            conds.push(self.gen_predicate(p, alias)?);
        }
        conds.extend(extra.iter().cloned());
        let over_s = over.map(|o| format!(" OVER ({o})")).unwrap_or_default();
        let filt = |conds: &[String]| -> String {
            if conds.is_empty() {
                String::new()
            } else {
                format!(" FILTER (WHERE {})", conds.join(" AND "))
            }
        };
        let result: Result<Sql> = match a.func {
            AggFunc::CountRows => Ok(Sql::new(format!("count(*){}{over_s}", filt(&conds)))),
            AggFunc::CountBlank => {
                let arg = need_arg(a)?;
                let x = self.gen(arg, alias)?.v;
                let blank = if arg.ty.scalar == ScalarType::Text {
                    format!("({x} IS NULL OR {x} = '')")
                } else {
                    format!("({x} IS NULL)")
                };
                conds.push(blank);
                Ok(Sql::new(format!("count(*){}{over_s}", filt(&conds))))
            }
            AggFunc::CountA => {
                let arg = need_arg(a)?;
                let x = self.gen(arg, alias)?.v;
                Ok(Sql::new(format!("count({x}){}{over_s}", filt(&conds))))
            }
            AggFunc::Count => {
                let arg = need_arg(a)?;
                let x = self.range_value(arg, alias, true)?;
                Ok(Sql::new(format!("count({x}){}{over_s}", filt(&conds))))
            }
            AggFunc::Sum => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                Ok(Sql::new(format!(
                    "COALESCE(sum({x}){}{over_s}, 0)",
                    filt(&conds)
                )))
            }
            AggFunc::Min | AggFunc::Max => {
                let arg = need_arg(a)?;
                let x = self.range_value(arg, alias, true)?;
                let f = if a.func == AggFunc::Min { "min" } else { "max" };
                let zero = match arg.ty.scalar {
                    ScalarType::Date => EPOCH,
                    ScalarType::DateTime => "TIMESTAMP '1899-12-30 00:00:00'",
                    _ => "0",
                };
                Ok(Sql::new(format!(
                    "COALESCE({f}({x}){}{over_s}, {zero})",
                    filt(&conds)
                )))
            }
            AggFunc::Average => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let fl = filt(&conds);
                Ok(Sql {
                    v: format!("avg({x}){fl}{over_s}"),
                    e: Some(format!("CASE WHEN count({x}){fl}{over_s} = 0 THEN 2 END")),
                })
            }
            AggFunc::CountUnique => {
                let arg = need_arg(a)?;
                let raw = self.gen(arg, alias)?.v;
                let x = if arg.ty.scalar == ScalarType::Text {
                    format!("lower({raw})")
                } else {
                    raw
                };
                Ok(Sql::new(format!("count(DISTINCT {x}){}", filt(&conds))))
            }
            AggFunc::SumProduct => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let y = self.range_value(
                    a.arg2.as_ref().ok_or_else(|| {
                        crate::FormulaError::new(
                            ErrorCode::Value,
                            "SUMPRODUCTIFS needs two ranges",
                            crate::Span::new(0, 0),
                        )
                    })?,
                    alias,
                    false,
                )?;
                Ok(Sql::new(format!(
                    "coalesce(sum({x} * {y}){}, 0)",
                    filt(&conds)
                )))
            }
            AggFunc::Mode => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let fl = filt(&conds);
                Ok(Sql {
                    v: format!("mode({x} ORDER BY {x}){fl}"),
                    e: Some(format!(
                        "CASE WHEN count({x}){fl} = count(DISTINCT {x}){fl} THEN 7 END"
                    )),
                })
            }
            AggFunc::Median => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let fl = filt(&conds);
                Ok(Sql {
                    v: format!("median({x}){fl}"),
                    e: Some(format!("CASE WHEN count({x}){fl} = 0 THEN 6 END")),
                })
            }
            AggFunc::StdevS | AggFunc::StdevP | AggFunc::VarS | AggFunc::VarP => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let fl = filt(&conds);
                let (f, min) = match a.func {
                    AggFunc::StdevS => ("stddev_samp", 2),
                    AggFunc::StdevP => ("stddev_pop", 1),
                    AggFunc::VarS => ("var_samp", 2),
                    _ => ("var_pop", 1),
                };
                Ok(Sql {
                    v: format!("{f}({x}){fl}"),
                    e: Some(format!("CASE WHEN count({x}){fl} < {min} THEN 2 END")),
                })
            }
            AggFunc::PercentileInc | AggFunc::QuartileInc => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let fl = filt(&conds);
                let Some(p) = a.param.as_ref() else {
                    return unsupported("percentile needs k");
                };
                let k = self.num(p, alias)?;
                let kv = if a.func == AggFunc::QuartileInc {
                    match &p.kind {
                        ExprKind::Literal(Literal::Number(q)) => sql_num(q / 4.0),
                        _ => format!("({} / 4.0)", k.v),
                    }
                } else {
                    k.v.clone()
                };
                let lit_bad = match &p.kind {
                    ExprKind::Literal(Literal::Number(q)) => {
                        let k = if a.func == AggFunc::QuartileInc {
                            q / 4.0
                        } else {
                            *q
                        };
                        !(0.0..=1.0).contains(&k)
                    }
                    _ => false,
                };
                let call = if lit_bad {
                    "CAST(NULL AS DOUBLE)".to_string()
                } else {
                    format!("quantile_cont({x}, {kv}){fl}")
                };
                Ok(Sql {
                    v: call,
                    e: Some(format!(
                        "CASE WHEN {kv} < 0 OR {kv} > 1 OR count({x}){fl} = 0 THEN 6 END"
                    )),
                })
            }
            AggFunc::Correl => {
                let x = self.range_value(need_arg(a)?, alias, false)?;
                let y = match a.arg2.as_ref() {
                    Some(b) => self.range_value(b, alias, false)?,
                    None => return unsupported("CORREL needs two columns"),
                };
                let fl = filt(&conds);
                Ok(Sql {
                    v: format!("corr({x}, {y}){fl}"),
                    e: Some(format!("CASE WHEN corr({x}, {y}){fl} IS NULL THEN 2 END")),
                })
            }
            AggFunc::And | AggFunc::Or => {
                let arg = need_arg(a)?;
                let raw = self.gen(arg, alias)?.v;
                let x = match arg.ty.scalar {
                    ScalarType::Bool => raw,
                    ScalarType::Text => format!("(lower({raw}) = 'true')"),
                    _ => format!("({raw} <> 0)"),
                };
                let (f, d) = if a.func == AggFunc::And {
                    ("bool_and", "TRUE")
                } else {
                    ("bool_or", "FALSE")
                };
                Ok(Sql::new(format!(
                    "COALESCE({f}({x}){}{over_s}, {d})",
                    filt(&conds)
                )))
            }
            AggFunc::StringAgg => {
                let arg = need_arg(a)?;
                let raw = self.gen(arg, alias)?;
                let x = if arg.ty.scalar == ScalarType::Text {
                    raw.v
                } else {
                    self.to_txt(raw, arg.ty.scalar, arg.ty.nullable).v
                };
                let d = match a.param.as_ref() {
                    Some(p) => self.txt(p, alias)?.v,
                    None => "''".to_string(),
                };
                if a.ignore_empty {
                    conds.push(format!("({x} IS NOT NULL AND {x} <> '')"));
                }
                Ok(Sql::new(format!(
                    "COALESCE(string_agg({x}, {d}){}, '')",
                    filt(&conds)
                )))
            }
        };
        let result = result?;
        let mut errors = Vec::new();
        for p in preds {
            if let Criteria::Dynamic { expr, .. } = &p.crit {
                if let Some(e) = self.gen(expr, alias)?.e {
                    // Keep this query aggregate-shaped, including nested criteria,
                    // but preserve a scalar error even when the range has no rows.
                    errors.push(Some(if expr.ty.range.is_none() && expr.ty.row.is_none() {
                        format!("COALESCE(max({e}){over_s}, {e})")
                    } else {
                        format!("max({e}){over_s}")
                    }));
                }
            }
        }
        errors.push(result.e);
        Ok(mk(result.v, &errors.iter().collect::<Vec<_>>(), None))
    }

    fn window_plan<'a>(
        &self,
        a: &'a Aggregate,
        ty: &TypeInfo,
    ) -> Option<(String, Vec<String>, Vec<&'a Predicate>)> {
        let host = self.host.as_ref()?;
        if ty.row.is_none() || &a.table != host {
            return None;
        }
        if !matches!(
            a.func,
            AggFunc::Sum
                | AggFunc::Average
                | AggFunc::Min
                | AggFunc::Max
                | AggFunc::Count
                | AggFunc::CountA
                | AggFunc::CountRows
        ) {
            return None;
        }
        if a.arg.as_ref().is_some_and(|x| x.ty.row.is_some()) {
            return None;
        }
        let mut keys = Vec::new();
        let mut notnull = Vec::new();
        let mut rest = Vec::new();
        for p in &a.filter {
            match &p.crit {
                Criteria::Dynamic { op, expr }
                    if expr.ty.row.is_some() || p.subject.ty.row.is_some() =>
                {
                    if *op != CmpOp::Eq {
                        return None;
                    }
                    let (
                        ExprKind::Col {
                            column: c1,
                            ctx: ColCtx::Range,
                            table: t1,
                        },
                        ExprKind::Col {
                            column: c2,
                            ctx: ColCtx::Current,
                            ..
                        },
                    ) = (&p.subject.kind, &expr.kind)
                    else {
                        return None;
                    };
                    if !c1.eq_ignore_ascii_case(c2)
                        || t1 != host
                        || p.subject.ty.scalar != expr.ty.scalar
                    {
                        return None;
                    }
                    let col = format!("t.{}", quote_ident(c1));
                    keys.push(if p.subject.ty.scalar == ScalarType::Text {
                        format!("lower({col})")
                    } else {
                        col.clone()
                    });
                    notnull.push(format!("{col} IS NOT NULL"));
                }
                _ => rest.push(p),
            }
        }
        if keys.is_empty() {
            return None;
        }
        Some((format!("PARTITION BY {}", keys.join(", ")), notnull, rest))
    }

    fn gen_aggregate(&mut self, a: &Aggregate, ty: &TypeInfo) -> Result<Sql> {
        let all: Vec<&Predicate> = a.filter.iter().collect();
        if self.measure_home.as_deref() == Some(a.table.as_str()) && !self.in_agg {
            self.in_agg = true;
            let res = self.render_agg(a, "", &[], None, &all);
            self.in_agg = false;
            return res;
        }
        if self.inline {
            return self.render_agg(a, "t", &[], None, &all);
        }
        if let Some((part, notnull, rest)) = self.window_plan(a, ty) {
            return self.render_agg(a, "t", &notnull, Some(&part), &rest);
        }
        let alias = self.new_alias();
        let s = self.render_agg(a, &alias, &[], None, &all)?;
        let wrap = |expr: &str| format!("(SELECT {expr} FROM {} AS {alias})", a.table);
        Ok(Sql {
            v: wrap(&s.v),
            e: s.e.as_deref().map(wrap),
        })
    }

    // ------------------------------------------------------------ lookups

    /// Predicate comparing key-column SQL `k` (of type `kty`) with the lookup value.
    fn key_cmp(
        &mut self,
        op: &str,
        k: &str,
        kty: ScalarType,
        key: &Expr,
        rng: &str,
    ) -> Result<Sql> {
        Ok(match kty {
            ScalarType::Text => {
                let kv = self.lower_of(key, rng)?;
                Sql {
                    v: format!("lower({k}) {op} {}", kv.v),
                    e: kv.e,
                }
            }
            ScalarType::Date => {
                let kv = self.date(key, rng)?;
                Sql {
                    v: format!("{k} {op} {}", kv.v),
                    e: kv.e,
                }
            }
            ScalarType::Bool => {
                let kv = self.boolean(key, rng)?;
                Sql {
                    v: format!("{k} {op} {}", kv.v),
                    e: kv.e,
                }
            }
            _ => {
                let kv = self.num(key, rng)?;
                Sql {
                    v: format!("{k} {op} {}", kv.v),
                    e: kv.e,
                }
            }
        })
    }

    fn lookup_cmp(
        &mut self,
        mode: i8,
        op: &str,
        column: &str,
        ty: ScalarType,
        key: &Expr,
        alias: &str,
    ) -> Result<Sql> {
        if mode != 2 {
            return self.key_cmp(op, column, ty, key, alias);
        }
        if ty != ScalarType::Text {
            return Ok(Sql::new("FALSE"));
        }
        let pattern = match &key.kind {
            ExprKind::Literal(Literal::Text(s)) => {
                crate::util::quote_str(&crate::criteria::translate_wildcards(s).0)
            }
            _ => return unsupported("wildcard lookup currently requires a literal pattern"),
        };
        Ok(Sql::new(format!("{column} ILIKE {pattern} ESCAPE '\\'")))
    }

    fn gen_lookup(&mut self, l: &Lookup, ty: &TypeInfo) -> Result<Sql> {
        let table = &l.table;
        let outer = "t";
        match l.kind {
            LookupKind::Find => {
                let (Some(kc), Some(ret)) = (l.key_col.as_ref(), l.ret.as_ref()) else {
                    return unsupported("malformed lookup");
                };
                let kty = kc.ty.scalar;
                let (cmp_op, order) = match l.match_mode {
                    -1 => ("<=", Some("DESC")),
                    1 => (">=", Some("ASC")),
                    _ => ("=", None),
                };
                // value subquery
                let a1 = self.new_alias();
                let k1 = self.gen(kc, &a1)?.v;
                let cond1 = self.lookup_cmp(l.match_mode, cmp_op, &k1, kty, &l.key, outer)?;
                let r1 = self.gen(ret, &a1)?;
                let r1v = if ret.ty.scalar == ty.scalar {
                    r1.v
                } else {
                    self.coerce(Sql::new(r1.v), ret.ty.scalar, ret.ty.nullable, ty.scalar)
                        .v
                };
                let found = match (order, l.search_mode) {
                    (Some(o), _) => format!(
                        "(SELECT {r1v} FROM {table} AS {a1} WHERE {} ORDER BY {k1} {o} LIMIT 1)",
                        cond1.v
                    ),
                    (None, -1) => format!(
                        "(SELECT last({r1v}) FROM {table} AS {a1} WHERE {})",
                        cond1.v
                    ),
                    (None, _) => format!(
                        "(SELECT first({r1v}) FROM {table} AS {a1} WHERE {})",
                        cond1.v
                    ),
                };
                // existence subquery
                let a2 = self.new_alias();
                let k2 = self.gen(kc, &a2)?.v;
                let cond2 = self.lookup_cmp(l.match_mode, cmp_op, &k2, kty, &l.key, outer)?;
                let missing = format!(
                    "NOT EXISTS (SELECT 1 FROM {table} AS {a2} WHERE {})",
                    cond2.v
                );
                match &l.not_found {
                    Some(nf) => {
                        let nfs = self.gen_as(nf, outer, ty.scalar)?;
                        let v = format!("CASE WHEN {missing} THEN {} ELSE {found} END", nfs.v);
                        let e = join_err(&[
                            &cond1.e,
                            &nfs.e.map(|x| format!("CASE WHEN {missing} THEN {x} END")),
                        ]);
                        Ok(Sql { v, e })
                    }
                    None => Ok(Sql {
                        v: found,
                        e: join_err(&[&cond1.e, &Some(format!("CASE WHEN {missing} THEN 7 END"))]),
                    }),
                }
            }
            LookupKind::Match => {
                let Some(kc) = l.key_col.as_ref() else {
                    return unsupported("malformed MATCH");
                };
                let kty = kc.ty.scalar;
                let a1 = self.new_alias();
                let k1 = self.gen(kc, &a1)?.v;
                let (op, order) = match l.match_mode {
                    -1 => ("<=", " ORDER BY m.k DESC, m.rn DESC LIMIT 1"),
                    1 => (">=", " ORDER BY m.k ASC, m.rn ASC LIMIT 1"),
                    _ => ("=", ""),
                };
                let cond = self.lookup_cmp(l.match_mode, op, "m.k", kty, &l.key, outer)?;
                let sel = if order.is_empty() {
                    if l.search_mode == -1 {
                        "max(m.rn)"
                    } else {
                        "min(m.rn)"
                    }
                } else {
                    "m.rn"
                };
                let v = format!(
                    "(SELECT {sel} FROM (SELECT {k1} AS k, row_number() OVER () AS rn FROM {table} AS {a1}) AS m WHERE {}{order})",
                    cond.v
                );
                let e = join_err(&[&cond.e, &Some(format!("CASE WHEN {v} IS NULL THEN 7 END"))]);
                Ok(Sql { v, e })
            }
            LookupKind::Index => {
                let Some(ret) = l.ret.as_ref() else {
                    return unsupported("malformed INDEX");
                };
                let n = self.num(&l.key, outer)?;
                let a1 = self.new_alias();
                let r1 = self.gen(ret, &a1)?.v;
                let a2 = self.new_alias();
                let idx = format!("CAST(floor({}) AS BIGINT)", n.v);
                let v = format!(
                    "(SELECT m.v FROM (SELECT {r1} AS v, row_number() OVER () AS rn FROM {table} AS {a1}) AS m WHERE m.rn = {idx})"
                );
                let e = join_err(&[
                    &n.e,
                    &Some(format!(
                        "CASE WHEN {idx} < 1 OR {idx} > (SELECT count(*) FROM {table} AS {a2}) THEN 4 END"
                    )),
                ]);
                Ok(Sql { v, e })
            }
        }
    }
}

/// Excel serial of a date for tests/helpers.
pub fn serial(y: i64, m: i64, d: i64) -> f64 {
    excel_serial(y, m, d)
}
