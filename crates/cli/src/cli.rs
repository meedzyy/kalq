//! clap definitions, dispatch and human/JSON output for the `kalq` binary.

use crate::error::{OpError, Result};
use crate::ops::{self, *};
use crate::render;
use clap::{Args, CommandFactory, Parser, Subcommand};
use kalq_engine::EngineConfig;
use serde::Serialize;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "kalq", version, about = "Speed-first, CLI-first data platform")]
pub struct Cli {
    /// Machine-readable output: {"ok":true,"data":...} / {"ok":false,"error":{...}}
    #[arg(long, global = true)]
    pub json: bool,
    /// Project directory (default: current directory, walking up to find project.yaml)
    #[arg(long, global = true, value_name = "DIR")]
    pub project: Option<PathBuf>,
    /// Engine threads
    #[arg(long, global = true)]
    pub threads: Option<usize>,
    /// Engine memory limit, e.g. 4GB
    #[arg(long, global = true, value_name = "SIZE")]
    pub memory_limit: Option<String>,
    /// Suppress notes and warnings
    #[arg(short, long, global = true)]
    pub quiet: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a project (project.yaml + data/)
    Init {
        dir: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Register a CSV/Parquet/JSON/XLSX/... file or URL as a table
    Import {
        path: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        format: Option<String>,
        /// Reserved for a later release (unavailable in Kalq 0.1)
        #[arg(long, hide = true)]
        table: Option<String>,
        /// File namespace (DuckDB schema) for the table
        #[arg(long)]
        namespace: Option<String>,
        /// Reference the file in place instead of copying into data/
        #[arg(long)]
        link: bool,
        /// Order of text dates such as 03/04/2026: dmy (day-first), mdy (month-first), ymd,
        /// or auto (default: day-first unless a column is clearly month-first). Saved with
        /// the table; ISO yyyy-mm-dd always works.
        #[arg(long, value_name = "ORDER", value_parser = ["dmy", "mdy", "ymd", "auto"])]
        date_order: Option<String>,
    },
    /// Create tables and manage calculated columns
    Table {
        #[command(subcommand)]
        cmd: ops::tables::TableCmd,
    },
    /// Inspect and manage table relationships
    Model {
        #[command(subcommand)]
        cmd: ops::model::ModelCmd,
    },
    /// Profile, suggest, and apply Power Query-style cleansing pipelines
    Clean {
        #[command(subcommand)]
        cmd: ops::cleanse::CleanCmd,
    },
    /// Manage and evaluate first-class semantic measures (ADR-0007)
    Measure {
        #[command(subcommand)]
        cmd: ops::measures::MeasureCmd,
    },
    /// List tables
    Tables,
    /// Show a table's schema and row count
    Describe { table: String },
    /// Show the first rows of a table
    Head {
        table: String,
        #[arg(short = 'n', default_value_t = 20)]
        n: usize,
    },
    /// Run SQL
    Query {
        sql: String,
        #[arg(long)]
        limit: Option<usize>,
        /// Write the full result to a file (.csv .parquet .json .xlsx ...)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Evaluate a formula (Excel or SQL syntax)
    Eval {
        formula: String,
        #[arg(long)]
        table: Option<String>,
        #[arg(long, default_value = "excel")]
        syntax: String,
        #[arg(long)]
        show_sql: bool,
        /// Persist into project.yaml (row formulas become columns of the `<table>__calc` view)
        #[arg(long, value_name = "NAME")]
        save: Option<String>,
        /// Rows to print for row formulas
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// Manage saved formulas
    Formula {
        #[command(subcommand)]
        cmd: FormulaCmd,
    },
    /// Statistics, Monte Carlo, actuarial and curve fitting
    Analyze {
        #[command(subcommand)]
        cmd: AnalyzeCmd,
    },
    /// Build a chart (standalone HTML)
    Chart(ChartCli),
    /// Render saved charts into one dashboard page
    Dashboard {
        #[command(subcommand)]
        cmd: Option<DashboardCmd>,
        /// Comma-separated saved chart names (default: all)
        #[arg(long, value_delimiter = ',')]
        charts: Option<Vec<String>>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        title: Option<String>,
    },
    /// Export a table or query result
    Export {
        table: Option<String>,
        #[arg(long)]
        sql: Option<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Write a checksummed project bundle (zip)
    Bundle {
        #[arg(long)]
        out: PathBuf,
        /// Copy table files that are outside the project into its data folder first (the
        /// tables then point at the copies); without it such tables make the bundle fail
        #[arg(long)]
        copy_outside: bool,
    },
    /// Verify a bundle's checksums
    VerifyBundle { file: PathBuf },
    /// Run code in a new interpreter (python, js, r, julia) with project tables as inputs
    Run {
        /// Code to run (or use --file)
        code: Option<String>,
        #[arg(long)]
        lang: String,
        #[arg(long)]
        file: Option<PathBuf>,
        /// Input table (repeatable): `Sales` or `file.parquet!Orders`; available as kalq.tables["Sales"]
        #[arg(long = "input")]
        input: Vec<String>,
        /// Save output tables (kalq.output(...)) as Parquet under data/ and register them
        #[arg(long, value_name = "NAME")]
        save_output: Option<String>,
        /// Kill the kernel run after this many seconds
        #[arg(long)]
        timeout: Option<u64>,
    },
    /// List the available kernel languages and versions
    Kernels,
    /// Sandboxed WASM plugins
    Plugin {
        #[command(subcommand)]
        cmd: PluginCmd,
    },
    /// Run the MCP stdio server (execs kalq-mcp)
    Mcp {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum DashboardCmd {
    List,
    Show {
        name: String,
    },
    Render {
        name: String,
        #[arg(long)]
        page: Option<String>,
        #[arg(long)]
        filters: Option<String>,
        #[arg(long)]
        cross: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        /// Parameter values as JSON, e.g. '{"year":2020,"metric":"inflation"}'
        #[arg(long)]
        params: Option<String>,
    },
    Export {
        name: String,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
pub enum PluginCmd {
    /// Create a vectorised WASM plugin template
    New { name: String },
    /// List installed plugins and their functions
    List,
    /// Validate a plugin directory (plugin.toml + plugin.wasm) and copy it into plugins/
    Install { dir: PathBuf },
    /// Call a plugin function over table columns
    Call {
        plugin: String,
        function: String,
        #[arg(long)]
        table: String,
        /// Argument columns in the function's argument order
        #[arg(long, value_delimiter = ',', required = true)]
        args: Vec<String>,
        /// Output column name (default: the function name)
        #[arg(long)]
        out: Option<String>,
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
}

pub use crate::ops::formulas::FormulaCmd;

#[derive(Args, Debug)]
pub struct ChartCli {
    pub table: Option<String>,
    #[arg(long)]
    pub sql: Option<String>,
    #[arg(long)]
    pub mark: Option<String>,
    #[arg(long)]
    pub x: Option<String>,
    #[arg(long)]
    pub y: Option<String>,
    #[arg(long)]
    pub agg: Option<String>,
    #[arg(long)]
    pub color: Option<String>,
    #[arg(long)]
    pub size: Option<String>,
    #[arg(long)]
    pub time: Option<String>,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Chart spec YAML/JSON (flags override it)
    #[arg(long)]
    pub spec: Option<PathBuf>,
    /// Store the spec under charts/ in the project
    #[arg(long, value_name = "NAME")]
    pub save: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum AnalyzeCmd {
    /// Centred PCA with sample explained variance and optional persisted scores
    Pca {
        #[arg(long)]
        table: String,
        #[arg(long, value_delimiter = ',')]
        cols: Vec<String>,
        #[arg(long)]
        k: Option<usize>,
        #[arg(long)]
        scores_table: Option<String>,
    },

    /// Thin singular value decomposition of numeric columns
    Svd {
        #[arg(long)]
        table: String,
        #[arg(long, value_delimiter = ',')]
        cols: Vec<String>,
    },

    /// Maximum likelihood fit: normal, exponential, gamma, Weibull or lognormal
    FitDist {
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
        #[arg(long)]
        distribution: String,
    },

    /// Poisson-process Omori–Utsu fit on a specified event-time window
    Omori {
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
        #[arg(long, default_value_t = 0.)]
        from: f64,
        #[arg(long)]
        to: f64,
    },

    /// Aki Gutenberg–Richter b-value with completeness and bin correction
    Bvalue {
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
        #[arg(long)]
        mc: f64,
        #[arg(long, default_value_t = 0.)]
        bin_width: f64,
    },

    /// Seeded paired bootstrap: mean, median, ratio or slope; percentile or BCa
    Bootstrap {
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
        #[arg(long)]
        column2: Option<String>,
        #[arg(long, default_value = "mean")]
        statistic: String,
        #[arg(long, default_value = "percentile")]
        method: String,
        #[arg(long, default_value_t = 10000)]
        n: usize,
        #[arg(long, default_value_t = 0.95)]
        confidence: f64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },

    /// Seeded two-sided permutation test: mean, median, correlation or grouped slopes
    Permutation {
        #[arg(long)]
        table: String,
        #[arg(long)]
        x: String,
        #[arg(long)]
        y: String,
        #[arg(long, default_value = "mean")]
        statistic: String,
        #[arg(long)]
        group: Option<String>,
        #[arg(long, default_value_t = 10000)]
        n: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },

    /// Empirical simulation of paired bootstrap slopes times observed predictor draws
    EmpiricalProduct {
        #[arg(long)]
        table: String,
        #[arg(long)]
        x: String,
        #[arg(long)]
        y: String,
        #[arg(long, default_value_t = 2000)]
        n: usize,
        #[arg(long, default_value_t = 20000)]
        draws: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    /// Adaptive Gauss–Kronrod quadrature (no project required)
    Integrate {
        #[arg(long)]
        expr: String,
        #[arg(long, allow_hyphen_values = true)]
        from: f64,
        #[arg(long, allow_hyphen_values = true)]
        to: f64,
        #[arg(long, default_value_t = 1e-9)]
        tolerance: f64,
    },

    /// AutoETS or MSTL + AutoETS forecast with 80% and 95% prediction intervals
    Forecast {
        #[arg(long)]
        table: String,
        #[arg(long)]
        date: String,
        #[arg(long)]
        value: String,
        #[arg(long)]
        horizon: usize,
        #[arg(long)]
        group: Option<String>,
        #[arg(long)]
        season: Option<usize>,
    },

    /// Fitted trend curve (linear, log, exp, poly2, power) with R² and p-values
    Trend {
        #[arg(long)]
        table: String,
        #[arg(long)]
        x: String,
        #[arg(long)]
        y: String,
        #[arg(long, default_value = "linear")]
        kind: String,
        #[arg(long)]
        group: Option<String>,
    },

    /// Deep numeric column profile (histogram, normality, outliers, AIC distribution fits)
    #[command(name = "column-profile-deep")]
    ColumnProfileDeep {
        #[arg(long)]
        table: String,
        #[arg(long)]
        column: String,
    },

    /// SQL decomposition tree ranking dimension splits by variance explained
    Decompose {
        #[arg(long)]
        table: String,
        #[arg(long)]
        measure: String,
        #[arg(long, default_value = "sum")]
        agg: String,
        #[arg(long, value_delimiter = ',', required = true)]
        dims: Vec<String>,
        /// Optional JSON object of dimension filters, e.g. '{"region":"EU"}'
        #[arg(long)]
        filters: Option<String>,
    },

    /// Time-series anomaly detection (robust_z, iqr, stl_resid)
    Anomalies {
        #[arg(long)]
        table: String,
        #[arg(long)]
        date: String,
        #[arg(long)]
        value: String,
        #[arg(long, default_value = "robust_z")]
        method: String,
        #[arg(long)]
        group: Option<String>,
        #[arg(long)]
        season: Option<usize>,
    },

    /// Solve a formula for a target output using Brent's root finder
    #[command(name = "goal-seek")]
    GoalSeek {
        #[arg(long)]
        formula: String,
        #[arg(long)]
        variable: String,
        #[arg(long, allow_hyphen_values = true)]
        target: f64,
        #[arg(long, allow_hyphen_values = true)]
        lower: f64,
        #[arg(long, allow_hyphen_values = true)]
        upper: f64,
    },

    /// 1-D what-if sensitivity table over a formula
    #[command(name = "data-table-1d")]
    DataTable1d {
        #[arg(long)]
        formula: String,
        /// JSON array of one GridInput: [{"name":"x","start":1,"end":10,"steps":10}]
        #[arg(long)]
        inputs: String,
    },

    /// 2-D what-if sensitivity grid over a formula
    #[command(name = "data-table-2d")]
    DataTable2d {
        #[arg(long)]
        formula: String,
        /// JSON array of two GridInputs
        #[arg(long)]
        inputs: String,
    },

    /// Tornado sensitivity chart (±% around a JSON baseline object)
    Tornado {
        #[arg(long)]
        formula: String,
        /// JSON object of baseline inputs, e.g. '{"x":10,"y":20}'
        #[arg(long)]
        baseline: String,
        #[arg(long, default_value_t = 10.0)]
        percent: f64,
    },

    /// Rank numeric and categorical drivers of a target column
    #[command(name = "key-drivers")]
    KeyDrivers {
        #[arg(long)]
        table: String,
        #[arg(long)]
        target: String,
        #[arg(long, value_delimiter = ',', required = true)]
        candidates: Vec<String>,
    },

    /// describe | corr | regress | ttest | anova
    Stats {
        #[command(subcommand)]
        cmd: StatsCmd,
    },
    /// Monte Carlo simulation
    Montecarlo {
        /// YAML spec: distributions, model, n, seed, levels
        #[arg(long)]
        spec: Option<PathBuf>,
        /// Repeatable: name=normal(100,15)
        #[arg(long = "dist")]
        dist: Vec<String>,
        /// Arithmetic over distribution names, e.g. "sales - cost" (default: sum)
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        n: Option<usize>,
        #[arg(long)]
        seed: Option<u64>,
        /// VaR/TVaR levels (repeatable)
        #[arg(long = "level")]
        level: Vec<f64>,
    },
    /// lifetable | chainladder | mack | bf | capecod
    Actuarial {
        #[command(subcommand)]
        cmd: ActCmd,
    },
    /// Curve fit y ~ f(x)
    Fit {
        table: String,
        #[arg(long)]
        x: String,
        #[arg(long)]
        y: String,
        /// linear | poly | exp | power | logistic
        #[arg(long, default_value = "linear")]
        model: String,
        #[arg(long)]
        degree: Option<usize>,
    },
}

#[derive(Subcommand, Debug)]
pub enum StatsCmd {
    Describe {
        table: String,
        column: String,
    },
    Corr {
        table: String,
        x: String,
        y: String,
        #[arg(long, default_value = "pearson")]
        method: String,
    },
    Regress {
        table: String,
        #[arg(long)]
        y: String,
        /// Predictor columns (repeatable or comma-separated)
        #[arg(long, value_delimiter = ',')]
        x: Vec<String>,
        #[arg(long)]
        no_intercept: bool,
        #[arg(long, default_value = "ordinary")]
        se: String,
        #[arg(long)]
        huber: bool,
    },
    Ttest {
        table: String,
        column: String,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        mu: f64,
        /// Second sample (Welch) or paired column
        #[arg(long)]
        column2: Option<String>,
        #[arg(long)]
        paired: bool,
    },
    Anova {
        table: String,
        #[arg(long)]
        value: String,
        #[arg(long)]
        group: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum ActCmd {
    /// Lee–Carter mortality SVD, optional deaths matching, and drift forecasts
    Leecarter {
        #[arg(long)]
        table: String,
        #[arg(long)]
        age: String,
        #[arg(long)]
        year: String,
        #[arg(long)]
        deaths: String,
        #[arg(long)]
        exposure: String,
        #[arg(long, default_value_t = 5)]
        horizon: usize,
        #[arg(long)]
        refit: bool,
    },

    Lifetable {
        table: String,
        #[arg(long)]
        age: String,
        #[arg(long)]
        qx: Option<String>,
        #[arg(long)]
        deaths: Option<String>,
        #[arg(long)]
        exposure: Option<String>,
        #[arg(long, default_value_t = 100000.0)]
        radix: f64,
    },
    Chainladder {
        table: String,
        /// Development columns in order (one row per origin, oldest first)
        #[arg(long, value_delimiter = ',')]
        columns: Vec<String>,
    },
    Mack {
        table: String,
        #[arg(long, value_delimiter = ',')]
        columns: Vec<String>,
    },
    Bf {
        table: String,
        #[arg(long, value_delimiter = ',')]
        columns: Vec<String>,
        /// Column of a-priori ultimate losses
        #[arg(long)]
        prior: String,
    },
    Capecod {
        table: String,
        #[arg(long, value_delimiter = ',')]
        columns: Vec<String>,
        /// Column of earned premiums
        #[arg(long)]
        premium: String,
    },
}

/// What a command produced: machine data, human text, optional notes (dropped by --quiet).
struct Output {
    data: Value,
    human: String,
    notes: String,
}

fn out<T: Serialize>(data: &T, human: String) -> Result<Output> {
    Ok(Output {
        data: serde_json::to_value(data)?,
        human,
        notes: String::new(),
    })
}

fn with_notes(mut o: Output, notes: String) -> Output {
    o.notes = notes;
    o
}

fn cols_of(q: &QueryOut) -> Vec<String> {
    q.columns.iter().map(|c| c.name.clone()).collect()
}

fn human_query(q: &QueryOut) -> (String, String) {
    let t = render::table(&cols_of(q), &q.rows, render::terminal_width());
    let mut note = format!(
        "({} row{})",
        q.row_count,
        if q.row_count == 1 { "" } else { "s" }
    );
    if q.truncated {
        note.push_str(" - truncated, use --limit or --out for the full result");
    }
    (t, note)
}

fn engine_cfg(c: &Cli) -> EngineConfig {
    EngineConfig {
        threads: c.threads,
        memory_limit: c.memory_limit.clone(),
        ..Default::default()
    }
}

fn open(c: &Cli) -> Result<Ctx> {
    let dir = match &c.project {
        Some(p) => p.clone(),
        None => std::env::current_dir()?,
    };
    Ctx::open(&dir, &engine_cfg(c), false)
}

fn fmt_value(v: &Value) -> String {
    match v {
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().unwrap();
            let s = format!("{f:.10}");
            let s = s.trim_end_matches('0').trim_end_matches('.');
            s.to_string()
        }
        o => render::fmt_cell(o),
    }
}

fn dispatch(cli: &Cli) -> Result<(Output, Vec<String>)> {
    use Command::*;
    if let Formula { cmd } = &cli.command {
        if let Some((value, human)) = ops::formula_discovery_command(cmd)? {
            return Ok((out(&value, human)?, vec![]));
        }
    }
    // Commands that do not need a project.
    match &cli.command {
        Analyze {
            cmd:
                AnalyzeCmd::Integrate {
                    expr,
                    from,
                    to,
                    tolerance,
                },
        } => {
            let r = kalq_analysis::quadrature::integrate(expr, *from, *to, *tolerance)?;
            let value = serde_json::to_value(&r)?;
            return Ok((out(&r, render::tree(&value))?, vec![]));
        }
        Init { dir, name } => {
            let dir = dir.clone().unwrap_or_else(|| PathBuf::from("."));
            let r = ops::init(&dir, name.as_deref())?;
            let h = format!("initialised project '{}' in {}", r.name, r.dir);
            return Ok((out(&r, h)?, vec![]));
        }
        VerifyBundle { file } => {
            let r = ops::verify_bundle(file)?;
            if !r.ok {
                return Err(OpError::new(
                    "verify_failed",
                    format!(
                        "bundle verification failed: {} mismatched, {} missing, {} unlisted",
                        r.mismatched.len(),
                        r.missing.len(),
                        r.unlisted.len()
                    ),
                ));
            }
            let h = format!("OK: {} files verified", r.checked);
            return Ok((out(&r, h)?, vec![]));
        }
        Plugin {
            cmd: PluginCmd::New { name },
        } => {
            let path = ops::plugin_new(&std::env::current_dir()?, name)?;
            return Ok((
                out(
                    &json!({"path": path}),
                    format!("created plugin {}", path.display()),
                )?,
                vec![],
            ));
        }
        Mcp { args } => return run_mcp(cli, args),
        Kernels => {
            let r = ops::kernels();
            let rows: Vec<Vec<Value>> = r
                .iter()
                .map(|k| {
                    vec![
                        json!(k.language),
                        json!(if k.available { "yes" } else { "no" }),
                        json!(k.version),
                    ]
                })
                .collect();
            let h = render::table(
                &["language".into(), "available".into(), "version".into()],
                &rows,
                render::terminal_width(),
            );
            return Ok((out(&r, h)?, vec![]));
        }
        _ => {}
    }
    let mut ctx = open(cli)?;
    let o = match &cli.command {
        Init { .. } | VerifyBundle { .. } | Mcp { .. } | Kernels => unreachable!(),
        Import {
            path,
            name,
            format,
            namespace,
            link,
            table,
            date_order,
        } => {
            let r = ops::import_with_table(
                &mut ctx,
                &ImportArgs {
                    path: path.clone(),
                    name: name.clone(),
                    format: format.clone(),
                    namespace: namespace.clone(),
                    link: *link,
                    date_order: date_order.clone(),
                },
                table.as_deref(),
            )?;
            let rows: Vec<Vec<Value>> = r
                .columns
                .iter()
                .map(|c| vec![json!(c.name), json!(c.ty)])
                .collect();
            let mut dates = String::new();
            if !r.dates.is_empty() {
                dates.push_str(&format!("date order: {}\n", r.date_order.label()));
                for d in &r.dates {
                    dates.push_str(&format!(
                        "  {} read as {} {}\n",
                        d.column,
                        d.ty,
                        d.order.label()
                    ));
                }
            } else if r.date_order != kalq_engine::DateOrder::Auto {
                dates.push_str(&format!("date order: {}\n", r.date_order.label()));
            }
            let h = format!(
                "imported '{}' ({:?}), {} rows\n{dates}\n{}",
                r.table,
                r.format,
                r.row_count,
                render::table(
                    &["column".into(), "type".into()],
                    &rows,
                    render::terminal_width()
                )
            );
            out(&r, h)?
        }
        Tables => {
            let r = ops::tables(&ctx)?;
            let rows: Vec<Vec<Value>> = r
                .iter()
                .map(|t| {
                    vec![
                        json!(t.name),
                        json!(t.namespace),
                        json!(format!("{:?}", t.format).to_lowercase()),
                        json!(t.columns),
                        json!(t.source),
                    ]
                })
                .collect();
            let h = if r.is_empty() {
                "(no tables - use `kalq import`)\n".to_string()
            } else {
                render::table(
                    &[
                        "table".into(),
                        "namespace".into(),
                        "format".into(),
                        "columns".into(),
                        "source".into(),
                    ],
                    &rows,
                    render::terminal_width(),
                )
            };
            out(&r, h)?
        }
        Describe { table } => {
            let r = ops::describe(&ctx, table)?;
            let rows: Vec<Vec<Value>> = r
                .info
                .columns
                .iter()
                .map(|c| vec![json!(c.name), json!(c.ty)])
                .collect();
            let h = format!(
                "{} - {} rows, {} columns\n\n{}",
                r.info.name,
                r.info.row_count,
                r.info.columns.len(),
                render::table(
                    &["column".into(), "type".into()],
                    &rows,
                    render::terminal_width()
                )
            );
            out(&r, h)?
        }
        Head { table, n } => {
            let r = ops::head(&ctx, table, *n)?;
            let (t, note) = human_query(&r);
            with_notes(out(&r, t)?, note)
        }
        Query { sql, limit, out: o } => {
            let r = ops::query(
                &ctx,
                &QueryArgs {
                    sql: sql.clone(),
                    limit: *limit,
                    out: o.clone(),
                },
            )?;
            match (&r.result, &r.exported) {
                (Some(q), _) => {
                    ctx.warnings.extend(q.warnings.clone());
                    let (t, note) = human_query(q);
                    with_notes(out(&r, t)?, note)
                }
                (_, Some(e)) => {
                    ctx.warnings.extend(e.warnings.clone());
                    let h = format!("wrote {} rows to {}", e.rows, e.out);
                    out(&r, h)?
                }
                _ => out(&r, String::new())?,
            }
        }
        Eval {
            formula,
            table,
            syntax,
            show_sql,
            save,
            limit,
        } => {
            let r = ops::eval(
                &mut ctx,
                &EvalArgs {
                    formula: formula.clone(),
                    table: table.clone(),
                    syntax: Some(syntax.clone()),
                    show_sql: *show_sql,
                    save: save.clone(),
                    limit: Some(*limit),
                },
            )?;
            ctx.warnings.extend(r.warnings.clone());
            let mut human = String::new();
            if let Some(sql) = &r.sql {
                human.push_str(&format!("{sql}\n\n"));
            }
            if r.grain == "scalar" && r.rows.len() == 1 && r.columns.len() == 1 {
                human.push_str(&fmt_value(&r.rows[0][0]));
                human.push('\n');
            } else {
                human.push_str(&render::table(
                    &r.columns,
                    &r.rows,
                    render::terminal_width(),
                ));
            }
            let mut notes = String::new();
            if r.truncated {
                notes.push_str(&format!("(first {} rows; use -n for more)\n", r.rows.len()));
            }
            if let Some(s) = &r.saved {
                notes.push_str(&format!(
                    "saved formula '{s}' ({} rows with errors)",
                    r.error_rows.unwrap_or(0)
                ));
                if let Some(v) = &r.view {
                    notes.push_str(&format!(" (queryable as view {v})"));
                }
            }
            with_notes(out(&r, human)?, notes)
        }
        Formula { cmd } => {
            let r = ops::formula_command(&mut ctx, cmd)?;
            out(&r, render::tree(&r))?
        }
        Model { cmd } => {
            let r = ops::model::model_command(&mut ctx, cmd)?;
            let human = r
                .get("mermaid")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| render::tree(&r));
            out(&r, human)?
        }
        Clean { cmd } => {
            let r = ops::cleanse::clean_command(&mut ctx, cmd)?;
            out(&r, render::tree(&r))?
        }
        Measure { cmd } => {
            let r = ops::measures::measure_command(&mut ctx, cmd)?;
            out(&r, render::tree(&r))?
        }
        Table { cmd } => {
            let r = ops::table_command(&mut ctx, cmd)?;
            out(&r, render::tree(&r))?
        }
        Analyze { cmd } => {
            if let Some(req) = interactive_analysis_request(cmd)? {
                let r = ops::analysis::execute(&ctx, &req)?;
                let h = render::tree(&r);
                out(&r, h)?
            } else {
                let spec = analyze_spec(cmd)?;
                let r = ops::analyze(&ctx, &spec)?;
                if let AnalyzeCmd::Pca {
                    scores_table: Some(name),
                    ..
                } = cmd
                {
                    ops::save_pca_scores(&mut ctx, name, &r)?;
                }
                let h = render::tree(&r);
                out(&r, h)?
            }
        }
        Chart(c) => {
            let r = ops::chart(
                &mut ctx,
                &ChartArgs {
                    table: c.table.clone(),
                    sql: c.sql.clone(),
                    spec_file: c.spec.clone(),
                    spec: None,
                    mark: c.mark.clone(),
                    x: c.x.clone(),
                    y: c.y.clone(),
                    agg: c.agg.clone(),
                    color: c.color.clone(),
                    size: c.size.clone(),
                    time: c.time.clone(),
                    title: c.title.clone(),
                    out: c.out.clone(),
                    save: c.save.clone(),
                    ..Default::default()
                },
            )?;
            ctx.warnings.extend(r.warnings.clone());
            let mut h = format!(
                "wrote {} ({:?}, {} data rows)",
                r.out.clone().unwrap_or_default(),
                r.mark,
                r.rows
            );
            if let Some(p) = &r.spec_path {
                h.push_str(&format!("\nsaved chart spec {p}"));
            }
            out(&r, h)?
        }
        Run {
            code,
            lang,
            file,
            input,
            save_output,
            timeout,
        } => {
            let code = match (code, file) {
                (Some(c), None) => c.clone(),
                (None, Some(f)) => std::fs::read_to_string(f)
                    .map_err(|e| OpError::new("io", format!("cannot read {}: {e}", f.display())))?,
                (Some(_), Some(_)) => return Err(OpError::usage("give code or --file, not both")),
                (None, None) => return Err(OpError::usage("code or --file is required")),
            };
            let r = ops::run(
                &mut ctx,
                &RunArgs {
                    lang: lang.clone(),
                    code,
                    inputs: input.clone(),
                    save_output: save_output.clone(),
                    timeout_secs: *timeout,
                },
            )?;
            let mut h = String::new();
            h.push_str(&r.stdout);
            if !r.stdout.is_empty() && !r.stdout.ends_with('\n') {
                h.push('\n');
            }
            if let Some(v) = &r.value {
                h.push_str(&fmt_value(v));
                h.push('\n');
            }
            let mut notes = String::new();
            for t in &r.tables {
                h.push_str(&format!("\n{} ({} rows)\n", t.name, t.row_count));
                h.push_str(&render::table(
                    &t.columns,
                    &t.rows,
                    render::terminal_width(),
                ));
                if t.truncated {
                    h.push_str(&format!("(showing first {} rows)\n", t.rows.len()));
                }
                if let Some(s) = &t.saved_as {
                    notes.push_str(&format!("saved output '{}' as table '{s}'\n", t.name));
                }
            }
            if !r.stderr.trim().is_empty() && !cli.quiet && !cli.json {
                eprint!("{}", r.stderr);
            }
            with_notes(out(&r, h)?, notes)
        }
        Plugin { cmd } => match cmd {
            PluginCmd::New { .. } => unreachable!("handled before opening a project"),
            PluginCmd::List => {
                let r = ops::plugin_list(&ctx)?;
                let rows: Vec<Vec<Value>> = r
                    .iter()
                    .flat_map(|p| {
                        p.functions.iter().map(|f| {
                            vec![
                                json!(p.name),
                                json!(p.version),
                                json!(f.name),
                                json!(format!("({}) -> {}", f.args.join(", "), f.returns)),
                                json!(p.sql_functions.contains(&f.name)),
                            ]
                        })
                    })
                    .collect();
                let h = if r.is_empty() {
                    "(no plugins - use `kalq plugin install <dir>`)\n".to_string()
                } else {
                    render::table(
                        &[
                            "plugin".into(),
                            "version".into(),
                            "function".into(),
                            "signature".into(),
                            "sql".into(),
                        ],
                        &rows,
                        render::terminal_width(),
                    )
                };
                out(&r, h)?
            }
            PluginCmd::Install { dir } => {
                let r = ops::plugin_install(&mut ctx, dir)?;
                let h = format!(
                    "installed plugin '{}' {} ({})\nfunctions: {}\npermissions: fs_read={} fs_write={} net={} env={}\nSQL/formula functions: {}",
                    r.name,
                    r.version,
                    r.licence,
                    r.functions
                        .iter()
                        .map(|f| f.name.clone())
                        .collect::<Vec<_>>()
                        .join(", "),
                    r.permissions["fs_read"],
                    r.permissions["fs_write"],
                    r.permissions["net"],
                    r.permissions["env"],
                    r.sql_functions.join(", ")
                );
                out(&r, h)?
            }
            PluginCmd::Call {
                plugin,
                function,
                table,
                args,
                out: o,
                limit,
            } => {
                let r = ops::plugin_call(
                    &ctx,
                    &PluginCallArgs {
                        plugin: plugin.clone(),
                        function: function.clone(),
                        table: table.clone(),
                        args: args.clone(),
                        out: o.clone(),
                        limit: Some(*limit),
                    },
                )?;
                let h = render::table(&r.columns, &r.rows, render::terminal_width());
                let note = format!(
                    "({} row{}{})",
                    r.row_count,
                    if r.row_count == 1 { "" } else { "s" },
                    if r.truncated {
                        ", truncated - use -n"
                    } else {
                        ""
                    }
                );
                with_notes(out(&r, h)?, note)
            }
        },
        Dashboard {
            cmd,
            charts,
            out: o,
            title,
        } => {
            if let Some(cmd) = cmd {
                match cmd {
                    DashboardCmd::List => {
                        let d = ops::dashboards::list(&ctx)?;
                        out(&d, serde_yaml::to_string(&d)?)?
                    }
                    DashboardCmd::Show { name } => {
                        let d = ops::dashboards::get(&ctx, name)?;
                        out(&d, d.to_yaml()?)?
                    }
                    DashboardCmd::Render {
                        name,
                        page,
                        filters,
                        cross,
                        theme,
                        params,
                    } => {
                        let r = ops::dashboards::render(
                            &ctx,
                            name,
                            &ops::dashboards::RenderRequest {
                                dashboard: None,
                                page: page.clone(),
                                filters: filters
                                    .as_ref()
                                    .map(|s| serde_json::from_str(s))
                                    .transpose()?
                                    .unwrap_or_default(),
                                cross: cross
                                    .as_ref()
                                    .map(|s| serde_json::from_str(s))
                                    .transpose()?
                                    .unwrap_or_default(),
                                theme: theme.clone(),
                                params: params
                                    .as_ref()
                                    .map(|s| serde_json::from_str(s))
                                    .transpose()?
                                    .unwrap_or_default(),
                            },
                        )?;
                        out(&r, serde_json::to_string_pretty(&r)?)?
                    }
                    DashboardCmd::Export { name, out: o } => {
                        let html = ops::dashboards::export(&ctx, name)?;
                        kalq_core::atomic_write(o, html.as_bytes())?;
                        out(&json!({"out":o}), format!("wrote {}", o.display()))?
                    }
                }
            } else {
                let r = ops::dashboard(
                    &ctx,
                    &DashboardArgs {
                        charts: charts.clone(),
                        out: o.clone().ok_or_else(|| {
                            OpError::usage("--out is required for legacy dashboard rendering")
                        })?,
                        title: title.clone(),
                    },
                )?;
                let mut h = format!("wrote {} ({} charts)", r.out, r.charts.len());
                for f in &r.failed {
                    // The page shows the same message in the chart's card.
                    h.push_str(&format!("\nchart '{}' not drawn: {}", f.chart, f.message));
                }
                out(&r, h)?
            }
        }
        Export { table, sql, out: o } => {
            let r = ops::export(
                &ctx,
                &ExportArgs {
                    table: table.clone(),
                    sql: sql.clone(),
                    out: o.clone(),
                },
            )?;
            ctx.warnings.extend(r.warnings.clone());
            let h = format!("wrote {} rows to {}", r.rows, r.out);
            out(&r, h)?
        }
        Bundle {
            out: o,
            copy_outside,
        } => {
            let r = if *copy_outside {
                ops::bundle_copying_outside(&mut ctx, o, true)?
            } else {
                ops::bundle(&ctx, o)?
            };
            let mut h = format!("wrote {} ({} files, {} charts)", r.out, r.files, r.charts);
            for c in &r.copied {
                h.push_str(&format!(
                    "\ncopied {} -> {} (table '{}')",
                    c.from, c.to, c.table
                ));
            }
            out(&r, h)?
        }
    };
    Ok((o, std::mem::take(&mut ctx.warnings)))
}

fn interactive_analysis_request(
    cmd: &AnalyzeCmd,
) -> Result<Option<ops::analysis::AnalysisRequest>> {
    use ops::analysis::{AnalysisRequest, GridInput};
    Ok(Some(match cmd {
        AnalyzeCmd::Forecast {
            table,
            date,
            value,
            horizon,
            group,
            season,
        } => AnalysisRequest::Forecast {
            table: table.clone(),
            date: date.clone(),
            value: value.clone(),
            horizon: *horizon,
            group: group.clone(),
            season: *season,
        },
        AnalyzeCmd::Trend {
            table,
            x,
            y,
            kind,
            group,
        } => AnalysisRequest::Trend {
            table: table.clone(),
            x: x.clone(),
            y: y.clone(),
            kind: kind.clone(),
            group: group.clone(),
        },
        AnalyzeCmd::ColumnProfileDeep { table, column } => AnalysisRequest::ColumnProfileDeep {
            table: table.clone(),
            column: column.clone(),
        },
        AnalyzeCmd::Decompose {
            table,
            measure,
            agg,
            dims,
            filters,
        } => {
            let filters = match filters {
                Some(raw) => serde_json::from_str(raw)
                    .map_err(|e| OpError::usage(format!("invalid --filters JSON: {e}")))?,
                None => Default::default(),
            };
            AnalysisRequest::Decompose {
                table: table.clone(),
                measure: measure.clone(),
                agg: agg.clone(),
                dims: dims.clone(),
                filters,
            }
        }
        AnalyzeCmd::Anomalies {
            table,
            date,
            value,
            method,
            group,
            season,
        } => AnalysisRequest::Anomalies {
            table: table.clone(),
            date: date.clone(),
            value: value.clone(),
            method: method.clone(),
            group: group.clone(),
            season: *season,
        },
        AnalyzeCmd::GoalSeek {
            formula,
            variable,
            target,
            lower,
            upper,
        } => AnalysisRequest::GoalSeek {
            formula: formula.clone(),
            variable: variable.clone(),
            target: *target,
            lower: *lower,
            upper: *upper,
        },
        AnalyzeCmd::DataTable1d { formula, inputs } => {
            let inputs: Vec<GridInput> = serde_json::from_str(inputs)
                .map_err(|e| OpError::usage(format!("invalid --inputs JSON: {e}")))?;
            AnalysisRequest::DataTable1d {
                formula: formula.clone(),
                inputs,
            }
        }
        AnalyzeCmd::DataTable2d { formula, inputs } => {
            let inputs: Vec<GridInput> = serde_json::from_str(inputs)
                .map_err(|e| OpError::usage(format!("invalid --inputs JSON: {e}")))?;
            AnalysisRequest::DataTable2d {
                formula: formula.clone(),
                inputs,
            }
        }
        AnalyzeCmd::Tornado {
            formula,
            baseline,
            percent,
        } => {
            let baseline = serde_json::from_str(baseline)
                .map_err(|e| OpError::usage(format!("invalid --baseline JSON: {e}")))?;
            AnalysisRequest::Tornado {
                formula: formula.clone(),
                baseline,
                percent: *percent,
            }
        }
        AnalyzeCmd::KeyDrivers {
            table,
            target,
            candidates,
        } => AnalysisRequest::KeyDrivers {
            table: table.clone(),
            target: target.clone(),
            candidates: candidates.clone(),
        },
        _ => return Ok(None),
    }))
}

fn analyze_spec(cmd: &AnalyzeCmd) -> Result<AnalyzeSpec> {
    Ok(match cmd {
        AnalyzeCmd::Forecast { .. }
        | AnalyzeCmd::Trend { .. }
        | AnalyzeCmd::ColumnProfileDeep { .. }
        | AnalyzeCmd::Decompose { .. }
        | AnalyzeCmd::Anomalies { .. }
        | AnalyzeCmd::GoalSeek { .. }
        | AnalyzeCmd::DataTable1d { .. }
        | AnalyzeCmd::DataTable2d { .. }
        | AnalyzeCmd::Tornado { .. }
        | AnalyzeCmd::KeyDrivers { .. } => {
            unreachable!("handled by interactive_analysis_request")
        }
        AnalyzeCmd::Pca { table, cols, k, .. } => AnalyzeSpec::Pca {
            table: table.clone(),
            cols: cols.clone(),
            k: *k,
        },
        AnalyzeCmd::Svd { table, cols } => AnalyzeSpec::Svd {
            table: table.clone(),
            cols: cols.clone(),
        },
        AnalyzeCmd::FitDist {
            table,
            column,
            distribution,
        } => AnalyzeSpec::FitDist {
            table: table.clone(),
            column: column.clone(),
            distribution: distribution.clone(),
        },
        AnalyzeCmd::Omori {
            table,
            column,
            from,
            to,
        } => AnalyzeSpec::Omori {
            table: table.clone(),
            column: column.clone(),
            from: *from,
            to: *to,
        },
        AnalyzeCmd::Bvalue {
            table,
            column,
            mc,
            bin_width,
        } => AnalyzeSpec::Bvalue {
            table: table.clone(),
            column: column.clone(),
            mc: *mc,
            bin_width: *bin_width,
        },
        AnalyzeCmd::Bootstrap {
            table,
            column,
            column2,
            statistic,
            method,
            n,
            confidence,
            seed,
        } => AnalyzeSpec::Bootstrap {
            table: table.clone(),
            column: column.clone(),
            column2: column2.clone(),
            statistic: statistic.clone(),
            method: method.clone(),
            n: *n,
            confidence: *confidence,
            seed: *seed,
        },
        AnalyzeCmd::Permutation {
            table,
            x,
            y,
            statistic,
            group,
            n,
            seed,
        } => AnalyzeSpec::Permutation {
            table: table.clone(),
            x: x.clone(),
            y: y.clone(),
            statistic: statistic.clone(),
            group: group.clone(),
            n: *n,
            seed: *seed,
        },
        AnalyzeCmd::EmpiricalProduct {
            table,
            x,
            y,
            n,
            draws,
            seed,
        } => AnalyzeSpec::EmpiricalProduct {
            table: table.clone(),
            x: x.clone(),
            y: y.clone(),
            n: *n,
            draws: *draws,
            seed: *seed,
        },
        AnalyzeCmd::Integrate {
            expr,
            from,
            to,
            tolerance,
        } => AnalyzeSpec::Integrate {
            expr: expr.clone(),
            from: *from,
            to: *to,
            tolerance: *tolerance,
        },
        AnalyzeCmd::Stats { cmd } => match cmd {
            StatsCmd::Describe { table, column } => AnalyzeSpec::Describe {
                table: table.clone(),
                column: column.clone(),
            },
            StatsCmd::Corr {
                table,
                x,
                y,
                method,
            } => AnalyzeSpec::Corr {
                table: table.clone(),
                x: x.clone(),
                y: y.clone(),
                method: match method.to_ascii_lowercase().as_str() {
                    "pearson" => CorrMethod::Pearson,
                    "spearman" => CorrMethod::Spearman,
                    o => return Err(OpError::usage(format!("unknown method '{o}'"))),
                },
            },
            StatsCmd::Regress {
                table,
                y,
                x,
                no_intercept,
                se,
                huber,
            } => {
                if x.is_empty() {
                    return Err(OpError::usage("regress needs at least one --x column"));
                }
                AnalyzeSpec::Regress {
                    table: table.clone(),
                    y: y.clone(),
                    x: x.clone(),
                    no_intercept: *no_intercept,
                    se: se.clone(),
                    huber: *huber,
                }
            }
            StatsCmd::Ttest {
                table,
                column,
                mu,
                column2,
                paired,
            } => AnalyzeSpec::Ttest {
                table: table.clone(),
                column: column.clone(),
                mu: *mu,
                column2: column2.clone(),
                paired: *paired,
            },
            StatsCmd::Anova {
                table,
                value,
                group,
            } => AnalyzeSpec::Anova {
                table: table.clone(),
                value: value.clone(),
                group: group.clone(),
            },
        },
        AnalyzeCmd::Montecarlo {
            spec,
            dist,
            model,
            n,
            seed,
            level,
        } => {
            let mut m: McSpec = match spec {
                Some(p) => {
                    let text = std::fs::read_to_string(p).map_err(|e| {
                        OpError::new("io", format!("cannot read {}: {e}", p.display()))
                    })?;
                    serde_yaml::from_str(&text)?
                }
                None => McSpec {
                    distributions: vec![],
                    model: None,
                    n: 100_000,
                    seed: 42,
                    levels: vec![0.95, 0.99],
                },
            };
            for d in dist {
                m.distributions.push(parse_dist_flag(d)?);
            }
            if model.is_some() {
                m.model = model.clone();
            }
            if let Some(n) = n {
                m.n = *n;
            }
            if let Some(s) = seed {
                m.seed = *s;
            }
            if !level.is_empty() {
                m.levels = level.clone();
            }
            AnalyzeSpec::Montecarlo(m)
        }
        AnalyzeCmd::Actuarial { cmd } => match cmd {
            ActCmd::Leecarter {
                table,
                age,
                year,
                deaths,
                exposure,
                horizon,
                refit,
            } => AnalyzeSpec::Leecarter {
                table: table.clone(),
                age: age.clone(),
                year: year.clone(),
                deaths: deaths.clone(),
                exposure: exposure.clone(),
                horizon: *horizon,
                refit: *refit,
            },

            ActCmd::Lifetable {
                table,
                age,
                qx,
                deaths,
                exposure,
                radix,
            } => AnalyzeSpec::Lifetable {
                table: table.clone(),
                age: age.clone(),
                qx: qx.clone(),
                deaths: deaths.clone(),
                exposure: exposure.clone(),
                radix: *radix,
            },
            ActCmd::Chainladder { table, columns } => AnalyzeSpec::Chainladder {
                table: table.clone(),
                columns: columns.clone(),
            },
            ActCmd::Mack { table, columns } => AnalyzeSpec::Mack {
                table: table.clone(),
                columns: columns.clone(),
            },
            ActCmd::Bf {
                table,
                columns,
                prior,
            } => AnalyzeSpec::Bf {
                table: table.clone(),
                columns: columns.clone(),
                prior: prior.clone(),
            },
            ActCmd::Capecod {
                table,
                columns,
                premium,
            } => AnalyzeSpec::Capecod {
                table: table.clone(),
                columns: columns.clone(),
                premium: premium.clone(),
            },
        },
        AnalyzeCmd::Fit {
            table,
            x,
            y,
            model,
            degree,
        } => AnalyzeSpec::Fit {
            table: table.clone(),
            x: x.clone(),
            y: y.clone(),
            model: match model.to_ascii_lowercase().as_str() {
                "linear" => FitModel::Linear,
                "poly" | "polynomial" => FitModel::Poly,
                "exp" | "exponential" => FitModel::Exp,
                "power" => FitModel::Power,
                "logistic" => FitModel::Logistic,
                o => return Err(OpError::usage(format!("unknown model '{o}'"))),
            },
            degree: *degree,
        },
    })
}

fn run_mcp(cli: &Cli, args: &[String]) -> Result<(Output, Vec<String>)> {
    let exe = std::env::current_exe().ok();
    let sibling = exe
        .as_ref()
        .and_then(|e| e.parent())
        .map(|d| {
            d.join(if cfg!(windows) {
                "kalq-mcp.exe"
            } else {
                "kalq-mcp"
            })
        })
        .filter(|p| p.exists());
    let mut cmd = std::process::Command::new(sibling.unwrap_or_else(|| PathBuf::from("kalq-mcp")));
    if let Some(p) = &cli.project {
        cmd.arg("--project").arg(p);
    }
    cmd.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let e = cmd.exec();
        Err(OpError::new("io", format!("cannot exec kalq-mcp: {e}")))
    }
    #[cfg(not(unix))]
    {
        let st = cmd
            .status()
            .map_err(|e| OpError::new("io", format!("cannot run kalq-mcp: {e}")))?;
        std::process::exit(st.code().unwrap_or(1));
    }
}

fn print_json(v: &Value) {
    println!(
        "{}",
        serde_json::to_string(v).unwrap_or_else(|_| "{}".into())
    );
}

/// Run the CLI; returns the process exit code (0 ok, 1 error, 2 usage).
pub fn run<I, T>(args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let want_json = args.iter().any(|a| a == "--json");
    let cli = match Cli::try_parse_from(&args) {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                print!("{e}");
                return 0;
            }
            if want_json {
                let msg = e.to_string();
                let first = msg
                    .lines()
                    .next()
                    .unwrap_or("usage error")
                    .trim_start_matches("error: ");
                print_json(&crate::envelope_err(&OpError::usage(first)));
            } else {
                let _ = e.print();
            }
            return 2;
        }
    };
    match dispatch(&cli) {
        Ok((o, warnings)) => {
            if cli.json {
                let mut env = crate::envelope_ok(&o.data);
                if !warnings.is_empty() {
                    env["warnings"] = json!(warnings);
                }
                print_json(&env);
            } else {
                print!("{}", o.human);
                if !o.human.ends_with('\n') && !o.human.is_empty() {
                    println!();
                }
                if !cli.quiet {
                    for w in &warnings {
                        eprintln!("warning: {w}");
                    }
                    if !o.notes.is_empty() {
                        println!("{}", o.notes.trim_end());
                    }
                }
            }
            0
        }
        Err(e) => {
            if cli.json {
                print_json(&crate::envelope_err(&e));
            } else {
                eprintln!("error: {}", e.message);
            }
            1
        }
    }
}

/// Used by docs/tests: the clap command tree.
pub fn command() -> clap::Command {
    Cli::command()
}
