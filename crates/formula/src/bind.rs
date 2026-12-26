//! Binder: Excel AST -> typed IR (catalog resolution, types, grain, criteria).

use crate::criteria;
use crate::error::{ErrorCode, FormulaError, Result, Span};
use crate::ir::*;
use crate::parser::{ColSel, Node, NodeKind, RefNode, Spec};
use crate::textfmt;
use crate::util::fmt_num;
use crate::{Catalog, ColumnInfo, CompileOptions, MeasureInfo, TableInfo};

fn err<T>(code: ErrorCode, msg: impl Into<String>, span: Span) -> Result<T> {
    Err(FormulaError::new(code, msg, span))
}

#[derive(Clone)]
struct TableSel {
    sql_name: String,
    cols: Vec<ColumnInfo>,
}

#[derive(Clone)]
enum Bound {
    E(Expr),
    Table(TableSel),
}

pub struct Binder<'a> {
    catalog: &'a dyn Catalog,
    opts: &'a CompileOptions<'a>,
    scopes: Vec<(String, Bound)>,
    measure_stack: Vec<String>,
}

#[derive(Clone, Copy)]
enum Ret {
    Num,
    Text,
    Bool,
    Date,
}

struct FnDef {
    name: &'static str,
    min: usize,
    max: usize,
    ret: Ret,
}

const fn f(name: &'static str, min: usize, max: usize, ret: Ret) -> FnDef {
    FnDef {
        name,
        min,
        max,
        ret,
    }
}

const MANY: usize = 255;

const SCALAR_FNS: &[FnDef] = &[
    f("ABS", 1, 1, Ret::Num),
    f("INT", 1, 1, Ret::Num),
    f("SIGN", 1, 1, Ret::Num),
    f("SQRT", 1, 1, Ret::Num),
    f("EXP", 1, 1, Ret::Num),
    f("LN", 1, 1, Ret::Num),
    f("LOG10", 1, 1, Ret::Num),
    f("ROUND", 2, 2, Ret::Num),
    f("ROUNDUP", 2, 2, Ret::Num),
    f("ROUNDDOWN", 2, 2, Ret::Num),
    f("MOD", 2, 2, Ret::Num),
    f("POWER", 2, 2, Ret::Num),
    f("CEILING", 1, 2, Ret::Num),
    f("FLOOR", 1, 2, Ret::Num),
    f("LEN", 1, 1, Ret::Num),
    f("LEFT", 1, 2, Ret::Text),
    f("RIGHT", 1, 2, Ret::Text),
    f("MID", 3, 3, Ret::Text),
    f("UPPER", 1, 1, Ret::Text),
    f("LOWER", 1, 1, Ret::Text),
    f("TRIM", 1, 1, Ret::Text),
    f("SUBSTITUTE", 3, 4, Ret::Text),
    f("FIND", 2, 3, Ret::Num),
    f("SEARCH", 2, 3, Ret::Num),
    f("TEXT", 2, 2, Ret::Text),
    f("VALUE", 1, 1, Ret::Num),
    f("DATE", 3, 3, Ret::Date),
    f("YEAR", 1, 1, Ret::Num),
    f("MONTH", 1, 1, Ret::Num),
    f("DAY", 1, 1, Ret::Num),
    f("TODAY", 0, 0, Ret::Date),
    f("EOMONTH", 2, 2, Ret::Date),
    f("EDATE", 2, 2, Ret::Date),
    f("DATEDIF", 3, 3, Ret::Num),
    f("WEEKDAY", 1, 2, Ret::Num),
    f("ISBLANK", 1, 1, Ret::Bool),
    f("ISNUMBER", 1, 1, Ret::Bool),
    f("ISTEXT", 1, 1, Ret::Bool),
    f("ISERROR", 1, 1, Ret::Bool),
    f("ISNA", 1, 1, Ret::Bool),
    f("NA", 0, 0, Ret::Num),
    f("NOT", 1, 1, Ret::Bool),
    f("XOR", 1, MANY, Ret::Bool),
];

/// Names handled by dedicated binder code (aggregates, lookups, control flow).
const SPECIAL_FNS: &[&str] = &[
    "RELATED",
    "RELATEDTABLE",
    "COUNTROWS",
    "SUMX",
    "SUM",
    "AVERAGE",
    "MIN",
    "MAX",
    "ROWS",
    "COLUMNS",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "MEANIFS",
    "MEDIANIFS",
    "MEDIANIF",
    "MODEIFS",
    "STDEVIFS",
    "STDEV.S.IFS",
    "VARIFS",
    "PERCENTILEIFS",
    "QUARTILEIFS",
    "COUNTUNIQUEIFS",
    "SUMPRODUCTIFS",
    "YOY",
    "RUNNINGSUM",
    "CUMSUM",
    "MOVINGAVG",
    "LAG",
    "LEAD",
    "PCTOFTOTAL",
    "RANK.EQ",
    "RANK.AVG",
    "PERCENTRANK",
    "SUMIFS",
    "SUMIF",
    "COUNTIFS",
    "COUNTIF",
    "AVERAGEIFS",
    "AVERAGEIF",
    "MAXIFS",
    "MINIFS",
    "IF",
    "IFS",
    "IFERROR",
    "IFNA",
    "AND",
    "OR",
    "SWITCH",
    "LET",
    "CONCAT",
    "CONCATENATE",
    "TEXTJOIN",
    "XLOOKUP",
    "VLOOKUP",
    "INDEX",
    "MATCH",
    "XMATCH",
    "MEDIAN",
    "STDEV.S",
    "STDEV",
    "STDEV.P",
    "STDEVP",
    "VAR.S",
    "VAR",
    "VAR.P",
    "VARP",
    "PERCENTILE.INC",
    "PERCENTILE",
    "QUARTILE.INC",
    "QUARTILE",
    "CORREL",
];

/// All function names this crate supports (upper-case).
pub fn supported_functions() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = SCALAR_FNS.iter().map(|d| d.name).collect();
    v.extend(SPECIAL_FNS.iter().copied());
    v.extend(crate::table::names().iter().copied());
    v.sort_unstable();
    v
}

fn fn_mask(name: &str) -> ErrMask {
    let codes: &[ErrorCode] = match name {
        "SQRT" | "LN" | "LOG10" => &[ErrorCode::Num],
        "POWER" => &[ErrorCode::Num, ErrorCode::Div0],
        "MOD" => &[ErrorCode::Div0],
        "FLOOR" => &[ErrorCode::Div0, ErrorCode::Num],
        "CEILING" => &[ErrorCode::Num],
        "LEFT" | "RIGHT" | "MID" | "FIND" | "SEARCH" | "VALUE" => &[ErrorCode::Value],
        "DATEDIF" => &[ErrorCode::Num],
        "NA" => &[ErrorCode::Na],
        _ => &[],
    };
    codes
        .iter()
        .fold(ErrMask::NONE, |m, c| m.union(ErrMask::of(*c)))
}

fn unify(a: ScalarType, b: ScalarType) -> ScalarType {
    use ScalarType::*;
    match (a, b) {
        (x, y) if x == y => x,
        (Blank, y) => y,
        (x, Blank) => x,
        (Number, Date) | (Date, Number) => Number,
        (Number, Bool) | (Bool, Number) => Number,
        _ => Text,
    }
}

fn lit(l: Literal) -> Expr {
    let (t, nullable) = match &l {
        Literal::Number(_) => (ScalarType::Number, false),
        Literal::Text(_) => (ScalarType::Text, false),
        Literal::Bool(_) => (ScalarType::Bool, false),
        Literal::Blank => (ScalarType::Blank, true),
    };
    let mut ty = TypeInfo::scalar(t);
    ty.nullable = nullable;
    Expr::new(ExprKind::Literal(l), ty)
}
fn lit_num(v: f64) -> Expr {
    lit(Literal::Number(v))
}

fn as_lit_num(e: &Expr) -> Option<f64> {
    match &e.kind {
        ExprKind::Literal(Literal::Number(v)) => Some(*v),
        _ => None,
    }
}
fn as_lit_text(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Literal(Literal::Text(s)) => Some(s),
        _ => None,
    }
}
fn as_lit_bool(e: &Expr) -> Option<bool> {
    match &e.kind {
        ExprKind::Literal(Literal::Bool(b)) => Some(*b),
        ExprKind::Literal(Literal::Number(n)) => Some(*n != 0.0),
        _ => None,
    }
}

fn merge_shape(parts: &[&Expr], span: Span) -> Result<(Option<String>, Option<String>)> {
    let mut range: Option<String> = None;
    let mut row: Option<String> = None;
    for p in parts {
        if let Some(r) = &p.ty.range {
            match &range {
                Some(existing) if existing != r => {
                    return err(
                        ErrorCode::Value,
                        "columns of different tables cannot be combined element-wise; use XLOOKUP or SUMIFS to bring values across tables",
                        span,
                    )
                }
                _ => range = Some(r.clone()),
            }
        }
        if let Some(r) = &p.ty.row {
            match &row {
                Some(existing) if existing != r => {
                    return err(
                        ErrorCode::Value,
                        "values from the current rows of different tables cannot be combined; use XLOOKUP or SUMIFS to bring values from one table into the other",
                        span,
                    )
                }
                _ => row = Some(r.clone()),
            }
        }
    }
    Ok((range, row))
}

fn mask_of(parts: &[&Expr]) -> ErrMask {
    parts
        .iter()
        .fold(ErrMask::NONE, |m, p| m.union(p.ty.may_error))
}

impl<'a> Binder<'a> {
    pub fn new(catalog: &'a dyn Catalog, opts: &'a CompileOptions<'a>) -> Self {
        Binder {
            catalog,
            opts,
            scopes: Vec::new(),
            measure_stack: Vec::new(),
        }
    }

    pub fn bind_root(&mut self, node: &Node) -> Result<Expr> {
        let e = self.bind(node)?;
        if e.ty.range.is_some() {
            return err(
                ErrorCode::Spill,
                "the formula returns a whole column; wrap it in an aggregate such as SUM(...) or use [@Column] for a per-row value",
                node.span,
            );
        }
        Ok(e)
    }

    fn bind(&mut self, n: &Node) -> Result<Expr> {
        match self.bind_b(n)? {
            Bound::E(e) => Ok(e),
            Bound::Table(t) => err(
                ErrorCode::Value,
                format!("whole-table reference {} is not allowed here; reference a column such as {}[Column]", t.sql_name, t.sql_name),
                n.span,
            ),
        }
    }

    fn bind_b(&mut self, n: &Node) -> Result<Bound> {
        if let Some(table) = crate::table::selection(n, self.catalog, self.opts)? {
            if table.columns.len() == 1 {
                return Ok(Bound::E(
                    col_expr(&table.sql_name, &table.columns[0], ColCtx::Range).with_span(n.span),
                ));
            }
            return Ok(Bound::Table(TableSel {
                sql_name: table.sql_name,
                cols: table.columns,
            }));
        }
        let e = match &n.kind {
            NodeKind::Num(v) => lit_num(*v),
            NodeKind::Str(s) => lit(Literal::Text(s.clone())),
            NodeKind::Bool(b) => lit(Literal::Bool(*b)),
            NodeKind::Err(c) => {
                let mut ty = TypeInfo::scalar(ScalarType::Any);
                ty.nullable = true;
                ty.may_error = ErrMask::of(*c);
                Expr::new(ExprKind::Error(*c), ty)
            }
            NodeKind::Unary(op, a) => {
                let a = self.bind(a)?;
                self.unary(*op, a, n.span)
            }
            NodeKind::Binary(op, a, b) => {
                let l = self.bind(a)?;
                let r = self.bind(b)?;
                self.binary(*op, l, r, n.span)?
            }
            NodeKind::Call { name, args } => self.bind_call(name, args, n.span)?,
            NodeKind::Name(name) => {
                let key = name.to_lowercase();
                if let Some((_, b)) = self.scopes.iter().rev().find(|(k, _)| *k == key) {
                    return Ok(match b.clone() {
                        Bound::E(e) => Bound::E(e.with_span(n.span)),
                        other => other,
                    });
                }
                if let Some(t) = self.catalog.resolve_table(None, name) {
                    return Ok(Bound::Table(TableSel {
                        sql_name: t.sql_name,
                        cols: t.columns,
                    }));
                }
                return err(ErrorCode::Name, format!("unknown name '{name}'"), n.span);
            }
            NodeKind::Ref(r) => return self.bind_ref(r, n.span),
        };
        Ok(Bound::E(e.with_span(n.span)))
    }

    // ---------------------------------------------------------------- references

    fn host(&self, span: Span) -> Result<TableInfo> {
        let Some(cur) = self.opts.current_table else {
            return err(
                ErrorCode::Ref,
                "no current table: [Column] / [@Column] need a host table",
                span,
            );
        };
        self.catalog.resolve_table(None, cur).ok_or_else(|| {
            FormulaError::new(
                ErrorCode::Ref,
                format!("current table '{cur}' not found"),
                span,
            )
        })
    }

    fn expand_measure(&mut self, measure: &MeasureInfo, span: Span) -> Result<Expr> {
        if let Some(pos) = self
            .measure_stack
            .iter()
            .position(|m| m.eq_ignore_ascii_case(&measure.name))
        {
            let mut path: Vec<&str> = self.measure_stack[pos..]
                .iter()
                .map(String::as_str)
                .collect();
            path.push(&measure.name);
            return err(
                ErrorCode::Ref,
                format!("circular measure reference: {}", path.join(" -> ")),
                span,
            );
        }
        let ast = crate::parser::parse(&measure.formula).map_err(|e| {
            FormulaError::new(
                e.code,
                format!("in measure '{}': {}", measure.name, e.message),
                span,
            )
        })?;
        let child_opts = CompileOptions {
            current_table: Some(measure.table.as_str()),
            output_name: None,
        };
        let mut stack = self.measure_stack.clone();
        stack.push(measure.name.clone());
        let mut child = Binder {
            catalog: self.catalog,
            opts: &child_opts,
            scopes: Vec::new(),
            measure_stack: stack,
        };
        let mut ir = child.bind_root(&ast).map_err(|e| {
            if e.code == ErrorCode::Ref && e.message.contains("circular measure reference") {
                FormulaError::new(e.code, e.message, span)
            } else {
                FormulaError::new(
                    e.code,
                    format!("in measure '{}': {}", measure.name, e.message),
                    span,
                )
            }
        })?;
        if ir.ty.row.is_some() {
            return err(
                ErrorCode::Value,
                format!(
                    "measure '{}' must be an aggregate expression, not row-level; use a calculated column instead",
                    measure.name
                ),
                span,
            );
        }
        ir.set_span_recursive(Some((span.start, span.end)));
        Ok(ir)
    }

    fn bind_ref(&mut self, r: &RefNode, span: Span) -> Result<Bound> {
        // Bare bracketed `[Measure Name]` (no table qualifier and not `@` this-row):
        // resolve host column first if a host table has that column; otherwise expand a measure.
        if r.source.is_none() && r.table.is_none() {
            if let Some(Spec {
                this_row: false,
                cols: ColSel::One(name),
            }) = &r.spec
            {
                let host_has_col = self
                    .opts
                    .current_table
                    .and_then(|c| self.catalog.resolve_table(None, c))
                    .is_some_and(|info| {
                        info.columns
                            .iter()
                            .any(|c| c.name.eq_ignore_ascii_case(name))
                    });
                if !host_has_col {
                    if let Some(measure) = self.catalog.resolve_measure(name) {
                        return Ok(Bound::E(self.expand_measure(&measure, span)?));
                    }
                }
            }
        }
        let (info, is_host) = match &r.table {
            None => (self.host(span)?, true),
            Some(t) => {
                let info = self.catalog.resolve_table(r.source.as_deref(), t);
                match info {
                    Some(i) => {
                        let host = self
                            .opts
                            .current_table
                            .and_then(|c| self.catalog.resolve_table(None, c));
                        let is_host = r.source.is_none()
                            && host.as_ref().is_some_and(|h| h.sql_name == i.sql_name);
                        (i, is_host)
                    }
                    None => {
                        return match &r.source {
                            Some(s) => err(
                                ErrorCode::Ref,
                                format!("table '{t}' not found in source '{s}'"),
                                span,
                            ),
                            None => err(ErrorCode::Ref, format!("table '{t}' not found"), span),
                        }
                    }
                }
            }
        };
        let Some(Spec { this_row, cols }) = &r.spec else {
            return Ok(Bound::Table(TableSel {
                sql_name: info.sql_name,
                cols: info.columns,
            }));
        };
        if *this_row && !is_host {
            return err(
                ErrorCode::Value,
                format!(
                    "[@...] refers to the current row of the host table, but {} is not the host table; use XLOOKUP or SUMIFS to bring values from another table",
                    r.table.as_deref().unwrap_or("?")
                ),
                span,
            );
        }
        match cols {
            ColSel::None => Ok(Bound::Table(TableSel {
                sql_name: info.sql_name,
                cols: info.columns,
            })),
            ColSel::One(name) => match find_col(&info, name, span) {
                Ok(col) => Ok(Bound::E(
                    col_expr(
                        &info.sql_name,
                        &col,
                        if *this_row {
                            ColCtx::Current
                        } else {
                            ColCtx::Range
                        },
                    )
                    .with_span(span),
                )),
                Err(col_err) => {
                    if !*this_row && r.source.is_none() {
                        if let Some(measure) = self.catalog.resolve_measure(name) {
                            let same_table = r.table.as_deref().is_none_or(|t| {
                                measure.table.eq_ignore_ascii_case(t)
                                    || self
                                        .catalog
                                        .resolve_table(None, &measure.table)
                                        .is_some_and(|mt| mt.sql_name == info.sql_name)
                            });
                            if same_table {
                                return Ok(Bound::E(self.expand_measure(&measure, span)?));
                            }
                            return err(
                                ErrorCode::Ref,
                                format!(
                                    "measure '{}' belongs to table '{}', not '{}'",
                                    measure.name,
                                    measure.table,
                                    r.table.as_deref().unwrap_or("")
                                ),
                                span,
                            );
                        }
                    }
                    Err(col_err)
                }
            },
            ColSel::Range(a, b) => {
                if *this_row {
                    return err(
                        ErrorCode::Ref,
                        "[@[A]:[B]] row ranges are not supported",
                        span,
                    );
                }
                let ia = col_index(&info, a, span)?;
                let ib = col_index(&info, b, span)?;
                let (lo, hi) = (ia.min(ib), ia.max(ib));
                Ok(Bound::Table(TableSel {
                    sql_name: info.sql_name.clone(),
                    cols: info.columns[lo..=hi].to_vec(),
                }))
            }
        }
    }

    // ---------------------------------------------------------------- operators

    fn unary(&self, op: UnOp, a: Expr, span: Span) -> Expr {
        match op {
            UnOp::Plus => return a.with_span(span),
            UnOp::Neg => {
                if let Some(v) = as_lit_num(&a) {
                    return lit_num(-v).with_span(span);
                }
            }
            UnOp::Percent => {
                if let Some(v) = as_lit_num(&a) {
                    return lit_num(v / 100.0).with_span(span);
                }
            }
        }
        let mut ty = TypeInfo::scalar(ScalarType::Number);
        ty.may_error = a.ty.may_error;
        if a.ty.scalar == ScalarType::Text {
            ty.may_error = ty.may_error.union(ErrMask::of(ErrorCode::Value));
        }
        ty.range = a.ty.range.clone();
        ty.row = a.ty.row.clone();
        Expr::new(
            ExprKind::Unary {
                op,
                arg: Box::new(a),
            },
            ty,
        )
        .with_span(span)
    }

    fn binary(&self, op: BinOp, l: Expr, r: Expr, span: Span) -> Result<Expr> {
        let (range, row) = merge_shape(&[&l, &r], span)?;
        // constant folding
        if let (Some(a), Some(b)) = (as_lit_num(&l), as_lit_num(&r)) {
            match op {
                BinOp::Add => return Ok(lit_num(a + b).with_span(span)),
                BinOp::Sub => return Ok(lit_num(a - b).with_span(span)),
                BinOp::Mul => return Ok(lit_num(a * b).with_span(span)),
                BinOp::Div if b != 0.0 => return Ok(lit_num(a / b).with_span(span)),
                _ => {}
            }
        }
        if op == BinOp::Concat {
            let t = |e: &Expr| match &e.kind {
                ExprKind::Literal(Literal::Text(s)) => Some(s.clone()),
                ExprKind::Literal(Literal::Number(n)) => Some(fmt_num(*n)),
                ExprKind::Literal(Literal::Bool(b)) => {
                    Some(if *b { "TRUE".into() } else { "FALSE".into() })
                }
                _ => None,
            };
            if let (Some(a), Some(b)) = (t(&l), t(&r)) {
                return Ok(lit(Literal::Text(format!("{a}{b}"))).with_span(span));
            }
        }
        let mut mask = mask_of(&[&l, &r]);
        let (lt, rt) = (l.ty.scalar, r.ty.scalar);
        let scalar = match op {
            BinOp::Add | BinOp::Sub => {
                if matches!(op, BinOp::Add) && lt == ScalarType::Date && rt == ScalarType::Date {
                    return err(ErrorCode::Value, "cannot add two dates", span);
                }
                match (lt, rt, op) {
                    (ScalarType::Date, ScalarType::Date, BinOp::Sub) => ScalarType::Number,
                    (ScalarType::Date, _, _) | (_, ScalarType::Date, BinOp::Add) => {
                        ScalarType::Date
                    }
                    _ => ScalarType::Number,
                }
            }
            BinOp::Mul | BinOp::Div | BinOp::Pow => ScalarType::Number,
            BinOp::Concat => ScalarType::Text,
            _ => ScalarType::Bool,
        };
        if !matches!(
            op,
            BinOp::Concat | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        ) && (lt == ScalarType::Text || rt == ScalarType::Text)
        {
            mask = mask.union(ErrMask::of(ErrorCode::Value));
        }
        match op {
            BinOp::Div => {
                if !matches!(as_lit_num(&r), Some(v) if v != 0.0) {
                    mask = mask.union(ErrMask::of(ErrorCode::Div0));
                }
            }
            BinOp::Pow => {
                mask = mask
                    .union(ErrMask::of(ErrorCode::Num))
                    .union(ErrMask::of(ErrorCode::Div0));
            }
            _ => {}
        }
        let mut ty = TypeInfo::scalar(scalar);
        ty.may_error = mask;
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Binary {
                op,
                lhs: Box::new(l),
                rhs: Box::new(r),
            },
            ty,
        )
        .with_span(span))
    }

    // ---------------------------------------------------------------- calls

    fn opt(args: &[Option<Node>], i: usize) -> Option<&Node> {
        args.get(i).and_then(|a| a.as_ref())
    }

    fn req(&mut self, name: &str, args: &[Option<Node>], i: usize, span: Span) -> Result<Expr> {
        match Self::opt(args, i) {
            Some(n) => self.bind(n),
            None => err(
                ErrorCode::Value,
                format!("{name}: argument {} is required", i + 1),
                span,
            ),
        }
    }

    fn opt_expr(&mut self, args: &[Option<Node>], i: usize) -> Result<Option<Expr>> {
        match Self::opt(args, i) {
            Some(n) => Ok(Some(self.bind(n)?)),
            None => Ok(None),
        }
    }

    fn arity(
        &self,
        name: &str,
        args: &[Option<Node>],
        min: usize,
        max: usize,
        span: Span,
    ) -> Result<()> {
        if args.len() < min || args.len() > max {
            let want = if min == max {
                format!("{min}")
            } else if max == MANY {
                format!("at least {min}")
            } else {
                format!("{min} to {max}")
            };
            return err(
                ErrorCode::Value,
                format!("{name} takes {want} argument(s), got {}", args.len()),
                span,
            );
        }
        Ok(())
    }

    fn related_aggregate(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity(
            name,
            args,
            if name == "SUMX" { 2 } else { 1 },
            if name == "SUMX" { 2 } else { 1 },
            span,
        )?;
        let node = Self::opt(args, 0)
            .ok_or_else(|| FormulaError::new(ErrorCode::Value, "related table required", span))?;
        let NodeKind::Call {
            name: call,
            args: related,
        } = &node.kind
        else {
            return err(ErrorCode::Value, "expected RELATEDTABLE(table)", span);
        };
        if !call.eq_ignore_ascii_case("RELATEDTABLE") {
            return err(ErrorCode::Value, "expected RELATEDTABLE(table)", span);
        }
        self.arity("RELATEDTABLE", related, 1, 1, span)?;
        let target = Self::opt(related, 0)
            .ok_or_else(|| FormulaError::new(ErrorCode::Ref, "table required", span))?;
        let table = match &target.kind {
            NodeKind::Name(t) => t.as_str(),
            NodeKind::Ref(r) => r.table.as_deref().unwrap_or(""),
            _ => return err(ErrorCode::Ref, "table required", span),
        };
        let target = self
            .catalog
            .resolve_table(None, table)
            .ok_or_else(|| FormulaError::new(ErrorCode::Ref, "unknown related table", span))?;
        let host = self
            .opts
            .current_table
            .and_then(|t| self.catalog.resolve_table(None, t))
            .ok_or_else(|| {
                FormulaError::new(ErrorCode::Ref, "RELATEDTABLE requires a current row", span)
            })?;
        let path = self
            .catalog
            .relationship_path(&host.sql_name, &target.sql_name)
            .ok_or_else(|| {
                FormulaError::new(ErrorCode::Ref, "no active relationship path", span)
            })?;
        let value = if name == "SUMX" {
            let e = self.req(name, args, 1, span)?;
            if e.ty.range.as_deref() != Some(&target.sql_name) {
                return err(
                    ErrorCode::Ref,
                    "SUMX expression must use the related table",
                    span,
                );
            }
            Some(Box::new(e))
        } else {
            None
        };
        let mut ty = TypeInfo::scalar(ScalarType::Number);
        ty.row = Some(host.sql_name);
        Ok(Expr::new(ExprKind::RelatedAggregate { value, path }, ty))
    }

    fn bind_call(&mut self, raw_name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        let name = raw_name.to_ascii_uppercase();
        let n = name.as_str();
        match n {
            "RELATED" => {
                self.arity(n, args, 1, 1, span)?;
                let value = self.req(n, args, 0, span)?;
                let ExprKind::Col { table, column, .. } = &value.kind else {
                    return err(ErrorCode::Ref, "RELATED requires a table column", span);
                };
                let host = self
                    .opts
                    .current_table
                    .and_then(|t| self.catalog.resolve_table(None, t))
                    .ok_or_else(|| {
                        FormulaError::new(ErrorCode::Ref, "RELATED requires a current row", span)
                    })?;
                let path = self
                    .catalog
                    .relationship_path(&host.sql_name, table)
                    .ok_or_else(|| {
                        FormulaError::new(ErrorCode::Ref, "no active relationship path", span)
                    })?;
                let mut ty = TypeInfo::scalar(value.ty.scalar);
                ty.nullable = true;
                ty.row = Some(host.sql_name);
                Ok(Expr::new(
                    ExprKind::Related {
                        column: column.clone(),
                        path,
                        current: true,
                    },
                    ty,
                ))
            }
            "COUNTROWS" | "SUMX" => self.related_aggregate(n, args, span),
            "ROWS" | "COLUMNS" => {
                self.arity(n, args, 1, 1, span)?;
                let node = Self::opt(args, 0)
                    .ok_or_else(|| FormulaError::new(ErrorCode::Value, "range required", span))?;
                let (table, count) = match self.bind_b(node)? {
                    Bound::Table(t) => (t.sql_name, t.cols.len()),
                    Bound::E(e) => (
                        e.ty.range.ok_or_else(|| {
                            FormulaError::new(ErrorCode::Value, "range required", span)
                        })?,
                        1,
                    ),
                };
                if n == "COLUMNS" {
                    return Ok(lit_num(count as f64));
                }
                Ok(Expr::new(
                    ExprKind::Aggregate(Box::new(Aggregate {
                        func: AggFunc::CountRows,
                        table,
                        arg: None,
                        arg2: None,
                        param: None,
                        filter: vec![],
                        ignore_empty: false,
                    })),
                    TypeInfo::scalar(ScalarType::Number),
                ))
            }
            "SUM" | "AVERAGE" | "MIN" | "MAX" | "COUNT" | "COUNTA" | "COUNTBLANK" => {
                if n == "SUM" && args.len() == 1 {
                    if let Some(Node {
                        kind: NodeKind::Call { name, args: inner },
                        ..
                    }) = Self::opt(args, 0)
                    {
                        if name == "__RELATEDCOLUMN" {
                            return self.related_aggregate("SUMX", inner, span);
                        }
                    }
                }
                self.basic_agg(n, args, span)
            }
            "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" | "COUNTIFS" | "SUMIF" | "AVERAGEIF"
            | "COUNTIF" | "MEANIFS" | "MEDIANIFS" | "MEDIANIF" | "MODEIFS" | "STDEVIFS"
            | "STDEV.S.IFS" | "VARIFS" | "PERCENTILEIFS" | "QUARTILEIFS" | "COUNTUNIQUEIFS"
            | "SUMPRODUCTIFS" => self.ifs(n, args, span),
            "MEDIAN" | "STDEV.S" | "STDEV" | "STDEV.P" | "STDEVP" | "VAR.S" | "VAR" | "VAR.P"
            | "VARP" | "PERCENTILE.INC" | "PERCENTILE" | "QUARTILE.INC" | "QUARTILE" | "CORREL" => {
                self.stat_agg(n, args, span)
            }
            "YOY" | "RUNNINGSUM" | "CUMSUM" | "MOVINGAVG" | "LAG" | "LEAD" | "PCTOFTOTAL"
            | "RANK.EQ" | "RANK.AVG" | "PERCENTRANK" => self.bind_window(n, args, span),
            "IF" => self.bind_if(args, span),
            "IFS" => self.bind_ifs(args, span),
            "SWITCH" => self.bind_switch(args, span),
            "IFERROR" | "IFNA" => {
                self.arity(n, args, 2, 2, span)?;
                let v = self.req(n, args, 0, span)?;
                let fb = self.req(n, args, 1, span)?;
                let (range, row) = merge_shape(&[&v, &fb], span)?;
                let na_only = n == "IFNA";
                let mut mask = fb.ty.may_error;
                if na_only {
                    mask = mask.union(ErrMask(v.ty.may_error.0 & !ErrorCode::Na.bit()));
                }
                let mut ty = TypeInfo::scalar(unify(v.ty.scalar, fb.ty.scalar));
                ty.nullable = v.ty.nullable || fb.ty.nullable;
                ty.may_error = mask;
                ty.range = range;
                ty.row = row;
                Ok(Expr::new(
                    ExprKind::Catch {
                        expr: Box::new(v),
                        fallback: Box::new(fb),
                        na_only,
                    },
                    ty,
                ))
            }
            "AND" | "OR" => self.bind_and_or(n, args, span),
            "LET" => self.bind_let(args, span),
            "CONCAT" | "CONCATENATE" => self.bind_concat(args, span),
            "TEXTJOIN" => self.bind_textjoin(args, span),
            "XLOOKUP" => self.bind_xlookup(args, span),
            "VLOOKUP" => self.bind_vlookup(args, span),
            "INDEX" => self.bind_index(args, span),
            "MATCH" => self.bind_match(args, span),
            "XMATCH" => self.bind_xmatch(args, span),
            _ => {
                if let Some(def) = SCALAR_FNS.iter().find(|d| d.name == n) {
                    return self.bind_scalar(def, args, span);
                }
                if matches!(
                    n,
                    "UNIQUE" | "FILTER" | "SORT" | "SORTBY" | "GROUPBY" | "XMATCH" | "LAMBDA"
                ) {
                    return err(ErrorCode::Name, format!("{n} is not supported yet"), span);
                }
                if let Some(u) = self.catalog.udf(raw_name) {
                    return self.bind_udf(&u, args, span);
                }
                let hint = match crate::error::closest(n, supported_functions()) {
                    Some(f) => {
                        format!(" Did you mean {f}? Check the spelling of the function name.")
                    }
                    None => " Check the spelling of the function name.".to_string(),
                };
                err(
                    ErrorCode::Name,
                    format!("unknown function '{raw_name}'.{hint}"),
                    span,
                )
            }
        }
    }

    /// Call of a catalog-registered scalar UDF: numeric in, numeric out, element-wise.
    fn bind_udf(&mut self, u: &crate::UdfSig, args: &[Option<Node>], span: Span) -> Result<Expr> {
        if args.len() != u.arity {
            return err(
                ErrorCode::Value,
                format!(
                    "{} takes {} argument(s), got {}",
                    u.name,
                    u.arity,
                    args.len()
                ),
                span,
            );
        }
        let mut bound = Vec::new();
        for (i, a) in args.iter().enumerate() {
            match a {
                Some(n) => bound.push(self.bind(n)?),
                None => {
                    return err(
                        ErrorCode::Value,
                        format!("{}: argument {} is required", u.name, i + 1),
                        span,
                    )
                }
            }
        }
        let refs: Vec<&Expr> = bound.iter().collect();
        let (range, row) = merge_shape(&refs, span)?;
        let mut ty = TypeInfo::scalar(ScalarType::Number);
        ty.nullable = true;
        ty.may_error = mask_of(&refs);
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Call {
                func: format!("UDF:{}", u.name),
                args: bound,
            },
            ty,
        ))
    }

    fn bind_scalar(&mut self, def: &FnDef, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity(def.name, args, def.min, def.max, span)?;
        let mut bound = Vec::new();
        for (i, a) in args.iter().enumerate() {
            match a {
                Some(n) => bound.push(self.bind(n)?),
                None => {
                    if matches!(def.name, "TEXT" | "DATEDIF") {
                        return err(
                            ErrorCode::Value,
                            format!("{}: argument {} is required", def.name, i + 1),
                            span,
                        );
                    }
                    bound.push(lit(Literal::Blank).with_span(span));
                }
            }
        }
        // static validation of constant-only arguments
        match def.name {
            "TEXT" => match as_lit_text(&bound[1]) {
                Some(fm) if textfmt::parse(fm).is_some() => {}
                Some(fm) => {
                    return err(
                        ErrorCode::Value,
                        format!("TEXT format \"{fm}\" is not supported yet"),
                        span,
                    )
                }
                None => {
                    return err(
                        ErrorCode::Value,
                        "TEXT needs a constant format string",
                        span,
                    )
                }
            },
            "DATEDIF" => match as_lit_text(&bound[2]).map(|s| s.to_ascii_uppercase()) {
                Some(u) if ["Y", "M", "D", "YM", "YD", "MD"].contains(&u.as_str()) => {}
                _ => {
                    return err(
                        ErrorCode::Num,
                        "DATEDIF unit must be one of \"Y\",\"M\",\"D\",\"YM\",\"YD\",\"MD\"",
                        span,
                    )
                }
            },
            "WEEKDAY" => {
                if let Some(t) = bound.get(1) {
                    if !matches!(as_lit_num(t), Some(v) if v == 1.0 || v == 2.0 || v == 3.0)
                        && !matches!(t.kind, ExprKind::Literal(Literal::Blank))
                    {
                        return err(
                            ErrorCode::Num,
                            "WEEKDAY return_type must be 1, 2 or 3",
                            span,
                        );
                    }
                }
            }
            "SUBSTITUTE" if bound.len() == 4 => {
                return err(
                    ErrorCode::Value,
                    "SUBSTITUTE with instance_num is not supported yet",
                    span,
                );
            }
            _ => {}
        }
        let refs: Vec<&Expr> = bound.iter().collect();
        let (range, row) = merge_shape(&refs, span)?;
        let mut mask = fn_mask(def.name);
        if !matches!(def.name, "ISERROR" | "ISNA") {
            mask = mask.union(mask_of(&refs));
        }
        let scalar = match def.ret {
            Ret::Num => ScalarType::Number,
            Ret::Text => ScalarType::Text,
            Ret::Bool => ScalarType::Bool,
            Ret::Date => ScalarType::Date,
        };
        let mut ty = TypeInfo::scalar(scalar);
        ty.may_error = mask;
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Call {
                func: def.name.to_string(),
                args: bound,
            },
            ty,
        ))
    }

    // ---------------------------------------------------------------- aggregates

    /// Bind args, expanding whole-table / column-range args into their columns.
    fn flat_args(&mut self, args: &[Option<Node>], span: Span, name: &str) -> Result<Vec<Expr>> {
        let mut out = Vec::new();
        for a in args {
            let Some(n) = a else {
                out.push(lit(Literal::Blank).with_span(span));
                continue;
            };
            match self.bind_b(n)? {
                Bound::E(e) => out.push(e),
                Bound::Table(t) => {
                    for c in &t.cols {
                        out.push(col_expr(&t.sql_name, c, ColCtx::Range).with_span(n.span));
                    }
                }
            }
        }
        if out.is_empty() {
            return err(
                ErrorCode::Value,
                format!("{name} needs at least one argument"),
                span,
            );
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn agg_node(
        &self,
        func: AggFunc,
        arg: Option<Expr>,
        arg2: Option<Expr>,
        param: Option<Expr>,
        mut filter: Vec<Predicate>,
        ignore_empty: bool,
        span: Span,
    ) -> Result<Expr> {
        let table = arg
            .as_ref()
            .and_then(|a| a.ty.range.clone())
            .or_else(|| filter.first().and_then(|p| p.subject.ty.range.clone()));
        let Some(table) = table else {
            return err(
                ErrorCode::Value,
                "aggregate needs a column range argument",
                span,
            );
        };
        for predicate in &mut filter {
            let subject = &mut predicate.subject;
            if let Some(other) = &subject.ty.range {
                if other != &table {
                    let path = self
                        .catalog
                        .relationship_path(&table, other)
                        .ok_or_else(|| {
                            FormulaError::new(
                                ErrorCode::Value,
                                "no active relationship path for criteria",
                                span,
                            )
                        })?;
                    let ExprKind::Col { column, .. } = &subject.kind else {
                        return err(ErrorCode::Value, "related criteria must be a column", span);
                    };
                    subject.kind = ExprKind::Related {
                        column: column.clone(),
                        path,
                        current: false,
                    };
                    subject.ty.range = Some(table.clone());
                }
            }
        }
        // all range parts must be from the same table; collect row dependency
        let mut parts: Vec<&Expr> = Vec::new();
        parts.extend(arg.iter());
        parts.extend(arg2.iter());
        for p in &filter {
            parts.push(&p.subject);
        }
        for p in &parts {
            if p.ty.range.as_deref() != Some(table.as_str()) {
                return err(
                    ErrorCode::Value,
                    "all ranges in an aggregate must be columns of the same table",
                    span,
                );
            }
        }
        let mut row: Option<String> = None;
        let mut mask = ErrMask::NONE;
        let mut scalar_parts: Vec<&Expr> = Vec::new();
        scalar_parts.extend(param.iter());
        for p in &filter {
            if let Criteria::Dynamic { expr, .. } = &p.crit {
                scalar_parts.push(expr);
            }
        }
        for p in parts.iter().chain(scalar_parts.iter()) {
            if let Some(r) = &p.ty.row {
                match &row {
                    Some(x) if x != r => {
                        return err(
                            ErrorCode::Value,
                            "mixed current-row references from different tables",
                            span,
                        )
                    }
                    _ => row = Some(r.clone()),
                }
            }
            mask = mask.union(p.ty.may_error);
        }
        for p in &scalar_parts {
            if p.ty.range.is_some() {
                return err(
                    ErrorCode::Value,
                    "criteria and parameters must be single values, not columns",
                    span,
                );
            }
        }
        let scalar = match func {
            AggFunc::Min | AggFunc::Max => match arg.as_ref().map(|a| a.ty.scalar) {
                Some(t @ (ScalarType::Date | ScalarType::DateTime)) => t,
                _ => ScalarType::Number,
            },
            AggFunc::And | AggFunc::Or => ScalarType::Bool,
            AggFunc::StringAgg => ScalarType::Text,
            _ => ScalarType::Number,
        };
        mask = mask.union(match func {
            AggFunc::Average
            | AggFunc::StdevS
            | AggFunc::StdevP
            | AggFunc::VarS
            | AggFunc::VarP
            | AggFunc::Correl => ErrMask::of(ErrorCode::Div0),
            AggFunc::Mode => ErrMask::of(ErrorCode::Na),
            AggFunc::Median | AggFunc::PercentileInc | AggFunc::QuartileInc => {
                ErrMask::of(ErrorCode::Num)
            }
            _ => ErrMask::NONE,
        });
        let mut ty = TypeInfo::scalar(scalar);
        ty.may_error = mask;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Aggregate(Box::new(Aggregate {
                func,
                table,
                arg,
                arg2,
                param,
                filter,
                ignore_empty,
            })),
            ty,
        )
        .with_span(span))
    }

    fn basic_agg(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        if args.is_empty() {
            return err(
                ErrorCode::Value,
                format!("{name} needs at least one argument"),
                span,
            );
        }
        let items = self.flat_args(args, span, name)?;
        let one = |v: f64| lit_num(v).with_span(span);
        match name {
            "COUNTBLANK" => {
                let mut acc: Option<Expr> = None;
                for it in items {
                    if it.ty.range.is_none() {
                        return err(ErrorCode::Value, "COUNTBLANK needs a column range", span);
                    }
                    let a = self.agg_node(
                        AggFunc::CountBlank,
                        Some(it),
                        None,
                        None,
                        vec![],
                        false,
                        span,
                    )?;
                    acc = Some(match acc {
                        None => a,
                        Some(p) => self.binary(BinOp::Add, p, a, span)?,
                    });
                }
                Ok(acc.unwrap())
            }
            "MIN" | "MAX" => {
                let func = if name == "MIN" {
                    AggFunc::Min
                } else {
                    AggFunc::Max
                };
                let mut parts = Vec::new();
                for it in items {
                    if it.ty.range.is_some() {
                        parts.push(self.agg_node(
                            func,
                            Some(it),
                            None,
                            None,
                            vec![],
                            false,
                            span,
                        )?);
                    } else {
                        parts.push(it);
                    }
                }
                if parts.len() == 1 {
                    return Ok(parts.pop().unwrap());
                }
                let refs: Vec<&Expr> = parts.iter().collect();
                let (range, row) = merge_shape(&refs, span)?;
                let mut ty = TypeInfo::scalar(ScalarType::Number);
                ty.may_error = mask_of(&refs);
                ty.range = range;
                ty.row = row;
                Ok(Expr::new(
                    ExprKind::Call {
                        func: if name == "MIN" { "LEAST" } else { "GREATEST" }.into(),
                        args: parts,
                    },
                    ty,
                ))
            }
            "AVERAGE" => {
                if items.len() == 1 && items[0].ty.range.is_some() {
                    let it = items.into_iter().next().unwrap();
                    return self.agg_node(
                        AggFunc::Average,
                        Some(it),
                        None,
                        None,
                        vec![],
                        false,
                        span,
                    );
                }
                let mut sum: Option<Expr> = None;
                let mut cnt: Option<Expr> = None;
                for it in items {
                    let (s, c) = if it.ty.range.is_some() {
                        (
                            self.agg_node(
                                AggFunc::Sum,
                                Some(it.clone()),
                                None,
                                None,
                                vec![],
                                false,
                                span,
                            )?,
                            self.agg_node(
                                AggFunc::Count,
                                Some(it),
                                None,
                                None,
                                vec![],
                                false,
                                span,
                            )?,
                        )
                    } else {
                        (it, one(1.0))
                    };
                    sum = Some(match sum {
                        None => s,
                        Some(p) => self.binary(BinOp::Add, p, s, span)?,
                    });
                    cnt = Some(match cnt {
                        None => c,
                        Some(p) => self.binary(BinOp::Add, p, c, span)?,
                    });
                }
                self.binary(BinOp::Div, sum.unwrap(), cnt.unwrap(), span)
            }
            _ => {
                let func = match name {
                    "SUM" => AggFunc::Sum,
                    "COUNT" => AggFunc::Count,
                    _ => AggFunc::CountA,
                };
                let mut acc: Option<Expr> = None;
                for it in items {
                    let part = if it.ty.range.is_some() {
                        self.agg_node(func, Some(it), None, None, vec![], false, span)?
                    } else if name == "SUM" {
                        it
                    } else {
                        let counts = name == "COUNTA"
                            || matches!(it.ty.scalar, ScalarType::Number | ScalarType::Date);
                        one(if counts { 1.0 } else { 0.0 })
                    };
                    acc = Some(match acc {
                        None => part,
                        Some(p) => self.binary(BinOp::Add, p, part, span)?,
                    });
                }
                Ok(acc.unwrap())
            }
        }
    }

    fn stat_agg(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        let (func, min, max) = match name {
            "MEDIAN" => (AggFunc::Median, 1, 1),
            "STDEV.S" | "STDEV" => (AggFunc::StdevS, 1, 1),
            "STDEV.P" | "STDEVP" => (AggFunc::StdevP, 1, 1),
            "VAR.S" | "VAR" => (AggFunc::VarS, 1, 1),
            "VAR.P" | "VARP" => (AggFunc::VarP, 1, 1),
            "PERCENTILE.INC" | "PERCENTILE" => (AggFunc::PercentileInc, 2, 2),
            "QUARTILE.INC" | "QUARTILE" => (AggFunc::QuartileInc, 2, 2),
            _ => (AggFunc::Correl, 2, 2),
        };
        self.arity(name, args, min, max, span)?;
        let a = self.req(name, args, 0, span)?;
        if a.ty.range.is_none() {
            return err(
                ErrorCode::Value,
                format!("{name} needs a column range as its first argument"),
                span,
            );
        }
        match func {
            AggFunc::Correl => {
                let b = self.req(name, args, 1, span)?;
                self.agg_node(func, Some(a), Some(b), None, vec![], false, span)
            }
            AggFunc::PercentileInc | AggFunc::QuartileInc => {
                let k = self.req(name, args, 1, span)?;
                if func == AggFunc::QuartileInc {
                    if let Some(q) = as_lit_num(&k) {
                        if !(0.0..=4.0).contains(&q) || q.fract() != 0.0 {
                            return err(
                                ErrorCode::Num,
                                "QUARTILE quart must be 0, 1, 2, 3 or 4",
                                span,
                            );
                        }
                    }
                }
                self.agg_node(func, Some(a), None, Some(k), vec![], false, span)
            }
            _ => self.agg_node(func, Some(a), None, None, vec![], false, span),
        }
    }

    fn bind_window(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        let ranked = matches!(name, "RANK.EQ" | "RANK.AVG" | "PERCENTRANK");
        let offset = matches!(name, "MOVINGAVG" | "LAG" | "LEAD");
        self.arity(
            name,
            args,
            if ranked || offset || name == "YOY" {
                2
            } else {
                1
            },
            if ranked || offset { 3 } else { 2 },
            span,
        )?;
        let mut bound = Vec::new();
        for i in 0..args.len() {
            bound.push(self.req(name, args, i, span)?);
        }
        let ri = if matches!(name, "RANK.EQ" | "RANK.AVG") {
            1
        } else {
            0
        };
        let range = &bound[ri];
        let scalar_rank = ranked && bound[1 - ri].ty.row.is_none();
        let host = if scalar_rank {
            TableInfo {
                sql_name: range.ty.range.clone().ok_or_else(|| {
                    FormulaError::new(
                        ErrorCode::Value,
                        "rank reference must be a numeric column",
                        span,
                    )
                })?,
                columns: vec![],
            }
        } else {
            self.opts
                .current_table
                .and_then(|t| self.catalog.resolve_table(None, t))
                .ok_or_else(|| {
                    FormulaError::new(
                        ErrorCode::Value,
                        "window helpers require a current table",
                        span,
                    )
                })?
        };
        if range.ty.range.as_deref() != Some(host.sql_name.as_str())
            || (!matches!(name, "LAG" | "LEAD") && range.ty.scalar != ScalarType::Number)
        {
            return err(
                ErrorCode::Value,
                "window value must be a numeric column of the current table",
                span,
            );
        }
        if name == "YOY" && !matches!(bound[1].ty.scalar, ScalarType::Date | ScalarType::DateTime) {
            return err(ErrorCode::Value, "YOY requires a date column", span);
        }
        if offset {
            let n = as_lit_num(&bound[1]).ok_or_else(|| {
                FormulaError::new(
                    ErrorCode::Value,
                    "window size must be a constant integer",
                    span,
                )
            })?;
            if n < 0.0
                || n.fract() != 0.0
                || n > i32::MAX as f64
                || (name == "MOVINGAVG" && n == 0.0)
            {
                return err(
                    ErrorCode::Value,
                    "window size must be a nonnegative integer (positive for MOVINGAVG)",
                    span,
                );
            }
        }
        for e in &bound {
            if let Some(table) = e.ty.range.as_ref().or(e.ty.row.as_ref()) {
                if table != &host.sql_name {
                    return err(
                        ErrorCode::Value,
                        "window columns must share the host table",
                        span,
                    );
                }
            }
        }
        if ranked {
            let vi = 1 - ri;
            if bound[vi].ty.range.is_some() {
                return err(ErrorCode::Value, "rank value must be a single value", span);
            }
            if let Some(order) = bound.get(2) {
                if name == "PERCENTRANK" {
                    if !as_lit_num(order)
                        .is_some_and(|n| (1. ..=15.).contains(&n) && n.fract() == 0.)
                    {
                        return err(
                            ErrorCode::Num,
                            "PERCENTRANK significance must be an integer in 1..15",
                            span,
                        );
                    }
                } else if as_lit_num(order).is_none() {
                    return err(
                        ErrorCode::Value,
                        "rank order must be a constant number; nonzero sorts ascending",
                        span,
                    );
                }
            }
        }
        let mut ty = TypeInfo::scalar(if matches!(name, "LAG" | "LEAD") {
            range.ty.scalar
        } else {
            ScalarType::Number
        });
        ty.row = if scalar_rank {
            None
        } else {
            Some(host.sql_name)
        };
        ty.nullable = true;
        if ranked {
            ty.may_error = ErrMask::of(ErrorCode::Na)
                .union(if name == "PERCENTRANK" {
                    ErrMask::of(ErrorCode::Num)
                } else {
                    ErrMask::NONE
                })
                .union(bound[1 - ri].ty.may_error);
        }

        Ok(Expr::new(
            ExprKind::Call {
                func: format!("WINDOW:{name}"),
                args: bound,
            },
            ty,
        ))
    }

    fn bind_criteria(&mut self, e: Expr, span: Span) -> Result<Criteria> {
        if e.ty.range.is_some() {
            return err(
                ErrorCode::Value,
                "a criterion must be a single value, not a column",
                span,
            );
        }
        match &e.kind {
            ExprKind::Literal(Literal::Text(s)) => {
                if !criteria::validate_text(s) {
                    return err(ErrorCode::Value, "invalid criteria; use text, >10, 10..20, >=10,<20, North|South, or last 30 days", span);
                }
                return Ok(criteria::parse_text(s));
            }
            ExprKind::Literal(Literal::Number(n)) => {
                return Ok(Criteria::Cmp {
                    op: CmpOp::Eq,
                    operand: CritOperand::Number(*n),
                })
            }
            ExprKind::Literal(Literal::Bool(b)) => {
                return Ok(Criteria::Cmp {
                    op: CmpOp::Eq,
                    operand: CritOperand::Bool(*b),
                })
            }
            ExprKind::Literal(Literal::Blank) => {
                return Ok(Criteria::Cmp {
                    op: CmpOp::Eq,
                    operand: CritOperand::Number(0.0),
                })
            }
            ExprKind::Binary {
                op: BinOp::Concat,
                lhs,
                rhs,
            } => {
                if let Some(op) = as_lit_text(lhs).and_then(criteria::is_pure_op) {
                    return Ok(Criteria::Dynamic {
                        op,
                        expr: rhs.clone(),
                    });
                }
            }
            _ => {}
        }
        Ok(Criteria::Dynamic {
            op: CmpOp::Eq,
            expr: Box::new(e),
        })
    }

    fn ifs(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        let (func, value, pairs_from, single): (AggFunc, bool, usize, bool) = match name {
            "SUMIFS" => (AggFunc::Sum, true, 1, false),
            "AVERAGEIFS" | "MEANIFS" => (AggFunc::Average, true, 1, false),
            "MEDIANIFS" => (AggFunc::Median, true, 1, false),
            "MEDIANIF" => (AggFunc::Median, false, 0, true),
            "MODEIFS" => (AggFunc::Mode, true, 1, false),
            "STDEVIFS" | "STDEV.S.IFS" => (AggFunc::StdevS, true, 1, false),
            "VARIFS" => (AggFunc::VarS, true, 1, false),
            "PERCENTILEIFS" => (AggFunc::PercentileInc, true, 2, false),
            "QUARTILEIFS" => (AggFunc::QuartileInc, true, 2, false),
            "COUNTUNIQUEIFS" => (AggFunc::CountUnique, true, 1, false),
            "SUMPRODUCTIFS" => (AggFunc::SumProduct, true, 2, false),
            "MAXIFS" => (AggFunc::Max, true, 1, false),
            "MINIFS" => (AggFunc::Min, true, 1, false),
            "COUNTIFS" => (AggFunc::CountRows, false, 0, false),
            "SUMIF" => (AggFunc::Sum, false, 0, true),
            "AVERAGEIF" => (AggFunc::Average, false, 0, true),
            _ => (AggFunc::CountRows, false, 0, true), // COUNTIF
        };
        let mut value_expr: Option<Expr> = None;
        let mut pairs: Vec<(Expr, Expr)> = Vec::new();
        if single {
            let max = if name == "COUNTIF" { 2 } else { 3 };
            self.arity(name, args, 2, max, span)?;
            let range = self.req(name, args, 0, span)?;
            let crit = self.req(name, args, 1, span)?;
            if name != "COUNTIF" {
                value_expr = Some(match self.opt_expr(args, 2)? {
                    Some(v) => v,
                    None => range.clone(),
                });
            }
            pairs.push((range, crit));
        } else {
            let min = pairs_from + 2;
            self.arity(name, args, min, MANY, span)?;
            if !(args.len() - pairs_from).is_multiple_of(2) {
                return err(
                    ErrorCode::Value,
                    format!("{name} needs range/criteria pairs"),
                    span,
                );
            }
            if value {
                value_expr = Some(self.req(name, args, 0, span)?);
            }
            let mut i = pairs_from;
            while i + 1 < args.len() {
                let r = self.req(name, args, i, span)?;
                let c = self.req(name, args, i + 1, span)?;
                pairs.push((r, c));
                i += 2;
            }
        }
        if let Some(v) = &value_expr {
            if v.ty.range.is_none() {
                return err(
                    ErrorCode::Value,
                    format!("{name}: the value range must be a table column"),
                    span,
                );
            }
        }
        let mut filter = Vec::new();
        for (r, c) in pairs {
            if r.ty.range.is_none() {
                return err(
                    ErrorCode::Value,
                    format!("{name}: criteria range must be a table column"),
                    span,
                );
            }
            let crit = self.bind_criteria(c, span)?;
            filter.push(Predicate { subject: r, crit });
        }
        let (arg2, param) = match func {
            AggFunc::SumProduct => (Some(self.req(name, args, 1, span)?), None),
            AggFunc::PercentileInc | AggFunc::QuartileInc => {
                (None, Some(self.req(name, args, 1, span)?))
            }
            _ => (None, None),
        };
        self.agg_node(func, value_expr, arg2, param, filter, false, span)
    }

    // ---------------------------------------------------------------- control flow

    fn unify_branches(&self, exprs: &[&Expr]) -> (ScalarType, bool) {
        let mut t = ScalarType::Blank;
        let mut nullable = false;
        for e in exprs {
            t = unify(t, e.ty.scalar);
            nullable |= e.ty.nullable;
        }
        (t, nullable)
    }

    fn cond_node(
        &self,
        branches: Vec<(Expr, Expr)>,
        otherwise: Option<Expr>,
        na_if_none: bool,
        span: Span,
    ) -> Result<Expr> {
        let mut all: Vec<&Expr> = Vec::new();
        for (c, r) in &branches {
            all.push(c);
            all.push(r);
        }
        if let Some(o) = &otherwise {
            all.push(o);
        }
        let (range, row) = merge_shape(&all, span)?;
        let mut results: Vec<&Expr> = branches.iter().map(|(_, r)| r).collect();
        if let Some(o) = &otherwise {
            results.push(o);
        }
        let (scalar, mut nullable) = self.unify_branches(&results);
        if otherwise.is_none() {
            nullable = true;
        }
        let mut mask = mask_of(&all);
        if na_if_none {
            mask = mask.union(ErrMask::of(ErrorCode::Na));
        }
        let mut ty = TypeInfo::scalar(scalar);
        ty.nullable = nullable;
        ty.may_error = mask;
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Cond {
                branches,
                otherwise: otherwise.map(Box::new),
                na_if_none,
            },
            ty,
        )
        .with_span(span))
    }

    fn bind_if(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("IF", args, 2, 3, span)?;
        let c = self.req("IF", args, 0, span)?;
        let a = match self.opt_expr(args, 1)? {
            Some(a) => a,
            None => lit_num(0.0).with_span(span),
        };
        let b = match args.len() {
            3 => Some(match self.opt_expr(args, 2)? {
                Some(b) => b,
                None => lit_num(0.0).with_span(span),
            }),
            _ => {
                if a.ty.scalar == ScalarType::Bool {
                    Some(lit(Literal::Bool(false)).with_span(span))
                } else {
                    None
                }
            }
        };
        self.cond_node(vec![(c, a)], b, false, span)
    }

    fn bind_ifs(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("IFS", args, 2, MANY, span)?;
        if !args.len().is_multiple_of(2) {
            return err(ErrorCode::Value, "IFS needs condition/value pairs", span);
        }
        let mut branches = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let c = self.req("IFS", args, i, span)?;
            let v = self.req("IFS", args, i + 1, span)?;
            branches.push((c, v));
            i += 2;
        }
        self.cond_node(branches, None, true, span)
    }

    fn bind_switch(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("SWITCH", args, 3, MANY, span)?;
        let subject = self.req("SWITCH", args, 0, span)?;
        let rest = args.len() - 1;
        let has_default = rest % 2 == 1;
        let pairs = rest / 2;
        let mut branches = Vec::new();
        for p in 0..pairs {
            let v = self.req("SWITCH", args, 1 + 2 * p, span)?;
            let r = self.req("SWITCH", args, 2 + 2 * p, span)?;
            let cond = self.binary(BinOp::Eq, subject.clone(), v, span)?;
            branches.push((cond, r));
        }
        let def = if has_default {
            Some(self.req("SWITCH", args, args.len() - 1, span)?)
        } else {
            None
        };
        let na = def.is_none();
        self.cond_node(branches, def, na, span)
    }

    fn bind_and_or(&mut self, name: &str, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity(name, args, 1, MANY, span)?;
        let items = self.flat_args(args, span, name)?;
        let func = if name == "AND" {
            AggFunc::And
        } else {
            AggFunc::Or
        };
        let mut parts = Vec::new();
        for it in items {
            if it.ty.range.is_some() {
                parts.push(self.agg_node(func, Some(it), None, None, vec![], false, span)?);
            } else {
                parts.push(it);
            }
        }
        let refs: Vec<&Expr> = parts.iter().collect();
        let (range, row) = merge_shape(&refs, span)?;
        let mut ty = TypeInfo::scalar(ScalarType::Bool);
        ty.may_error = mask_of(&refs);
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Call {
                func: name.to_string(),
                args: parts,
            },
            ty,
        ))
    }

    fn bind_let(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("LET", args, 3, MANY, span)?;
        if args.len().is_multiple_of(2) {
            return err(
                ErrorCode::Value,
                "LET needs name/value pairs followed by a result expression",
                span,
            );
        }
        let depth = self.scopes.len();
        let mut i = 0;
        while i + 1 < args.len() {
            let name = match Self::opt(args, i).map(|n| &n.kind) {
                Some(NodeKind::Name(n)) => n.clone(),
                _ => {
                    return err(
                        ErrorCode::Name,
                        "LET variable names must be plain identifiers",
                        span,
                    )
                }
            };
            let value = match Self::opt(args, i + 1) {
                Some(n) => self.bind_b(n),
                None => err(ErrorCode::Value, "LET value is required", span),
            };
            let value = match value {
                Ok(v) => v,
                Err(e) => {
                    self.scopes.truncate(depth);
                    return Err(e);
                }
            };
            self.scopes.push((name.to_lowercase(), value));
            i += 2;
        }
        let body = match Self::opt(args, args.len() - 1) {
            Some(n) => self.bind(n),
            None => err(ErrorCode::Value, "LET result expression is required", span),
        };
        self.scopes.truncate(depth);
        body
    }

    // ---------------------------------------------------------------- text aggregates

    fn bind_concat(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("CONCAT", args, 1, MANY, span)?;
        let items = self.flat_args(args, span, "CONCAT")?;
        let mut parts = Vec::new();
        for it in items {
            if it.ty.range.is_some() {
                parts.push(self.agg_node(
                    AggFunc::StringAgg,
                    Some(it),
                    None,
                    Some(lit(Literal::Text(String::new())).with_span(span)),
                    vec![],
                    false,
                    span,
                )?);
            } else {
                parts.push(it);
            }
        }
        let refs: Vec<&Expr> = parts.iter().collect();
        let (range, row) = merge_shape(&refs, span)?;
        let mut ty = TypeInfo::scalar(ScalarType::Text);
        ty.may_error = mask_of(&refs);
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Call {
                func: "CONCAT".into(),
                args: parts,
            },
            ty,
        ))
    }

    fn bind_textjoin(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("TEXTJOIN", args, 3, MANY, span)?;
        let delim = self.req("TEXTJOIN", args, 0, span)?;
        let ign = self.req("TEXTJOIN", args, 1, span)?;
        let Some(ignore_empty) = as_lit_bool(&ign) else {
            return err(
                ErrorCode::Value,
                "TEXTJOIN ignore_empty must be TRUE or FALSE",
                span,
            );
        };
        let items = self.flat_args(&args[2..], span, "TEXTJOIN")?;
        let mut parts = vec![
            delim.clone(),
            lit(Literal::Bool(ignore_empty)).with_span(span),
        ];
        for it in items {
            if it.ty.range.is_some() {
                parts.push(self.agg_node(
                    AggFunc::StringAgg,
                    Some(it),
                    None,
                    Some(delim.clone()),
                    vec![],
                    ignore_empty,
                    span,
                )?);
            } else {
                parts.push(it);
            }
        }
        let refs: Vec<&Expr> = parts.iter().collect();
        let (range, row) = merge_shape(&refs, span)?;
        let mut ty = TypeInfo::scalar(ScalarType::Text);
        ty.may_error = mask_of(&refs);
        ty.range = range;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Call {
                func: "TEXTJOIN".into(),
                args: parts,
            },
            ty,
        ))
    }

    // ---------------------------------------------------------------- lookups

    #[allow(clippy::too_many_arguments)]
    fn lookup_node(
        &self,
        kind: LookupKind,
        key: Expr,
        key_col: Option<Expr>,
        ret: Option<Expr>,
        not_found: Option<Expr>,
        match_mode: i8,
        search_mode: i8,
        span: Span,
    ) -> Result<Expr> {
        let table = ret
            .as_ref()
            .and_then(|r| r.ty.range.clone())
            .or_else(|| key_col.as_ref().and_then(|r| r.ty.range.clone()));
        let Some(table) = table else {
            return err(
                ErrorCode::Value,
                "lookup needs table column arguments",
                span,
            );
        };
        for c in key_col.iter().chain(ret.iter()) {
            if c.ty.range.as_deref() != Some(table.as_str()) {
                return err(
                    ErrorCode::Value,
                    "lookup arrays must be columns of the same table",
                    span,
                );
            }
        }
        if key.ty.range.is_some() || not_found.as_ref().is_some_and(|n| n.ty.range.is_some()) {
            return err(
                ErrorCode::Value,
                "lookup value must be a single value",
                span,
            );
        }
        let mut row: Option<String> = None;
        let mut mask = ErrMask::NONE;
        let outer: Vec<&Expr> = std::iter::once(&key).chain(not_found.iter()).collect();
        for p in outer
            .iter()
            .chain(key_col.iter().chain(ret.iter()).collect::<Vec<_>>().iter())
        {
            if let Some(r) = &p.ty.row {
                match &row {
                    Some(x) if x != r => {
                        return err(
                            ErrorCode::Value,
                            "mixed current-row references from different tables",
                            span,
                        )
                    }
                    _ => row = Some(r.clone()),
                }
            }
            mask = mask.union(p.ty.may_error);
        }
        let (scalar, mut nullable) = match kind {
            LookupKind::Match => (ScalarType::Number, false),
            _ => {
                let r = ret.as_ref().map(|r| r.ty.scalar).unwrap_or(ScalarType::Any);
                match &not_found {
                    Some(nf) => (unify(r, nf.ty.scalar), true),
                    None => (r, true),
                }
            }
        };
        if kind == LookupKind::Match {
            nullable = false;
        }
        match kind {
            LookupKind::Index => mask = mask.union(ErrMask::of(ErrorCode::Ref)),
            _ => {
                if not_found.is_none() {
                    mask = mask.union(ErrMask::of(ErrorCode::Na));
                }
            }
        }
        let mut ty = TypeInfo::scalar(scalar);
        ty.nullable = nullable;
        ty.may_error = mask;
        ty.row = row;
        Ok(Expr::new(
            ExprKind::Lookup(Box::new(Lookup {
                kind,
                table,
                key,
                key_col,
                ret,
                not_found,
                match_mode,
                search_mode,
            })),
            ty,
        )
        .with_span(span))
    }

    fn bind_xmatch(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("XMATCH", args, 2, 4, span)?;
        let key = self.req("XMATCH", args, 0, span)?;
        let arr = self.req("XMATCH", args, 1, span)?;
        let mm = match self.opt_expr(args, 2)? {
            None => 0,
            Some(e) => match as_lit_num(&e) {
                Some(v) if [-1., 0., 1., 2.].contains(&v) => v as i8,
                _ => {
                    return err(
                        ErrorCode::Value,
                        "XMATCH match_mode must be -1, 0, 1 or 2",
                        span,
                    )
                }
            },
        };
        let sm = match self.opt_expr(args, 3)? {
            None => 1,
            Some(e) => match as_lit_num(&e) {
                Some(v) if [-2., -1., 1., 2.].contains(&v) => {
                    if v < 0. {
                        -1
                    } else {
                        1
                    }
                }
                _ => {
                    return err(
                        ErrorCode::Value,
                        "XMATCH search_mode must be -2, -1, 1 or 2",
                        span,
                    )
                }
            },
        };
        self.lookup_node(LookupKind::Match, key, Some(arr), None, None, mm, sm, span)
    }

    fn bind_xlookup(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("XLOOKUP", args, 3, 6, span)?;
        let key = self.req("XLOOKUP", args, 0, span)?;
        let arr = self.req("XLOOKUP", args, 1, span)?;
        let ret = self.req("XLOOKUP", args, 2, span)?;
        if arr.ty.range.is_none() || ret.ty.range.is_none() {
            return err(
                ErrorCode::Value,
                "XLOOKUP arrays must be table columns",
                span,
            );
        }
        let nf = self.opt_expr(args, 3)?;
        let mm = match self.opt_expr(args, 4)? {
            None => 0,
            Some(e) => match as_lit_num(&e) {
                Some(v) if v == 0.0 || v == -1.0 || v == 1.0 || v == 2.0 => v as i8,
                _ => {
                    return err(
                        ErrorCode::Value,
                        "XLOOKUP match_mode must be a constant 0, -1, 1 or 2",
                        span,
                    )
                }
            },
        };
        let sm = match self.opt_expr(args, 5)? {
            None => 1,
            Some(e) => match as_lit_num(&e) {
                Some(v) if [-2., -1., 1., 2.].contains(&v) => {
                    if v < 0. {
                        -1
                    } else {
                        1
                    }
                }
                _ => {
                    return err(
                        ErrorCode::Value,
                        "XLOOKUP search_mode must be a constant 1, -1, 2 or -2",
                        span,
                    )
                }
            },
        };
        self.lookup_node(
            LookupKind::Find,
            key,
            Some(arr),
            Some(ret),
            nf,
            mm,
            sm,
            span,
        )
    }

    fn bind_vlookup(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("VLOOKUP", args, 3, 4, span)?;
        let key = self.req("VLOOKUP", args, 0, span)?;
        let tbl = match Self::opt(args, 1) {
            Some(n) => self.bind_b(n)?,
            None => return err(ErrorCode::Value, "VLOOKUP table is required", span),
        };
        let Bound::Table(t) = tbl else {
            return err(
                ErrorCode::Value,
                "VLOOKUP table_array must be a table or a column range such as Table1[[A]:[C]]",
                span,
            );
        };
        let idx = self.req("VLOOKUP", args, 2, span)?;
        let Some(i) = as_lit_num(&idx) else {
            return err(
                ErrorCode::Value,
                "VLOOKUP col_index_num must be a constant",
                span,
            );
        };
        if i < 1.0 || i.fract() != 0.0 || i as usize > t.cols.len() {
            return err(
                ErrorCode::Ref,
                format!(
                    "VLOOKUP col_index_num {i} is outside the table ({} column(s))",
                    t.cols.len()
                ),
                span,
            );
        }
        let approx = match self.opt_expr(args, 3)? {
            None => true,
            Some(e) => match as_lit_bool(&e) {
                Some(b) => b,
                None => {
                    return err(
                        ErrorCode::Value,
                        "VLOOKUP range_lookup must be TRUE or FALSE",
                        span,
                    )
                }
            },
        };
        let tbl_span = Self::opt(args, 1).map(|n| n.span).unwrap_or(span);
        let key_col = col_expr(&t.sql_name, &t.cols[0], ColCtx::Range).with_span(tbl_span);
        let ret = col_expr(&t.sql_name, &t.cols[i as usize - 1], ColCtx::Range).with_span(tbl_span);
        self.lookup_node(
            LookupKind::Find,
            key,
            Some(key_col),
            Some(ret),
            None,
            if approx { -1 } else { 0 },
            1,
            span,
        )
    }

    fn bind_index(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("INDEX", args, 2, 3, span)?;
        let arr = match Self::opt(args, 0) {
            Some(n) => self.bind_b(n)?,
            None => return err(ErrorCode::Value, "INDEX array is required", span),
        };
        let row = self.req("INDEX", args, 1, span)?;
        let ret = match arr {
            Bound::E(e) => {
                if e.ty.range.is_none() {
                    return err(ErrorCode::Value, "INDEX array must be a table column", span);
                }
                e
            }
            Bound::Table(t) => {
                let ci = if t.cols.len() == 1 && args.len() == 2 {
                    1.0
                } else {
                    match self.opt_expr(args, 2)?.as_ref().and_then(as_lit_num) {
                        Some(v) => v,
                        None => {
                            return err(
                                ErrorCode::Value,
                                "INDEX on a multi-column table needs a constant column number",
                                span,
                            )
                        }
                    }
                };
                if ci < 1.0 || ci.fract() != 0.0 || ci as usize > t.cols.len() {
                    return err(
                        ErrorCode::Ref,
                        "INDEX column number is outside the table",
                        span,
                    );
                }
                let arr_span = Self::opt(args, 0).map(|n| n.span).unwrap_or(span);
                col_expr(&t.sql_name, &t.cols[ci as usize - 1], ColCtx::Range).with_span(arr_span)
            }
        };
        self.lookup_node(LookupKind::Index, row, None, Some(ret), None, 0, 1, span)
    }

    fn bind_match(&mut self, args: &[Option<Node>], span: Span) -> Result<Expr> {
        self.arity("MATCH", args, 2, 3, span)?;
        let key = self.req("MATCH", args, 0, span)?;
        let arr = self.req("MATCH", args, 1, span)?;
        if arr.ty.range.is_none() {
            return err(
                ErrorCode::Value,
                "MATCH lookup_array must be a table column",
                span,
            );
        }
        let mm = match self.opt_expr(args, 2)? {
            None => -1,
            Some(e) => match as_lit_num(&e) {
                Some(0.0) => 0,
                Some(1.0) => -1,
                Some(-1.0) => 1,
                _ => {
                    return err(
                        ErrorCode::Value,
                        "MATCH match_type must be a constant 0, 1 or -1",
                        span,
                    )
                }
            },
        };
        let mm = if mm == 0 && as_lit_text(&key).is_some_and(|s| s.contains(['*', '?', '~'])) {
            2
        } else {
            mm
        };
        self.lookup_node(LookupKind::Match, key, Some(arr), None, None, mm, 1, span)
    }
}

fn col_index(info: &TableInfo, name: &str, span: Span) -> Result<usize> {
    let lname = name.to_lowercase();
    info.columns
        .iter()
        .position(|c| c.name.to_lowercase() == lname)
        .ok_or_else(|| {
            FormulaError::new(
                ErrorCode::Ref,
                format!(
                    "column '{name}' not found in table {} (have: {}).{}",
                    info.sql_name,
                    info.columns
                        .iter()
                        .map(|c| c.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    match crate::error::closest(name, info.columns.iter().map(|c| c.name.as_str()))
                    {
                        Some(c) => format!(" Did you mean [{c}]?"),
                        None => " Check the column name (names with spaces go in brackets).".into(),
                    }
                ),
                span,
            )
        })
}

fn find_col(info: &TableInfo, name: &str, span: Span) -> Result<ColumnInfo> {
    Ok(info.columns[col_index(info, name, span)?].clone())
}

fn col_expr(table: &str, col: &ColumnInfo, ctx: ColCtx) -> Expr {
    let mut ty = TypeInfo::scalar(col.ty);
    ty.nullable = true;
    match ctx {
        ColCtx::Range => ty.range = Some(table.to_string()),
        ColCtx::Current => ty.row = Some(table.to_string()),
    }
    Expr::new(
        ExprKind::Col {
            table: table.to_string(),
            column: col.name.clone(),
            ctx,
        },
        ty,
    )
}
