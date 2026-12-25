//! Formula and table quality-of-life endpoints: function catalog, live validation, completion,
//! plain-English intent, table creation, calculated-column CRUD and criteria quick-filters.
//! Engine work goes through `formula_adapter` (stopgap until the real ops are wired) on
//! `spawn_blocking`.

use crate::api::{json_err, json_ok, run_op};
use crate::{formula_adapter as ad, AppState};
use axum::extract::{Path, State};
use axum::response::Response;
use axum::Json;
pub use kalq_cli::ops::formulas::criteria_sql;
use kalq_cli::ops::{self, Ctx, RowsArgs};
use kalq_cli::{OpError, Result};
use kalq_engine::quote_ident;
use serde::Deserialize;
use serde_json::{json, Value};

macro_rules! respond {
    ($state:expr, $f:expr) => {
        match run_op($state, $f).await {
            Ok(v) => json_ok(&v),
            Err(e) => json_err(e),
        }
    };
}

pub async fn catalog(State(state): State<AppState>) -> Response {
    respond!(state, |ctx| ad::catalog(ctx))
}

#[derive(Debug, Deserialize)]
pub struct FormulaBody {
    #[serde(default)]
    pub table: Option<String>,
    #[serde(default)]
    pub formula: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub cursor: Option<usize>,
}

/// Validate and, when valid, attach a small result preview (value or first rows).
pub async fn validate(State(state): State<AppState>, Json(b): Json<FormulaBody>) -> Response {
    respond!(state, move |ctx| {
        let mut v = ad::validate(ctx, b.table.as_deref(), &b.formula)?;
        if v["ok"] == true {
            let a = ops::EvalArgs {
                formula: b.formula.clone(),
                table: b.table.clone(),
                syntax: None,
                show_sql: false,
                save: None,
                limit: Some(5),
            };
            if let Ok(o) = ops::eval(ctx, &a) {
                v["preview"] =
                    json!({"grain": o.grain, "value": o.value, "rows": o.rows, "error": o.error});
            }
        }
        Ok(v)
    })
}

pub async fn complete(State(state): State<AppState>, Json(b): Json<FormulaBody>) -> Response {
    respond!(state, move |ctx| {
        let cursor = b.cursor.unwrap_or(b.text.len());
        ad::complete(ctx, b.table.as_deref(), &b.text, cursor)
    })
}

pub async fn explain(State(state): State<AppState>, Json(b): Json<FormulaBody>) -> Response {
    respond!(state, move |ctx| {
        ops::formula_explain(ctx, b.table.as_deref().unwrap_or(""), &b.formula, 5)
    })
}

/// 1-3 candidate formulas for plain English, each with a live preview.
pub async fn intent(State(state): State<AppState>, Json(b): Json<FormulaBody>) -> Response {
    respond!(state, move |ctx| {
        let table = b.table.clone().unwrap_or_default();
        let found = ad::intent(ctx, &table, &b.text)?;
        let mut out = vec![];
        for c in found
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .take(3)
        {
            let formula = c["formula"].as_str().unwrap_or("").to_string();
            let a = ops::EvalArgs {
                formula: formula.clone(),
                table: b.table.clone(),
                syntax: None,
                show_sql: false,
                save: None,
                limit: Some(3),
            };
            let preview = match ops::eval(ctx, &a) {
                Ok(o) => {
                    json!({"ok": o.error.is_none(), "grain": o.grain, "value": o.value, "rows": o.rows, "error": o.error})
                }
                Err(e) => json!({"ok": false, "error": e.message}),
            };
            out.push(
                json!({"formula": formula, "explanation": c["explanation"], "preview": preview}),
            );
        }
        Ok(json!({ "candidates": out }))
    })
}

// ---------------------------------------------------------------- tables

pub async fn create_table(State(state): State<AppState>, Json(b): Json<Value>) -> Response {
    respond!(state, move |ctx| ad::create_table(ctx, &b))
}

pub async fn preview_table(State(state): State<AppState>, Json(b): Json<Value>) -> Response {
    respond!(state, move |ctx| ad::preview_table(ctx, &b))
}

// ---------------------------------------------------------------- calculated columns

pub async fn calc_list(State(state): State<AppState>, Path(t): Path<String>) -> Response {
    respond!(state, move |ctx| ad::calc_list(ctx, &t))
}

#[derive(Debug, Deserialize)]
pub struct CalcBody {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub formula: Option<String>,
}

pub async fn calc_add(
    State(state): State<AppState>,
    Path(t): Path<String>,
    Json(b): Json<CalcBody>,
) -> Response {
    respond!(state, move |ctx| {
        let name = b
            .name
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| OpError::invalid("a column name is required"))?;
        let formula = b
            .formula
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| OpError::invalid("a formula is required"))?;
        ad::calc_upsert(ctx, &t, name.trim(), &formula)
    })
}

/// Edit the formula and/or rename a calculated column. A rename that other formulas depend on
/// is refused by the op and reported in `dependents`.
pub async fn calc_patch(
    State(state): State<AppState>,
    Path((t, col)): Path<(String, String)>,
    Json(b): Json<CalcBody>,
) -> Response {
    respond!(state, move |ctx| {
        let mut result = json!({"name": col, "dependents": [], "columns": ad::calc_list(ctx, &t)?});
        if let Some(f) = b.formula.as_deref().filter(|f| !f.trim().is_empty()) {
            result = ad::calc_upsert(ctx, &t, &col, f)?;
        }
        if let Some(n) = b
            .name
            .as_deref()
            .filter(|n| !n.trim().is_empty() && *n != col)
        {
            result = ad::calc_rename(ctx, &t, &col, n.trim())?;
        }
        Ok(result)
    })
}

pub async fn calc_delete(
    State(state): State<AppState>,
    Path((t, col)): Path<(String, String)>,
) -> Response {
    respond!(state, move |ctx| ad::calc_delete(ctx, &t, &col))
}

#[derive(Debug, Deserialize)]
pub struct OrderBody {
    pub order: Vec<String>,
}

/// Reorder a table's calculated columns (the order of their saved formulas).
pub async fn calc_order(
    State(state): State<AppState>,
    Path(t): Path<String>,
    Json(b): Json<OrderBody>,
) -> Response {
    respond!(state, move |ctx| {
        ctx.ensure_writable("reordering columns")?;
        let rank = |n: &str| {
            b.order
                .iter()
                .position(|o| o.eq_ignore_ascii_case(n))
                .unwrap_or(usize::MAX)
        };
        let (mut mine, others): (Vec<_>, Vec<_>) = ctx.project.formulas.drain(..).partition(|f| {
            f.table
                .as_deref()
                .is_some_and(|x| x.eq_ignore_ascii_case(&t))
        });
        if mine.is_empty() {
            ctx.project.formulas = others;
            return Err(OpError::usage(
                "columns of derived tables keep the order they were created in",
            ));
        }
        mine.sort_by_key(|f| rank(&f.name));
        ctx.project.formulas = others.into_iter().chain(mine).collect();
        ctx.project.save()?;
        ctx.refresh_calc();
        ad::calc_list(ctx, &t)
    })
}

// ---------------------------------------------------------------- criteria quick filters

#[derive(Debug, Clone, Deserialize)]
pub struct Criterion {
    pub column: String,
    pub text: String,
}

/// Rows with extra criteria filters: a transient (non-persisted) filtered view is created and
/// paged/sorted with the ordinary rows op, so criteria compose with column filters and sorting.
pub fn rows_with_criteria(
    ctx: &mut Ctx,
    mut args: RowsArgs,
    criteria: &[Criterion],
) -> Result<ops::RowsOut> {
    if criteria.is_empty() {
        return ops::rows(ctx, &args);
    }
    let shown = ctx.display_table(&args.table);
    let cols = ctx
        .engine
        .table_columns(None, &shown)
        .ok_or_else(|| OpError::new("not_found", format!("table '{}'", args.table)))?;
    let mut wheres = vec![];
    for c in criteria {
        let real = cols
            .iter()
            .find(|x| x.0.eq_ignore_ascii_case(&c.column))
            .ok_or_else(|| OpError::invalid(format!("unknown filter column '{}'", c.column)))?;
        wheres.push(criteria_sql(&quote_ident(&real.0), &c.text));
    }
    let view = "__kalq_criteria_view";
    ctx.engine.exec(&format!(
        "CREATE OR REPLACE VIEW {} AS SELECT * FROM {} WHERE {}",
        quote_ident(view),
        ctx.table_ref(&shown),
        wheres.join(" AND ")
    ))?;
    let total = ctx
        .engine
        .query(&format!("SELECT count(*) FROM {}", ctx.table_ref(&shown)))
        .ok()
        .and_then(|r| r.rows.first().and_then(|r| r[0].as_u64()));
    args.table = view.to_string();
    let res = ops::rows(ctx, &args);
    let _ = ctx
        .engine
        .exec(&format!("DROP VIEW IF EXISTS {}", quote_ident(view)));
    let mut out = res?;
    if let Some(t) = total {
        out.total_rows = t;
    }
    Ok(out)
}
