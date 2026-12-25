//! kalq-formula: Excel-syntax (and SQL passthrough) formulas compiled to DuckDB SQL.
//!
//! Pipeline: lexer -> Pratt parser -> binder (catalog, types, grain, criteria) -> IR -> DuckDB SQL.
//! See `docs/adr/0003-formula-language-and-ir.md` and `docs/research/C-formula-languages.md`.
//!
//! Error model: a formula whose result can be an Excel error (`#DIV/0!`, `#N/A`, ...) gets an
//! extra *error column* `"<name>$err"` (`UTINYINT`, `ERROR.TYPE` numbering, NULL = no error) in
//! `query_sql`, and `Compiled::err_sql` holds the same expression. The value is NULL when set.
#![forbid(unsafe_code)]

pub mod bind;
pub mod catalog;
pub use catalog::{function_catalog, FunctionArg, FunctionDoc, FunctionExample};
pub mod criteria;
pub mod error;
pub mod explain;
pub use explain::{explain_text, ExplainPhrase};
pub mod ir;
pub mod lexer;
pub mod parser;
pub mod sql;
pub mod sqlfront;
mod table;
pub mod textfmt;
pub mod util;

pub use error::{ErrorCode, FormulaError, Span};
pub use ir::{Expr, ExprKind, Grain, ScalarType};

use std::collections::BTreeSet;
use util::quote_ident;

/// Formula syntax.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Excel,
    /// Passthrough validation/wrapping of a DuckDB SQL expression or query.
    Sql,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnInfo {
    pub name: String,
    pub ty: ScalarType,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableInfo {
    /// Fully-quoted relation, e.g. `"sales.parquet"."Orders"` or `"Table1"`.
    pub sql_name: String,
    pub columns: Vec<ColumnInfo>,
}

/// A user-defined scalar SQL function (e.g. a plugin function registered with the engine) that
/// formulas may call when the name is not a built-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdfSig {
    /// SQL function name (matched case-insensitively against the formula's function name).
    pub name: String,
    pub arity: usize,
}

/// A declared semantic measure in the project model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasureInfo {
    pub name: String,
    pub table: String,
    pub formula: String,
}

/// One active relationship hop, expressed using resolved SQL table names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipJoin {
    pub table: String,
    pub from_column: String,
    pub to_column: String,
}
pub trait Catalog {
    /// Saved Excel row expression, resolved against its base table.
    fn row_formula(&self, _table: &str, _column: &str) -> Option<String> {
        None
    }

    /// A unique active path, or None when the tables are unrelated.
    fn relationship_path(&self, _from: &str, _to: &str) -> Option<Vec<RelationshipJoin>> {
        None
    }

    /// Resolve a table (case-insensitively). `file` is the source qualifier, if any.
    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo>;

    /// Look up a registered scalar UDF by name; unknown formula functions fall through to this.
    fn udf(&self, _name: &str) -> Option<UdfSig> {
        None
    }

    /// Declared semantic measures visible to formulas.
    fn measures(&self) -> Vec<MeasureInfo> {
        Vec::new()
    }

    /// Resolve a declared semantic measure by name (case-insensitively).
    fn resolve_measure(&self, name: &str) -> Option<MeasureInfo> {
        self.measures()
            .into_iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
    }
}

/// Wrapper that layers declared measures onto any existing [`Catalog`] implementation.
pub struct MeasureCatalog<'a> {
    inner: &'a dyn Catalog,
    pub measures: Vec<MeasureInfo>,
}

impl<'a> MeasureCatalog<'a> {
    pub fn new(inner: &'a dyn Catalog) -> Self {
        Self {
            inner,
            measures: Vec::new(),
        }
    }

    pub fn with_measures(mut self, measures: Vec<MeasureInfo>) -> Self {
        self.measures = measures;
        self
    }

    pub fn add_measure(&mut self, measure: MeasureInfo) -> &mut Self {
        self.measures.push(measure);
        self
    }
}

impl Catalog for MeasureCatalog<'_> {
    fn relationship_path(&self, from: &str, to: &str) -> Option<Vec<RelationshipJoin>> {
        self.inner.relationship_path(from, to)
    }

    fn resolve_table(&self, file: Option<&str>, table: &str) -> Option<TableInfo> {
        self.inner.resolve_table(file, table)
    }

    fn udf(&self, name: &str) -> Option<UdfSig> {
        self.inner.udf(name)
    }

    fn measures(&self) -> Vec<MeasureInfo> {
        let mut all = self.measures.clone();
        all.extend(self.inner.measures());
        all
    }

    fn resolve_measure(&self, name: &str) -> Option<MeasureInfo> {
        self.measures
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .cloned()
            .or_else(|| self.inner.resolve_measure(name))
    }
}

/// Result of compiling a semantic measure to a grouped DuckDB SQL aggregate expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledMeasure {
    pub sql_expr: String,
    pub referenced_tables: Vec<String>,
    pub scalar_type: ir::ScalarType,
}

/// Compile a semantic measure formula anchored at `home_table` into a grouped DuckDB SQL
/// aggregate expression (suitable for `SELECT <dims>, <sql_expr> AS "Name" FROM <source> GROUP BY <dims>`).
pub fn compile_measure_expr(
    catalog: &dyn Catalog,
    home_table: &str,
    formula: &str,
) -> Result<CompiledMeasure, FormulaError> {
    let home_info = catalog.resolve_table(None, home_table).ok_or_else(|| {
        FormulaError::new(
            ErrorCode::Ref,
            format!("home table '{home_table}' not found"),
            Span::new(0, formula.len()),
        )
    })?;
    let ast = parser::parse(formula)?;
    if table::is_table_formula(&ast) {
        return Err(FormulaError::new(
            ErrorCode::Value,
            "measures must return a single scalar aggregate value, not a table",
            ast.span,
        ));
    }
    let opts = CompileOptions {
        current_table: Some(home_table),
        output_name: None,
    };
    let mut binder = bind::Binder::new(catalog, &opts);
    let ir = binder.bind_root(&ast)?;
    if ir.ty.row.is_some() {
        return Err(FormulaError::new(
            ErrorCode::Value,
            "measures must be aggregate expressions, not row-level formulas; use a calculated column instead",
            ast.span,
        ));
    }
    let mut tables = BTreeSet::new();
    ir.walk(&mut |node| match &node.kind {
        ExprKind::Aggregate(a) => {
            tables.insert(explain::clean_table_name(&a.table));
        }
        ExprKind::Col { table, .. } => {
            tables.insert(explain::clean_table_name(table));
        }
        ExprKind::Lookup(l) => {
            tables.insert(explain::clean_table_name(&l.table));
        }
        ExprKind::Related { path, .. } | ExprKind::RelatedAggregate { path, .. } => {
            for hop in path {
                tables.insert(explain::clean_table_name(&hop.table));
            }
        }
        _ => {}
    });
    let sql_expr = sql::generate_measure(&ir, &home_info.sql_name)?;
    Ok(CompiledMeasure {
        sql_expr,
        referenced_tables: tables.into_iter().collect(),
        scalar_type: ir.ty.scalar,
    })
}

#[derive(Clone, Debug, Default)]
pub struct CompileOptions<'a> {
    /// Host table for `[@Col]` / `[Col]` references.
    pub current_table: Option<&'a str>,
    /// Output column name (default `result`).
    pub output_name: Option<&'a str>,
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub grain: Grain,
    pub ty: ScalarType,
    /// Value expression. Scalar grain: self-contained `(SELECT ...)` or bare expression.
    /// Row grain: refers to the host table through the alias `t` (`FROM <table> AS t`).
    pub expr_sql: String,
    /// Complete query: one value (scalar) or `SELECT t.*, <expr> AS "name"` (row).
    pub query_sql: String,
    pub ir: Expr,
    /// Error-code expression (`ERROR.TYPE`, NULL when fine); `None` when the formula cannot error.
    /// Same self-containment rules as `expr_sql`.
    pub err_sql: Option<String>,
    /// Name of the output column (`"<name>$err"` is the error column).
    pub output_name: String,
    /// Scalar formulas over one table: `(from, value, err)` for fusing several formulas into one scan.
    pub fused: Option<FusedParts>,
}

#[derive(Clone, Debug)]
pub struct FusedParts {
    /// `"Table1" AS t`
    pub from: String,
    pub value: String,
    pub err: Option<String>,
}

impl Compiled {
    /// Possible error codes (static analysis).
    pub fn may_error(&self) -> Vec<ErrorCode> {
        self.ir.ty.may_error.codes()
    }
}

/// Fuse scalar formulas that scan the same table into a single `SELECT` (one scan).
/// Returns `None` unless every formula has `fused` parts over the same relation.
pub fn fuse_scalar(items: &[(&str, &Compiled)]) -> Option<String> {
    let first = items.first()?.1.fused.as_ref()?;
    let mut cols = Vec::new();
    for (name, c) in items {
        let f = c.fused.as_ref()?;
        if f.from != first.from {
            return None;
        }
        cols.push(format!("{} AS {}", f.value, quote_ident(name)));
        if let Some(e) = &f.err {
            cols.push(format!(
                "CAST({e} AS UTINYINT) AS {}",
                quote_ident(&format!("{name}$err"))
            ));
        }
    }
    Some(format!("SELECT {} FROM {}", cols.join(", "), first.from))
}

/// Sorted list of supported function names.
pub fn supported_functions() -> Vec<&'static str> {
    bind::supported_functions()
}

pub fn compile(
    src: &str,
    syntax: Syntax,
    catalog: &dyn Catalog,
    opts: &CompileOptions,
) -> Result<Compiled, FormulaError> {
    let name = opts.output_name.unwrap_or("result").to_string();
    match syntax {
        Syntax::Sql => compile_sql(src, catalog, opts, name),
        Syntax::Excel => compile_excel(src, catalog, opts, name),
    }
}

fn host_relation(
    catalog: &dyn Catalog,
    opts: &CompileOptions,
    span: Span,
) -> Result<TableInfo, FormulaError> {
    let Some(cur) = opts.current_table else {
        return Err(FormulaError::new(ErrorCode::Ref, "no current table", span));
    };
    catalog.resolve_table(None, cur).ok_or_else(|| {
        FormulaError::new(
            ErrorCode::Ref,
            format!("current table '{cur}' not found"),
            span,
        )
    })
}

fn err_col(name: &str) -> String {
    quote_ident(&format!("{name}$err"))
}

/// Inline saved row expressions before binding so their error expressions propagate too.
fn expand_saved_rows(
    node: &mut parser::Node,
    catalog: &dyn Catalog,
    current: Option<&str>,
    active: &mut Vec<(String, String)>,
) -> Result<(), FormulaError> {
    use parser::{ColSel, NodeKind};
    match &mut node.kind {
        NodeKind::Ref(r) if r.source.is_none() => {
            if let Some(spec) = &r.spec {
                if spec.this_row {
                    if let (Some(table), ColSel::One(column)) =
                        (r.table.as_deref().or(current), &spec.cols)
                    {
                        if let Some(formula) = catalog.row_formula(table, column) {
                            let key = (table.to_ascii_lowercase(), column.to_ascii_lowercase());
                            if active.contains(&key) || active.len() >= 64 {
                                return Err(FormulaError::new(
                                    ErrorCode::Ref,
                                    "circular or excessively deep saved formula",
                                    node.span,
                                ));
                            }
                            active.push(key);
                            let mut replacement = parser::parse(&formula)?;
                            expand_saved_rows(&mut replacement, catalog, Some(table), active)?;
                            active.pop();
                            *node = replacement;
                        }
                    }
                }
            }
        }
        NodeKind::Unary(_, arg) => expand_saved_rows(arg, catalog, current, active)?,
        NodeKind::Binary(_, lhs, rhs) => {
            expand_saved_rows(lhs, catalog, current, active)?;
            expand_saved_rows(rhs, catalog, current, active)?;
        }
        NodeKind::Call { args, .. } => {
            for arg in args.iter_mut().flatten() {
                expand_saved_rows(arg, catalog, current, active)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn compile_excel(
    src: &str,
    catalog: &dyn Catalog,
    opts: &CompileOptions,
    name: String,
) -> Result<Compiled, FormulaError> {
    let mut ast = parser::parse(src)?;
    expand_saved_rows(&mut ast, catalog, opts.current_table, &mut Vec::new())?;
    if let Some(compiled) = table::compile(&ast, catalog, opts)? {
        return Ok(compiled);
    }
    let mut binder = bind::Binder::new(catalog, opts);
    let ir = binder.bind_root(&ast)?;
    let out = sql::generate(&ir)?;
    let qname = quote_ident(&name);
    let ty = ir.ty.scalar;
    match ir.ty.grain() {
        Grain::Table => unreachable!("table formulas use relational lowering"),
        Grain::Scalar => {
            let (expr_sql, err_sql, fused, query_sql) = match &out.inline_from {
                Some(from) => {
                    let e = out.err.as_ref();
                    let expr_sql = format!("(SELECT {} FROM {from})", out.value);
                    let err_sql = e.map(|e| format!("(SELECT {e} FROM {from})"));
                    let mut cols = format!("{} AS {qname}", out.value);
                    if let Some(e) = e {
                        cols.push_str(&format!(", CAST({e} AS UTINYINT) AS {}", err_col(&name)));
                    }
                    (
                        expr_sql,
                        err_sql,
                        Some(FusedParts {
                            from: from.clone(),
                            value: out.value.clone(),
                            err: out.err.clone(),
                        }),
                        format!("SELECT {cols} FROM {from}"),
                    )
                }
                None => {
                    let mut cols = format!("{} AS {qname}", out.value);
                    if let Some(e) = &out.err {
                        cols.push_str(&format!(", CAST({e} AS UTINYINT) AS {}", err_col(&name)));
                    }
                    (
                        out.value.clone(),
                        out.err.clone(),
                        None,
                        format!("SELECT {cols}"),
                    )
                }
            };
            Ok(Compiled {
                grain: Grain::Scalar,
                ty,
                expr_sql,
                query_sql,
                ir,
                err_sql,
                output_name: name,
                fused,
            })
        }
        Grain::Row { .. } => {
            let host = host_relation(catalog, opts, ast.span)?;
            let mut cols = format!("t.*, {} AS {qname}", out.value);
            if let Some(e) = &out.err {
                cols.push_str(&format!(", CAST({e} AS UTINYINT) AS {}", err_col(&name)));
            }
            Ok(Compiled {
                grain: Grain::Row {
                    table: opts.current_table.unwrap_or_default().to_string(),
                },
                ty,
                expr_sql: out.value,
                query_sql: format!("SELECT {cols} FROM {} AS t", host.sql_name),
                ir,
                err_sql: out.err,
                output_name: name,
                fused: None,
            })
        }
    }
}

fn compile_sql(
    src: &str,
    catalog: &dyn Catalog,
    opts: &CompileOptions,
    name: String,
) -> Result<Compiled, FormulaError> {
    let (text, kind) = sqlfront::check(src)?;
    let qname = quote_ident(&name);
    let mut ty = ir::TypeInfo::scalar(ScalarType::Any);
    ty.nullable = true;
    let ir = Expr::new(ExprKind::Sql(text.clone()), ty).with_span(Span::new(0, src.len()));
    match kind {
        sqlfront::SqlKind::Query => Ok(Compiled {
            grain: Grain::Scalar,
            ty: ScalarType::Any,
            expr_sql: format!("({text})"),
            query_sql: text,
            ir,
            err_sql: None,
            output_name: name,
            fused: None,
        }),
        sqlfront::SqlKind::Expression => match opts.current_table {
            Some(cur) => {
                let host = host_relation(catalog, opts, Span::new(0, src.len()))?;
                Ok(Compiled {
                    grain: Grain::Row {
                        table: cur.to_string(),
                    },
                    ty: ScalarType::Any,
                    expr_sql: format!("({text})"),
                    query_sql: format!(
                        "SELECT t.*, ({text}) AS {qname} FROM {} AS t",
                        host.sql_name
                    ),
                    ir,
                    err_sql: None,
                    output_name: name,
                    fused: None,
                })
            }
            None => Ok(Compiled {
                grain: Grain::Scalar,
                ty: ScalarType::Any,
                expr_sql: format!("({text})"),
                query_sql: format!("SELECT ({text}) AS {qname}"),
                ir,
                err_sql: None,
                output_name: name,
                fused: None,
            }),
        },
    }
}
