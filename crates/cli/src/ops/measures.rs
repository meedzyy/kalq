//! First-class semantic measures (ADR-0007): CRUD, SQL lowering, chart/KPI resolution, and CLI.

use super::Ctx;
use crate::catalog::EngineCatalog;
use crate::error::{OpError, Result};
use clap::Subcommand;
use kalq_core::MeasureDef;
use kalq_engine::quote_ident;
use kalq_formula::{Catalog, CompiledMeasure, MeasureInfo};
use kalq_viz::ChartSpec;
use serde_json::{json, Value};

pub struct MeasureEngineCatalog<'a> {
    ctx: &'a Ctx,
    infos: Vec<MeasureInfo>,
}

impl<'a> MeasureEngineCatalog<'a> {
    pub fn new(ctx: &'a Ctx) -> Self {
        let infos = ctx
            .project
            .measures
            .iter()
            .map(|m| MeasureInfo {
                name: m.name.clone(),
                table: m.table.clone(),
                formula: m.formula.clone(),
            })
            .collect();
        Self { ctx, infos }
    }
}

impl Catalog for MeasureEngineCatalog<'_> {
    fn relationship_path(
        &self,
        from: &str,
        to: &str,
    ) -> Option<Vec<kalq_formula::RelationshipJoin>> {
        super::model::formula_path(self.ctx, from, to, None)
    }

    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<kalq_formula::TableInfo> {
        let physical = if file.is_none() {
            self.ctx.display_table(table)
        } else {
            table.into()
        };
        EngineCatalog::new(&self.ctx.engine, &self.ctx.udfs).resolve_table(file, &physical)
    }

    fn udf(&self, name: &str) -> Option<kalq_formula::UdfSig> {
        EngineCatalog::new(&self.ctx.engine, &self.ctx.udfs).udf(name)
    }

    fn measures(&self) -> Vec<MeasureInfo> {
        self.infos.clone()
    }
}

fn compile_with(ctx: &Ctx, def: &MeasureDef, include_self: bool) -> Result<CompiledMeasure> {
    let mut infos: Vec<MeasureInfo> = ctx
        .project
        .measures
        .iter()
        .filter(|m| !m.name.eq_ignore_ascii_case(&def.name))
        .map(|m| MeasureInfo {
            name: m.name.clone(),
            table: m.table.clone(),
            formula: m.formula.clone(),
        })
        .collect();
    if include_self {
        infos.push(MeasureInfo {
            name: def.name.clone(),
            table: def.table.clone(),
            formula: def.formula.clone(),
        });
    }
    let cat = MeasureEngineCatalog { ctx, infos };
    kalq_formula::compile_measure_expr(&cat, &def.table, &def.formula)
        .map_err(|e| OpError::new("formula", e.to_string()))
}

pub fn measure_list(ctx: &Ctx) -> Vec<MeasureDef> {
    ctx.project.measures.clone()
}

pub fn measure_get<'a>(ctx: &'a Ctx, name: &str) -> Option<&'a MeasureDef> {
    ctx.project
        .measures
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
}

pub fn measure_upsert(ctx: &mut Ctx, def: MeasureDef) -> Result<Value> {
    ctx.ensure_writable("saving measures")?;
    if def.name.trim().is_empty() {
        return Err(OpError::invalid("measure name must not be empty"));
    }
    if def.table.trim().is_empty() {
        return Err(OpError::invalid("measure home table is required"));
    }
    if def.formula.trim().is_empty() {
        return Err(OpError::invalid("measure formula is required"));
    }
    let compiled = compile_with(ctx, &def, true)?;
    ctx.project
        .measures
        .retain(|m| !m.name.eq_ignore_ascii_case(&def.name));
    ctx.project.measures.push(def.clone());
    ctx.project.save()?;
    Ok(json!({
        "measure": def,
        "sql_expr": compiled.sql_expr,
        "referenced_tables": compiled.referenced_tables,
        "scalar_type": format!("{:?}", compiled.scalar_type).to_lowercase(),
    }))
}

pub fn measure_delete(ctx: &mut Ctx, name: &str) -> Result<Value> {
    ctx.ensure_writable("deleting measures")?;
    let before = ctx.project.measures.len();
    ctx.project
        .measures
        .retain(|m| !m.name.eq_ignore_ascii_case(name));
    if ctx.project.measures.len() == before {
        return Err(OpError::new("not_found", format!("measure '{name}'")));
    }
    ctx.project.save()?;
    Ok(json!({"removed": true, "name": name}))
}

pub fn measure_eval(ctx: &Ctx, name: &str, filter_where: Option<&str>) -> Result<Value> {
    let def = measure_get(ctx, name)
        .ok_or_else(|| OpError::new("not_found", format!("measure '{name}'")))?;
    let compiled = compile_with(ctx, def, true)?;
    let from = ctx.table_ref(&ctx.display_table(&def.table));
    let mut sql = format!(
        "SELECT ({}) AS {} FROM {from}",
        compiled.sql_expr,
        quote_ident(&def.name)
    );
    if let Some(w) = filter_where.filter(|w| !w.trim().is_empty()) {
        sql.push_str(&format!(" WHERE ({w})"));
    }
    let r = ctx.engine.query(&sql)?;
    let value = r
        .rows
        .first()
        .and_then(|row| row.first())
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({
        "name": def.name,
        "table": def.table,
        "value": value,
        "warnings": ctx.calc_error_warnings(&sql),
        "sql": sql,
        "sql_expr": compiled.sql_expr,
        "format": def.format,
    }))
}

/// Compile a named measure into a standalone `SELECT (<expr>) AS v FROM <table>` query for KPI tiles.
pub fn kpi_measure_sql(ctx: &Ctx, name: &str) -> Result<String> {
    let def = measure_get(ctx, name)
        .ok_or_else(|| OpError::new("not_found", format!("measure '{name}'")))?;
    let compiled = compile_with(ctx, def, true)?;
    let from = ctx.table_ref(&ctx.display_table(&def.table));
    Ok(format!("SELECT ({}) AS v FROM {from}", compiled.sql_expr))
}

/// Resolve any `measure:<Name>` encoding channels on `spec` into pre-aggregated `measure_sql`.
pub fn resolve_spec_measures(ctx: &Ctx, spec: &mut ChartSpec) -> Result<()> {
    if ctx.project.measures.is_empty() {
        return Ok(());
    }
    let channels = [
        &mut spec.encodings.x,
        &mut spec.encodings.y,
        &mut spec.encodings.z,
        &mut spec.encodings.color,
        &mut spec.encodings.size,
        &mut spec.encodings.shape,
        &mut spec.encodings.opacity,
        &mut spec.encodings.facet_row,
        &mut spec.encodings.facet_col,
        &mut spec.encodings.time,
        &mut spec.encodings.geo,
        &mut spec.encodings.longitude,
        &mut spec.encodings.latitude,
    ];
    for ch in channels.into_iter().flatten() {
        if ch.measure_sql.is_some() {
            continue;
        }
        if let Some(mname) = ch.field.strip_prefix("measure:") {
            let def = measure_get(ctx, mname)
                .ok_or_else(|| OpError::new("not_found", format!("measure '{mname}'")))?;
            let compiled = compile_with(ctx, def, true)?;
            ch.field = def.name.clone();
            ch.measure_sql = Some(compiled.sql_expr);
        }
    }
    Ok(())
}

#[derive(Subcommand, Debug)]
pub enum MeasureCmd {
    /// List semantic measures defined in project.yaml
    List,
    /// Create or update a semantic measure
    Add {
        name: String,
        #[arg(long)]
        table: String,
        #[arg(long)]
        formula: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Remove a semantic measure
    Rm { name: String },
    /// Evaluate a semantic measure (optionally with a SQL WHERE filter)
    Eval {
        name: String,
        #[arg(long = "where")]
        filter: Option<String>,
    },
}

pub fn measure_command(ctx: &mut Ctx, cmd: &MeasureCmd) -> Result<Value> {
    match cmd {
        MeasureCmd::List => Ok(serde_json::to_value(measure_list(ctx))?),
        MeasureCmd::Add {
            name,
            table,
            formula,
            description,
            folder,
        } => measure_upsert(
            ctx,
            MeasureDef {
                name: name.clone(),
                table: table.clone(),
                formula: formula.clone(),
                description: description.clone(),
                folder: folder.clone(),
                format: None,
            },
        ),
        MeasureCmd::Rm { name } => measure_delete(ctx, name),
        MeasureCmd::Eval { name, filter } => measure_eval(ctx, name, filter.as_deref()),
    }
}
