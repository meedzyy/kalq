//! Thin adapter from the HTTP layer to the shared formula/table ops
//! (`kalq_cli::ops::{formula_catalog, formula_validate, formula_complete, formula_from_intent,
//! create_table, calc_columns, upsert_calc_column, rename_calc_column, delete_calc_column}`),
//! returning JSON. The wizard's no-write preview lives here because it is Studio-only.

use kalq_cli::ops::{self, CalcColumn, CreateTable, Ctx, Source};
use kalq_cli::{OpError, Result};
use kalq_engine::quote_ident;
use serde_json::{json, Value};

fn js<T: serde::Serialize>(v: T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| OpError::new("internal", e.to_string()))
}

pub fn catalog(_ctx: &Ctx) -> Result<Value> {
    js(ops::formula_catalog())
}

pub fn validate(ctx: &Ctx, table: Option<&str>, formula: &str) -> Result<Value> {
    js(ops::formula_validate(ctx, table.unwrap_or(""), formula))
}

pub fn complete(ctx: &Ctx, table: Option<&str>, text: &str, cursor: usize) -> Result<Value> {
    js(ops::formula_complete(
        ctx,
        table.unwrap_or(""),
        text,
        cursor,
    ))
}

pub fn intent(ctx: &Ctx, table: &str, text: &str) -> Result<Value> {
    js(ops::formula_from_intent(ctx, table, text))
}

// ------------------------------------------------------------------ calculated columns

/// Calculated columns of a table (saved scalar formulas are not columns and are skipped).
pub fn calc_list(ctx: &Ctx, table: &str) -> Result<Value> {
    let cols: Vec<_> = ops::calc_columns(ctx, table)
        .into_iter()
        .filter(|c| {
            let v = ops::formula_validate(ctx, table, &c.formula);
            !v.ok || v.grain.as_deref() == Some("row")
        })
        .collect();
    js(cols)
}

pub fn calc_upsert(ctx: &mut Ctx, table: &str, name: &str, formula: &str) -> Result<Value> {
    let m = ops::upsert_calc_column(
        ctx,
        table,
        CalcColumn {
            name: name.into(),
            formula: formula.into(),
        },
    )?;
    Ok(json!({"name": m.name, "dependents": m.dependents, "columns": calc_list(ctx, table)?}))
}

/// Deleting is refused (nothing changes) while other formulas still use the column.
pub fn calc_delete(ctx: &mut Ctx, table: &str, name: &str) -> Result<Value> {
    let m = ops::delete_calc_column(ctx, table, name)?;
    Ok(json!({"name": m.name, "removed": m.dependents.is_empty(), "dependents": m.dependents}))
}

pub fn calc_rename(ctx: &mut Ctx, table: &str, name: &str, new_name: &str) -> Result<Value> {
    let m = ops::rename_calc_column(ctx, table, name, new_name)?;
    Ok(json!({"name": m.name, "dependents": m.dependents, "columns": calc_list(ctx, table)?}))
}

// ------------------------------------------------------------------ create table

/// Translate the wizard's JSON into the shared `CreateTable` and run it. A column subset becomes
/// a SELECT over the source table.
pub fn create_table(ctx: &mut Ctx, body: &Value) -> Result<Value> {
    let from = &body["from"];
    let source = if let Some(t) = from["table"].as_str() {
        let cols: Vec<String> = body["columns"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(quote_ident))
                    .collect()
            })
            .unwrap_or_default();
        if cols.is_empty() {
            Source::Table(t.to_string())
        } else {
            Source::Sql(format!(
                "SELECT {} FROM {}",
                cols.join(", "),
                ctx.table_ref(&ctx.display_table(t))
            ))
        }
    } else if let Some(s) = from["sql"].as_str() {
        Source::Sql(s.trim().trim_end_matches(';').to_string())
    } else if let Some(cols) = from["empty"].as_array() {
        Source::Empty {
            columns: cols
                .iter()
                .map(|c| {
                    (
                        c["name"].as_str().unwrap_or("col").to_string(),
                        c["type"].as_str().unwrap_or("text").to_string(),
                    )
                })
                .collect(),
        }
    } else if let Some(csv) = from["paste"].as_str() {
        Source::Paste {
            csv_text: csv.to_string(),
        }
    } else {
        return Err(OpError::usage(
            "choose a source: table, sql, empty or paste",
        ));
    };
    let calc = body["calc"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| CalcColumn {
                    name: c["name"].as_str().unwrap_or("").into(),
                    formula: c["formula"].as_str().unwrap_or("").into(),
                })
                .collect()
        })
        .unwrap_or_default();
    let def = CreateTable {
        name: body["name"].as_str().unwrap_or("").trim().to_string(),
        from: source,
        calc,
        filter: body["filter"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        materialize: body["materialize"].as_bool().unwrap_or(false),
    };
    let out = ops::create_table(ctx, def)?;
    Ok(json!({"table": out.name, "materialized": out.materialized, "columns": out.columns}))
}

/// Preview (first rows, no writes) of the table the wizard describes. Not part of the shared
/// contract, so this stays in the server after the real `create_table` op lands.
pub fn preview_table(ctx: &mut Ctx, body: &Value) -> Result<Value> {
    let sql = build_sql(ctx, body, "preview")?;
    let r = ctx.engine.query_limit(&sql, 8)?;
    let total = ctx
        .engine
        .query(&format!("SELECT count(*) FROM ({sql})"))
        .ok()
        .and_then(|q| q.rows.first().and_then(|r| r[0].as_i64()));
    let _ = std::fs::remove_file(ctx.project.dir.join(".paste_preview.csv"));
    Ok(
        json!({"columns": r.columns.iter().map(|c| json!({"name": c.name, "type": c.ty})).collect::<Vec<_>>(), "rows": r.rows, "row_count": total}),
    )
}

fn build_sql(ctx: &mut Ctx, body: &Value, name: &str) -> Result<String> {
    let from = &body["from"];
    let base = if let Some(t) = from["table"].as_str() {
        let cols = body["columns"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(quote_ident))
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());
        format!(
            "SELECT {} FROM {}",
            cols.map(|c| c.join(", ")).unwrap_or("*".into()),
            ctx.table_ref(&ctx.display_table(t))
        )
    } else if let Some(s) = from["sql"].as_str() {
        kalq_cli::ops::validate_read_only_sql(&ctx.engine, s)?;
        ctx.engine.check_single_read(s)?;
        s.trim().trim_end_matches(';').to_string()
    } else if let Some(cols) = from["empty"].as_array() {
        let sel: Vec<String> = cols
            .iter()
            .map(|c| {
                format!(
                    "CAST(NULL AS {}) AS {}",
                    map_type(c["type"].as_str().unwrap_or("text")),
                    quote_ident(c["name"].as_str().unwrap_or("col"))
                )
            })
            .collect();
        format!("SELECT {} WHERE false", sel.join(", "))
    } else if let Some(csv) = from["paste"].as_str() {
        let p = ctx.project.dir.join(format!(".paste_{name}.csv"));
        std::fs::write(&p, csv).map_err(|e| OpError::new("io", e.to_string()))?;
        format!(
            "SELECT * FROM read_csv({}, auto_detect=true)",
            kalq_engine::quote_lit(&p.display().to_string())
        )
    } else {
        return Err(OpError::usage(
            "choose a source: table, sql, empty or paste",
        ));
    };
    let mut sql = base.clone();
    let calcs = body["calc"].as_array().cloned().unwrap_or_default();
    let filter = body["filter"].as_str().filter(|s| !s.trim().is_empty());
    if !calcs.is_empty() || filter.is_some() {
        let probe = format!("__kalq_probe_{name}");
        ctx.engine.exec(&format!(
            "CREATE OR REPLACE VIEW {} AS {base}",
            quote_ident(&probe)
        ))?;
        let res = (|| -> Result<String> {
            let cat = kalq_cli::catalog::EngineCatalog::new(&ctx.engine, &ctx.udfs);
            let mut sel = vec!["t.*".to_string()];
            for c in &calcs {
                let (n, f) = (
                    c["name"].as_str().unwrap_or(""),
                    c["formula"].as_str().unwrap_or(""),
                );
                let opts = kalq_formula::CompileOptions {
                    current_table: Some(&probe),
                    output_name: Some(n),
                };
                let comp = kalq_formula::compile(f, kalq_formula::Syntax::Excel, &cat, &opts)
                    .map_err(|e| OpError::invalid(format!("calculated field '{n}': {e}")))?;
                sel.push(format!("{} AS {}", comp.expr_sql, quote_ident(n)));
            }
            let mut q = format!("SELECT {} FROM ({base}) AS t", sel.join(", "));
            if let Some(p) = filter {
                let opts = kalq_formula::CompileOptions {
                    current_table: Some(&probe),
                    output_name: Some("p"),
                };
                let comp = kalq_formula::compile(p, kalq_formula::Syntax::Excel, &cat, &opts)
                    .map_err(|e| OpError::invalid(format!("filter: {e}")))?;
                q.push_str(&format!(" WHERE {}", comp.expr_sql));
            }
            Ok(q)
        })();
        let _ = ctx
            .engine
            .exec(&format!("DROP VIEW IF EXISTS {}", quote_ident(&probe)));
        sql = res?;
    }
    Ok(sql)
}

/// Wizard column types (as accepted by `create_table`) to DuckDB types, for the preview only.
fn map_type(t: &str) -> &'static str {
    match t.to_ascii_lowercase().as_str() {
        "int" => "BIGINT",
        "number" => "DOUBLE",
        "bool" => "BOOLEAN",
        "date" => "DATE",
        "datetime" => "TIMESTAMP",
        _ => "VARCHAR",
    }
}
