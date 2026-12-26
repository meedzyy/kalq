//! Formula evaluation, saved formulas and calculated-column views.
//!
//! Design choice: a saved *row* formula (one that yields a value per row of its host table) is
//! materialised as a lazy VIEW named `<Table>__calc` = `SELECT t.*, <expr> AS "<name>", ... FROM
//! <Table> AS t`. Excel references to saved row expressions are expanded against the base
//! table, including their errors. Views are rebuilt each time a project is opened.
//! Saved *scalar* formulas are stored in `project.yaml` only and can be re-run with `kalq eval`.

use super::model::ModelCatalog;
use super::Ctx;
use crate::error::{OpError, Result};
use kalq_core::{FormulaDef, Syntax as CoreSyntax};
use kalq_engine::quote_ident;
use kalq_formula::ir::AggFunc;
use kalq_formula::{CompileOptions, ErrorCode, Expr, ExprKind, Grain, ScalarType, Syntax};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CALC_SUFFIX: &str = "__calc";

pub fn parse_syntax(s: &str) -> Result<CoreSyntax> {
    match s.to_ascii_lowercase().as_str() {
        "excel" => Ok(CoreSyntax::Excel),
        "sql" => Ok(CoreSyntax::Sql),
        o => Err(OpError::usage(format!(
            "unknown syntax '{o}' (expected excel or sql)"
        ))),
    }
}

fn to_formula_syntax(s: CoreSyntax) -> Syntax {
    match s {
        CoreSyntax::Excel => Syntax::Excel,
        CoreSyntax::Sql => Syntax::Sql,
    }
}

/// Strip any (repeated) `__calc` suffix: calculated formulas always target the base table.
pub fn base_table_name(name: &str) -> &str {
    let mut n = name;
    while n.len() > CALC_SUFFIX.len() && n.to_ascii_lowercase().ends_with(CALC_SUFFIX) {
        n = &n[..n.len() - CALC_SUFFIX.len()];
    }
    n
}

/// Warnings already counted in this request, by `__calc` view name.
pub type ErrorCounts = std::cell::RefCell<std::collections::HashMap<String, Vec<String>>>;

impl Ctx {
    /// The relation to read when a user opens `table`: the base table plus its saved calculated
    /// columns (`<table>__calc` view) when it has any; `<table>__calc` maps to the same view.
    pub fn display_table(&self, table: &str) -> String {
        let base = base_table_name(table);
        let is_project_table = self
            .project
            .tables
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case(base));
        if is_project_table {
            let v = format!("{base}{CALC_SUFFIX}");
            if self.engine.table_columns(None, &v).is_some() {
                return v;
            }
            return base.to_string();
        }
        table.to_string()
    }

    /// Names of the `<table>__calc` views that exist for this project.
    /// Count all errors, independently of the display row limit.
    pub fn calc_error_warnings(&self, source: &str) -> Vec<String> {
        self.calc_error_warnings_with(source, &ErrorCounts::default())
    }

    /// `calc_error_warnings` for several sources in one request: each `__calc` view is scanned
    /// once, however many tiles read it.
    pub fn calc_error_warnings_with(&self, source: &str, seen: &ErrorCounts) -> Vec<String> {
        let mut warnings = Vec::new();
        // Follow saved SQL definitions to a fixed point. The visited set also breaks cycles.
        let mut sources = vec![source.to_string()];
        let mut visited = std::collections::HashSet::new();
        loop {
            let mut added = false;
            for view in &self.project.views {
                if !visited.contains(&view.name.to_lowercase())
                    && sources.iter().any(|sql| mentions_name(sql, &view.name))
                {
                    visited.insert(view.name.to_lowercase());
                    sources.push(view.sql.clone());
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        for view in self.calc_views() {
            if !sources.iter().any(|sql| mentions_name(sql, &view)) {
                continue;
            }
            if let Some(known) = seen.borrow().get(&view) {
                warnings.extend(known.clone());
                continue;
            }
            let first = warnings.len();
            let columns: Vec<String> = self
                .engine
                .table_columns(None, &view)
                .unwrap_or_default()
                .into_iter()
                .map(|(name, _)| name)
                .filter(|name| name.ends_with("$err"))
                .collect();
            if columns.is_empty() {
                seen.borrow_mut().insert(view, vec![]);
                continue;
            }
            // One scan counts every saved column in this view.
            let counts = columns
                .iter()
                .map(|column| format!("count({})", quote_ident(column)))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("SELECT {counts} FROM {}", quote_ident(&view));
            match self.engine.query(&sql) {
                Ok(r) => {
                    for (i, column) in columns.iter().enumerate() {
                        let count = r
                            .rows
                            .first()
                            .and_then(|row| row.get(i))
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        if count > 0 {
                            let name = column.strip_suffix("$err").unwrap();
                            let table = base_table_name(&view);
                            warnings.push(if count == 1 {
                                format!("{table}.{name}: 1 row has an error and is left out of totals")
                            } else {
                                format!("{table}.{name}: {count} rows have errors and are left out of totals")
                            });
                        }
                    }
                }
                Err(e) => warnings.push(format!("cannot count errors in {view}: {e}")),
            }
            seen.borrow_mut().insert(view, warnings[first..].to_vec());
        }
        warnings
    }

    pub fn calc_views(&self) -> Vec<String> {
        let mut seen: Vec<String> = vec![];
        for f in &self.project.formulas {
            if let Some(t) = &f.table {
                let v = format!("{t}{CALC_SUFFIX}");
                if !seen.iter().any(|s| s.eq_ignore_ascii_case(&v))
                    && self.engine.table_columns(None, &v).is_some()
                {
                    seen.push(v);
                }
            }
        }
        seen
    }

    /// (Re)build `<table>__calc` views from the saved row formulas.
    pub fn refresh_calc(&mut self) {
        let cat = ModelCatalog { ctx: self };
        let mut tables: Vec<String> = vec![];
        for f in &self.project.formulas {
            if let Some(t) = &f.table {
                if !tables.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    tables.push(t.clone());
                }
            }
        }
        let mut stmts = vec![];
        let mut warns = vec![];
        // drop calculated views whose host table no longer has any saved formula
        if let Ok(r) = self.engine.query(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = 'main' AND table_type = 'VIEW' AND table_name LIKE '%\\_\\_calc' ESCAPE '\\'",
        ) {
            for row in r.rows {
                let Some(name) = row.first().and_then(|v| v.as_str()) else {
                    continue;
                };
                let base = &name[..name.len() - CALC_SUFFIX.len()];
                let is_project_table = self
                    .project
                    .tables
                    .iter()
                    .any(|t| t.name.eq_ignore_ascii_case(name));
                let is_saved_view = self
                    .project
                    .views
                    .iter()
                    .any(|v| v.name.eq_ignore_ascii_case(name));
                if !is_project_table
                    && !is_saved_view
                    && !tables.iter().any(|t| t.eq_ignore_ascii_case(base))
                {
                    stmts.push(format!("DROP VIEW IF EXISTS {}", quote_ident(name)));
                }
            }
        }
        for t in &tables {
            let view = quote_ident(&format!("{t}{CALC_SUFFIX}"));
            let mut cols = vec![];
            let mut host = None;
            for f in self.project.formulas.iter().filter(|f| {
                f.table
                    .as_deref()
                    .is_some_and(|x| x.eq_ignore_ascii_case(t))
            }) {
                let opts = CompileOptions {
                    current_table: Some(t),
                    output_name: Some(&f.name),
                };
                let compiled =
                    kalq_formula::compile(&f.expr, to_formula_syntax(f.syntax), &cat, &opts)
                        .map_err(OpError::from)
                        .and_then(|compiled| {
                            if f.syntax == CoreSyntax::Sql {
                                super::validate_read_only_sql(&self.engine, &compiled.query_sql)?;
                                self.engine.check_single_read(&compiled.query_sql)?;
                            }
                            Ok(compiled)
                        });
                match compiled {
                    Ok(c) if matches!(c.grain, Grain::Row { .. }) => {
                        cols.push(format!("{} AS {}", c.expr_sql, quote_ident(&f.name)));
                        if let Some(err) = c.err_sql {
                            cols.push(format!(
                                "{err} AS {}",
                                quote_ident(&format!("{}$err", f.name))
                            ));
                        }
                        if host.is_none() {
                            host = kalq_formula::Catalog::resolve_table(&cat, None, t)
                                .map(|i| i.sql_name);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => warns.push(format!("formula '{}' on '{t}': {e}", f.name)),
                }
            }
            match (host, cols.is_empty()) {
                (Some(h), false) => stmts.push(format!(
                    "CREATE OR REPLACE VIEW {view} AS SELECT t.*, {} FROM {h} AS t",
                    cols.join(", ")
                )),
                _ => stmts.push(format!("DROP VIEW IF EXISTS {view}")),
            }
        }
        for s in stmts {
            if let Err(e) = self.engine.exec(&s) {
                warns.push(format!("calculated view: {e}"));
            }
        }
        self.warnings.extend(warns);
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct EvalArgs {
    pub formula: String,
    pub table: Option<String>,
    #[serde(default)]
    pub syntax: Option<String>,
    #[serde(default)]
    pub show_sql: bool,
    pub save: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct EvalOut {
    pub warnings: Vec<String>,
    /// "scalar" or "row"
    pub grain: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub truncated: bool,
    /// Present for scalar formulas yielding a single value.
    pub value: Option<Value>,
    /// Excel error literal (e.g. `#DIV/0!`) when the value is an error.
    pub error: Option<String>,
    pub sql: Option<String>,
    pub saved: Option<String>,
    pub error_rows: Option<u64>,
    /// Name of the calculated view, when a row formula was saved.
    pub view: Option<String>,
}

fn err_literal(v: &Value) -> Option<String> {
    v.as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .and_then(ErrorCode::from_code)
        .map(|c| c.literal().to_string())
}

/// Render error literals while retaining the numeric companion for consumers.
pub(super) fn render_errors(result: &mut kalq_engine::QueryResult) {
    for (err_index, column) in result.columns.iter().enumerate() {
        let Some(name) = column.name.strip_suffix("$err") else {
            continue;
        };
        let Some(value_index) = result.columns.iter().position(|c| c.name == name) else {
            continue;
        };
        for row in &mut result.rows {
            if let Some(literal) = row.get(err_index).and_then(err_literal) {
                row[value_index] = Value::String(literal);
            }
        }
    }
}

/// As in Excel, functions over a range of numbers skip text. A whole column of amounts that came
/// in as text ("$1,200", "1.234,56") then adds up to 0, so name every such column.
fn skipped_text(ir: &Expr) -> Vec<String> {
    // Column name, and whether the column itself is text.
    let mut columns: Vec<(&str, bool)> = vec![];
    ir.walk(&mut |e| {
        let ExprKind::Aggregate(a) = &e.kind else {
            return;
        };
        if matches!(
            a.func,
            AggFunc::CountA
                | AggFunc::CountBlank
                | AggFunc::CountRows
                | AggFunc::CountUnique
                | AggFunc::And
                | AggFunc::Or
                | AggFunc::StringAgg
        ) {
            return;
        }
        for arg in [&a.arg, &a.arg2].into_iter().flatten() {
            // Also text made from a column: SUM(TRIM(T[amount])).
            if arg.ty.scalar != ScalarType::Text {
                continue;
            }
            arg.walk(&mut |x| {
                if let ExprKind::Col { column, .. } = &x.kind {
                    let found = (column.as_str(), x.ty.scalar == ScalarType::Text);
                    if !columns.contains(&found) {
                        columns.push(found);
                    }
                }
            });
        }
    });
    columns
        .into_iter()
        .map(|(c, text)| {
            if !text {
                return format!(
                    "the formula makes text out of column '{c}', and number functions such as SUM skip text"
                );
            }
            format!(
                "column '{c}' holds text, and number functions such as SUM skip text. A column is text when some of its cells are, such as an amount typed with its currency sign or \"N/A\""
            )
        })
        .collect()
}

pub fn eval(ctx: &mut Ctx, a: &EvalArgs) -> Result<EvalOut> {
    eval_impl(ctx, a).map_err(|e| super::plugin_error(ctx, &a.formula, e))
}

fn eval_impl(ctx: &mut Ctx, a: &EvalArgs) -> Result<EvalOut> {
    if a.save.is_some() {
        ctx.ensure_writable("saving formulas")?;
    }
    let syntax = a
        .syntax
        .as_deref()
        .map(parse_syntax)
        .transpose()?
        .unwrap_or_default();
    let mut a = a.clone();
    if let Some(t) = &a.table {
        a.table = Some(base_table_name(t).to_string());
    }
    let a = &a;
    let out_name = a.save.clone().unwrap_or_else(|| "result".into());
    let limit = a.limit.unwrap_or(20);
    let compiled = {
        let cat = ModelCatalog { ctx };
        let opts = CompileOptions {
            current_table: a.table.as_deref(),
            output_name: Some(&out_name),
        };
        kalq_formula::compile(&a.formula, to_formula_syntax(syntax), &cat, &opts)?
    };
    if syntax == CoreSyntax::Sql {
        super::validate_read_only_sql(&ctx.engine, &compiled.query_sql)?;
        ctx.engine.check_single_read(&compiled.query_sql)?;
    }
    let is_row = matches!(compiled.grain, Grain::Row { .. });
    let has_err = compiled.err_sql.is_some();
    let err_col = format!("{out_name}$err");
    let ty = format!("{:?}", compiled.ty).to_lowercase();

    let (columns, rows, truncated, value, error) = if is_row {
        let sel = if has_err {
            format!("{}, {}", quote_ident(&out_name), quote_ident(&err_col))
        } else {
            quote_ident(&out_name)
        };
        let sql = format!("SELECT {sel} FROM ({})", compiled.query_sql);
        let r = ctx.engine.query_limit(&sql, limit.saturating_add(1))?;
        let truncated = r.rows.len() > limit;
        let rows: Vec<Vec<Value>> = r
            .rows
            .into_iter()
            .take(limit)
            .map(|row| {
                let v = match (row.first(), row.get(1).and_then(err_literal)) {
                    (_, Some(lit)) => Value::String(lit),
                    (Some(v), None) => v.clone(),
                    _ => Value::Null,
                };
                vec![v]
            })
            .collect();
        (vec![out_name.clone()], rows, truncated, None, None)
    } else {
        let r = ctx
            .engine
            .query_limit(&compiled.query_sql, limit.saturating_add(1))?;
        let names: Vec<String> = r.columns.iter().map(|c| c.name.clone()).collect();
        let single =
            r.rows.len() == 1 && (names.len() == 1 || (names.len() == 2 && names[1] == err_col));
        if single {
            let row = &r.rows[0];
            let error = row.get(1).and_then(err_literal);
            let value = if error.is_some() {
                Value::Null
            } else {
                row[0].clone()
            };
            (
                vec![names[0].clone()],
                vec![vec![error
                    .clone()
                    .map(Value::String)
                    .unwrap_or_else(|| value.clone())]],
                false,
                Some(value),
                error,
            )
        } else {
            let truncated = r.rows.len() > limit;
            let rows = r.rows.into_iter().take(limit).collect();
            (names, rows, truncated, None, None)
        }
    };

    let error_rows = if a.save.is_some() {
        if has_err {
            let sql = format!(
                "SELECT count(*) FROM ({}) WHERE {} IS NOT NULL",
                compiled.query_sql,
                quote_ident(&err_col)
            );
            Some(ctx.engine.query(&sql)?.rows[0][0].as_u64().unwrap_or(0))
        } else {
            Some(0)
        }
    } else {
        None
    };
    let mut saved = None;
    let mut view = None;
    if let Some(name) = &a.save {
        if name.trim().is_empty() {
            return Err(OpError::invalid("formula name must not be empty"));
        }
        let def = FormulaDef {
            name: name.clone(),
            table: a.table.clone(),
            expr: a.formula.clone(),
            syntax,
        };
        match ctx
            .project
            .formulas
            .iter_mut()
            .find(|f| f.name.eq_ignore_ascii_case(name))
        {
            Some(f) => *f = def,
            None => ctx.project.formulas.push(def),
        }
        ctx.project.save()?;
        ctx.refresh_calc();
        saved = Some(name.clone());
        if is_row {
            view = a.table.as_ref().map(|t| format!("{t}{CALC_SUFFIX}"));
        }
    }
    // The formula's own source, plus the view it was saved into.
    let mut warnings = ctx.calc_error_warnings(&format!(
        "{} {}",
        compiled.query_sql,
        view.as_deref().map(quote_ident).unwrap_or_default()
    ));
    warnings.extend(skipped_text(&compiled.ir));
    Ok(EvalOut {
        warnings,
        grain: if is_row { "row" } else { "scalar" }.into(),
        ty,
        columns,
        rows,
        truncated,
        value,
        error,
        sql: a.show_sql.then(|| compiled.query_sql.clone()),
        saved,
        error_rows,
        view,
    })
}

#[derive(Debug, Serialize)]
pub struct FormulaListItem {
    pub name: String,
    pub table: Option<String>,
    pub syntax: CoreSyntax,
    pub expr: String,
}

pub fn formula_list(ctx: &Ctx) -> Vec<FormulaListItem> {
    ctx.project
        .formulas
        .iter()
        .map(|f| FormulaListItem {
            name: f.name.clone(),
            table: f.table.clone(),
            syntax: f.syntax,
            expr: f.expr.clone(),
        })
        .collect()
}

#[derive(Debug, Serialize)]
pub struct FormulaRemoveOut {
    pub removed: String,
}

pub fn formula_remove(ctx: &mut Ctx, name: &str) -> Result<FormulaRemoveOut> {
    ctx.ensure_writable("removing formulas")?;
    let before = ctx.project.formulas.len();
    ctx.project
        .formulas
        .retain(|f| !f.name.eq_ignore_ascii_case(name));
    if ctx.project.formulas.len() == before {
        return Err(OpError::new("not_found", format!("formula '{name}'")));
    }
    ctx.project.save()?;
    ctx.refresh_calc();
    Ok(FormulaRemoveOut {
        removed: name.to_string(),
    })
}

/// Conservative identifier matching, including SQL escaped quoted identifiers.
fn mentions_name(sql: &str, name: &str) -> bool {
    let sql = sql.to_lowercase();
    let name = name.to_lowercase();
    let quoted = format!("\"{}\"", name.replace('"', "\"\""));
    if sql.contains(&quoted) {
        return true;
    }
    sql.match_indices(&name).any(|(start, _)| {
        let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        !sql[..start].chars().next_back().is_some_and(ident)
            && !sql[start + name.len()..].chars().next().is_some_and(ident)
    })
}
