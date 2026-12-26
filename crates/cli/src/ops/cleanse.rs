//! Power Query-style data cleansing engine shared by CLI, MCP, and Studio.
//!
//! A cleaned query is `source + steps`. Each enabled step compiles to one CTE (`s1`, `s2`, ...)
//! over the previous one; `s0` is the source plus a hidden `"__rn"` row number that keeps order
//! stable (dedupe, forward fill, preview highlighting). The final SQL drops `"__rn"`.
//! Steps are bound incrementally with DESCRIBE, so a failing step is reported with its index.
//!
//! Persistence: typed `queries:` in `project.yaml` (`kalq_core::QueryDef`). Any legacy
//! `.queries.yaml` sidecar is migrated into `project.yaml` once on open.

use super::formulas::criteria_sql;
use super::{self as ops, Ctx, ViewArgs};
use crate::{OpError, Result};
use clap::Subcommand;
use kalq_core::QueryDef;
use kalq_engine::{quote_ident as qi, quote_lit as ql};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

const RN: &str = "__rn";
const PROBE_VIEW: &str = "__kalq_clean_probe";
const LEGACY_SIDECAR: &str = ".queries.yaml";

// ---------------------------------------------------------------- small helpers

fn inv<T>(msg: impl Into<String>) -> Result<T> {
    Err(OpError::invalid(msg))
}

fn as_i64(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0)
}

fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn as_s(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        o => Some(o.to_string()),
    }
}

fn pct(part: i64, whole: i64) -> f64 {
    if whole <= 0 {
        0.0
    } else {
        ((part as f64 / whole as f64) * 1000.0).round() / 10.0
    }
}

#[derive(Debug, Clone)]
pub struct Col {
    pub name: String,
    pub ty: String,
}

fn is_text(ty: &str) -> bool {
    ty.eq_ignore_ascii_case("VARCHAR") || ty.eq_ignore_ascii_case("TEXT")
}

fn is_num(ty: &str) -> bool {
    let t = ty.to_ascii_uppercase();
    t.starts_with("DECIMAL")
        || matches!(
            t.as_str(),
            "TINYINT"
                | "SMALLINT"
                | "INTEGER"
                | "BIGINT"
                | "HUGEINT"
                | "UTINYINT"
                | "USMALLINT"
                | "UINTEGER"
                | "UBIGINT"
                | "UHUGEINT"
                | "FLOAT"
                | "DOUBLE"
                | "REAL"
        )
}

fn is_date(ty: &str) -> bool {
    let t = ty.to_ascii_uppercase();
    t == "DATE" || t.starts_with("TIMESTAMP")
}

fn is_bool(ty: &str) -> bool {
    ty.eq_ignore_ascii_case("BOOLEAN")
}

fn is_nested(ty: &str) -> bool {
    ty.contains('[') || ty.starts_with("STRUCT") || ty.starts_with("MAP") || ty.starts_with("UNION")
}

fn kind_of(ty: &str) -> &'static str {
    if is_text(ty) {
        "text"
    } else if is_num(ty) {
        "number"
    } else if is_date(ty) {
        "date"
    } else if is_bool(ty) {
        "boolean"
    } else {
        "other"
    }
}

fn describe(ctx: &Ctx, sql: &str) -> Result<Vec<Col>> {
    let d = ctx.engine.query(&format!("DESCRIBE ({sql})"))?;
    Ok(d.rows
        .iter()
        .map(|r| Col {
            name: r[0].as_str().unwrap_or("").to_string(),
            ty: r[1].as_str().unwrap_or("").to_string(),
        })
        .collect())
}

fn data_cols(cols: Vec<Col>) -> Vec<Col> {
    cols.into_iter().filter(|c| c.name != RN).collect()
}

fn find<'a>(cols: &'a [Col], name: &str) -> Result<&'a Col> {
    cols.iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            let have: Vec<&str> = cols.iter().take(12).map(|c| c.name.as_str()).collect();
            OpError::invalid(format!(
                "unknown column '{name}' (available: {}{})",
                have.join(", "),
                if cols.len() > 12 { ", ..." } else { "" }
            ))
        })
}

fn str_arg(step: &Value, key: &str) -> Option<String> {
    step.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

fn req_str(step: &Value, key: &str) -> Result<String> {
    str_arg(step, key).ok_or_else(|| OpError::invalid(format!("'{key}' is required")))
}

fn list_arg(step: &Value, key: &str) -> Vec<String> {
    match step.get(key) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    }
}

/// `columns: [...]` or a single `column: ...`.
fn cols_arg(step: &Value) -> Vec<String> {
    let mut v = list_arg(step, "columns");
    if v.is_empty() {
        if let Some(c) = str_arg(step, "column") {
            v.push(c);
        }
    }
    v
}

fn blank_pred(c: &Col) -> String {
    let q = qi(&c.name);
    if is_text(&c.ty) {
        format!("({q} IS NULL OR trim({q}) = '')")
    } else {
        format!("({q} IS NULL)")
    }
}

/// `SELECT` list over `cols` (+ hidden row number). `f` returns replacement expressions for a
/// column (empty = drop); `extra` columns go last.
fn select_list(
    cols: &[Col],
    f: &mut dyn FnMut(&Col) -> Option<Vec<String>>,
    extra: &[String],
) -> String {
    let mut out = vec![];
    for c in cols {
        match f(c) {
            Some(v) => out.extend(v),
            None => out.push(qi(&c.name)),
        }
    }
    out.extend(extra.iter().cloned());
    out.push(qi(RN));
    out.join(", ")
}

fn check_new_names(existing: &[Col], keep: &dyn Fn(&str) -> bool, new: &[String]) -> Result<()> {
    let mut seen: HashSet<String> = existing
        .iter()
        .filter(|c| keep(&c.name))
        .map(|c| c.name.to_lowercase())
        .collect();
    for n in new {
        if n.trim().is_empty() {
            return inv("a new column name is empty");
        }
        if n == RN {
            return inv("that column name is reserved");
        }
        if !seen.insert(n.to_lowercase()) {
            return inv(format!("a column named '{n}' already exists"));
        }
    }
    Ok(())
}

/// Text read as a number (DOUBLE), or NULL when it isn't written as one with this decimal sign.
/// Never a guess: "12,75" read with a decimal point is NULL, not 1275. Known are thousands signs
/// in the right places, spaces between thousands, `$ € £ %`, and three ways to write a negative
/// amount: `-45.20`, `(45.20)` and `45.20-`. Whole numbers of 16 or more digits stay text: they
/// are mostly names (accounts), and DOUBLE would change their last digits.
fn num_clean(q: &str, decimal: char) -> String {
    const W: &str = r"[\s\p{Z}]*";
    const C: &str = "[$€£]?";
    // A thousands group never starts with 0: "0,125" is an eighth, not 125.
    // \x27 is the plain apostrophe of Swiss amounts, 1'234.50; it can't stand in the SQL text itself.
    let spaced = r"[1-9]\d{0,2}(?:(?:[\s\p{Z}]\d{3})+|(?:[\x27’]\d{3})+)";
    // The number itself, without sign and currency.
    let (num, group) = if decimal == ',' {
        (
            format!(
                r"(?:(?:[1-9]\d{{0,2}}(?:\.\d{{3}})+|{spaced}|\d+)(?:,\d+)?|,\d+|0+\.0+)(?:[eE][+-]?\d+)?"
            ),
            r"\.",
        )
    } else {
        // Groups of two before the last three: 12,34,567 as written in India.
        (
            format!(
                r"(?:(?:[1-9]\d{{0,2}}(?:,\d{{2,3}})*,\d{{3}}|{spaced}|\d+)(?:\.\d*)?|\.\d+|0+,0+)(?:[eE][+-]?\d+)?"
            ),
            ",",
        )
    };
    let x = format!("replace(CAST({q} AS VARCHAR), '−', '-')");
    let whole = [
        format!("[+-]?{W}{C}{W}{num}{W}{C}{W}%?"),
        format!("{C}{W}[+-]{W}{num}{W}%?"),
        format!("{C}{W}{num}{W}{C}{W}-"),
        format!(r"{C}{W}\({W}{C}{W}{num}{W}{C}{W}\)"),
    ]
    .join("|");
    let mut size = format!(
        r"regexp_replace(regexp_extract({x}, '{num}'), '[{group}\s\p{{Z}}\x27’]', '', 'g')"
    );
    if decimal == ',' {
        size = format!("replace({size}, ',', '.')");
    }
    format!(
        r"CASE WHEN regexp_full_match({x}, '{W}(?:{whole}){W}') AND NOT regexp_matches({size}, '^0*[1-9][0-9]{{15,}}(\.|$)') THEN CASE WHEN regexp_matches({x}, '^[^0-9]*[-(]|-{W}$') THEN 0.0 - TRY_CAST({size} AS DOUBLE) ELSE TRY_CAST({size} AS DOUBLE) END END"
    )
}

/// The decimal sign a `change_type` step names, if it names one.
fn decimal_arg(step: &Value) -> Result<Option<char>> {
    match str_arg(step, "decimal").as_deref() {
        None | Some("" | "auto") => Ok(None),
        Some("." | "point") => Ok(Some('.')),
        Some("," | "comma") => Ok(Some(',')),
        Some(other) => inv(format!("'decimal' must be \".\" or \",\", not '{other}'")),
    }
}

/// What the values of a text column say about the decimal sign: how many can only be read with a
/// point, how many only with a comma, and how many either way with different results.
/// "0,00" is 0 either way, but it hints at the comma: that counts when no other value decides.
fn decimal_proof(ctx: &Ctx, with_prefix: &str, from: &str, q: &str) -> Result<(i64, i64, i64)> {
    let r = ctx.engine.query(&format!(
        "{with_prefix} SELECT count(*) FILTER (WHERE p IS NOT NULL AND c IS NULL), \
         count(*) FILTER (WHERE c IS NOT NULL AND p IS NULL), \
         count(*) FILTER (WHERE p <> c), \
         count(*) FILTER (WHERE p = 0 AND c = 0 AND contains(v, '0.0')), \
         count(*) FILTER (WHERE p = 0 AND c = 0 AND contains(v, '0,0')) \
         FROM (SELECT CAST({q} AS VARCHAR) AS v, {} AS p, {} AS c FROM {from}) AS u",
        num_clean(q, '.'),
        num_clean(q, ',')
    ))?;
    let row = r.rows.first().cloned().unwrap_or_default();
    let g = |i: usize| row.get(i).map(as_i64).unwrap_or(0);
    let (point, comma, open, zero_point, zero_comma) = (g(0), g(1), g(2), g(3), g(4));
    if point > 0 || comma > 0 {
        return Ok((point, comma, open));
    }
    if open == 0 && zero_point > 0 && zero_comma > 0 {
        // Nothing but zeros and whole numbers: every reading gives the same.
        return Ok((0, 0, 0));
    }
    Ok((zero_point, zero_comma, open))
}

/// A type that holds whole numbers only, long ones as DECIMAL(38,0).
fn is_whole(ty: &str) -> bool {
    let t = ty.to_ascii_uppercase().replace(' ', "");
    is_num(&t) && (t.ends_with("INT") || t == "INTEGER" || t.ends_with(",0)"))
}

/// Refuse to turn long numbers into DOUBLE when that would change their last digits.
fn keeps_digits(ctx: &Ctx, with_prefix: &str, from: &str, c: &Col) -> Result<()> {
    let up = c.ty.to_uppercase();
    if matches!(up.as_str(), "DOUBLE" | "FLOAT" | "REAL") {
        return Ok(());
    }
    let q = qi(&c.name);
    let r = ctx.engine.query(&format!(
        "{with_prefix} SELECT count(*), min(CAST({q} AS VARCHAR)) FROM {from} \
         WHERE {q} IS NOT NULL AND TRY_CAST(CAST({q} AS DOUBLE) AS {}) IS DISTINCT FROM {q}",
        c.ty
    ))?;
    let row = r.rows.first().cloned().unwrap_or_default();
    let lost = row.first().map(as_i64).unwrap_or(0);
    if lost > 0 {
        let one = row.get(1).and_then(as_s).unwrap_or_default();
        return inv(format!(
            "{}: {lost} numbers have more digits than this type can keep, for example {one}; the column already holds numbers, so leave it as it is",
            c.name
        ));
    }
    Ok(())
}

const BOOL_TRUE: &str = "'true','yes','y','t','1'";
const BOOL_FALSE: &str = "'false','no','n','f','0'";

fn bool_expr(q: &str) -> String {
    format!(
        "CASE WHEN lower(trim(CAST({q} AS VARCHAR))) IN ({BOOL_TRUE}) THEN true \
         WHEN lower(trim(CAST({q} AS VARCHAR))) IN ({BOOL_FALSE}) THEN false END"
    )
}

/// Date formats tried when a text column looks like dates: (strptime format, display).
pub const DATE_FORMATS: &[(&str, &str)] = &[
    ("%Y-%m-%d", "yyyy-mm-dd"),
    ("%d/%m/%Y", "dd/mm/yyyy"),
    ("%m/%d/%Y", "mm/dd/yyyy"),
    ("%d-%m-%Y", "dd-mm-yyyy"),
    ("%Y/%m/%d", "yyyy/mm/dd"),
    ("%d.%m.%Y", "dd.mm.yyyy"),
    ("%d %b %Y", "dd Mon yyyy"),
    ("%b %d, %Y", "Mon dd, yyyy"),
    ("%Y-%m-%d %H:%M:%S", "yyyy-mm-dd hh:mm:ss"),
    ("%Y-%m-%dT%H:%M:%S", "ISO timestamp"),
    ("%d/%m/%Y %H:%M", "dd/mm/yyyy hh:mm"),
];

fn date_display(fmt: &str) -> String {
    DATE_FORMATS
        .iter()
        .find(|(f, _)| *f == fmt)
        .map(|(_, d)| d.to_string())
        .unwrap_or_else(|| fmt.to_string())
}

fn has_time(fmt: &str) -> bool {
    fmt.contains("%H")
}

fn strp(q: &str, fmt: &str) -> String {
    format!("TRY_STRPTIME(trim(CAST({q} AS VARCHAR)), {})", ql(fmt))
}

// ---------------------------------------------------------------- fuzzy clustering

fn jaro(a: &[char], b: &[char]) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let window = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut am = vec![false; a.len()];
    let mut bm = vec![false; b.len()];
    let mut m = 0usize;
    for i in 0..a.len() {
        let lo = i.saturating_sub(window);
        let hi = (i + window + 1).min(b.len());
        for j in lo..hi {
            if !bm[j] && a[i] == b[j] {
                am[i] = true;
                bm[j] = true;
                m += 1;
                break;
            }
        }
    }
    if m == 0 {
        return 0.0;
    }
    let (mut t, mut k) = (0usize, 0usize);
    for i in 0..a.len() {
        if am[i] {
            while !bm[k] {
                k += 1;
            }
            if a[i] != b[k] {
                t += 1;
            }
            k += 1;
        }
    }
    let m = m as f64;
    (m / a.len() as f64 + m / b.len() as f64 + (m - t as f64 / 2.0) / m) / 3.0
}

pub fn jaro_winkler(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let j = jaro(&a, &b);
    let prefix = a.iter().zip(&b).take(4).take_while(|(x, y)| x == y).count();
    j + prefix as f64 * 0.1 * (1.0 - j)
}

fn norm_key(s: &str) -> String {
    // Punctuation vanishes ("U.S." -> "us"); other whitespace separates words.
    let cleaned: String = s
        .chars()
        .filter_map(|c| {
            if c.is_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c.is_whitespace() || c == '-' || c == '_' || c == '/' {
                Some(' ')
            } else {
                None
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_digits(s: &str) -> String {
    s.chars().filter(|c| !c.is_ascii_digit()).collect()
}

fn similar(a: &str, b: &str, thr: f64) -> bool {
    let (na, nb) = (norm_key(a), norm_key(b));
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na.replace(' ', "") == nb.replace(' ', "") {
        return true;
    }
    if na.chars().all(|c| c.is_ascii_digit() || c == ' ')
        || nb.chars().all(|c| c.is_ascii_digit() || c == ' ')
    {
        return false;
    }
    // "Category 1" vs "Category 2": differing only in digits are different categories.
    if strip_digits(&na) == strip_digits(&nb) {
        return false;
    }
    // "Product A" vs "Product B": same tokens except short ones.
    let (ta, tb): (Vec<&str>, Vec<&str>) = (na.split(' ').collect(), nb.split(' ').collect());
    if ta.len() == tb.len()
        && ta.len() > 1
        && ta
            .iter()
            .zip(&tb)
            .all(|(x, y)| x == y || (x.len() <= 2 && y.len() <= 2))
    {
        return false;
    }
    jaro_winkler(&na, &nb) >= thr
}

#[derive(Debug, Clone)]
struct Cluster {
    members: Vec<(String, i64)>,
    canonical: String,
    kind: &'static str,
    impact: i64,
}

/// Group near-identical values. `values` are `(trimmed value, row count)`.
fn cluster_values(values: &[(String, i64)], thr: f64) -> Vec<Cluster> {
    let n = values.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..n {
        for j in (i + 1)..n {
            if similar(&values[i].0, &values[j].0, thr) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                if a != b {
                    parent[b] = a;
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<(String, i64)>> = BTreeMap::new();
    for (i, v) in values.iter().enumerate() {
        let r = root(&mut parent, i);
        groups.entry(r).or_default().push(v.clone());
    }
    let mut out = vec![];
    for (_, mut members) in groups {
        if members.len() < 2 {
            continue;
        }
        members.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let lowers: HashSet<String> = members.iter().map(|m| m.0.to_lowercase()).collect();
        let kind = if lowers.len() == 1 { "case" } else { "fuzzy" };
        let canonical = members[0].0.clone();
        let impact = members.iter().skip(1).map(|m| m.1).sum();
        out.push(Cluster {
            members,
            canonical,
            kind,
            impact,
        });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.impact));
    out
}

fn cluster_json(c: &Cluster) -> Value {
    json!({
        "kind": c.kind,
        "canonical": c.canonical,
        "impact": c.impact,
        "members": c.members.iter().map(|(v, n)| json!({"value": v, "count": n})).collect::<Vec<_>>(),
    })
}

fn distinct_text(ctx: &Ctx, from: &str, col: &str, cap: usize) -> Result<Vec<(String, i64)>> {
    let q = qi(col);
    let r = ctx.engine.query(&format!(
        "SELECT trim(CAST({q} AS VARCHAR)) AS v, count(*) AS n FROM ({from}) AS t \
         WHERE {q} IS NOT NULL AND trim(CAST({q} AS VARCHAR)) <> '' GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {cap}"
    ))?;
    Ok(r.rows
        .iter()
        .map(|r| (as_s(&r[0]).unwrap_or_default(), as_i64(&r[1])))
        .collect())
}

// ================================================================ compile

#[derive(Debug, Clone)]
pub struct StepOut {
    pub index: usize,
    pub op: String,
    pub enabled: bool,
    /// CTE holding the data as of this step (same as the previous step's when disabled).
    pub cte: String,
    pub cols: Vec<Col>,
    pub error: Option<String>,
    pub skipped: bool,
}

#[derive(Debug, Clone)]
pub struct Compiled {
    pub with_sql: String,
    pub steps: Vec<StepOut>,
    pub source_cols: Vec<Col>,
}

impl Compiled {
    pub fn cte_at(&self, i: i64) -> &str {
        if i < 0 {
            "s0"
        } else {
            self.steps
                .get(i as usize)
                .map(|s| s.cte.as_str())
                .unwrap_or("s0")
        }
    }

    pub fn cols_at(&self, i: i64) -> &[Col] {
        if i < 0 {
            &self.source_cols
        } else {
            self.steps
                .get(i as usize)
                .map(|s| s.cols.as_slice())
                .unwrap_or(&self.source_cols)
        }
    }

    /// Public SQL as of step `i` (-1 = source): no hidden row number.
    pub fn select_sql(&self, i: i64) -> String {
        format!(
            "{} SELECT * EXCLUDE ({}) FROM {}",
            self.with_sql,
            qi(RN),
            self.cte_at(i)
        )
    }

    pub fn first_error(&self) -> Option<(usize, String)> {
        self.steps
            .iter()
            .find_map(|s| s.error.as_ref().map(|e| (s.index, e.clone())))
    }

    /// Highest step index (inclusive) that compiled; -1 when none did.
    pub fn last_good(&self) -> i64 {
        let mut last = -1i64;
        for s in &self.steps {
            if s.error.is_some() || s.skipped {
                break;
            }
            last = s.index as i64;
        }
        last
    }
}

fn step_op(step: &Value) -> String {
    step.get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn step_enabled(step: &Value) -> bool {
    step.get("enabled").and_then(Value::as_bool).unwrap_or(true)
}

/// Compile `source` + `steps` (up to and including `upto`) into a CTE chain.
/// Never fails on a bad step: the step's `error` is set and later steps are skipped.
pub fn query_compile(
    ctx: &Ctx,
    source: &str,
    steps: &[Value],
    upto: Option<usize>,
) -> Result<Compiled> {
    let src = ctx.source_sql(Some(source), None)?;
    let s0 = format!(
        "SELECT *, row_number() OVER () AS {} FROM ({src}) AS t",
        qi(RN)
    );
    let mut ctes: Vec<(String, String)> = vec![("s0".into(), s0)];
    let with = |c: &[(String, String)]| -> String {
        format!(
            "WITH {}",
            c.iter()
                .map(|(n, b)| format!("{n} AS ({b})"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let full = |c: &[(String, String)], last: &str| format!("{} SELECT * FROM {last}", with(c));
    let source_cols = data_cols(describe(ctx, &full(&ctes, "s0"))?);
    let mut cols = source_cols.clone();
    let mut prev = "s0".to_string();
    let mut outs: Vec<StepOut> = vec![];
    let mut failed = false;
    let limit = upto.map(|u| u + 1).unwrap_or(steps.len()).min(steps.len());
    for (i, step) in steps.iter().take(limit).enumerate() {
        let op = step_op(step);
        let enabled = step_enabled(step);
        let mut out = StepOut {
            index: i,
            op: op.clone(),
            enabled,
            cte: prev.clone(),
            cols: cols.clone(),
            error: None,
            skipped: false,
        };
        if failed {
            out.skipped = true;
            outs.push(out);
            continue;
        }
        if !enabled {
            outs.push(out);
            continue;
        }
        let name = format!("s{}", i + 1);
        let with_prefix = with(&ctes);
        let res = compile_step(ctx, step, &op, &prev, &cols, &with_prefix).and_then(|body| {
            let mut probe = ctes.clone();
            probe.push((name.clone(), body.clone()));
            let new_cols = describe(ctx, &full(&probe, &name))
                .map_err(|e| OpError::invalid(clean_err(&e.to_string())))?;
            if !new_cols.iter().any(|c| c.name == RN) {
                return inv(
                    "this step dropped the hidden row-order column; keep `SELECT *` columns",
                );
            }
            Ok((body, data_cols(new_cols)))
        });
        match res {
            Ok((body, new_cols)) => {
                ctes.push((name.clone(), body));
                prev = name.clone();
                cols = new_cols;
                out.cte = name;
                out.cols = cols.clone();
            }
            Err(e) => {
                out.error = Some(clean_err(&e.to_string()));
                failed = true;
            }
        }
        outs.push(out);
    }
    Ok(Compiled {
        with_sql: with(&ctes),
        steps: outs,
        source_cols,
    })
}

/// Make DuckDB's multi-line errors fit a one-line inline step error.
fn clean_err(e: &str) -> String {
    let e = e.trim_start_matches("engine error: ");
    let first: Vec<&str> = e
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("LINE ") && !l.starts_with('^'))
        .collect();
    let mut s = first.first().copied().unwrap_or(e).to_string();
    for k in [
        "Binder Error: ",
        "Conversion Error: ",
        "Parser Error: ",
        "Catalog Error: ",
        "Invalid Input Error: ",
    ] {
        if let Some(r) = s.strip_prefix(k) {
            s = r.to_string();
        }
    }
    if let Some(hint) = first
        .iter()
        .find(|l| l.starts_with("Candidate bindings") || l.starts_with("Did you mean"))
    {
        s.push_str(&format!(" ({hint})"));
    }
    s
}

/// Compile to the final public SQL, or fail naming the first bad step.
pub fn compile_sql(ctx: &Ctx, source: &str, steps: &[Value]) -> Result<String> {
    let c = query_compile(ctx, source, steps, None)?;
    if let Some((i, e)) = c.first_error() {
        return inv(format!("step {} ({}): {e}", i + 1, c.steps[i].op));
    }
    Ok(c.select_sql(c.steps.len() as i64 - 1))
}

fn text_cols_in(cols: &[Col], names: &[String]) -> Result<Vec<Col>> {
    let mut out = vec![];
    for n in names {
        out.push(find(cols, n)?.clone());
    }
    Ok(out)
}

fn compile_step(
    ctx: &Ctx,
    step: &Value,
    op: &str,
    prev: &str,
    cols: &[Col],
    with_prefix: &str,
) -> Result<String> {
    match op {
        "trim" => {
            let names = list_arg(step, "columns");
            let targets: HashSet<String> = if names.is_empty() {
                cols.iter()
                    .filter(|c| is_text(&c.ty))
                    .map(|c| c.name.to_lowercase())
                    .collect()
            } else {
                text_cols_in(cols, &names)?
                    .iter()
                    .map(|c| c.name.to_lowercase())
                    .collect()
            };
            let collapse = step.get("collapse").and_then(Value::as_bool).unwrap_or(true);
            let sel = select_list(
                cols,
                &mut |c| {
                    if !targets.contains(&c.name.to_lowercase()) || !is_text(&c.ty) {
                        return None;
                    }
                    let q = qi(&c.name);
                    let inner = if collapse {
                        format!(r"regexp_replace(trim({q}), '\s+', ' ', 'g')")
                    } else {
                        format!("trim({q})")
                    };
                    Some(vec![format!("NULLIF({inner}, '') AS {q}")])
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "change_type" => {
            let c = find(cols, &req_str(step, "column")?)?.clone();
            let to = req_str(step, "to")?.to_lowercase();
            let on_error = str_arg(step, "on_error").unwrap_or_else(|| "null".into());
            let q = qi(&c.name);
            let fmt = str_arg(step, "format");
            let decimal = match decimal_arg(step)? {
                Some(d) => d,
                None if is_text(&c.ty) && to_number(&to) =>
                {
                    // Not named: the whole column decides, never the single value.
                    let (point, comma, _) = decimal_proof(ctx, with_prefix, prev, &q)?;
                    if point > 0 && comma > 0 {
                        return inv(format!(
                            "in {} some numbers use a comma as the decimal sign and others a point; choose the decimal sign",
                            c.name
                        ));
                    }
                    if comma > 0 {
                        ','
                    } else {
                        '.'
                    }
                }
                None => '.',
            };
            let new = match to.as_str() {
                "text" | "string" | "varchar" => format!("CAST({q} AS VARCHAR)"),
                "date" | "datetime" | "timestamp" => {
                    let target = if to == "date" { "DATE" } else { "TIMESTAMP" };
                    if is_date(&c.ty) {
                        format!("CAST({q} AS {target})")
                    } else if let Some(f) = &fmt {
                        format!("CAST({} AS {target})", strp(&q, f))
                    } else {
                        format!("TRY_CAST(NULLIF(trim(CAST({q} AS VARCHAR)), '') AS {target})")
                    }
                }
                "number" | "decimal" | "double" | "float" => {
                    if is_num(&c.ty) {
                        keeps_digits(ctx, with_prefix, prev, &c)?;
                        format!("CAST({q} AS DOUBLE)")
                    } else {
                        num_clean(&q, decimal)
                    }
                }
                // Whole numbers already: a detour through DOUBLE would change long ones.
                "integer" | "int" | "bigint" if is_whole(&c.ty) => q.clone(),
                "integer" | "int" | "bigint" => {
                    let x = if is_num(&c.ty) {
                        keeps_digits(ctx, with_prefix, prev, &c)?;
                        format!("CAST({q} AS DOUBLE)")
                    } else {
                        num_clean(&q, decimal)
                    };
                    format!("CASE WHEN {x} = floor({x}) THEN CAST({x} AS BIGINT) END")
                }
                "boolean" | "bool" => {
                    if is_bool(&c.ty) {
                        q.clone()
                    } else {
                        bool_expr(&q)
                    }
                }
                other => return inv(format!("unknown type '{other}' (text, integer, number, date, datetime, boolean)")),
            };
            let repl = match on_error.as_str() {
                "keep_text" => format!("COALESCE(CAST({new} AS VARCHAR), CAST({q} AS VARCHAR))"),
                _ => new.clone(),
            };
            let sel = select_list(
                cols,
                &mut |x| {
                    if x.name == c.name {
                        Some(vec![format!("{repl} AS {q}")])
                    } else {
                        None
                    }
                },
                &[],
            );
            let wher = if on_error == "drop_row" {
                let blank = if is_text(&c.ty) {
                    format!("{q} IS NULL OR trim({q}) = ''")
                } else {
                    format!("{q} IS NULL")
                };
                format!(" WHERE {blank} OR {new} IS NOT NULL")
            } else {
                String::new()
            };
            Ok(format!("SELECT {sel} FROM {prev}{wher}"))
        }
        "replace" => {
            let names = cols_arg(step);
            if names.is_empty() {
                return inv("'column' is required");
            }
            let targets = text_cols_in(cols, &names)?;
            let find_s = step
                .get("find")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| OpError::invalid("'find' is required"))?;
            let with_s = step
                .get("with")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mode = str_arg(step, "match").unwrap_or_else(|| "whole".into());
            let sensitive = step.get("case").and_then(Value::as_bool).unwrap_or(false);
            if mode == "regex" {
                ctx.engine
                    .query(&format!("SELECT regexp_matches('', {})", ql(&find_s)))
                    .map_err(|e| OpError::invalid(format!("invalid regular expression: {}", clean_err(&e.to_string()))))?;
            }
            let set: HashSet<String> = targets.iter().map(|c| c.name.clone()).collect();
            let sel = select_list(
                cols,
                &mut |c| {
                    if !set.contains(&c.name) {
                        return None;
                    }
                    let q = format!("CAST({} AS VARCHAR)", qi(&c.name));
                    let e = match mode.as_str() {
                        "contains" => {
                            if sensitive {
                                format!("replace({q}, {}, {})", ql(&find_s), ql(&with_s))
                            } else {
                                let pat = format!("(?i){}", regex_escape(&find_s));
                                format!(
                                    "regexp_replace({q}, {}, {}, 'g')",
                                    ql(&pat),
                                    ql(&with_s.replace('\\', "\\\\"))
                                )
                            }
                        }
                        "regex" => format!(
                            "regexp_replace({q}, {}, {}, {})",
                            ql(&find_s),
                            ql(&with_s),
                            ql(if sensitive { "g" } else { "gi" })
                        ),
                        _ => {
                            if sensitive {
                                format!("CASE WHEN {q} = {} THEN {} ELSE {q} END", ql(&find_s), ql(&with_s))
                            } else {
                                format!(
                                    "CASE WHEN lower({q}) = lower({}) THEN {} ELSE {q} END",
                                    ql(&find_s),
                                    ql(&with_s)
                                )
                            }
                        }
                    };
                    Some(vec![format!("{e} AS {}", qi(&c.name))])
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "fill" => {
            let names = list_arg(step, "columns");
            let strategy = str_arg(step, "strategy").unwrap_or_else(|| "value".into());
            let targets = if names.is_empty() {
                cols.to_vec()
            } else {
                text_cols_in(cols, &names)?
            };
            let set: HashSet<String> = targets.iter().map(|c| c.name.clone()).collect();
            let value = step.get("value").cloned().unwrap_or(Value::Null);
            let mut err: Option<OpError> = None;
            let sel = select_list(
                cols,
                &mut |c| {
                    if !set.contains(&c.name) {
                        return None;
                    }
                    let q = qi(&c.name);
                    let base = if is_text(&c.ty) {
                        format!("CASE WHEN trim({q}) = '' THEN NULL ELSE {q} END")
                    } else {
                        q.clone()
                    };
                    let numeric = is_num(&c.ty);
                    let e = match strategy.as_str() {
                        "value" => {
                            let lit = if numeric {
                                match as_f64(&value) {
                                    Some(f) => format!("{f}"),
                                    None => {
                                        err = Some(OpError::invalid(format!("'{}' needs a number to fill with", c.name)));
                                        "NULL".into()
                                    }
                                }
                            } else {
                                ql(&as_s(&value).unwrap_or_default())
                            };
                            format!("COALESCE({base}, CAST({lit} AS {}))", c.ty)
                        }
                        "zero" => {
                            if !numeric {
                                err = Some(OpError::invalid(format!("'{}' is not a number column", c.name)));
                            }
                            format!("COALESCE({base}, CAST(0 AS {}))", c.ty)
                        }
                        "forward" => format!(
                            "COALESCE({base}, last_value({base} IGNORE NULLS) OVER (ORDER BY {} ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW))",
                            qi(RN)
                        ),
                        "backward" => format!(
                            "COALESCE({base}, first_value({base} IGNORE NULLS) OVER (ORDER BY {} ROWS BETWEEN CURRENT ROW AND UNBOUNDED FOLLOWING))",
                            qi(RN)
                        ),
                        "mean" | "median" => {
                            if !numeric {
                                err = Some(OpError::invalid(format!("'{}' is not a number column", c.name)));
                            }
                            let f = if strategy == "mean" { "avg" } else { "median" };
                            format!("COALESCE({base}, CAST({f}({base}) OVER () AS {}))", c.ty)
                        }
                        "mode" => format!("COALESCE({base}, mode({base}) OVER ())"),
                        other => {
                            err = Some(OpError::invalid(format!(
                                "unknown fill strategy '{other}' (value, forward, backward, mean, median, mode, zero)"
                            )));
                            base
                        }
                    };
                    Some(vec![format!("{e} AS {q}")])
                },
                &[],
            );
            if let Some(e) = err {
                return Err(e);
            }
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "drop_nulls" => {
            let names = list_arg(step, "columns");
            let wher = if names.is_empty() {
                let all: Vec<String> = cols.iter().map(blank_pred).collect();
                if all.is_empty() {
                    return inv("table has no columns");
                }
                format!("NOT ({})", all.join(" AND "))
            } else {
                let t = text_cols_in(cols, &names)?;
                format!(
                    "NOT ({})",
                    t.iter().map(blank_pred).collect::<Vec<_>>().join(" OR ")
                )
            };
            Ok(format!("SELECT * FROM {prev} WHERE {wher}"))
        }
        "dedupe" => {
            let names = list_arg(step, "columns");
            let keys: Vec<String> = if names.is_empty() {
                cols.iter().map(|c| qi(&c.name)).collect()
            } else {
                text_cols_in(cols, &names)?
                    .iter()
                    .map(|c| qi(&c.name))
                    .collect()
            };
            if keys.is_empty() {
                return inv("table has no columns");
            }
            let dir = if str_arg(step, "keep").as_deref() == Some("last") {
                " DESC"
            } else {
                ""
            };
            Ok(format!(
                "SELECT * EXCLUDE (\"__dn\") FROM (SELECT *, row_number() OVER (PARTITION BY {} ORDER BY {}{dir}) AS \"__dn\" FROM {prev}) WHERE \"__dn\" = 1",
                keys.join(", "),
                qi(RN)
            ))
        }
        "filter" => {
            let pred = if let Some(f) = str_arg(step, "formula") {
                formula_sql(ctx, prev, with_prefix, &f, None)?
            } else if let (Some(col), Some(crit)) = (str_arg(step, "column"), str_arg(step, "criteria")) {
                let c = find(cols, &col)?;
                criteria_sql(&qi(&c.name), &crit)
            } else {
                return inv("filter needs a `formula`, or a `column` and `criteria`");
            };
            Ok(format!("SELECT * FROM {prev} AS t WHERE {pred}"))
        }
        "split" => {
            let c = find(cols, &req_str(step, "column")?)?.clone();
            let mode = str_arg(step, "mode").unwrap_or_else(|| "delimiter".into());
            let by = req_str(step, "by")?;
            let mut into = list_arg(step, "into");
            let q = format!("CAST({} AS VARCHAR)", qi(&c.name));
            let keep = step.get("keep").and_then(Value::as_bool).unwrap_or(false);
            let exprs: Vec<String> = match mode.as_str() {
                "delimiter" => {
                    if into.is_empty() {
                        into = vec![format!("{} 1", c.name), format!("{} 2", c.name)];
                    }
                    (0..into.len())
                        .map(|i| {
                            format!(
                                "NULLIF(trim(list_extract(string_split({q}, {}), {})), '')",
                                ql(&by),
                                i + 1
                            )
                        })
                        .collect()
                }
                "positions" => {
                    let mut pos: Vec<i64> = vec![];
                    for p in by.split(',') {
                        pos.push(p.trim().parse().map_err(|_| OpError::invalid("positions must be numbers like 3,6"))?);
                    }
                    let mut starts = vec![1i64];
                    starts.extend(pos.iter().map(|p| p + 1));
                    if into.is_empty() {
                        into = (1..=starts.len()).map(|i| format!("{} {i}", c.name)).collect();
                    }
                    (0..into.len())
                        .map(|i| {
                            let s = starts.get(i).copied().unwrap_or(1);
                            match starts.get(i + 1) {
                                Some(n) => format!("NULLIF(trim(substr({q}, {s}, {})), '')", n - s),
                                None => format!("NULLIF(trim(substr({q}, {s})), '')"),
                            }
                        })
                        .collect()
                }
                "regex" => {
                    ctx.engine
                        .query(&format!("SELECT regexp_matches('', {})", ql(&by)))
                        .map_err(|e| OpError::invalid(format!("invalid regular expression: {}", clean_err(&e.to_string()))))?;
                    if into.is_empty() {
                        into = vec![format!("{} 1", c.name), format!("{} 2", c.name)];
                    }
                    (0..into.len())
                        .map(|i| format!("NULLIF(trim(regexp_extract({q}, {}, {})), '')", ql(&by), i + 1))
                        .collect()
                }
                other => return inv(format!("unknown split mode '{other}' (delimiter, positions, regex)")),
            };
            let src = c.name.clone();
            check_new_names(cols, &|n| keep || n != src, &into)?;
            let news: Vec<String> = exprs
                .iter()
                .zip(&into)
                .map(|(e, n)| format!("{e} AS {}", qi(n)))
                .collect();
            let sel = select_list(
                cols,
                &mut |x| {
                    if x.name == src {
                        let mut v = vec![];
                        if keep {
                            v.push(qi(&x.name));
                        }
                        v.extend(news.clone());
                        Some(v)
                    } else {
                        None
                    }
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "merge" => {
            let names = list_arg(step, "columns");
            if names.len() < 2 {
                return inv("merge needs at least two columns");
            }
            let t = text_cols_in(cols, &names)?;
            let into = req_str(step, "into")?;
            let sep = step.get("sep").and_then(Value::as_str).unwrap_or(" ").to_string();
            let keep = step.get("keep").and_then(Value::as_bool).unwrap_or(false);
            let srcs: HashSet<String> = t.iter().map(|c| c.name.clone()).collect();
            check_new_names(cols, &|n| keep || !srcs.contains(n), std::slice::from_ref(&into))?;
            let expr = format!(
                "concat_ws({}, {}) AS {}",
                ql(&sep),
                t.iter()
                    .map(|c| format!("CAST({} AS VARCHAR)", qi(&c.name)))
                    .collect::<Vec<_>>()
                    .join(", "),
                qi(&into)
            );
            let first = t[0].name.clone();
            let sel = select_list(
                cols,
                &mut |x| {
                    if x.name == first {
                        Some(if keep { vec![qi(&x.name), expr.clone()] } else { vec![expr.clone()] })
                    } else if srcs.contains(&x.name) && !keep {
                        Some(vec![])
                    } else {
                        None
                    }
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "rename" => {
            let map = step
                .get("map")
                .and_then(Value::as_object)
                .ok_or_else(|| OpError::invalid("'map' ({old: new}) is required"))?;
            let mut ren: HashMap<String, String> = HashMap::new();
            for (old, new) in map {
                let c = find(cols, old)?;
                let new = new.as_str().unwrap_or("").trim().to_string();
                ren.insert(c.name.clone(), new);
            }
            let news: Vec<String> = ren.values().cloned().collect();
            check_new_names(cols, &|n| !ren.contains_key(n), &news)?;
            let sel = select_list(
                cols,
                &mut |c| {
                    ren.get(&c.name)
                        .map(|n| vec![format!("{} AS {}", qi(&c.name), qi(n))])
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "drop_columns" => {
            let names = list_arg(step, "columns");
            let t = text_cols_in(cols, &names)?;
            if t.is_empty() {
                return inv("choose at least one column to drop");
            }
            if t.len() >= cols.len() {
                return inv("cannot drop every column");
            }
            let set: HashSet<String> = t.iter().map(|c| c.name.clone()).collect();
            let sel = select_list(cols, &mut |c| if set.contains(&c.name) { Some(vec![]) } else { None }, &[]);
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "reorder" => {
            let names = list_arg(step, "columns");
            let t = text_cols_in(cols, &names)?;
            let mut order: Vec<String> = vec![];
            for c in &t {
                if !order.contains(&c.name) {
                    order.push(c.name.clone());
                }
            }
            for c in cols {
                if !order.contains(&c.name) {
                    order.push(c.name.clone());
                }
            }
            order.push(RN.to_string());
            Ok(format!(
                "SELECT {} FROM {prev}",
                order.iter().map(|n| qi(n)).collect::<Vec<_>>().join(", ")
            ))
        }
        "case" => {
            let names = list_arg(step, "columns");
            let to = str_arg(step, "to").unwrap_or_else(|| "title".into());
            let targets = text_cols_in(cols, &names)?;
            if targets.is_empty() {
                return inv("choose at least one column");
            }
            let set: HashSet<String> = targets.iter().map(|c| c.name.clone()).collect();
            let sel = select_list(
                cols,
                &mut |c| {
                    if !set.contains(&c.name) || !is_text(&c.ty) {
                        return None;
                    }
                    let q = qi(&c.name);
                    let e = match to.as_str() {
                        "upper" => format!("upper({q})"),
                        "lower" => format!("lower({q})"),
                        _ => format!(
                            "array_to_string(list_transform(string_split(lower({q}), ' '), lambda w: upper(w[1:1]) || w[2:]), ' ')"
                        ),
                    };
                    Some(vec![format!("{e} AS {q}")])
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "standardize" => {
            let c = find(cols, &req_str(step, "column")?)?.clone();
            if !is_text(&c.ty) {
                return inv(format!("'{}' is not a text column", c.name));
            }
            let mut mapping: Vec<(String, String)> = match step.get("mapping").and_then(Value::as_object) {
                Some(m) => m
                    .iter()
                    .map(|(k, v)| (k.clone(), as_s(v).unwrap_or_default()))
                    .collect(),
                None => vec![],
            };
            if let Some(thr) = step.get("fuzzy").and_then(as_f64).filter(|t| *t > 0.0 && *t <= 1.0) {
                let vals = distinct_text(ctx, &format!("{with_prefix} SELECT * FROM {prev}"), &c.name, 3000)?;
                let have: HashSet<String> = mapping.iter().map(|m| m.0.clone()).collect();
                for cl in cluster_values(&vals, thr) {
                    for (v, _) in cl.members.iter().skip(1) {
                        if !have.contains(v) {
                            mapping.push((v.clone(), cl.canonical.clone()));
                        }
                    }
                }
            }
            let q = qi(&c.name);
            let e = if mapping.is_empty() {
                q.clone()
            } else {
                format!(
                    "CASE trim({q}) {} ELSE {q} END",
                    mapping
                        .iter()
                        .map(|(k, v)| format!("WHEN {} THEN {}", ql(k), ql(v)))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            };
            let sel = select_list(
                cols,
                &mut |x| {
                    if x.name == c.name {
                        Some(vec![format!("{e} AS {q}")])
                    } else {
                        None
                    }
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "outliers" => {
            let c = find(cols, &req_str(step, "column")?)?.clone();
            if !is_num(&c.ty) {
                return inv(format!("'{}' is not a number column; change its type first", c.name));
            }
            let method = str_arg(step, "method").unwrap_or_else(|| "iqr".into());
            let action = str_arg(step, "action").unwrap_or_else(|| "flag".into());
            let thr = step.get("threshold").and_then(as_f64);
            let q = qi(&c.name);
            let x = format!("CAST({q} AS DOUBLE)");
            let (lo, hi) = match method.as_str() {
                "iqr" => {
                    let k = thr.unwrap_or(1.5);
                    let (q1, q3) = (format!("quantile_cont({x}, 0.25)"), format!("quantile_cont({x}, 0.75)"));
                    (
                        format!("{q1} - {k} * ({q3} - {q1})"),
                        format!("{q3} + {k} * ({q3} - {q1})"),
                    )
                }
                "zscore" => {
                    let k = thr.unwrap_or(3.0);
                    (
                        format!("avg({x}) - {k} * stddev_samp({x})"),
                        format!("avg({x}) + {k} * stddev_samp({x})"),
                    )
                }
                "percentile" => {
                    let mut p = thr.unwrap_or(0.99);
                    if p > 1.0 {
                        p /= 100.0;
                    }
                    if !(0.5..1.0).contains(&p) {
                        return inv("percentile threshold must be between 0.5 and 0.999");
                    }
                    (format!("quantile_cont({x}, {})", 1.0 - p), format!("quantile_cont({x}, {p})"))
                }
                other => return inv(format!("unknown outlier method '{other}' (iqr, zscore, percentile)")),
            };
            let bounds = format!("(SELECT {lo} AS \"__lo\", {hi} AS \"__hi\" FROM {prev}) AS b");
            let flag_name = format!("{} outlier", c.name);
            let is_out = format!("COALESCE({x} < \"__lo\" OR {x} > \"__hi\", false)");
            match action.as_str() {
                "flag" => {
                    check_new_names(cols, &|_| true, std::slice::from_ref(&flag_name))?;
                    let sel = select_list(cols, &mut |_| None, &[format!("{is_out} AS {}", qi(&flag_name))]);
                    Ok(format!("SELECT {sel} FROM {prev} CROSS JOIN {bounds}"))
                }
                "drop" => {
                    let sel = select_list(cols, &mut |_| None, &[]);
                    Ok(format!("SELECT {sel} FROM {prev} CROSS JOIN {bounds} WHERE NOT {is_out}"))
                }
                "cap" => {
                    let sel = select_list(
                        cols,
                        &mut |col| {
                            if col.name == c.name {
                                Some(vec![format!(
                                    "CAST(LEAST(GREATEST({x}, \"__lo\"), \"__hi\") AS {}) AS {q}",
                                    c.ty
                                )])
                            } else {
                                None
                            }
                        },
                        &[],
                    );
                    Ok(format!("SELECT {sel} FROM {prev} CROSS JOIN {bounds}"))
                }
                other => inv(format!("unknown outlier action '{other}' (flag, drop, cap)")),
            }
        }
        "unpivot" => {
            let ids = list_arg(step, "id_columns");
            let vals = list_arg(step, "value_columns");
            if vals.is_empty() {
                return inv("choose the columns to unpivot (value_columns)");
            }
            let idc = text_cols_in(cols, &ids)?;
            let valc = text_cols_in(cols, &vals)?;
            let name = str_arg(step, "name").unwrap_or_else(|| "name".into());
            let value = str_arg(step, "value").unwrap_or_else(|| "value".into());
            let keep: Vec<String> = idc.iter().chain(valc.iter()).map(|c| qi(&c.name)).collect();
            Ok(format!(
                "SELECT *, row_number() OVER () AS {} FROM (UNPIVOT (SELECT {} FROM {prev}) ON {} INTO NAME {} VALUE {})",
                qi(RN),
                keep.join(", "),
                valc.iter().map(|c| qi(&c.name)).collect::<Vec<_>>().join(", "),
                qi(&name),
                qi(&value)
            ))
        }
        "pivot" => {
            let index = list_arg(step, "index");
            let col = find(cols, &req_str(step, "column")?)?.clone();
            let values = find(cols, &req_str(step, "values")?)?.clone();
            let agg = str_arg(step, "agg").unwrap_or_else(|| "sum".into());
            if !["sum", "avg", "min", "max", "count", "first", "median"].contains(&agg.as_str()) {
                return inv(format!("unknown aggregate '{agg}' (sum, avg, min, max, count, first, median)"));
            }
            let idc = text_cols_in(cols, &index)?;
            let r = ctx.engine.query(&format!(
                "{with_prefix} SELECT DISTINCT CAST({} AS VARCHAR) AS v FROM {prev} WHERE {} IS NOT NULL ORDER BY 1 LIMIT 201",
                qi(&col.name),
                qi(&col.name)
            ))?;
            if r.rows.len() > 200 {
                return inv(format!("'{}' has more than 200 distinct values; pivot would be too wide", col.name));
            }
            let list: Vec<String> = r.rows.iter().map(|r| ql(&as_s(&r[0]).unwrap_or_default())).collect();
            if list.is_empty() {
                return inv("nothing to pivot: the column has no values");
            }
            let mut inner: Vec<String> = idc.iter().map(|c| qi(&c.name)).collect();
            inner.push(format!("CAST({} AS VARCHAR) AS {}", qi(&col.name), qi(&col.name)));
            inner.push(qi(&values.name));
            let group = if idc.is_empty() {
                String::new()
            } else {
                format!(" GROUP BY {}", idc.iter().map(|c| qi(&c.name)).collect::<Vec<_>>().join(", "))
            };
            Ok(format!(
                "SELECT *, row_number() OVER () AS {} FROM (PIVOT (SELECT {} FROM {prev}) ON {} IN ({}) USING {agg}({}){group})",
                qi(RN),
                inner.join(", "),
                qi(&col.name),
                list.join(", "),
                qi(&values.name)
            ))
        }
        "calc" => {
            let name = req_str(step, "name")?;
            let formula = req_str(step, "formula")?;
            let expr = formula_sql(ctx, prev, with_prefix, &formula, Some(&name))?;
            let exists = cols.iter().any(|c| c.name.eq_ignore_ascii_case(&name));
            if exists {
                let target = cols.iter().find(|c| c.name.eq_ignore_ascii_case(&name)).map(|c| c.name.clone());
                let sel = select_list(
                    cols,
                    &mut |c| {
                        if Some(&c.name) == target.as_ref() {
                            Some(vec![format!("{expr} AS {}", qi(&name))])
                        } else {
                            None
                        }
                    },
                    &[],
                );
                Ok(format!("SELECT {sel} FROM {prev} AS t"))
            } else {
                check_new_names(cols, &|_| true, std::slice::from_ref(&name))?;
                let sel = select_list(cols, &mut |_| None, &[format!("{expr} AS {}", qi(&name))]);
                Ok(format!("SELECT {sel} FROM {prev} AS t"))
            }
        }
        "extract" => {
            let c = find(cols, &req_str(step, "column")?)?.clone();
            let mut parts = list_arg(step, "parts");
            if parts.is_empty() {
                parts = vec!["year".into(), "month".into()];
            }
            let q = qi(&c.name);
            let x = if is_date(&c.ty) {
                q.clone()
            } else {
                format!("TRY_CAST(NULLIF(trim(CAST({q} AS VARCHAR)), '') AS TIMESTAMP)")
            };
            let mut news: Vec<String> = vec![];
            let mut names: Vec<String> = vec![];
            for p in &parts {
                let e = match p.as_str() {
                    "year" => format!("year({x})"),
                    "month" => format!("month({x})"),
                    "day" => format!("day({x})"),
                    "quarter" => format!("quarter({x})"),
                    "week" => format!("week({x})"),
                    "weekday" => format!("dayname({x})"),
                    "hour" => format!("hour({x})"),
                    "minute" => format!("minute({x})"),
                    other => return inv(format!("unknown date part '{other}' (year, month, day, quarter, week, weekday, hour, minute)")),
                };
                let n = format!("{} {p}", c.name);
                news.push(format!("{e} AS {}", qi(&n)));
                names.push(n);
            }
            check_new_names(cols, &|_| true, &names)?;
            let src = c.name.clone();
            let sel = select_list(
                cols,
                &mut |col| {
                    if col.name == src {
                        let mut v = vec![qi(&col.name)];
                        v.extend(news.clone());
                        Some(v)
                    } else {
                        None
                    }
                },
                &[],
            );
            Ok(format!("SELECT {sel} FROM {prev}"))
        }
        "sql" => {
            let user = req_str(step, "sql")?;
            let user = user.trim().trim_end_matches(';').trim().to_string();
            ops::validate_read_only_sql(&ctx.engine, &user)?;
            ctx.engine.check_single_read(&user)?;
            let body = format!("WITH input AS (SELECT * FROM {prev}) {user}");
            // Keep the hidden row-order column when the query drops it.
            let probe = format!("{with_prefix}, __probe AS ({body}) SELECT * FROM __probe");
            let has_rn = describe(ctx, &probe)
                .map_err(|e| OpError::invalid(clean_err(&e.to_string())))?
                .iter()
                .any(|c| c.name == RN);
            if has_rn {
                Ok(body)
            } else {
                Ok(format!(
                    "SELECT *, row_number() OVER () AS {} FROM ({body})",
                    qi(RN)
                ))
            }
        }
        "" => inv("step has no `op`"),
        other => inv(format!(
            "unknown step op '{other}' (trim, change_type, replace, fill, drop_nulls, dedupe, filter, split, merge, rename, drop_columns, reorder, case, standardize, outliers, unpivot, pivot, calc, extract, sql)"
        )),
    }
}

fn regex_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Compile a row-level formula (`=[@Amount]*0.9`, criteria language) to a SQL expression over
/// the previous step, by binding it to a transient probe view.
fn formula_sql(
    ctx: &Ctx,
    prev: &str,
    with_prefix: &str,
    formula: &str,
    out_name: Option<&str>,
) -> Result<String> {
    let f = formula.trim();
    let f = if f.starts_with('=') {
        f.to_string()
    } else {
        format!("={f}")
    };
    ctx.engine.exec(&format!(
        "CREATE OR REPLACE VIEW {} AS {with_prefix} SELECT * FROM {prev}",
        qi(PROBE_VIEW)
    ))?;
    let res = (|| -> Result<String> {
        let cat = crate::catalog::EngineCatalog::new(&ctx.engine, &ctx.udfs);
        let c = kalq_formula::compile(
            &f,
            kalq_formula::Syntax::Excel,
            &cat,
            &kalq_formula::CompileOptions {
                current_table: Some(PROBE_VIEW),
                output_name: Some(out_name.unwrap_or("filter")),
            },
        )
        .map_err(|e| OpError::invalid(format!("formula: {e}")))?;
        if c.grain == kalq_formula::Grain::Table {
            return inv(
                "use a row formula such as =[@Amount]>0 (not an aggregate over the whole table)",
            );
        }
        if out_name.is_none() && c.ty != kalq_formula::ScalarType::Bool {
            return inv("a filter formula must give TRUE/FALSE, e.g. =[@Amount]>0");
        }
        Ok(c.expr_sql)
    })();
    let _ = ctx
        .engine
        .exec(&format!("DROP VIEW IF EXISTS {}", qi(PROBE_VIEW)));
    res
}

// ================================================================ preview

fn row_preserving(op: &str, step: &Value) -> bool {
    match op {
        "trim" | "replace" | "fill" | "case" | "standardize" | "calc" | "extract" | "split"
        | "merge" | "rename" | "reorder" | "drop_columns" => true,
        "change_type" => str_arg(step, "on_error").as_deref() != Some("drop_row"),
        "outliers" => str_arg(step, "action").as_deref() != Some("drop"),
        _ => false,
    }
}

fn counts(ctx: &Ctx, comp: &Compiled, upto_good: i64) -> Result<HashMap<String, i64>> {
    let mut names: Vec<String> = vec!["s0".into()];
    for s in comp
        .steps
        .iter()
        .filter(|s| s.enabled && (s.index as i64) <= upto_good)
    {
        if !names.contains(&s.cte) {
            names.push(s.cte.clone());
        }
    }
    let sel: Vec<String> = names
        .iter()
        .map(|n| format!("(SELECT count(*) FROM {n})"))
        .collect();
    let r = ctx
        .engine
        .query(&format!("{} SELECT {}", comp.with_sql, sel.join(", ")))?;
    let row = r.rows.first().cloned().unwrap_or_default();
    Ok(names
        .into_iter()
        .enumerate()
        .map(|(i, n)| (n, row.get(i).map(as_i64).unwrap_or(0)))
        .collect())
}

fn to_number(to: &str) -> bool {
    matches!(
        to,
        "number" | "decimal" | "double" | "float" | "integer" | "int" | "bigint"
    )
}

/// What type changes emptied or had to assume: one sentence for each step that made filled cells empty. An empty
/// cell is left out of a sum without a word, so the person has to be told.
fn emptied(ctx: &Ctx, comp: &Compiled, steps: &[Value], upto: i64) -> Result<Vec<String>> {
    let mut out = vec![];
    let mut prev = -1i64;
    for s in comp.steps.iter().filter(|s| s.enabled) {
        let i = s.index as i64;
        if i > upto {
            break;
        }
        let before = std::mem::replace(&mut prev, i);
        let step = &steps[s.index];
        let on_error = str_arg(step, "on_error").unwrap_or_else(|| "null".into());
        if s.op != "change_type" {
            continue;
        }
        let c = find(comp.cols_at(before), &req_str(step, "column")?)?;
        let (q, rn) = (qi(&c.name), qi(RN));
        let mut read_as = "";
        if is_text(&c.ty) && to_number(&req_str(step, "to")?.to_lowercase()) {
            let sign = match decimal_arg(step)? {
                Some(d) => d,
                None => {
                    let (point, comma, open) =
                        decimal_proof(ctx, &comp.with_sql, comp.cte_at(before), &q)?;
                    if point == 0 && comma == 0 && open > 0 {
                        out.push(format!(
                            "{}: no value shows which decimal sign is meant, so a point is assumed: 1,234 is read as 1234, and 1.234 as a little more than 1. Choose the decimal sign if that is wrong",
                            c.name
                        ));
                    }
                    if comma > 0 {
                        ','
                    } else {
                        '.'
                    }
                }
            };
            read_as = if sign == ',' {
                " (the comma is read as the decimal sign)"
            } else {
                " (the point is read as the decimal sign)"
            };
        }
        if on_error == "keep_text" {
            continue;
        }
        let filled = format!("p.{q} IS NOT NULL AND trim(CAST(p.{q} AS VARCHAR)) <> ''");
        let from = format!(
            "FROM {} AS p LEFT JOIN {} AS c ON c.{rn} = p.{rn} WHERE {filled}",
            comp.cte_at(before),
            s.cte
        );
        let r = ctx.engine.query(&format!(
            "{} SELECT count(*), count(*) FILTER (WHERE c.{q} IS NULL) {from}",
            comp.with_sql
        ))?;
        let row = r.rows.first().cloned().unwrap_or_default();
        let (all, lost) = (
            row.first().map(as_i64).unwrap_or(0),
            row.get(1).map(as_i64).unwrap_or(0),
        );
        if lost == 0 {
            continue;
        }
        let r = ctx.engine.query(&format!(
            "{} SELECT DISTINCT CAST(p.{q} AS VARCHAR) AS v {from} AND c.{q} IS NULL ORDER BY v LIMIT 3",
            comp.with_sql
        ))?;
        let some: Vec<String> = r.rows.iter().filter_map(|r| as_s(&r[0])).collect();
        out.push(format!(
            "{}: {lost} of {all} filled cells can't be read as {}{read_as} and {}, for example {}",
            c.name,
            step["to"].as_str().unwrap_or("that type"),
            if on_error == "drop_row" {
                "their rows are removed"
            } else {
                "become empty"
            },
            some.join("; ")
        ));
    }
    Ok(out)
}

fn query_parts(query: &Value) -> Result<(String, Vec<Value>)> {
    let source = query
        .get("source")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| OpError::invalid("a query needs a `source` table"))?
        .to_string();
    let steps = query
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok((source, steps))
}

/// Rows (capped), per-step row counts, per-step errors and changed-cell highlights as of step
/// `upto` (-1 = the source, None = the last step).
pub fn query_preview(
    ctx: &Ctx,
    query: &Value,
    upto: Option<i64>,
    limit: usize,
    want_affected: bool,
) -> Result<Value> {
    let (source, steps) = query_parts(query)?;
    let comp = query_compile(ctx, &source, &steps, None)?;
    let n = comp.steps.len() as i64;
    let want = upto.unwrap_or(n - 1).clamp(-1, n - 1);
    let good = comp.last_good();
    let eff = want.min(good);
    let cnt = counts(ctx, &comp, good)?;
    let cur = comp.cte_at(eff).to_string();
    let cols = comp.cols_at(eff).to_vec();
    let limit = limit.clamp(1, 5000);

    // Previous enabled step's CTE and columns, for highlighting.
    let mut prev_idx = eff - 1;
    while prev_idx >= 0 && !comp.steps[prev_idx as usize].enabled {
        prev_idx -= 1;
    }
    let prev_cte = comp.cte_at(prev_idx).to_string();
    let prev_cols = comp.cols_at(prev_idx).to_vec();
    let step_ok = eff >= 0 && comp.steps[eff as usize].enabled;
    let highlight = step_ok && row_preserving(&comp.steps[eff as usize].op, &steps[eff as usize]);
    let common: Vec<&Col> = if highlight {
        cols.iter()
            .filter(|c| prev_cols.iter().any(|p| p.name == c.name))
            .collect()
    } else {
        vec![]
    };

    let data_sel: Vec<String> = cols.iter().map(|c| format!("c.{}", qi(&c.name))).collect();
    let sql = if !common.is_empty() {
        let mut flags: Vec<String> = common
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "(CAST(c.{q} AS VARCHAR) IS DISTINCT FROM CAST(p.{q} AS VARCHAR)) AS \"__chg{i}\"",
                    q = qi(&c.name)
                )
            })
            .collect();
        flags.extend(
            common
                .iter()
                .enumerate()
                .map(|(i, c)| format!("CAST(p.{} AS VARCHAR) AS \"__old{i}\"", qi(&c.name))),
        );
        format!(
            "{} SELECT {}, {} FROM (SELECT * FROM {cur} ORDER BY {rn} LIMIT {limit}) AS c LEFT JOIN {prev_cte} AS p ON c.{rn} = p.{rn} ORDER BY c.{rn}",
            comp.with_sql,
            data_sel.join(", "),
            flags.join(", "),
            rn = qi(RN)
        )
    } else {
        format!(
            "{} SELECT {} FROM (SELECT * FROM {cur} ORDER BY {rn} LIMIT {limit}) AS c ORDER BY c.{rn}",
            comp.with_sql,
            data_sel.join(", "),
            rn = qi(RN)
        )
    };
    let r = ctx.engine.query(&sql)?;
    let ncols = cols.len();
    let mut rows: Vec<Value> = Vec::with_capacity(r.rows.len());
    let mut changed: Vec<Value> = Vec::with_capacity(r.rows.len());
    let common_idx: Vec<usize> = common
        .iter()
        .map(|c| cols.iter().position(|x| x.name == c.name).unwrap_or(0))
        .collect();
    for row in &r.rows {
        rows.push(Value::Array(row[..ncols.min(row.len())].to_vec()));
        if !common.is_empty() {
            let mut ch = vec![];
            for (k, ci) in common_idx.iter().enumerate() {
                if row.get(ncols + k).and_then(Value::as_bool).unwrap_or(false) {
                    ch.push(json!([
                        ci,
                        row.get(ncols + common.len() + k)
                            .cloned()
                            .unwrap_or(Value::Null)
                    ]));
                }
            }
            changed.push(Value::Array(ch));
        }
    }
    // Exact number of rows the selected step touches (not just the displayed ones).
    let affected: Option<i64> = if !want_affected || !step_ok {
        None
    } else if !common.is_empty() {
        let any = common
            .iter()
            .map(|c| {
                format!(
                    "CAST(c.{q} AS VARCHAR) IS DISTINCT FROM CAST(p.{q} AS VARCHAR)",
                    q = qi(&c.name)
                )
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let r = ctx.engine.query(&format!(
            "{} SELECT count(*) FILTER (WHERE {any}) FROM {cur} AS c JOIN {prev_cte} AS p ON c.{rn} = p.{rn}",
            comp.with_sql,
            rn = qi(RN)
        ))?;
        r.rows.first().map(|r| as_i64(&r[0]))
    } else {
        let a = cnt.get(&cur).copied().unwrap_or(0);
        let b = cnt.get(&prev_cte).copied().unwrap_or(0);
        Some((b - a).max(0))
    };
    let new_cols: Vec<&str> = if step_ok {
        cols.iter()
            .filter(|c| !prev_cols.iter().any(|p| p.name == c.name))
            .map(|c| c.name.as_str())
            .collect()
    } else {
        vec![]
    };
    let mut step_json = vec![];
    let mut before = *cnt.get("s0").unwrap_or(&0);
    for s in &comp.steps {
        let rows_after = if s.error.is_some() || s.skipped || (s.index as i64) > good {
            None
        } else {
            cnt.get(&s.cte).copied()
        };
        let removed = rows_after.map(|a| (before - a).max(0)).unwrap_or(0);
        if let Some(a) = rows_after {
            if s.enabled {
                before = a;
            }
        }
        step_json.push(json!({
            "index": s.index,
            "op": s.op,
            "enabled": s.enabled,
            "rows_after": rows_after,
            "rows_removed": removed,
            "error": s.error,
            "skipped": s.skipped,
            "columns": s.cols.len(),
        }));
    }
    Ok(json!({
        "columns": cols.iter().map(|c| json!({"name": c.name, "type": c.ty, "new": new_cols.contains(&c.name.as_str())})).collect::<Vec<_>>(),
        "rows": rows,
        "changed": if common.is_empty() { Value::Null } else { Value::Array(changed) },
        "row_count": cnt.get(&cur).copied().unwrap_or(0),
        "source_rows": cnt.get("s0").copied().unwrap_or(0),
        "upto": want,
        "affected": affected,
        "shown_upto": eff,
        "warnings": emptied(ctx, &comp, &steps, eff)?,
        "limit": limit,
        "steps": step_json,
        "error": comp.first_error().map(|(i, e)| json!({"index": i, "message": e})),
    }))
}

/// Profile of the query output as of step `upto`.
pub fn query_profile(ctx: &Ctx, query: &Value, upto: Option<i64>) -> Result<Value> {
    let (source, steps) = query_parts(query)?;
    let comp = query_compile(ctx, &source, &steps, None)?;
    let n = comp.steps.len() as i64;
    let eff = upto.unwrap_or(n - 1).clamp(-1, n - 1).min(comp.last_good());
    profile_sql(ctx, &comp.select_sql(eff), None, false)
}

pub fn query_suggest(ctx: &Ctx, query: &Value, upto: Option<i64>) -> Result<Value> {
    let (source, steps) = query_parts(query)?;
    let comp = query_compile(ctx, &source, &steps, None)?;
    let n = comp.steps.len() as i64;
    let eff = upto.unwrap_or(n - 1).clamp(-1, n - 1).min(comp.last_good());
    suggest_sql(ctx, &comp.select_sql(eff))
}

// ================================================================ profile

struct Q {
    sel: Vec<String>,
}

impl Q {
    fn add(&mut self, e: impl Into<String>) -> usize {
        self.sel.push(e.into());
        self.sel.len() - 1
    }
}

#[derive(Default, Clone)]
struct Stat {
    name: String,
    ty: String,
    kind: &'static str,
    nn: i64,
    distinct: i64,
    blanks: i64,
    ws: i64,
    min_len: Option<i64>,
    max_len: Option<i64>,
    min: Option<String>,
    max: Option<String>,
    mean: Option<f64>,
    std: Option<f64>,
    q1: Option<f64>,
    q3: Option<f64>,
    // inferred type for text columns
    inferred: String,
    date_fmt: Option<String>,
    ambiguous: bool,
    /// Decimal sign of numbers written as text, and whether the column leaves it open.
    decimal: char,
    decimal_open: bool,
    valid: i64,
    errors: i64,
    error_examples: Vec<String>,
    outliers: i64,
    integral: bool,
    clusters: Vec<Cluster>,
}

pub fn profile(ctx: &Ctx, table: &str, sample: Option<usize>) -> Result<Value> {
    let base = ctx.source_sql(Some(table), None)?;
    profile_sql(ctx, &base, sample, true)
}

fn count_rows(ctx: &Ctx, src: &str) -> Result<i64> {
    let r = ctx
        .engine
        .query(&format!("SELECT count(*) FROM ({src}) AS t"))?;
    Ok(r.rows.first().map(|r| as_i64(&r[0])).unwrap_or(0))
}

pub fn profile_sql(ctx: &Ctx, base: &str, sample: Option<usize>, detail: bool) -> Result<Value> {
    let src = match sample {
        Some(n) => format!("SELECT * FROM ({base}) AS t LIMIT {n}"),
        None => base.to_string(),
    };
    let cols = data_cols(describe(ctx, &src)?);
    let n = count_rows(ctx, &src)?;
    let exact = n <= 300_000;
    let mut stats: Vec<Stat> = cols
        .iter()
        .map(|c| Stat {
            name: c.name.clone(),
            ty: c.ty.clone(),
            kind: kind_of(&c.ty),
            decimal: '.',
            ..Default::default()
        })
        .collect();

    // ---- A: cheap exact aggregates for every column, one pass
    if !cols.is_empty() && n > 0 {
        let mut q = Q { sel: vec![] };
        let mut idx: Vec<HashMap<&'static str, usize>> = vec![];
        for s in &stats {
            let qc = qi(&s.name);
            let mut m = HashMap::new();
            m.insert("nn", q.add(format!("count({qc})")));
            if !is_nested(&s.ty) {
                m.insert(
                    "distinct",
                    q.add(if exact {
                        format!("count(DISTINCT {qc})")
                    } else {
                        format!("approx_count_distinct({qc})")
                    }),
                );
            }
            if s.kind == "text" {
                m.insert(
                    "blanks",
                    q.add(format!("count(*) FILTER (WHERE trim({qc}) = '')")),
                );
                m.insert(
                    "ws",
                    q.add(format!(
                        "count(*) FILTER (WHERE {qc} <> trim({qc}) OR {qc} LIKE '%  %')"
                    )),
                );
                m.insert("minlen", q.add(format!("min(length({qc}))")));
                m.insert("maxlen", q.add(format!("max(length({qc}))")));
            } else if !is_nested(&s.ty) {
                m.insert("min", q.add(format!("CAST(min({qc}) AS VARCHAR)")));
                m.insert("max", q.add(format!("CAST(max({qc}) AS VARCHAR)")));
            }
            if s.kind == "number" {
                m.insert("mean", q.add(format!("avg({qc})")));
                m.insert("std", q.add(format!("stddev_samp({qc})")));
                m.insert("q1", q.add(format!("quantile_cont({qc}, 0.25)")));
                m.insert("q3", q.add(format!("quantile_cont({qc}, 0.75)")));
            }
            idx.push(m);
        }
        let r = ctx
            .engine
            .query(&format!("SELECT {} FROM ({src}) AS t", q.sel.join(", ")))?;
        let row = r.rows.first().cloned().unwrap_or_default();
        let g = |i: usize| row.get(i).cloned().unwrap_or(Value::Null);
        for (s, m) in stats.iter_mut().zip(&idx) {
            s.nn = m.get("nn").map(|i| as_i64(&g(*i))).unwrap_or(0);
            s.distinct = m.get("distinct").map(|i| as_i64(&g(*i))).unwrap_or(0);
            s.blanks = m.get("blanks").map(|i| as_i64(&g(*i))).unwrap_or(0);
            s.ws = m.get("ws").map(|i| as_i64(&g(*i))).unwrap_or(0);
            s.min_len = m.get("minlen").map(|i| as_i64(&g(*i)));
            s.max_len = m.get("maxlen").map(|i| as_i64(&g(*i)));
            s.min = m.get("min").and_then(|i| as_s(&g(*i)));
            s.max = m.get("max").and_then(|i| as_s(&g(*i)));
            s.mean = m.get("mean").and_then(|i| as_f64(&g(*i)));
            s.std = m.get("std").and_then(|i| as_f64(&g(*i)));
            s.q1 = m.get("q1").and_then(|i| as_f64(&g(*i)));
            s.q3 = m.get("q3").and_then(|i| as_f64(&g(*i)));
        }
    }

    // ---- B: infer what text columns really hold, from the first 2000 rows
    let text_idx: Vec<usize> = stats
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == "text" && s.nn - s.blanks > 0)
        .map(|(i, _)| i)
        .collect();
    for s in stats.iter_mut() {
        s.inferred = s.kind.to_string();
    }
    if !text_idx.is_empty() {
        let mut q = Q { sel: vec![] };
        let mut ix: Vec<(usize, usize, usize, usize, usize, Vec<usize>)> = vec![];
        for &i in &text_idx {
            let qc = qi(&stats[i].name);
            let nb = q.add(format!(
                "count(*) FILTER (WHERE {qc} IS NOT NULL AND trim({qc}) <> '')"
            ));
            let num = q.add(format!(
                "greatest(count({}), count({}))",
                num_clean(&qc, '.'),
                num_clean(&qc, ',')
            ));
            let lz = q.add(format!(
                r"count(*) FILTER (WHERE regexp_matches(trim({qc}), '^0[0-9]+$'))"
            ));
            let bo = q.add(format!(
                "count(*) FILTER (WHERE lower(trim({qc})) IN ({BOOL_TRUE}, {BOOL_FALSE}))"
            ));
            let fm: Vec<usize> = DATE_FORMATS
                .iter()
                .map(|(f, _)| q.add(format!("count({})", strp(&qc, f))))
                .collect();
            ix.push((i, nb, num, lz, bo, fm));
        }
        let r = ctx.engine.query(&format!(
            "SELECT {} FROM (SELECT * FROM ({src}) AS t LIMIT 2000) AS smp",
            q.sel.join(", ")
        ))?;
        let row = r.rows.first().cloned().unwrap_or_default();
        let g = |i: usize| as_i64(row.get(i).unwrap_or(&Value::Null));
        for (i, nb, num, lz, bo, fm) in ix {
            let nbv = g(nb);
            if nbv < 1 {
                continue;
            }
            let (mut best, mut best_n) = (0usize, 0i64);
            for (k, &ci) in fm.iter().enumerate() {
                if g(ci) > best_n {
                    best = k;
                    best_n = g(ci);
                }
            }
            let s = &mut stats[i];
            let frac = |c: i64| c as f64 / nbv as f64;
            if best_n >= 2 && frac(best_n) >= 0.6 {
                s.inferred = "date".into();
                s.date_fmt = Some(DATE_FORMATS[best].0.to_string());
                // d/m vs m/d ambiguity: both formats parse everything in the sample.
                let dm = DATE_FORMATS.iter().position(|f| f.0 == "%d/%m/%Y");
                let md = DATE_FORMATS.iter().position(|f| f.0 == "%m/%d/%Y");
                if let (Some(a), Some(b)) = (dm, md) {
                    if (best == a || best == b) && g(fm[a]) == g(fm[b]) {
                        s.ambiguous = true;
                    }
                }
            } else if frac(g(num)) >= 0.6 && g(lz) == 0 {
                s.inferred = "number".into();
            } else if frac(g(bo)) >= 0.95 && s.distinct <= 6 {
                s.inferred = "boolean".into();
            }
        }
    }

    // ---- C: exact validity for inferred text types
    for s in stats.iter_mut() {
        if s.kind == "text" && s.inferred == "number" {
            decimal_sign(ctx, &src, s)?;
        }
        if s.kind != "text" {
            s.valid = s.nn;
            continue;
        }
        let nonblank = (s.nn - s.blanks).max(0);
        let qc = qi(&s.name);
        let parse = match (s.inferred.as_str(), &s.date_fmt) {
            ("date", Some(f)) => Some(strp(&qc, f)),
            ("number", _) => Some(num_clean(&qc, s.decimal)),
            ("boolean", _) => Some(bool_expr(&qc)),
            _ => None,
        };
        match parse {
            None => s.valid = nonblank,
            Some(p) => {
                let extra = match s.inferred.as_str() {
                    "number" => ", count(*) FILTER (WHERE x IS NOT NULL AND x <> floor(x)), CAST(min(x) AS VARCHAR), CAST(max(x) AS VARCHAR), avg(x), stddev_samp(x), quantile_cont(x, 0.25), quantile_cont(x, 0.75)".to_string(),
                    "date" => ", 0, CAST(min(x) AS VARCHAR), CAST(max(x) AS VARCHAR), NULL, NULL, NULL, NULL".to_string(),
                    _ => ", 0, NULL, NULL, NULL, NULL, NULL, NULL".to_string(),
                };
                let r = ctx.engine.query(&format!(
                    "SELECT count(x){extra} FROM (SELECT {p} AS x FROM ({src}) AS t) AS u"
                ))?;
                let row = r.rows.first().cloned().unwrap_or_default();
                let g = |i: usize| row.get(i).cloned().unwrap_or(Value::Null);
                s.valid = as_i64(&g(0));
                s.errors = (nonblank - s.valid).max(0);
                s.integral = as_i64(&g(1)) == 0;
                s.min = as_s(&g(2));
                s.max = as_s(&g(3));
                s.mean = as_f64(&g(4));
                s.std = as_f64(&g(5));
                s.q1 = as_f64(&g(6));
                s.q3 = as_f64(&g(7));
                if s.errors > 0 {
                    let r = ctx.engine.query(&format!(
                        "SELECT DISTINCT trim(CAST({qc} AS VARCHAR)) FROM ({src}) AS t WHERE {qc} IS NOT NULL AND trim({qc}) <> '' AND ({p}) IS NULL LIMIT 5"
                    ))?;
                    s.error_examples = r.rows.iter().filter_map(|r| as_s(&r[0])).collect();
                }
            }
        }
    }

    // ---- A2: outlier counts (IQR x3 = "extreme") for numeric columns
    let out_idx: Vec<usize> = stats
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            (s.kind == "number" || s.inferred == "number") && s.q1.is_some() && s.q3.is_some()
        })
        .map(|(i, _)| i)
        .collect();
    if !out_idx.is_empty() && n > 0 {
        let mut q = Q { sel: vec![] };
        let mut ix = vec![];
        for &i in &out_idx {
            let s = &stats[i];
            let (q1, q3) = (s.q1.unwrap_or(0.0), s.q3.unwrap_or(0.0));
            let iqr = q3 - q1;
            if iqr.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
                continue;
            }
            let x = if s.kind == "number" {
                format!("CAST({} AS DOUBLE)", qi(&s.name))
            } else {
                num_clean(&qi(&s.name), s.decimal)
            };
            let (lo, hi) = (q1 - 3.0 * iqr, q3 + 3.0 * iqr);
            ix.push((
                i,
                q.add(format!(
                    "count(*) FILTER (WHERE {x} < {lo:?} OR {x} > {hi:?})"
                )),
            ));
        }
        if !ix.is_empty() {
            let r = ctx
                .engine
                .query(&format!("SELECT {} FROM ({src}) AS t", q.sel.join(", ")))?;
            let row = r.rows.first().cloned().unwrap_or_default();
            for (i, k) in ix {
                stats[i].outliers = as_i64(row.get(k).unwrap_or(&Value::Null));
            }
        }
    }

    // ---- E: near-duplicate / mixed-case clusters on categorical text columns
    for s in stats.iter_mut() {
        if s.inferred == "text"
            && s.kind == "text"
            && s.distinct >= 2
            && s.distinct <= 400
            && s.distinct * 3 <= s.nn
        {
            let vals = distinct_text(ctx, &src, &s.name, 400)?;
            s.clusters = cluster_values(&vals, 0.9);
        }
    }

    // ---- D: distribution detail per column
    let mut out = vec![];
    for s in &stats {
        let mut v = column_json(s, n);
        if detail {
            let d = column_detail(ctx, &src, s)?;
            if let Value::Object(m) = d {
                if let Value::Object(vm) = &mut v {
                    vm.extend(m);
                }
            }
        }
        out.push(v);
    }
    Ok(Value::Array(out))
}

fn column_json(s: &Stat, n: i64) -> Value {
    let empty = (n - s.nn) + s.blanks;
    let (valid, errors) = if s.kind == "text" && s.inferred != "text" {
        (s.valid, s.errors)
    } else {
        ((n - empty).max(0), 0)
    };
    let mut issues: Vec<Value> = vec![];
    let mut issue = |kind: &str, count: i64, detail: Value| {
        if count > 0 {
            issues.push(json!({"kind": kind, "count": count, "detail": detail}));
        }
    };
    issue(
        "blanks",
        empty,
        json!({"nulls": n - s.nn, "empty_strings": s.blanks}),
    );
    issue("whitespace", s.ws, json!({}));
    if s.kind == "text" {
        let case_impact: i64 = s
            .clusters
            .iter()
            .filter(|c| c.kind == "case")
            .map(|c| c.impact)
            .sum();
        let fuzzy_impact: i64 = s
            .clusters
            .iter()
            .filter(|c| c.kind == "fuzzy")
            .map(|c| c.impact)
            .sum();
        issue("mixed_case", case_impact, json!({}));
        issue("near_duplicates", fuzzy_impact, json!({}));
        match s.inferred.as_str() {
            "date" => issue(
                "dates_as_text",
                s.valid,
                json!({"format": s.date_fmt, "display": s.date_fmt.as_deref().map(date_display), "ambiguous": s.ambiguous}),
            ),
            "number" => issue("numbers_as_text", s.valid, json!({"integer": s.integral})),
            "boolean" => issue("booleans_as_text", s.valid, json!({})),
            _ => {}
        }
        if s.inferred != "text" {
            issue("errors", errors, json!({"examples": s.error_examples}));
        }
    }
    issue(
        "outliers",
        s.outliers,
        json!({"method": "iqr", "threshold": 3}),
    );
    if s.distinct == 1 && s.nn > 1 {
        issue("constant", s.nn, json!({}));
    }
    json!({
        "column": s.name,
        "type": s.ty,
        "kind": s.kind,
        "inferred_type": s.inferred,
        "date_format": s.date_fmt,
        "date_ambiguous": s.ambiguous,
        "integral": s.integral,
        "decimal": s.decimal.to_string(),
        "decimal_open": s.decimal_open,
        "rows": n,
        "nulls": n - s.nn,
        "blanks": s.blanks,
        "empty": empty,
        "distinct": s.distinct,
        "valid": valid,
        "errors": errors,
        "valid_pct": pct(valid, n),
        "empty_pct": pct(empty, n),
        "error_pct": pct(errors, n),
        "min": s.min,
        "max": s.max,
        "mean": s.mean,
        "std": s.std,
        "q1": s.q1,
        "q3": s.q3,
        "min_len": s.min_len,
        "max_len": s.max_len,
        "error_examples": s.error_examples,
        "issues": issues,
        "clusters": s.clusters.iter().map(cluster_json).collect::<Vec<_>>(),
    })
}

/// Find the decimal sign from every value of a text column, not from a sample. A value such as
/// "12,75" or "1,234.50" proves it, "1,234" does not. Where some values prove a comma and others
/// a point, the column stays text: either reading would turn "1,234" into a wrong number.
fn decimal_sign(ctx: &Ctx, src: &str, s: &mut Stat) -> Result<()> {
    let from = format!("({src}) AS t");
    let (point, comma, open) = decimal_proof(ctx, "", &from, &qi(&s.name))?;
    if point > 0 && comma > 0 {
        s.inferred = "text".into();
    } else {
        s.decimal = if comma > 0 { ',' } else { '.' };
        s.decimal_open = point == 0 && comma == 0 && open > 0;
    }
    Ok(())
}

/// Numeric SQL expression for a column when it has one (native number/date, or text that
/// parses as one).
fn value_expr(s: &Stat) -> Option<(String, &'static str)> {
    let q = qi(&s.name);
    match (s.kind, s.inferred.as_str()) {
        ("number", _) => Some((format!("CAST({q} AS DOUBLE)"), "number")),
        ("date", _) => Some((format!("epoch(CAST({q} AS TIMESTAMP))"), "date")),
        ("text", "number") => Some((num_clean(&q, s.decimal), "number")),
        ("text", "date") => s
            .date_fmt
            .as_ref()
            .map(|f| (format!("epoch({})", strp(&q, f)), "date")),
        _ => None,
    }
}

/// Top values, histogram and pattern examples for one column.
fn column_detail(ctx: &Ctx, src: &str, s: &Stat) -> Result<Value> {
    let qc = qi(&s.name);
    let mut m = Map::new();
    let uniqueish = s.distinct > 1000 && s.distinct * 2 > s.nn;
    if s.nn > 0 && !uniqueish && !is_nested(&s.ty) {
        let r = ctx.engine.query(&format!(
            "SELECT CAST({qc} AS VARCHAR) AS v, count(*) AS c FROM ({src}) AS t WHERE {qc} IS NOT NULL GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 10"
        ))?;
        m.insert(
            "top_values".into(),
            Value::Array(
                r.rows
                    .iter()
                    .map(|r| json!({"value": as_s(&r[0]), "count": as_i64(&r[1])}))
                    .collect(),
            ),
        );
    } else {
        m.insert("top_values".into(), json!([]));
    }
    if let Some((x, hk)) = value_expr(s) {
        let r = ctx.engine.query(&format!(
            "SELECT min(x), max(x) FROM (SELECT {x} AS x FROM ({src}) AS t) AS u WHERE x IS NOT NULL AND isfinite(x)"
        ))?;
        let (lo, hi) = r
            .rows
            .first()
            .map(|r| (as_f64(&r[0]), as_f64(&r[1])))
            .unwrap_or((None, None));
        if let (Some(lo), Some(hi)) = (lo, hi) {
            if hi > lo {
                let bins = 20usize;
                let w = (hi - lo) / bins as f64;
                let r = ctx.engine.query(&format!(
                    "SELECT LEAST(CAST(floor((x - {lo:?}) / {w:?}) AS INTEGER), {}) AS b, count(*) FROM (SELECT {x} AS x FROM ({src}) AS t) AS u WHERE x IS NOT NULL AND isfinite(x) GROUP BY 1 ORDER BY 1",
                    bins - 1
                ))?;
                let mut counts = vec![0i64; bins];
                for row in &r.rows {
                    let b = as_i64(&row[0]).clamp(0, bins as i64 - 1) as usize;
                    counts[b] += as_i64(&row[1]);
                }
                m.insert(
                    "histogram".into(),
                    json!({"kind": hk, "min": lo, "max": hi, "width": w, "counts": counts}),
                );
            }
        }
    }
    if s.kind == "text" && s.nn > 0 {
        let r = ctx.engine.query(&format!(
            "SELECT pat, count(*) AS c, any_value(v) AS ex FROM (SELECT trim(CAST({qc} AS VARCHAR)) AS v, regexp_replace(regexp_replace(trim(CAST({qc} AS VARCHAR)), '[0-9]+', '9', 'g'), '[A-Za-z]+', 'A', 'g') AS pat FROM ({src}) AS t WHERE {qc} IS NOT NULL AND trim({qc}) <> '' LIMIT 20000) AS u GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 5"
        ))?;
        m.insert(
            "pattern_examples".into(),
            Value::Array(
                r.rows
                    .iter()
                    .map(|r| json!({"pattern": as_s(&r[0]), "count": as_i64(&r[1]), "example": as_s(&r[2])}))
                    .collect(),
            ),
        );
    }
    Ok(Value::Object(m))
}

/// One column's full profile (top values, histogram, patterns, clusters), used by the profile
/// panel. Profiles only that column, so it stays cheap on wide tables.
pub fn profile_column(ctx: &Ctx, base: &str, column: &str) -> Result<Value> {
    let cols = data_cols(describe(ctx, base)?);
    let c = find(&cols, column)?;
    let narrow = format!("SELECT {} FROM ({base}) AS t", qi(&c.name));
    let all = profile_sql(ctx, &narrow, None, true)?;
    all.as_array()
        .and_then(|a| a.first().cloned())
        .ok_or_else(|| OpError::invalid(format!("unknown column '{column}'")))
}

// ================================================================ suggest

pub fn suggest_steps(ctx: &Ctx, table: &str) -> Result<Value> {
    let base = ctx.source_sql(Some(table), None)?;
    suggest_sql(ctx, &base)
}

pub fn suggest_sql(ctx: &Ctx, base: &str) -> Result<Value> {
    let prof = profile_sql(ctx, base, None, false)?;
    let cols = prof.as_array().cloned().unwrap_or_default();
    let n = cols.first().and_then(|c| c["rows"].as_i64()).unwrap_or(0);
    let mut out: Vec<Value> = vec![];
    if n == 0 {
        return Ok(Value::Array(out));
    }
    let sev = |impact: i64| if impact * 20 >= n { "high" } else { "low" };
    let mut push = |kind: &str,
                    column: Option<&str>,
                    step: Value,
                    reason: String,
                    impact: i64,
                    detail: Value| {
        let id = format!("{kind}:{}", column.unwrap_or("*"));
        out.push(json!({
            "id": id, "kind": kind, "column": column, "step": step,
            "reason": reason, "impact_rows": impact, "severity": sev(impact), "detail": detail,
        }));
    };
    let stats: Vec<Cols> = cols.iter().map(Cols::from).collect();

    // table-level: completely empty rows, exact duplicate rows
    let all: Vec<Col> = describe(ctx, base)?
        .into_iter()
        .filter(|c| c.name != RN)
        .collect();
    if !all.is_empty() {
        let blank_all = all.iter().map(blank_pred).collect::<Vec<_>>().join(" AND ");
        let r = ctx.engine.query(&format!(
            "SELECT count(*) FILTER (WHERE {blank_all}) FROM ({base}) AS t"
        ))?;
        let empty_rows = r.rows.first().map(|r| as_i64(&r[0])).unwrap_or(0);
        if empty_rows > 0 {
            push(
                "empty_rows",
                None,
                json!({"op": "drop_nulls"}),
                format!(
                    "Remove {empty_rows} completely empty row{}",
                    plural(empty_rows)
                ),
                empty_rows,
                json!({}),
            );
        }
        if n * all.len() as i64 <= 40_000_000 {
            let r = ctx.engine.query(&format!(
                "SELECT (SELECT count(*) FROM ({base}) AS a) - (SELECT count(*) FROM (SELECT DISTINCT * FROM ({base}) AS b) AS c)"
            ))?;
            let dups = r.rows.first().map(|r| as_i64(&r[0])).unwrap_or(0);
            if dups > 0 {
                push(
                    "duplicates",
                    None,
                    json!({"op": "dedupe", "keep": "first"}),
                    format!(
                        "Remove {dups} duplicate row{} (identical in every column)",
                        plural(dups)
                    ),
                    dups,
                    json!({}),
                );
            }
        }
    }

    // whitespace (one step over all affected columns)
    let ws: Vec<&Cols> = stats.iter().filter(|s| s.ws > 0).collect();
    if !ws.is_empty() {
        let any = ws
            .iter()
            .map(|s| {
                let q = qi(&s.name);
                format!("({q} <> trim({q}) OR {q} LIKE '%  %')")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let r = ctx.engine.query(&format!(
            "SELECT count(*) FILTER (WHERE {any}) FROM ({base}) AS t"
        ))?;
        let rows = r.rows.first().map(|r| as_i64(&r[0])).unwrap_or(0);
        let names: Vec<String> = ws.iter().map(|s| s.name.clone()).collect();
        push(
            "whitespace",
            None,
            json!({"op": "trim", "columns": names}),
            format!(
                "Trim stray spaces in {} ({rows} row{})",
                join_names(&names),
                plural(rows)
            ),
            rows,
            json!({"columns": names}),
        );
    }

    for s in &stats {
        let c = s.name.as_str();
        match s.inferred.as_str() {
            "date" if s.kind == "text" && s.valid_pct_of_nonblank() >= 80.0 => {
                let fmt = s.date_format.clone().unwrap_or_default();
                let to = if has_time(&fmt) { "datetime" } else { "date" };
                push(
                    "dates_as_text",
                    Some(c),
                    json!({"op": "change_type", "column": c, "to": to, "format": fmt, "on_error": "null"}),
                    format!(
                        "Parse {c} as {to} ({}, {:.1}% valid{})",
                        date_display(&fmt),
                        s.valid_pct_of_nonblank(),
                        if s.ambiguous {
                            "; day/month order is ambiguous"
                        } else {
                            ""
                        }
                    ),
                    s.valid,
                    json!({"format": fmt, "display": date_display(&fmt), "ambiguous": s.ambiguous, "error_examples": s.error_examples}),
                );
            }
            "number" if s.kind == "text" && s.valid_pct_of_nonblank() >= 80.0 => {
                let to = if s.integral { "integer" } else { "number" };
                push(
                    "numbers_as_text",
                    Some(c),
                    json!({"op": "change_type", "column": c, "to": to, "decimal": s.decimal, "on_error": "null"}),
                    format!(
                        "Convert {c} from text to {to} ({:.1}% valid{})",
                        s.valid_pct_of_nonblank(),
                        if s.decimal == "," {
                            "; the comma is read as the decimal sign"
                        } else if s.decimal_open {
                            "; check the decimal sign: 1,234 is read as 1234, and 1.234 as a little more than 1"
                        } else {
                            ""
                        }
                    ),
                    s.valid,
                    json!({"error_examples": s.error_examples}),
                );
            }
            "boolean" if s.kind == "text" => push(
                "booleans_as_text",
                Some(c),
                json!({"op": "change_type", "column": c, "to": "boolean", "on_error": "null"}),
                format!("Convert {c} from text to true/false"),
                s.valid,
                json!({}),
            ),
            _ => {}
        }
        // near duplicates and mixed case
        for (kind, label) in [("fuzzy", "near_duplicates"), ("case", "mixed_case")] {
            let cl: Vec<&Value> = s.clusters.iter().filter(|x| x["kind"] == kind).collect();
            if cl.is_empty() {
                continue;
            }
            let mut mapping = Map::new();
            let mut impact = 0i64;
            for x in &cl {
                let canon = x["canonical"].as_str().unwrap_or("");
                impact += x["impact"].as_i64().unwrap_or(0);
                for mem in x["members"].as_array().into_iter().flatten().skip(1) {
                    mapping.insert(
                        mem["value"].as_str().unwrap_or("").to_string(),
                        json!(canon),
                    );
                }
            }
            let first = cl[0];
            let sample: Vec<String> = first["members"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
                .map(|m| format!("'{}'", m["value"].as_str().unwrap_or("")))
                .collect();
            let reason = if kind == "fuzzy" {
                format!(
                    "Merge {} into '{}' in {c}{}",
                    sample.join(", "),
                    first["canonical"].as_str().unwrap_or(""),
                    if cl.len() > 1 {
                        format!(
                            " (+{} more group{})",
                            cl.len() - 1,
                            plural(cl.len() as i64 - 1)
                        )
                    } else {
                        String::new()
                    }
                )
            } else {
                format!(
                    "Make capitalisation consistent in {c} ({} -> '{}')",
                    sample.join(", "),
                    first["canonical"].as_str().unwrap_or("")
                )
            };
            push(
                label,
                Some(c),
                json!({"op": "standardize", "column": c, "mapping": mapping}),
                reason,
                impact,
                json!({"clusters": cl}),
            );
        }
        if s.outliers > 0 && s.outliers * 20 <= n {
            push(
                "outliers",
                Some(c),
                json!({"op": "outliers", "column": c, "method": "iqr", "threshold": 3, "action": "flag"}),
                format!(
                    "Flag {} extreme outlier{} in {c} (beyond 3x the interquartile range)",
                    s.outliers,
                    plural(s.outliers)
                ),
                s.outliers,
                json!({"q1": s.q1, "q3": s.q3}),
            );
        }
        if s.empty > 0 && s.empty * 10 <= n * 3 && s.empty < n {
            push(
                "blanks",
                Some(c),
                json!({"op": "drop_nulls", "columns": [c]}),
                format!(
                    "Remove {} row{} where {c} is blank",
                    s.empty,
                    plural(s.empty)
                ),
                s.empty,
                json!({"alt": "fill"}),
            );
        }
    }
    let order = |k: &str| match k {
        "empty_rows" => 0,
        "duplicates" => 1,
        "whitespace" => 2,
        "dates_as_text" => 3,
        "numbers_as_text" => 4,
        "booleans_as_text" => 5,
        "mixed_case" => 6,
        "near_duplicates" => 7,
        "outliers" => 8,
        _ => 9,
    };
    out.sort_by(|a, b| {
        order(a["kind"].as_str().unwrap_or(""))
            .cmp(&order(b["kind"].as_str().unwrap_or("")))
            .then(b["impact_rows"].as_i64().cmp(&a["impact_rows"].as_i64()))
    });
    Ok(Value::Array(out))
}

fn plural(n: i64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn join_names(v: &[String]) -> String {
    match v.len() {
        0 => String::new(),
        1..=3 => v.join(", "),
        _ => format!("{}, {} and {} more", v[0], v[1], v.len() - 2),
    }
}

/// The few profile fields suggestions read, parsed back from the profile JSON.
struct Cols {
    name: String,
    kind: String,
    inferred: String,
    date_format: Option<String>,
    ambiguous: bool,
    decimal: String,
    decimal_open: bool,
    integral: bool,
    valid: i64,
    empty: i64,
    ws: i64,
    outliers: i64,
    q1: Option<f64>,
    q3: Option<f64>,
    nonblank: i64,
    error_examples: Vec<String>,
    clusters: Vec<Value>,
}

impl Cols {
    fn from(c: &Value) -> Cols {
        let issue = |k: &str| {
            c["issues"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|i| i["kind"] == k)
                .and_then(|i| i["count"].as_i64())
                .unwrap_or(0)
        };
        let rows = c["rows"].as_i64().unwrap_or(0);
        let empty = c["empty"].as_i64().unwrap_or(0);
        Cols {
            name: c["column"].as_str().unwrap_or("").into(),
            kind: c["kind"].as_str().unwrap_or("").into(),
            inferred: c["inferred_type"].as_str().unwrap_or("").into(),
            date_format: c["date_format"].as_str().map(String::from),
            ambiguous: c["date_ambiguous"].as_bool().unwrap_or(false),
            decimal: c["decimal"].as_str().unwrap_or(".").to_string(),
            decimal_open: c["decimal_open"].as_bool().unwrap_or(false),
            integral: c["integral"].as_bool().unwrap_or(false),
            valid: c["valid"].as_i64().unwrap_or(0),
            empty,
            ws: issue("whitespace"),
            outliers: issue("outliers"),
            q1: c["q1"].as_f64(),
            q3: c["q3"].as_f64(),
            nonblank: (rows - empty).max(0),
            error_examples: c["error_examples"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            clusters: c["clusters"].as_array().cloned().unwrap_or_default(),
        }
    }

    fn valid_pct_of_nonblank(&self) -> f64 {
        if self.nonblank == 0 {
            0.0
        } else {
            self.valid as f64 * 100.0 / self.nonblank as f64
        }
    }
}

// ================================================================ persistence (`queries:`)

pub fn check_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let ok = name.len() <= 80
        && chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        inv("name must start with a letter or '_' and contain only letters, digits and '_'")
    }
}

/// The queries in an old `.queries.yaml`: a list, alone or under `queries:`.
fn legacy_queries(text: &str) -> std::result::Result<Vec<QueryDef>, String> {
    let all: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
    let list = all.get("queries").cloned().unwrap_or(all);
    if list.is_null() {
        return Ok(vec![]);
    }
    let list = serde_json::to_value(list).map_err(|e| e.to_string())?;
    serde_json::from_value(list).map_err(|e| e.to_string())
}

/// One-time migration from the obsolete `.queries.yaml` sidecar into typed `project.yaml`.
/// The old file is renamed, not deleted; one that can't be read stays as it is, with a warning.
pub(super) fn migrate(ctx: &mut Ctx) -> Result<()> {
    let side = ctx.project.dir.join(LEGACY_SIDECAR);
    if !side.exists() || ctx.read_only {
        return Ok(());
    }
    let old = match std::fs::read_to_string(&side)
        .map_err(|e| e.to_string())
        .and_then(|text| legacy_queries(&text))
    {
        Ok(old) => old,
        Err(e) => {
            ctx.warnings.push(format!(
                "the old saved queries in {LEGACY_SIDECAR} could not be read, so they are missing here; the file was left as it is ({e})"
            ));
            return Ok(());
        }
    };
    let mut changed = false;
    for q in old {
        if !ctx
            .project
            .queries
            .iter()
            .any(|existing| existing.name.eq_ignore_ascii_case(&q.name))
        {
            ctx.project.queries.push(q);
            changed = true;
        }
    }
    if changed {
        ctx.project.save()?;
    }
    // Only now, with the queries saved, is the old file set aside, under a name that is free.
    let aside = (1..1000)
        .map(|n| match n {
            1 => format!("{LEGACY_SIDECAR}.old"),
            n => format!("{LEGACY_SIDECAR}.old{n}"),
        })
        .map(|name| ctx.project.dir.join(name))
        .find(|p| !p.exists());
    let failed = match aside {
        Some(aside) => std::fs::rename(&side, aside).err().map(|e| e.to_string()),
        None => Some("no name is free for it".to_string()),
    };
    if let Some(e) = failed {
        ctx.warnings.push(format!(
            "the old saved queries were taken over, but {LEGACY_SIDECAR} could not be renamed ({e}); as long as it is there, a query you delete comes back"
        ));
    }
    Ok(())
}

/// Saved queries from typed `ctx.project.queries`.
pub fn query_list(ctx: &Ctx) -> Result<Vec<Value>> {
    ctx.project
        .queries
        .iter()
        .map(|q| serde_json::to_value(q).map_err(|e| OpError::new("internal", e.to_string())))
        .collect()
}

pub fn query_get(ctx: &Ctx, name: &str) -> Result<Value> {
    query_list(ctx)?
        .into_iter()
        .find(|q| {
            q["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| OpError::new("not_found", format!("query '{name}'")))
}

fn materialized_path(ctx: &Ctx, name: &str) -> std::path::PathBuf {
    ctx.project
        .dir
        .join("data")
        .join("cleaned")
        .join(format!("{name}.parquet"))
}

/// Compile, store under `queries:` and register the result as a view (or, with `materialize`,
/// a Parquet file read through a view). Returns before/after row counts.
pub fn query_save(ctx: &mut Ctx, name: &str, query: &Value) -> Result<Value> {
    ctx.ensure_writable("saving cleaned tables")?;
    check_name(name)?;
    let (source, steps) = query_parts(query)?;
    if source.eq_ignore_ascii_case(name) {
        return inv("a cleaned table needs a different name than its source");
    }
    let materialize = query
        .get("materialize")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let sql = compile_sql(ctx, &source, &steps)?;
    let comp = query_compile(ctx, &source, &steps, None)?;
    let warnings = emptied(ctx, &comp, &steps, steps.len() as i64 - 1)?;
    let before = count_rows(ctx, &ctx.source_sql(Some(&source), None)?)?;
    let was_materialized = ctx
        .project
        .queries
        .iter()
        .find(|q| q.name.eq_ignore_ascii_case(name))
        .map(|q| q.materialize)
        .unwrap_or(false);
    let view_sql = if materialize {
        let p = materialized_path(ctx, name);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| OpError::new("io", e.to_string()))?;
        }
        ctx.engine.exec(&format!(
            "COPY ({}) TO {} (FORMAT PARQUET)",
            ctx.engine.exact_for_parquet(&sql),
            ql(&p.display().to_string())
        ))?;
        format!(
            "SELECT * FROM read_parquet({})",
            ql(&p.display().to_string())
        )
    } else {
        sql
    };
    let v = ops::view_save(
        ctx,
        &ViewArgs {
            name: name.to_string(),
            sql: view_sql,
        },
    )?;
    if was_materialized && !materialize {
        let _ = std::fs::remove_file(materialized_path(ctx, name));
    }
    let def = QueryDef {
        name: name.to_string(),
        source,
        materialize,
        steps,
    };
    let q = serde_json::to_value(&def).map_err(|e| OpError::new("internal", e.to_string()))?;
    ctx.project
        .queries
        .retain(|x| !x.name.eq_ignore_ascii_case(name));
    ctx.project.queries.push(def);
    ctx.project.save()?;
    Ok(json!({
        "query": q,
        "view": name,
        "materialized": materialize,
        "rows_before": before,
        "rows_after": v.row_count,
        "columns": v.columns,
        "warnings": warnings,
    }))
}

pub fn query_delete(ctx: &mut Ctx, name: &str) -> Result<Value> {
    ctx.ensure_writable("deleting cleaned tables")?;
    let before = ctx.project.queries.len();
    ctx.project
        .queries
        .retain(|x| !x.name.eq_ignore_ascii_case(name));
    if ctx.project.queries.len() == before {
        return Err(OpError::new("not_found", format!("query '{name}'")));
    }
    let _ = ops::view_remove(ctx, name);
    let _ = std::fs::remove_file(materialized_path(ctx, name));
    ctx.project.save()?;
    Ok(json!({"removed": true}))
}

/// CLI subcommands for `kalq clean`.
#[derive(Subcommand, Debug)]
pub enum CleanCmd {
    /// Profile every column of a table (valid/empty/error %, patterns, issues)
    Profile {
        table: String,
        #[arg(long)]
        sample: Option<usize>,
    },
    /// Suggest cleansing steps with row-impact counts
    Suggest { table: String },
    /// Apply JSON steps to a table and save as a cleaned query view (or materialized Parquet)
    Apply {
        table: String,
        /// Target query name
        #[arg(long = "as")]
        name: String,
        /// JSON step object (repeatable), e.g. --step '{"op":"trim","columns":["Region"]}'
        #[arg(long = "step", required = true)]
        steps: Vec<String>,
        /// Materialize to Parquet instead of a live SQL view
        #[arg(long)]
        materialize: bool,
    },
    /// List saved cleaned queries
    List,
    /// Show a saved cleaned query definition
    Show { name: String },
    /// Remove a saved cleaned query
    Rm { name: String },
}

pub fn clean_command(ctx: &mut Ctx, cmd: &CleanCmd) -> Result<Value> {
    match cmd {
        CleanCmd::Profile { table, sample } => profile(ctx, table, *sample),
        CleanCmd::Suggest { table } => suggest_steps(ctx, table),
        CleanCmd::Apply {
            table,
            name,
            steps,
            materialize,
        } => {
            let parsed: Vec<Value> = steps
                .iter()
                .map(|s| {
                    serde_json::from_str::<Value>(s)
                        .map_err(|e| OpError::usage(format!("invalid --step JSON: {e}")))
                })
                .collect::<Result<_>>()?;
            let saved = query_save(
                ctx,
                name,
                &json!({"source": table, "materialize": materialize, "steps": parsed}),
            )?;
            for w in saved["warnings"].as_array().into_iter().flatten() {
                ctx.warnings.extend(w.as_str().map(str::to_string));
            }
            Ok(saved)
        }
        CleanCmd::List => Ok(Value::Array(query_list(ctx)?)),
        CleanCmd::Show { name } => query_get(ctx, name),
        CleanCmd::Rm { name } => query_delete(ctx, name),
    }
}

/// Pseudo table summaries for the sidebar: every saved query with its column count.
pub fn query_summaries(ctx: &Ctx) -> Result<Value> {
    let list = query_list(ctx)?;
    Ok(Value::Array(
        list.iter()
            .map(|q| {
                let n = q["name"].as_str().unwrap_or("");
                let cols = ctx
                    .engine
                    .table_columns(None, n)
                    .map(|c| c.len())
                    .unwrap_or(0);
                json!({
                    "name": n,
                    "source": q["source"],
                    "materialize": q["materialize"],
                    "steps": q["steps"].as_array().map(|a| a.len()).unwrap_or(0),
                    "columns": cols,
                })
            })
            .collect(),
    ))
}
