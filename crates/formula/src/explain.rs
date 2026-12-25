//! Deterministic plain-English explanation generated directly from the typed formula IR.
//!
//! Each emitted [`ExplainPhrase`] carries the byte span of its corresponding IR subexpression so
//! editors can highlight the exact formula text when hovering a phrase.

use serde::{Deserialize, Serialize};

use crate::ir::{
    AggFunc, Aggregate, BinOp, CmpOp, ColCtx, CritOperand, Criteria, Expr, ExprKind, Literal,
    Lookup, LookupKind, Predicate, UnOp,
};
use crate::util::fmt_num;

/// One fragment of a plain-English formula explanation, linked back to a source byte span.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplainPhrase {
    pub text: String,
    pub span: Option<(usize, usize)>,
}

impl ExplainPhrase {
    fn new(text: impl Into<String>, span: Option<(usize, usize)>) -> Self {
        Self {
            text: text.into(),
            span,
        }
    }
}

/// Convert a bound formula IR expression into a sequence of plain-English phrases with source spans.
pub fn explain_text(expr: &Expr) -> Vec<ExplainPhrase> {
    let mut out = Vec::new();
    emit_expr(expr, &mut out, false);
    out
}

/// Strip SQL double-quote delimiters from a table identifier for display.
pub(crate) fn clean_table_name(sql_name: &str) -> String {
    let trimmed = sql_name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quote && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quote = !in_quote;
                }
            }
            '.' if !in_quote => {
                parts.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    parts.join(".")
}

fn push(out: &mut Vec<ExplainPhrase>, text: impl Into<String>, span: Option<(usize, usize)>) {
    let text = text.into();
    if !text.is_empty() {
        out.push(ExplainPhrase::new(text, span));
    }
}

fn needs_parens(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Binary { .. } | ExprKind::Cond { .. } | ExprKind::Catch { .. }
    )
}

fn emit_expr(expr: &Expr, out: &mut Vec<ExplainPhrase>, paren_if_compound: bool) {
    let wrap = paren_if_compound && needs_parens(expr);
    if wrap {
        push(out, "(", expr.span);
    }
    match &expr.kind {
        ExprKind::Literal(l) => emit_literal(l, expr.span, out),
        ExprKind::Col { table, column, ctx } => {
            let text = match ctx {
                ColCtx::Current => format!("this row's {column}"),
                ColCtx::Range => format!("{}[{column}]", clean_table_name(table)),
            };
            push(out, text, expr.span);
        }
        ExprKind::Error(code) => push(out, format!("error {code}"), expr.span),
        ExprKind::Unary { op, arg } => match op {
            UnOp::Neg => {
                push(out, "negative ", expr.span);
                emit_expr(arg, out, true);
            }
            UnOp::Percent => {
                emit_expr(arg, out, true);
                push(out, " percent", expr.span);
            }
            UnOp::Plus => emit_expr(arg, out, paren_if_compound),
        },
        ExprKind::Binary { op, lhs, rhs } => {
            let wrap_child = matches!(op, BinOp::Mul | BinOp::Div | BinOp::Pow);
            emit_expr(lhs, out, wrap_child);
            let op_words = match op {
                BinOp::Add => " plus ",
                BinOp::Sub => " minus ",
                BinOp::Mul => " times ",
                BinOp::Div => " divided by ",
                BinOp::Pow => " to the power of ",
                BinOp::Concat => " combined with ",
                BinOp::Eq => " equals ",
                BinOp::Ne => " does not equal ",
                BinOp::Lt => " is less than ",
                BinOp::Le => " is at most ",
                BinOp::Gt => " is greater than ",
                BinOp::Ge => " is at least ",
            };
            push(out, op_words, expr.span);
            emit_expr(rhs, out, wrap_child);
        }
        ExprKind::Cond {
            branches,
            otherwise,
            na_if_none,
        } => {
            for (i, (cond, val)) in branches.iter().enumerate() {
                if i == 0 {
                    push(out, "If ", expr.span);
                } else {
                    push(out, "; otherwise if ", expr.span);
                }
                emit_expr(cond, out, false);
                push(out, ", then ", expr.span);
                emit_expr(val, out, false);
            }
            if let Some(alt) = otherwise {
                let sep = if branches.len() > 1 {
                    "; otherwise "
                } else {
                    ", otherwise "
                };
                push(out, sep, expr.span);
                emit_expr(alt, out, false);
            } else if *na_if_none {
                let sep = if branches.len() > 1 {
                    "; otherwise #N/A"
                } else {
                    ", otherwise #N/A"
                };
                push(out, sep, expr.span);
            } else {
                push(out, ", otherwise blank", expr.span);
            }
        }
        ExprKind::Catch {
            expr: inner,
            fallback,
            na_only,
        } => {
            emit_expr(inner, out, false);
            let words = if *na_only {
                ", or if #N/A then "
            } else {
                ", or on error then "
            };
            push(out, words, expr.span);
            emit_expr(fallback, out, false);
        }
        ExprKind::Aggregate(a) => emit_aggregate(a, expr.span, out),
        ExprKind::Lookup(l) => emit_lookup(l, expr.span, out),
        ExprKind::Related { column, path, .. } => {
            let tbl = path
                .last()
                .map(|h| clean_table_name(&h.table))
                .unwrap_or_default();
            push(out, format!("related {column} from {tbl}"), expr.span);
        }
        ExprKind::RelatedAggregate { value, path } => {
            let tbl = path
                .last()
                .map(|h| clean_table_name(&h.table))
                .unwrap_or_default();
            if let Some(v) = value {
                push(out, "sum of ", expr.span);
                emit_col_or_expr(v, out);
                push(out, format!(" across related {tbl}"), expr.span);
            } else {
                push(out, format!("count of related rows in {tbl}"), expr.span);
            }
        }
        ExprKind::Call { func, args } => emit_call(func, args, expr.span, out),
        ExprKind::Sql(sql) => push(out, format!("SQL expression ({sql})"), expr.span),
    }
    if wrap {
        push(out, ")", expr.span);
    }
}

fn emit_literal(l: &Literal, span: Option<(usize, usize)>, out: &mut Vec<ExplainPhrase>) {
    let text = match l {
        Literal::Number(n) => fmt_num(*n),
        Literal::Text(s) => format!("\"{s}\""),
        Literal::Bool(true) => "true".to_string(),
        Literal::Bool(false) => "false".to_string(),
        Literal::Blank => "blank".to_string(),
    };
    push(out, text, span);
}

fn emit_col_or_expr(expr: &Expr, out: &mut Vec<ExplainPhrase>) {
    match &expr.kind {
        ExprKind::Col { column, .. } => push(out, column.clone(), expr.span),
        ExprKind::Related { column, path, .. } => {
            let tbl = path
                .last()
                .map(|h| clean_table_name(&h.table))
                .unwrap_or_default();
            if tbl.is_empty() {
                push(out, column.clone(), expr.span);
            } else {
                push(out, format!("{tbl}[{column}]"), expr.span);
            }
        }
        _ => emit_expr(expr, out, false),
    }
}

fn emit_aggregate(a: &Aggregate, span: Option<(usize, usize)>, out: &mut Vec<ExplainPhrase>) {
    let table = clean_table_name(&a.table);
    match a.func {
        AggFunc::CountRows => {
            push(out, format!("Count of rows in {table}"), span);
        }
        AggFunc::SumProduct => {
            push(out, "Sum of products of ", span);
            if let Some(arg) = &a.arg {
                emit_col_or_expr(arg, out);
            }
            if let Some(arg2) = &a.arg2 {
                push(out, " and ", span);
                emit_col_or_expr(arg2, out);
            }
            push(out, format!(" in {table}"), span);
        }
        AggFunc::Correl => {
            push(out, "Correlation between ", span);
            if let Some(arg) = &a.arg {
                emit_col_or_expr(arg, out);
            }
            if let Some(arg2) = &a.arg2 {
                push(out, " and ", span);
                emit_col_or_expr(arg2, out);
            }
            push(out, format!(" in {table}"), span);
        }
        AggFunc::PercentileInc | AggFunc::QuartileInc => {
            let label = if a.func == AggFunc::PercentileInc {
                "Percentile "
            } else {
                "Quartile "
            };
            push(out, label, span);
            if let Some(p) = &a.param {
                emit_expr(p, out, false);
                push(out, " of ", span);
            }
            if let Some(arg) = &a.arg {
                emit_col_or_expr(arg, out);
            }
            push(out, format!(" in {table}"), span);
        }
        _ => {
            let verb = match a.func {
                AggFunc::Sum => "Sum of ",
                AggFunc::Average => "Average of ",
                AggFunc::Min => "Minimum of ",
                AggFunc::Max => "Maximum of ",
                AggFunc::Count => "Count of numeric ",
                AggFunc::CountA => "Count of non-empty ",
                AggFunc::CountBlank => "Count of blank ",
                AggFunc::Median => "Median of ",
                AggFunc::Mode => "Most frequent ",
                AggFunc::CountUnique => "Count of unique ",
                AggFunc::StdevS => "Sample standard deviation of ",
                AggFunc::StdevP => "Population standard deviation of ",
                AggFunc::VarS => "Sample variance of ",
                AggFunc::VarP => "Population variance of ",
                AggFunc::And => "All true for ",
                AggFunc::Or => "Any true for ",
                AggFunc::StringAgg => "Joined text of ",
                AggFunc::CountRows
                | AggFunc::SumProduct
                | AggFunc::Correl
                | AggFunc::PercentileInc
                | AggFunc::QuartileInc => unreachable!(),
            };
            push(out, verb, span);
            if let Some(arg) = &a.arg {
                emit_col_or_expr(arg, out);
            }
            push(out, format!(" in {table}"), span);
        }
    }
    if !a.filter.is_empty() {
        push(out, " where ", span);
        for (i, pred) in a.filter.iter().enumerate() {
            if i > 0 {
                push(out, " and ", span);
            }
            emit_predicate(pred, span, out);
        }
    }
}

fn emit_predicate(
    pred: &Predicate,
    parent_span: Option<(usize, usize)>,
    out: &mut Vec<ExplainPhrase>,
) {
    emit_col_or_expr(&pred.subject, out);
    let crit_span = pred.subject.span.or(parent_span);
    push(out, " ", crit_span);
    emit_criteria(&pred.crit, crit_span, out);
}

fn format_operand(op: &CritOperand) -> String {
    match op {
        CritOperand::Number(n) => fmt_num(*n),
        CritOperand::Text(t) => format!("\"{t}\""),
        CritOperand::Bool(true) => "true".to_string(),
        CritOperand::Bool(false) => "false".to_string(),
    }
}

fn cmp_phrase(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "is ",
        CmpOp::Ne => "is not ",
        CmpOp::Lt => "is less than ",
        CmpOp::Le => "is at most ",
        CmpOp::Gt => "is greater than ",
        CmpOp::Ge => "is at least ",
    }
}

fn unescape_like(like: &str) -> String {
    let mut out = String::new();
    let mut chars = like.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else if c == '%' {
            out.push('*');
        } else if c == '_' {
            out.push('?');
        } else {
            out.push(c);
        }
    }
    out
}

fn emit_criteria(crit: &Criteria, span: Option<(usize, usize)>, out: &mut Vec<ExplainPhrase>) {
    match crit {
        Criteria::All(parts) => {
            // Recognize `lo..hi` range parsed as [>= lo, <= hi]
            if let [Criteria::Cmp {
                op: CmpOp::Ge,
                operand: CritOperand::Number(lo),
            }, Criteria::Cmp {
                op: CmpOp::Le,
                operand: CritOperand::Number(hi),
            }] = parts.as_slice()
            {
                push(
                    out,
                    format!("is between {} and {}", fmt_num(*lo), fmt_num(*hi)),
                    span,
                );
                return;
            }
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    push(out, " and ", span);
                }
                emit_criteria(part, span, out);
            }
        }
        Criteria::Any(parts) => {
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    push(out, " or ", span);
                }
                emit_criteria(part, span, out);
            }
        }
        Criteria::Year(y) => push(out, format!("is in year {y}"), span),
        Criteria::Relative(r) => {
            let text = match r.as_str() {
                "ytd" => "is year to date".to_string(),
                "this year" => "is in this year".to_string(),
                other => format!("is in the {other}"),
            };
            push(out, text, span);
        }
        Criteria::Blank => push(out, "is blank", span),
        Criteria::NonBlank => push(out, "is not blank", span),
        Criteria::Cmp { op, operand } => {
            push(
                out,
                format!("{}{}", cmp_phrase(*op), format_operand(operand)),
                span,
            );
        }
        Criteria::Pattern { like, negate } => {
            let pat = unescape_like(like);
            let phrase = if let Some(prefix) =
                pat.strip_suffix('*').filter(|p| !p.contains(['*', '?']))
            {
                if *negate {
                    format!("does not start with \"{prefix}\"")
                } else {
                    format!("starts with \"{prefix}\"")
                }
            } else if let Some(suffix) = pat.strip_prefix('*').filter(|p| !p.contains(['*', '?'])) {
                if *negate {
                    format!("does not end with \"{suffix}\"")
                } else {
                    format!("ends with \"{suffix}\"")
                }
            } else if let Some(mid) = pat
                .strip_prefix('*')
                .and_then(|p| p.strip_suffix('*'))
                .filter(|p| !p.contains(['*', '?']))
            {
                if *negate {
                    format!("does not contain \"{mid}\"")
                } else {
                    format!("contains \"{mid}\"")
                }
            } else if *negate {
                format!("does not match \"{pat}\"")
            } else {
                format!("matches \"{pat}\"")
            };
            push(out, phrase, span);
        }
        Criteria::Dynamic { op, expr } => {
            push(out, cmp_phrase(*op), span);
            emit_expr(expr, out, false);
        }
    }
}

fn emit_lookup(l: &Lookup, span: Option<(usize, usize)>, out: &mut Vec<ExplainPhrase>) {
    match l.kind {
        LookupKind::Find => {
            push(out, "Look up ", span);
            emit_expr(&l.key, out, false);
            if let Some(kc) = &l.key_col {
                push(out, " in ", span);
                emit_expr(kc, out, false);
            }
            if let Some(ret) = &l.ret {
                push(out, " and return ", span);
                emit_expr(ret, out, false);
            }
            if let Some(nf) = &l.not_found {
                push(out, " (defaulting to ", span);
                emit_expr(nf, out, false);
                push(out, ")", span);
            }
        }
        LookupKind::Match => {
            push(out, "Find position of ", span);
            emit_expr(&l.key, out, false);
            if let Some(kc) = &l.key_col {
                push(out, " in ", span);
                emit_expr(kc, out, false);
            }
        }
        LookupKind::Index => {
            push(out, "Get row ", span);
            emit_expr(&l.key, out, false);
            if let Some(ret) = &l.ret {
                push(out, " of ", span);
                emit_expr(ret, out, false);
            }
        }
    }
}

fn emit_call(
    func: &str,
    args: &[Expr],
    span: Option<(usize, usize)>,
    out: &mut Vec<ExplainPhrase>,
) {
    match func {
        "AND" | "OR" => {
            let sep = if func == "AND" { " and " } else { " or " };
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    push(out, sep, span);
                }
                emit_expr(a, out, true);
            }
        }
        "NOT" if args.len() == 1 => {
            push(out, "not ", span);
            emit_expr(&args[0], out, true);
        }
        "ABS" if args.len() == 1 => {
            push(out, "absolute value of ", span);
            emit_expr(&args[0], out, false);
        }
        "ROUND" if args.len() == 2 => {
            push(out, "round ", span);
            emit_expr(&args[0], out, false);
            push(out, " to ", span);
            emit_expr(&args[1], out, false);
            push(out, " decimal places", span);
        }
        "UPPER" if args.len() == 1 => {
            push(out, "uppercase of ", span);
            emit_expr(&args[0], out, false);
        }
        "LOWER" if args.len() == 1 => {
            push(out, "lowercase of ", span);
            emit_expr(&args[0], out, false);
        }
        "TRIM" if args.len() == 1 => {
            push(out, "trimmed ", span);
            emit_expr(&args[0], out, false);
        }
        "LEN" if args.len() == 1 => {
            push(out, "length of ", span);
            emit_expr(&args[0], out, false);
        }
        "ISBLANK" if args.len() == 1 => {
            emit_expr(&args[0], out, true);
            push(out, " is blank", span);
        }
        "ISERROR" if args.len() == 1 => {
            emit_expr(&args[0], out, true);
            push(out, " is an error", span);
        }
        "ISNA" if args.len() == 1 => {
            emit_expr(&args[0], out, true);
            push(out, " is #N/A", span);
        }
        "YEAR" if args.len() == 1 => {
            push(out, "year of ", span);
            emit_expr(&args[0], out, false);
        }
        "MONTH" if args.len() == 1 => {
            push(out, "month of ", span);
            emit_expr(&args[0], out, false);
        }
        "DAY" if args.len() == 1 => {
            push(out, "day of ", span);
            emit_expr(&args[0], out, false);
        }
        "TODAY" if args.is_empty() => {
            push(out, "today's date", span);
        }
        "LEAST" | "GREATEST" => {
            let label = if func == "LEAST" {
                "minimum of "
            } else {
                "maximum of "
            };
            push(out, label, span);
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    push(out, ", ", span);
                }
                emit_expr(a, out, false);
            }
        }
        "CONCAT" => {
            push(out, "concatenate ", span);
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    push(out, ", ", span);
                }
                emit_expr(a, out, false);
            }
        }
        _ => {
            let display = func
                .strip_prefix("WINDOW:")
                .or_else(|| func.strip_prefix("UDF:"))
                .unwrap_or(func);
            push(out, format!("{display}("), span);
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    push(out, ", ", span);
                }
                emit_expr(a, out, false);
            }
            push(out, ")", span);
        }
    }
}
