//! Run code in warm language kernels (Python, JavaScript, R, Julia) with project tables as
//! Arrow inputs; optionally persist output tables as Parquet and register them.

use super::Ctx;
use crate::error::{OpError, Result};
use kalq_core::{Format, Source, TableDef};
use kalq_engine::{quote_ident, DbConn, RecordBatch};
use kalq_kernels::{KernelError, KernelManager, KernelSpec, Language};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// One warm manager per process (kernels stay alive between runs; restarted after crashes).
fn manager() -> &'static Mutex<KernelManager> {
    static M: OnceLock<Mutex<KernelManager>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(KernelManager::new()))
}

pub fn parse_language(s: &str) -> Result<Language> {
    match s.to_ascii_lowercase().as_str() {
        "python" | "py" => Ok(Language::Python),
        "js" | "javascript" | "node" => Ok(Language::JavaScript),
        "r" => Ok(Language::R),
        "julia" | "jl" => Ok(Language::Julia),
        o => Err(OpError::usage(format!(
            "unknown language '{o}' (python, js, r, julia)"
        ))),
    }
}

#[derive(Debug, Serialize)]
pub struct KernelInfo {
    pub language: String,
    pub available: bool,
    pub version: Option<String>,
}

pub fn lang_name(l: Language) -> &'static str {
    match l {
        Language::Python => "python",
        Language::JavaScript => "js",
        Language::R => "r",
        Language::Julia => "julia",
    }
}

/// Interpreters found on this machine.
pub fn kernels() -> Vec<KernelInfo> {
    let m = manager().lock().unwrap_or_else(|p| p.into_inner());
    m.available()
        .into_iter()
        .map(|(l, v)| KernelInfo {
            language: lang_name(l).into(),
            available: v.is_some(),
            version: v,
        })
        .collect()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RunArgs {
    pub lang: String,
    pub code: String,
    /// Table names, or `file!table` for a table in a file namespace.
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Persist output tables as Parquet under `data/` and register them. With a single output the
    /// table is named NAME; with several, `NAME_<output>` (or the output called NAME, if any).
    pub save_output: Option<String>,
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct RunTable {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
    pub saved_as: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RunOut {
    pub language: String,
    pub stdout: String,
    pub stderr: String,
    pub value: Option<Value>,
    pub tables: Vec<RunTable>,
    pub duration_ms: u64,
}

const PREVIEW_ROWS: usize = 100;

fn kerr(e: KernelError) -> OpError {
    match e {
        KernelError::Unavailable { message, .. } => OpError::new("unavailable", message),
        KernelError::User {
            message,
            traceback,
            stdout,
            stderr,
        } => {
            let mut m = message;
            if !traceback.trim().is_empty() {
                m.push('\n');
                m.push_str(traceback.trim_end());
            }
            if !stdout.trim().is_empty() {
                m.push_str("\n--- stdout ---\n");
                m.push_str(stdout.trim_end());
            }
            if !stderr.trim().is_empty() {
                m.push_str("\n--- stderr ---\n");
                m.push_str(stderr.trim_end());
            }
            OpError::new("kernel_error", m)
        }
        other => OpError::new("kernel", other.to_string()),
    }
}

fn input_sql(ctx: &Ctx, spec: &str) -> Result<(String, String)> {
    match spec.split_once('!') {
        Some((ns, t)) if !ns.is_empty() && !t.is_empty() => Ok((
            t.to_string(),
            format!("SELECT * FROM {}.{}", quote_ident(ns), quote_ident(t)),
        )),
        _ => {
            let sql = ctx.source_sql(Some(spec), None)?;
            Ok((spec.to_string(), sql))
        }
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Write batches to `data/<name>.parquet` through DuckDB and register the table.
pub(crate) fn save_table(ctx: &mut Ctx, name: &str, batches: &[RecordBatch]) -> Result<()> {
    if !valid_name(name) {
        return Err(OpError::invalid(format!(
            "output table name '{name}' may only contain letters, digits and '_'"
        )));
    }
    let Some(first) = batches.first() else {
        return Err(OpError::invalid(format!("output '{name}' has no columns")));
    };
    let cols: Vec<String> = first
        .schema()
        .fields()
        .iter()
        .map(|f| {
            format!(
                "{} {}",
                quote_ident(f.name()),
                kalq_engine::arrow_type_name(f.data_type())
            )
        })
        .collect();
    let tmp = format!("__kalq_out_{name}");
    let rel = format!("data/{name}.parquet");
    let path = ctx.project.resolve(&rel);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let q = quote_ident(&tmp);
    ctx.engine.exec(&format!(
        "DROP TABLE IF EXISTS {q}; CREATE TEMP TABLE {q} ({})",
        cols.join(", ")
    ))?;
    let res: std::result::Result<(), String> = ctx.engine.with_connection(|conn| {
        let mut app = conn.appender(&tmp).map_err(|e| e.to_string())?;
        for b in batches {
            app.append_record_batch(b.clone())
                .map_err(|e| e.to_string())?;
        }
        app.flush().map_err(|e| e.to_string())
    });
    let copy = res.map_err(|e| OpError::new("engine", e)).and_then(|_| {
        ctx.engine
            .exec(&format!(
                "COPY ({}) TO {} (FORMAT PARQUET, COMPRESSION ZSTD)",
                ctx.engine.exact_for_parquet(&format!("SELECT * FROM {q}")),
                kalq_engine::quote_lit(&path.to_string_lossy())
            ))
            .map_err(OpError::from)
    });
    let _ = ctx.engine.exec(&format!("DROP TABLE IF EXISTS {q}"));
    copy?;
    let def = TableDef {
        name: name.to_string(),
        source: Source {
            path: Some(rel),
            ..Default::default()
        },
        format: Format::Parquet,
        options: Default::default(),
        schema: None,
    };
    match ctx
        .project
        .tables
        .iter_mut()
        .find(|t| t.name.eq_ignore_ascii_case(name))
    {
        Some(t) => *t = def.clone(),
        None => ctx.project.add_table(def.clone())?,
    }
    ctx.project.save()?;
    ctx.engine.register_table(&ctx.project, &def)?;
    ctx.refresh_calc();
    Ok(())
}

pub fn run(ctx: &mut Ctx, a: &RunArgs) -> Result<RunOut> {
    ctx.ensure_writable("running code")?;
    let lang = parse_language(&a.lang)?;
    if a.code.trim().is_empty() {
        return Err(OpError::usage("no code to run"));
    }
    if let Some(n) = &a.save_output {
        if !valid_name(n) {
            return Err(OpError::invalid(format!(
                "output table name '{n}' may only contain letters, digits and '_'"
            )));
        }
    }
    let mut inputs: Vec<(String, Vec<RecordBatch>)> = vec![];
    for spec in &a.inputs {
        let (name, sql) = input_sql(ctx, spec)?;
        let r = ctx.engine.query(&sql)?;
        inputs.push((name, r.to_arrow()));
    }
    let mut ks = KernelSpec::new(lang);
    if let Some(s) = a.timeout_secs {
        ks.timeout = Duration::from_secs(s.max(1));
    }
    let out = {
        let mut m = manager().lock().unwrap_or_else(|p| p.into_inner());
        m.run(&ks, &a.code, inputs).map_err(kerr)?
    };
    let mut saved: Vec<Option<String>> = vec![None; out.tables.len()];
    if let Some(base) = &a.save_output {
        let n = out.tables.len();
        for (i, (oname, batches)) in out.tables.iter().enumerate() {
            let target = if n == 1 || oname == base {
                base.clone()
            } else {
                format!("{base}_{oname}")
            };
            save_table(ctx, &target, batches)?;
            saved[i] = Some(target);
        }
    }
    let tables = out
        .tables
        .iter()
        .zip(saved)
        .map(|((name, batches), saved_as)| {
            let columns = batches
                .first()
                .map(|b| {
                    b.schema()
                        .fields()
                        .iter()
                        .map(|f| f.name().clone())
                        .collect()
                })
                .unwrap_or_default();
            let all = kalq_engine::batches_to_rows(batches);
            RunTable {
                name: name.clone(),
                columns,
                row_count: all.len(),
                truncated: all.len() > PREVIEW_ROWS,
                rows: all.into_iter().take(PREVIEW_ROWS).collect(),
                saved_as,
            }
        })
        .collect();
    Ok(RunOut {
        language: lang_name(lang).into(),
        stdout: out.stdout,
        stderr: out.stderr,
        value: out.value,
        tables,
        duration_ms: out.duration.as_millis() as u64,
    })
}
