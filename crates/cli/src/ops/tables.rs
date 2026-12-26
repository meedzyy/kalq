//! Derived tables and calculated-column authoring.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{init, Ctx};
    use kalq_engine::EngineConfig;
    #[test]
    fn create_reopen_and_calc_crud() {
        let d = tempfile::tempdir().unwrap();
        init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
        create_table(
            &mut ctx,
            CreateTable {
                name: "Sales".into(),
                from: Source::Sql("SELECT 100 AS Amount UNION ALL SELECT 200".into()),
                calc: vec![CalcColumn {
                    name: "Net".into(),
                    formula: "=[@Amount]*0.9".into(),
                }],
                filter: Some("=[@Amount]>100".into()),
                materialize: false,
            },
        )
        .unwrap();
        assert_eq!(
            ctx.engine.query("SELECT Net FROM Sales").unwrap().rows[0][0],
            serde_json::json!(180.0)
        );
        assert!(super::super::tables(&ctx)
            .unwrap()
            .iter()
            .any(|t| t.name == "Sales"));
        drop(ctx);
        let mut ctx = Ctx::open(d.path(), &EngineConfig::default(), false).unwrap();
        assert_eq!(
            ctx.engine.query("SELECT count(*) FROM Sales").unwrap().rows[0][0],
            serde_json::json!(1)
        );
        upsert_calc_column(
            &mut ctx,
            "Sales",
            CalcColumn {
                name: "Tax".into(),
                formula: "=[@Net]*0.1".into(),
            },
        )
        .unwrap();
        assert_eq!(calc_columns(&ctx, "Sales").len(), 2);
        rename_calc_column(&mut ctx, "Sales", "Tax", "VAT").unwrap();
        assert!(calc_columns(&ctx, "Sales").iter().any(|c| c.name == "VAT"));
        assert!(delete_calc_column(&mut ctx, "Sales", "VAT")
            .unwrap()
            .dependents
            .is_empty());
        create_table(
            &mut ctx,
            CreateTable {
                name: "Empty".into(),
                from: Source::Empty {
                    columns: vec![("a".into(), "int".into()), ("b".into(), "text".into())],
                },
                calc: vec![],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
        create_table(
            &mut ctx,
            CreateTable {
                name: "Paste".into(),
                from: Source::Paste {
                    csv_text: "a,b\n1,x\n2,y\n".into(),
                },
                calc: vec![],
                filter: None,
                materialize: true,
            },
        )
        .unwrap();
        assert_eq!(
            ctx.engine.query("SELECT count(*) FROM Paste").unwrap().rows[0][0],
            serde_json::json!(2)
        );
    }
}

use super::Ctx;
use crate::error::{OpError, Result};
use kalq_engine::{quote_ident, quote_lit};
use kalq_formula::{Catalog, ColumnInfo, CompileOptions, Syntax, TableInfo};
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Source {
    Table(String),
    Sql(String),
    Empty { columns: Vec<(String, String)> },
    Paste { csv_text: String },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalcColumn {
    pub name: String,
    pub formula: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTable {
    pub name: String,
    pub from: Source,
    #[serde(default)]
    pub calc: Vec<CalcColumn>,
    pub filter: Option<String>,
    #[serde(default)]
    pub materialize: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedTable {
    pub name: String,
    pub materialized: bool,
    pub columns: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalcColumnInfo {
    pub name: String,
    pub formula: String,
    #[serde(rename = "type")]
    pub ty: Option<String>,
    pub error: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalcMutation {
    pub name: String,
    pub dependents: Vec<String>,
}
const DEFINITIONS: &str = "derived-tables.json";
fn definitions(ctx: &Ctx) -> Result<Vec<CreateTable>> {
    let path = ctx.project.dir.join(DEFINITIONS);
    if !path.exists() {
        return Ok(vec![]);
    }
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}
fn save_definitions(ctx: &Ctx, defs: &[CreateTable]) -> Result<()> {
    let path = ctx.project.dir.join(DEFINITIONS);
    let temp = ctx.project.dir.join("derived-tables.json.tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(defs)?)?;
    if let Err(e) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(temp);
        return Err(e.into());
    }
    Ok(())
}
fn valid_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.contains('\0') {
        Err(OpError::invalid("name must be nonempty and contain no NUL"))
    } else {
        Ok(())
    }
}
fn empty_sql(columns: &[(String, String)]) -> Result<String> {
    if columns.is_empty() {
        return Err(OpError::invalid("empty table requires columns"));
    }
    let mut names = std::collections::HashSet::new();
    let mut fields = vec![];
    for (name, ty) in columns {
        valid_name(name)?;
        if !names.insert(name.to_lowercase()) {
            return Err(OpError::invalid("duplicate column"));
        }
        let ty = match ty.to_lowercase().as_str() {
            "int" | "integer" => "BIGINT",
            "float" | "number" | "double" => "DOUBLE",
            "text" | "string" | "varchar" => "VARCHAR",
            "bool" | "boolean" => "BOOLEAN",
            "date" => "DATE",
            "datetime" | "timestamp" => "TIMESTAMP",
            _ => {
                return Err(OpError::invalid(
                    "supported types: int, number, text, bool, date, datetime",
                ))
            }
        };
        fields.push(format!("CAST(NULL AS {ty}) AS {}", quote_ident(name)));
    }
    Ok(format!("SELECT {} WHERE FALSE", fields.join(",")))
}
fn is_overlay(def: &CreateTable) -> bool {
    !def.materialize && matches!(&def.from,Source::Table(t) if t.eq_ignore_ascii_case(&def.name))
}
fn view_name(def: &CreateTable) -> String {
    if is_overlay(def) {
        format!("{}{}", def.name, super::CALC_SUFFIX)
    } else {
        def.name.clone()
    }
}
fn source_sql(ctx: &Ctx, def: &CreateTable) -> Result<String> {
    match &def.from {
        Source::Table(t) => {
            if t.eq_ignore_ascii_case(&def.name) {
                if ctx.engine.table_columns(None, t).is_none() {
                    return Err(OpError::invalid("a table cannot source itself"));
                }
                return Ok(format!("SELECT * FROM {}", ctx.table_ref(t)));
            }
            ctx.source_sql(Some(t), None)
        }
        Source::Sql(sql) => {
            super::validate_saved_sql(ctx, sql)?;
            ctx.engine.check_single_read(sql)?;
            Ok(sql.trim().trim_end_matches(';').into())
        }
        Source::Empty { columns } => empty_sql(columns),
        Source::Paste { .. } => Err(OpError::invalid(
            "paste must be persisted before compilation",
        )),
    }
}
fn columns_for(ctx: &Ctx, sql: &str) -> Result<Vec<ColumnInfo>> {
    let d = ctx.engine.query(&format!("DESCRIBE ({sql})"))?;
    Ok(d.rows
        .iter()
        .map(|r| ColumnInfo {
            name: r[0].as_str().unwrap_or("").into(),
            ty: crate::catalog::scalar_type(r[1].as_str().unwrap_or("")),
        })
        .collect())
}
fn build_sql(ctx: &Ctx, def: &CreateTable) -> Result<String> {
    struct Local<'a> {
        ctx: &'a Ctx,
        name: &'a str,
        columns: Vec<ColumnInfo>,
        sql: String,
    }
    impl Catalog for Local<'_> {
        fn relationship_path(
            &self,
            from: &str,
            to: &str,
        ) -> Option<Vec<kalq_formula::RelationshipJoin>> {
            super::model::formula_path(self.ctx, from, to, Some((self.name, &self.sql)))
        }
        fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
            if file.is_none() && table.eq_ignore_ascii_case(self.name) {
                Some(TableInfo {
                    sql_name: self.sql.clone(),
                    columns: self.columns.clone(),
                })
            } else {
                crate::catalog::EngineCatalog::new(&self.ctx.engine, &self.ctx.udfs)
                    .resolve_table(file, table)
            }
        }
    }
    let mut sql = source_sql(ctx, def)?;
    let mut seen = std::collections::HashSet::new();
    for calc in &def.calc {
        valid_name(&calc.name)?;
        if !seen.insert(calc.name.to_lowercase()) {
            return Err(OpError::invalid("duplicate calculated column"));
        }
        let columns = columns_for(ctx, &sql)?;
        let replace = columns
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&calc.name));
        let cat = Local {
            ctx,
            name: &def.name,
            sql: format!("({sql})"),
            columns,
        };
        let c = kalq_formula::compile(
            &calc.formula,
            Syntax::Excel,
            &cat,
            &CompileOptions {
                current_table: Some(&def.name),
                output_name: Some(&calc.name),
            },
        )?;
        if c.grain == kalq_formula::Grain::Table {
            return Err(OpError::invalid(
                "calculated columns require a scalar or row formula",
            ));
        }
        let star = if replace {
            format!("t.* EXCLUDE ({})", quote_ident(&calc.name))
        } else {
            "t.*".into()
        };
        sql = format!(
            "SELECT {star}, {} AS {} FROM ({sql}) AS t",
            c.expr_sql,
            quote_ident(&calc.name)
        );
    }
    if let Some(filter) = &def.filter {
        let cat = Local {
            ctx,
            name: &def.name,
            sql: format!("({sql})"),
            columns: columns_for(ctx, &sql)?,
        };
        let c = kalq_formula::compile(
            filter,
            Syntax::Excel,
            &cat,
            &CompileOptions {
                current_table: Some(&def.name),
                output_name: None,
            },
        )?;
        if c.ty != kalq_formula::ScalarType::Bool || c.grain == kalq_formula::Grain::Table {
            return Err(OpError::invalid("filter must be a Boolean predicate"));
        }
        sql = format!("SELECT * FROM ({sql}) AS t WHERE {}", c.expr_sql);
    }
    Ok(sql)
}
pub fn restore_tables(ctx: &mut Ctx) {
    match definitions(ctx) {
        Ok(mut pending) => {
            pending.retain(|d| !d.materialize);
            let mut failures = vec![];
            while !pending.is_empty() {
                let before = pending.len();
                let mut next = vec![];
                failures.clear();
                for d in pending {
                    match build_sql(ctx, &d).and_then(|sql| {
                        ctx.engine.exec(&format!(
                            "CREATE OR REPLACE VIEW {} AS {sql}",
                            quote_ident(&view_name(&d))
                        ))?;
                        Ok(())
                    }) {
                        Ok(()) => {}
                        Err(e) => {
                            failures.push(format!("derived table '{}': {e}", d.name));
                            next.push(d);
                        }
                    }
                }
                if next.len() == before {
                    ctx.warnings.extend(failures);
                    break;
                }
                pending = next;
            }
        }
        Err(e) => ctx.warnings.push(format!("derived tables: {e}")),
    }
}
pub fn create_table(ctx: &mut Ctx, mut def: CreateTable) -> Result<CreatedTable> {
    ctx.ensure_writable("create table")?;
    valid_name(&def.name)?;
    if ctx.engine.table_columns(None, &def.name).is_some() || ctx.project.table(&def.name).is_some()
    {
        return Err(OpError::invalid("table already exists"));
    }
    let mut defs = definitions(ctx)?;
    if defs.iter().any(|d| d.name.eq_ignore_ascii_case(&def.name)) {
        return Err(OpError::invalid("table already exists"));
    }
    let mut pasted = None;
    if let Source::Paste { csv_text } = &def.from {
        let path = ctx
            .project
            .dir
            .join("data")
            .join(format!("paste-{}.csv", safe_file(&def.name)));
        if path.exists() {
            return Err(OpError::invalid("paste source file already exists"));
        }
        std::fs::write(&path, csv_text)?;
        pasted = Some(path.clone());
        def.from = Source::Sql(format!(
            "SELECT * FROM read_csv_auto({}, header=true)",
            quote_lit(&path.to_string_lossy())
        ));
    }
    let outcome = (|| {
        let sql = build_sql(ctx, &def)?;
        let columns = columns_for(ctx, &sql)?
            .into_iter()
            .map(|c| c.name)
            .collect();
        if def.materialize {
            let path = ctx
                .project
                .dir
                .join("data")
                .join(format!("{}.parquet", safe_file(&def.name)));
            if path.exists() {
                return Err(OpError::invalid("materialized output already exists"));
            }
            ctx.engine.exec(&format!(
                "COPY ({}) TO {} (FORMAT PARQUET)",
                ctx.engine.exact_for_parquet(&sql),
                quote_lit(&path.to_string_lossy())
            ))?;
            let result = super::import(
                ctx,
                &super::ImportArgs {
                    path: path.to_string_lossy().into(),
                    name: Some(def.name.clone()),
                    format: Some("parquet".into()),
                    link: true,
                    ..Default::default()
                },
            );
            if let Err(e) = result {
                let _ = std::fs::remove_file(path);
                return Err(e);
            }
        } else {
            ctx.engine
                .exec(&format!("CREATE VIEW {} AS {sql}", quote_ident(&def.name)))?;
            defs.push(def.clone());
            if let Err(e) = save_definitions(ctx, &defs) {
                let _ = ctx
                    .engine
                    .exec(&format!("DROP VIEW {}", quote_ident(&def.name)));
                return Err(e);
            }
        }
        if def.materialize {
            defs.push(def.clone());
            if let Err(e) = save_definitions(ctx, &defs) {
                let _ = ctx
                    .engine
                    .exec(&format!("DROP VIEW IF EXISTS {}", quote_ident(&def.name)));
                if let Some(path) = ctx
                    .project
                    .table(&def.name)
                    .and_then(|t| t.source.path.as_ref())
                    .map(|p| ctx.project.resolve(p))
                {
                    let _ = std::fs::remove_file(path);
                }
                ctx.project
                    .tables
                    .retain(|t| !t.name.eq_ignore_ascii_case(&def.name));
                let _ = ctx.project.save();
                return Err(e);
            }
        }
        Ok(CreatedTable {
            name: def.name.clone(),
            materialized: def.materialize,
            columns,
        })
    })();
    if outcome.is_err() {
        if let Some(path) = pasted {
            let _ = std::fs::remove_file(path);
        }
    }
    outcome
}
fn safe_file(name: &str) -> String {
    name.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn calc_columns(ctx: &Ctx, table: &str) -> Vec<CalcColumnInfo> {
    if let Ok(defs) = definitions(ctx) {
        if let Some(d) = defs.iter().find(|d| d.name.eq_ignore_ascii_case(table)) {
            let types = ctx
                .engine
                .table_columns(None, &view_name(d))
                .unwrap_or_default();
            return d
                .calc
                .iter()
                .map(|c| CalcColumnInfo {
                    name: c.name.clone(),
                    formula: c.formula.clone(),
                    ty: types
                        .iter()
                        .find(|(n, _)| n.eq_ignore_ascii_case(&c.name))
                        .map(|(_, t)| t.clone()),
                    error: None,
                })
                .collect();
        }
    }
    ctx.project
        .formulas
        .iter()
        .filter(|f| {
            f.table
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(table))
        })
        .map(|f| {
            let v = super::formula_validate(ctx, table, &f.expr);
            CalcColumnInfo {
                name: f.name.clone(),
                formula: f.expr.clone(),
                ty: v.result_type,
                error: v.error,
            }
        })
        .collect()
}
fn update(ctx: &mut Ctx, defs: Vec<CreateTable>, index: usize) -> Result<()> {
    let sql = build_sql(ctx, &defs[index])?;
    // Validate before changing the persisted definition or live view.
    ctx.engine
        .query(&format!("SELECT * FROM ({sql}) LIMIT 0"))?;
    if defs[index].materialize {
        let table = ctx
            .project
            .table(&defs[index].name)
            .cloned()
            .ok_or_else(|| OpError::invalid("materialized table is not registered"))?;
        let source = table
            .source
            .path
            .as_deref()
            .ok_or_else(|| OpError::invalid("materialized table has no local file"))?;
        let path = ctx.project.resolve(source);
        let temp = path.with_extension("parquet.tmp");
        let backup = path.with_extension("parquet.backup");
        if temp.exists() || backup.exists() {
            return Err(OpError::invalid(
                "materialization temporary path already exists",
            ));
        }
        if let Err(e) = ctx.engine.exec(&format!(
            "COPY ({}) TO {} (FORMAT PARQUET)",
            ctx.engine.exact_for_parquet(&sql),
            quote_lit(&temp.to_string_lossy())
        )) {
            let _ = std::fs::remove_file(&temp);
            return Err(e.into());
        }
        let previous = definitions(ctx)?;
        let result = (|| {
            save_definitions(ctx, &defs)?;
            if let Err(e) = std::fs::rename(&path, &backup) {
                let _ = save_definitions(ctx, &previous);
                return Err(e.into());
            }
            if let Err(e) = std::fs::rename(&temp, &path) {
                let _ = std::fs::rename(&backup, &path);
                let _ = save_definitions(ctx, &previous);
                return Err(e.into());
            }
            if let Err(e) = ctx.engine.register_table(&ctx.project, &table) {
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::rename(&backup, &path);
                let _ = save_definitions(ctx, &previous);
                let _ = ctx.engine.register_table(&ctx.project, &table);
                return Err(e.into());
            }
            std::fs::remove_file(&backup)?;
            Ok(())
        })();
        let _ = std::fs::remove_file(&temp);
        return result;
    }
    let old = definitions(ctx)?;
    save_definitions(ctx, &defs)?;
    if let Err(e) = ctx.engine.exec(&format!(
        "CREATE OR REPLACE VIEW {} AS {sql}",
        quote_ident(&view_name(&defs[index]))
    )) {
        let _ = save_definitions(ctx, &old);
        return Err(e.into());
    }
    Ok(())
}
pub fn upsert_calc_column(ctx: &mut Ctx, table: &str, column: CalcColumn) -> Result<CalcMutation> {
    ctx.ensure_writable("edit calculated columns")?;
    valid_name(&column.name)?;
    let mut defs = definitions(ctx)?;
    if let Some(i) = defs.iter().position(|d| d.name.eq_ignore_ascii_case(table)) {
        if let Some(c) = defs[i]
            .calc
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(&column.name))
        {
            *c = column.clone();
        } else {
            defs[i].calc.push(column.clone());
        }
        update(ctx, defs, i)?;
    } else {
        if ctx.engine.table_columns(None, table).is_none() {
            return Err(OpError::invalid("table not found"));
        }
        let target = format!("{table}{}", super::CALC_SUFFIX);
        if ctx.project.table(&target).is_some() {
            return Err(OpError::invalid(
                "calculated-view name is already a project table",
            ));
        }
        let mut calc = ctx
            .project
            .formulas
            .iter()
            .filter(|f| {
                f.table
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(table))
            })
            .filter(|f| {
                super::formula_validate(ctx, table, &f.expr)
                    .grain
                    .as_deref()
                    == Some("row")
            })
            .map(|f| CalcColumn {
                name: f.name.clone(),
                formula: f.expr.clone(),
            })
            .collect::<Vec<_>>();
        if let Some(c) = calc
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(&column.name))
        {
            *c = column.clone();
        } else {
            calc.push(column.clone());
        }
        let names = calc
            .iter()
            .map(|c| c.name.to_lowercase())
            .collect::<Vec<_>>();
        defs.push(CreateTable {
            name: table.into(),
            from: Source::Table(table.into()),
            calc,
            filter: None,
            materialize: false,
        });
        let index = defs.len() - 1;
        update(ctx, defs, index)?;
        ctx.project.formulas.retain(|f| {
            !(f.table
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(table))
                && names.contains(&f.name.to_lowercase()))
        });
        ctx.project.save()?;
    }

    Ok(CalcMutation {
        name: column.name,
        dependents: vec![],
    })
}
fn references(formula: &str, name: &str) -> bool {
    let Ok(ast) = kalq_formula::parser::parse(formula) else {
        return false;
    };
    fn visit(n: &kalq_formula::parser::Node, name: &str) -> bool {
        use kalq_formula::parser::{ColSel, NodeKind};
        match &n.kind {
            NodeKind::Ref(r) => r.spec.as_ref().is_some_and(|s| match &s.cols {
                ColSel::One(c) => c.eq_ignore_ascii_case(name),
                ColSel::Range(a, b) => a.eq_ignore_ascii_case(name) || b.eq_ignore_ascii_case(name),
                _ => false,
            }),
            NodeKind::Unary(_, a) => visit(a, name),
            NodeKind::Binary(_, a, b) => visit(a, name) || visit(b, name),
            NodeKind::Call { args, .. } => args.iter().flatten().any(|a| visit(a, name)),
            _ => false,
        }
    }
    visit(&ast, name)
}
pub fn rename_calc_column(
    ctx: &mut Ctx,
    table: &str,
    name: &str,
    new_name: &str,
) -> Result<CalcMutation> {
    ctx.ensure_writable("rename calculated column")?;
    valid_name(new_name)?;
    let mut defs = definitions(ctx)?;
    if let Some(i) = defs.iter().position(|d| d.name.eq_ignore_ascii_case(table)) {
        if defs[i]
            .calc
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(new_name))
        {
            return Err(OpError::invalid("column name already exists"));
        }
        let dependents = defs[i]
            .calc
            .iter()
            .filter(|c| references(&c.formula, name))
            .map(|c| c.name.clone())
            .collect::<Vec<_>>();
        if !dependents.is_empty() {
            return Ok(CalcMutation {
                name: name.into(),
                dependents,
            });
        }
        let c = defs[i]
            .calc
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| OpError::invalid("calculated column not found"))?;
        c.name = new_name.into();
        update(ctx, defs, i)?;
    } else {
        if ctx
            .project
            .formulas
            .iter()
            .any(|f| f.name.eq_ignore_ascii_case(new_name))
        {
            return Err(OpError::invalid("column name already exists"));
        }
        let f = ctx
            .project
            .formulas
            .iter_mut()
            .find(|f| f.name.eq_ignore_ascii_case(name) && f.table.as_deref() == Some(table))
            .ok_or_else(|| OpError::invalid("calculated column not found"))?;
        f.name = new_name.into();
        ctx.project.save()?;
        ctx.refresh_calc();
    }
    Ok(CalcMutation {
        name: new_name.into(),
        dependents: vec![],
    })
}
pub fn delete_calc_column(ctx: &mut Ctx, table: &str, name: &str) -> Result<CalcMutation> {
    ctx.ensure_writable("delete calculated column")?;
    let mut defs = definitions(ctx)?;
    let mut dependents = ctx
        .project
        .formulas
        .iter()
        .filter(|f| references(&f.expr, name))
        .map(|f| f.name.clone())
        .collect::<Vec<_>>();
    if let Some(i) = defs.iter().position(|d| d.name.eq_ignore_ascii_case(table)) {
        dependents.extend(
            defs[i]
                .calc
                .iter()
                .filter(|c| !c.name.eq_ignore_ascii_case(name) && references(&c.formula, name))
                .map(|c| c.name.clone()),
        );
        if defs[i].filter.as_ref().is_some_and(|f| references(f, name)) {
            dependents.push("table filter".into());
        }
        if !dependents.is_empty() {
            return Ok(CalcMutation {
                name: name.into(),
                dependents,
            });
        }
        let before = defs[i].calc.len();
        defs[i].calc.retain(|c| !c.name.eq_ignore_ascii_case(name));
        if defs[i].calc.len() == before {
            return Err(OpError::invalid("calculated column not found"));
        }
        update(ctx, defs, i)?;
    } else {
        if !dependents.is_empty() {
            return Ok(CalcMutation {
                name: name.into(),
                dependents,
            });
        }
        if !ctx.project.formulas.iter().any(|f| {
            f.name.eq_ignore_ascii_case(name)
                && f.table
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(table))
        }) {
            return Err(OpError::invalid(
                "calculated column not found on this table",
            ));
        }
        super::formula_remove(ctx, name)?;
    }
    Ok(CalcMutation {
        name: name.into(),
        dependents,
    })
}
#[derive(clap::Subcommand, Debug)]
pub enum TableCmd {
    Create {
        name: String,
        #[arg(long, group = "source")]
        from: Option<String>,
        #[arg(long, group = "source")]
        sql: Option<String>,
        #[arg(long, group = "source")]
        empty: Option<String>,
        #[arg(long = "calc")]
        calc: Vec<String>,
        #[arg(long = "where")]
        filter: Option<String>,
        #[arg(long)]
        materialize: bool,
    },
    Calc {
        #[command(subcommand)]
        cmd: CalcCmd,
    },
}
#[derive(clap::Subcommand, Debug)]
pub enum CalcCmd {
    List {
        table: String,
    },
    Add {
        table: String,
        name: String,
        formula: String,
    },
    Rename {
        table: String,
        name: String,
        new_name: String,
    },
    Rm {
        table: String,
        name: String,
    },
}
pub fn table_command(ctx: &mut Ctx, cmd: &TableCmd) -> Result<serde_json::Value> {
    Ok(match cmd {
        TableCmd::Create {
            name,
            from,
            sql,
            empty,
            calc,
            filter,
            materialize,
        } => {
            let from = match (from, sql, empty) {
                (Some(t), None, None) => Source::Table(t.clone()),
                (None, Some(s), None) => Source::Sql(s.clone()),
                (None, None, Some(s)) => Source::Empty {
                    columns: s
                        .split(',')
                        .map(|c| {
                            c.split_once(':')
                                .map(|(n, t)| (n.trim().into(), t.trim().into()))
                                .ok_or_else(|| {
                                    OpError::usage("empty schema must be name:type pairs")
                                })
                        })
                        .collect::<Result<_>>()?,
                },
                _ => return Err(OpError::usage("choose --from, --sql or --empty")),
            };
            let calc = calc
                .iter()
                .map(|c| {
                    c.split_once('=')
                        .map(|(n, f)| CalcColumn {
                            name: n.into(),
                            formula: format!("={f}"),
                        })
                        .ok_or_else(|| OpError::usage("--calc must be Name=formula"))
                })
                .collect::<Result<_>>()?;
            serde_json::to_value(create_table(
                ctx,
                CreateTable {
                    name: name.clone(),
                    from,
                    calc,
                    filter: filter.clone(),
                    materialize: *materialize,
                },
            )?)?
        }
        TableCmd::Calc { cmd } => match cmd {
            CalcCmd::List { table } => serde_json::to_value(calc_columns(ctx, table))?,
            CalcCmd::Add {
                table,
                name,
                formula,
            } => serde_json::to_value(upsert_calc_column(
                ctx,
                table,
                CalcColumn {
                    name: name.clone(),
                    formula: formula.clone(),
                },
            )?)?,
            CalcCmd::Rename {
                table,
                name,
                new_name,
            } => serde_json::to_value(rename_calc_column(ctx, table, name, new_name)?)?,
            CalcCmd::Rm { table, name } => {
                serde_json::to_value(delete_calc_column(ctx, table, name)?)?
            }
        },
    })
}
#[cfg(test)]
mod dependency_tests {
    use super::*;
    #[test]
    fn dependent_columns_warn_and_failed_edits_preserve_state() {
        let d = tempfile::tempdir().unwrap();
        super::super::init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        create_table(
            &mut ctx,
            CreateTable {
                name: "T".into(),
                from: Source::Sql("SELECT 10 AS Amount".into()),
                calc: vec![
                    CalcColumn {
                        name: "Net".into(),
                        formula: "=[@Amount]*0.9".into(),
                    },
                    CalcColumn {
                        name: "Tax".into(),
                        formula: "=[@Net]*0.1".into(),
                    },
                ],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
        assert_eq!(
            delete_calc_column(&mut ctx, "T", "Net").unwrap().dependents,
            vec!["Tax"]
        );
        assert_eq!(
            rename_calc_column(&mut ctx, "T", "Net", "Revenue")
                .unwrap()
                .dependents,
            vec!["Tax"]
        );
        assert!(upsert_calc_column(
            &mut ctx,
            "T",
            CalcColumn {
                name: "Net".into(),
                formula: "=[@Nope]".into()
            }
        )
        .is_err());
        assert_eq!(
            ctx.engine.query("SELECT Net FROM T").unwrap().rows[0][0],
            serde_json::json!(9.0)
        );
        ctx.read_only = true;
        assert!(delete_calc_column(&mut ctx, "T", "Tax").is_err());
        assert!(create_table(
            &mut ctx,
            CreateTable {
                name: "X".into(),
                from: Source::Empty {
                    columns: vec![("a".into(), "int);DROP TABLE T;--".into())]
                },
                calc: vec![],
                filter: None,
                materialize: false
            }
        )
        .is_err());
    }
}
#[cfg(test)]
mod scoped_tests {
    use super::*;
    #[test]
    fn base_calc_crud_is_table_scoped() {
        let d = tempfile::tempdir().unwrap();
        super::super::init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        ctx.engine.exec("CREATE TABLE A(Amount DOUBLE); INSERT INTO A VALUES(10); CREATE TABLE B(Amount DOUBLE); INSERT INTO B VALUES(20)").unwrap();
        upsert_calc_column(
            &mut ctx,
            "A",
            CalcColumn {
                name: "Net".into(),
                formula: "=[@Amount]*0.9".into(),
            },
        )
        .unwrap();
        assert!(delete_calc_column(&mut ctx, "B", "Net").is_err());
        upsert_calc_column(
            &mut ctx,
            "B",
            CalcColumn {
                name: "Net".into(),
                formula: "=[@Amount]*0.8".into(),
            },
        )
        .unwrap();
        assert_eq!(
            ctx.engine.query("SELECT Net FROM B__calc").unwrap().rows[0][0],
            serde_json::json!(16.0)
        );
        assert_eq!(calc_columns(&ctx, "A").len(), 1);
    }
}

/// Integrate live derived views into the existing table discovery operation.
pub(super) fn derived_summaries(ctx: &Ctx) -> Result<Vec<super::TableSummary>> {
    Ok(definitions(ctx)?
        .into_iter()
        .filter(|d| !d.materialize && !is_overlay(d))
        .map(|d| super::TableSummary {
            columns: ctx
                .engine
                .table_columns(None, &d.name)
                .map(|c| c.len())
                .unwrap_or(0),
            name: d.name,
            namespace: None,
            format: kalq_core::Format::Csv,
            source: "(live derived view; derived-tables.json)".into(),
            calculated: true,
        })
        .collect())
}
#[cfg(test)]
mod materialized_tests {
    use super::*;
    #[test]
    fn materialized_calc_metadata_survives_and_can_be_edited() {
        let d = tempfile::tempdir().unwrap();
        super::super::init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        create_table(
            &mut ctx,
            CreateTable {
                name: "Snapshot".into(),
                from: Source::Sql("SELECT 10 AS Amount".into()),
                calc: vec![CalcColumn {
                    name: "Net".into(),
                    formula: "=[@Amount]*0.9".into(),
                }],
                filter: None,
                materialize: true,
            },
        )
        .unwrap();
        assert_eq!(calc_columns(&ctx, "Snapshot").len(), 1);
        upsert_calc_column(
            &mut ctx,
            "Snapshot",
            CalcColumn {
                name: "Net".into(),
                formula: "=[@Amount]*0.8".into(),
            },
        )
        .unwrap();
        drop(ctx);
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        assert_eq!(
            ctx.engine.query("SELECT Net FROM Snapshot").unwrap().rows[0][0],
            serde_json::json!(8.0)
        );
        delete_calc_column(&mut ctx, "Snapshot", "Net").unwrap();
        assert_eq!(ctx.engine.table_columns(None, "Snapshot").unwrap().len(), 1);
    }
}
#[cfg(test)]
mod window_calc_tests {
    use super::*;
    #[test]
    fn calculated_columns_can_use_reference_and_window_helpers() {
        let d = tempfile::tempdir().unwrap();
        super::super::init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        create_table(
            &mut ctx,
            CreateTable {
                name: "Ranked".into(),
                from: Source::Sql("SELECT 10 AS Amount UNION ALL SELECT 20".into()),
                calc: vec![
                    CalcColumn {
                        name: "Rank".into(),
                        formula: "=RANK.EQ([@Amount],Ranked[Amount])".into(),
                    },
                    CalcColumn {
                        name: "Total".into(),
                        formula: "=SUM(Ranked[Amount])".into(),
                    },
                ],
                filter: None,
                materialize: false,
            },
        )
        .unwrap();
        let result = ctx
            .engine
            .query("SELECT Rank,Total FROM Ranked ORDER BY Amount")
            .unwrap();
        assert_eq!(
            result.rows[0],
            vec![serde_json::json!(2), serde_json::json!(30)]
        );
    }
}
#[cfg(test)]
mod base_dependency_tests {
    use super::*;
    #[test]
    fn imported_table_calc_dependencies_survive_reopen() {
        let d = tempfile::tempdir().unwrap();
        super::super::init(d.path(), None).unwrap();
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        let path = d.path().join("sales.csv");
        std::fs::write(&path, "Amount\n10\n20\n").unwrap();
        super::super::import(
            &mut ctx,
            &super::super::ImportArgs {
                path: path.to_string_lossy().into(),
                name: Some("Sales".into()),
                ..Default::default()
            },
        )
        .unwrap();
        upsert_calc_column(
            &mut ctx,
            "Sales",
            CalcColumn {
                name: "Net".into(),
                formula: "=[@Amount]*0.9".into(),
            },
        )
        .unwrap();
        assert!(super::super::formula_validate(&ctx, "Sales", "=[@Net]*0.1").ok);
        assert!(
            super::super::formula_complete(&ctx, "Sales", "=SUM(Sales[", 100)
                .items
                .iter()
                .any(|i| i.label == "Net")
        );
        upsert_calc_column(
            &mut ctx,
            "Sales",
            CalcColumn {
                name: "Tax".into(),
                formula: "=[@Net]*0.1".into(),
            },
        )
        .unwrap();
        drop(ctx);
        let mut ctx = Ctx::open(d.path(), &kalq_engine::EngineConfig::default(), false).unwrap();
        assert_eq!(
            ctx.engine
                .query("SELECT Tax FROM Sales__calc ORDER BY Amount")
                .unwrap()
                .rows[0][0],
            serde_json::json!(0.9)
        );
        assert_eq!(
            delete_calc_column(&mut ctx, "Sales", "Net")
                .unwrap()
                .dependents,
            vec!["Tax"]
        );
    }
}
