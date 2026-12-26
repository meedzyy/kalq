//! All operations. Pure functions over a [`Ctx`] taking typed args and returning
//! serde-serialisable results: the CLI, the MCP server and the future GUI share this code path.

pub mod analysis;
pub mod analyze;
pub mod chart;
pub mod chart_fields;
pub mod chart_visuals;
pub mod cleanse;
pub mod dashboards;
pub mod eval;
pub mod formulas;
#[cfg(feature = "db-connect")]
mod import;
pub mod measures;
pub mod model;
pub mod plugins;
pub mod run;
pub mod tables;

use crate::error::{OpError, Result};
use kalq_core::{Format, Project, Source as CoreSource, TableDef, PROJECT_FILE};
use kalq_engine::remote::RemoteTable;
use kalq_engine::{is_url, quote_ident, Engine, EngineConfig, LocalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub use analyze::*;
pub use chart::*;
pub use chart_fields::*;
pub use chart_visuals::*;
pub use eval::*;
pub use formulas::*;
pub use plugins::*;
pub use run::*;
pub use tables::*;

/// An opened project with a live DuckDB catalog restricted to project files.
pub struct Ctx {
    pub(crate) plugin_bindings: std::collections::HashMap<String, crate::udf::UdfState>,
    pub project: Project,
    pub engine: Engine,
    pub read_only: bool,
    /// Non-fatal problems found while opening (tables that failed to register, ...).
    pub warnings: Vec<String>,
    /// Loaded plugins (None when the project has none).
    pub plugins: Option<std::sync::Arc<kalq_plugins::PluginRegistry>>,
    /// Plugin functions registered as DuckDB scalar functions (callable from formulas).
    pub udfs: Vec<kalq_formula::UdfSig>,
    /// Engine settings, kept so the catalog can be rebuilt with a new file access list.
    pub(crate) cfg: EngineConfig,
    /// Tables that did not register when this catalog was opened, by namespace and name.
    pub(crate) registration_failures: Vec<kalq_engine::RegistrationFailure>,
}

/// Walk up from `start` to find the directory holding `project.yaml`.
pub fn find_project(start: &Path) -> Result<PathBuf> {
    let start = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir()?.join(start)
    };
    let mut cur: &Path = &start;
    loop {
        if cur.join(PROJECT_FILE).is_file() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => {
                return Err(OpError::new(
                    "not_found",
                    format!(
                        "no {PROJECT_FILE} found in {} or any parent (run `kalq init`)",
                        start.display()
                    ),
                ))
            }
        }
    }
}

impl Ctx {
    pub fn open(dir: &Path, cfg: &EngineConfig, read_only: bool) -> Result<Ctx> {
        let dir = find_project(dir)?;
        let project = Project::load(&dir)?;
        let (engine, registration_failures) = Engine::open_locked(&project, cfg)?;
        let warnings = registration_failures
            .iter()
            .map(|f| {
                format!(
                    "table '{}' failed to register: {}",
                    f.qualified_name(),
                    f.error
                )
            })
            .collect();
        let mut ctx = Ctx {
            plugin_bindings: Default::default(),
            project,
            engine,
            read_only,
            warnings,
            plugins: None,
            udfs: vec![],
            cfg: cfg.clone(),
            registration_failures,
        };
        model::migrate(&mut ctx)?;
        cleanse::migrate(&mut ctx)?;
        ctx.warnings.extend(ctx.engine.take_warnings());
        ctx.load_plugins();
        ctx.refresh_calc();
        tables::restore_tables(&mut ctx);
        chart::register_views(&mut ctx);
        Ok(ctx)
    }

    /// Rebuild the project catalog (after a table file outside `data/` joined the project).
    /// On failure the session (and its warnings) is left as it was. On success the earlier
    /// warnings come first, followed only by fresh warnings not already among them (each
    /// open repeats the open-time warnings, such as a table that is still broken).
    pub(crate) fn reopen(&mut self) -> Result<()> {
        let fresh = Ctx::open(&self.project.dir, &self.cfg, self.read_only)?;
        let earlier = std::mem::replace(self, fresh).warnings;
        let fresh = std::mem::replace(&mut self.warnings, earlier);
        for w in fresh {
            if !self.warnings.contains(&w) {
                self.warnings.push(w);
            }
        }
        Ok(())
    }

    pub fn ensure_writable(&self, what: &str) -> Result<()> {
        if self.read_only {
            Err(OpError::read_only(what))
        } else {
            Ok(())
        }
    }

    /// SQL reference for a table name (resolves its file namespace).
    pub fn table_ref(&self, name: &str) -> String {
        let ns = self
            .engine
            .tables()
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .and_then(|t| t.schema);
        match ns {
            Some(s) => format!("{}.{}", quote_ident(&s), quote_ident(name)),
            None => quote_ident(name),
        }
    }

    /// Exactly one of table / sql.
    pub fn source_sql(&self, table: Option<&str>, sql: Option<&str>) -> Result<String> {
        match (table, sql) {
            (Some(t), None) => {
                let t = &self.display_table(t);
                if self.engine.table_columns(None, t).is_none()
                    && !self
                        .engine
                        .tables()
                        .iter()
                        .any(|r| r.name.eq_ignore_ascii_case(t))
                {
                    return Err(OpError::new("not_found", format!("table '{t}'")));
                }
                Ok(format!("SELECT * FROM {}", self.table_ref(t)))
            }
            (None, Some(s)) => Ok(s.trim().trim_end_matches(';').trim().to_string()),
            (Some(_), Some(_)) => Err(OpError::usage("give either a table or --sql, not both")),
            (None, None) => Err(OpError::usage("a table name or --sql is required")),
        }
    }
}

// ---------------------------------------------------------------- init

#[derive(Debug, Serialize)]
pub struct InitOut {
    pub dir: String,
    pub name: String,
}

pub fn init(dir: &Path, name: Option<&str>) -> Result<InitOut> {
    let mut p = Project::init(dir)?;
    if let Some(n) = name {
        if n.trim().is_empty() {
            return Err(OpError::invalid("project name must not be empty"));
        }
        p.name = n.to_string();
        p.save()?;
    }
    let abs = kalq_core::paths::canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
    Ok(InitOut {
        dir: abs.display().to_string(),
        name: p.name,
    })
}

// ---------------------------------------------------------------- import

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ImportArgs {
    /// Local path or http(s)/s3 URL.
    pub path: String,
    pub name: Option<String>,
    pub format: Option<String>,
    pub namespace: Option<String>,
    #[serde(default)]
    pub link: bool,
    /// Order of text dates in CSV/TSV/Excel files: `dmy`, `mdy`, `ymd` or `auto` (the
    /// default: day-first unless a column is clearly month-first). Saved with the table.
    #[serde(default)]
    pub date_order: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportOut {
    /// Non-fatal auto-typing fallbacks, also recorded in Ctx::warnings.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub table: String,
    pub format: Format,
    pub source: String,
    pub columns: Vec<kalq_engine::Column>,
    pub row_count: u64,
    /// The table's text-date order setting (`auto` unless set on import).
    pub date_order: kalq_engine::DateOrder,
    /// Text columns read as dates, with the order used for each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dates: Vec<kalq_engine::DateColumn>,
}

fn default_table_name(path: &str) -> String {
    let stem = path
        .split(['?', '#'])
        .next()
        .unwrap_or(path)
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path);
    let stem = stem.rsplit_once('.').map(|(s, _)| s).unwrap_or(stem);
    let mut n: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if n.is_empty() {
        n = "table".into();
    }
    if n.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        n.insert_str(0, "t_");
    }
    n
}

pub fn parse_format(s: &str) -> Result<Format> {
    serde_yaml::from_str::<Format>(&s.to_ascii_lowercase())
        .map_err(|_| OpError::usage(format!("unknown format '{s}'")))
}

/// Reject files that are plainly not delimited tables (binary/control characters, or a text
/// file whose first line has no delimiter at all) before they become a one-column "dataset".
fn check_tabular(path: &Path, format: Option<Format>) -> Result<()> {
    use std::io::Read;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let textual = matches!(
        ext.as_str(),
        "csv" | "tsv" | "txt" | "tab" | "dat" | "text" | ""
    );
    let fmt_ok = matches!(format, None | Some(Format::Csv) | Some(Format::Tsv));
    if !textual || !fmt_ok {
        return Ok(());
    }
    let mut buf = vec![0u8; 8192];
    let n = std::fs::File::open(path)?.read(&mut buf)?;
    buf.truncate(n);
    let bad = buf
        .iter()
        .any(|&b| b == 0 || (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c)));
    if bad {
        return Err(OpError::invalid(format!(
            "{} does not look like a data table: it contains binary or control characters. \
             Import a CSV, TSV, Parquet, XLSX or JSON file.",
            path.display()
        )));
    }
    let text = String::from_utf8_lossy(&buf);
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let has_delim = first.contains([',', ';', '\t', '|']);
    if ext != "csv" && ext != "tsv" && !has_delim {
        return Err(OpError::invalid(format!(
            "{} does not look like a data table: the first line has no column delimiter \
             (comma, semicolon, tab or pipe). Plain text is not imported as data.",
            path.display()
        )));
    }
    Ok(())
}

/// Refuse a CSV or TSV file in another encoding before it is copied, whatever its name ends in.
fn check_utf8(path: &Path, format: Option<Format>) -> Result<()> {
    if !path.is_file() {
        return Ok(()); // the import itself says so
    }
    let format = format.or_else(|| kalq_io::sniff_format(path).ok());
    if matches!(format, Some(Format::Csv | Format::Tsv)) && !is_utf8(path)? {
        return Err(OpError::invalid(format!(
            "{} is not saved as UTF-8, so its accents and signs such as \u{20ac} or \u{a3} would be lost. \
             Open it in your spreadsheet program, save it as \"CSV UTF-8\" and import that file.",
            path.display()
        )));
    }
    Ok(())
}

/// Reads the file once in pieces; a character may lie across two of them.
fn is_utf8(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut kept = 0;
    let mut first = true;
    loop {
        let n = file.read(&mut buf[kept..])?;
        if n == 0 {
            return Ok(kept == 0);
        }
        let end = kept + n;
        // Compressed (gzip, zstd): the reader unpacks it and judges the text itself.
        if std::mem::take(&mut first)
            && (buf[..end].starts_with(&[0x1f, 0x8b])
                || buf[..end].starts_with(&[0x28, 0xb5, 0x2f, 0xfd]))
        {
            return Ok(true);
        }
        kept = match std::str::from_utf8(&buf[..end]) {
            Ok(_) => 0,
            Err(e) if e.error_len().is_some() => return Ok(false),
            Err(e) => {
                buf.copy_within(e.valid_up_to()..end, 0);
                end - e.valid_up_to()
            }
        };
    }
}

pub fn import(ctx: &mut Ctx, a: &ImportArgs) -> Result<ImportOut> {
    import_with_table(ctx, a, None)
}

/// Import all database tables, or a selected source table. Existing callers import all tables.
pub fn import_with_table(ctx: &mut Ctx, a: &ImportArgs, table: Option<&str>) -> Result<ImportOut> {
    let database_format = a.format.as_deref().is_some_and(|f| {
        matches!(
            f.trim().to_ascii_lowercase().as_str(),
            "sqlite" | "sqlite3" | "duckdb" | "postgres" | "postgresql" | "mysql"
        )
    });
    let database_path = kalq_core::database_path(&a.path);
    let database_scheme = kalq_core::database_uri(&a.path);
    if table.is_some()
        || database_format
        || (database_path && a.format.is_none())
        || database_scheme
    {
        kalq_core::refuse_database_connections()?;
    }
    ctx.ensure_writable("import")?;
    let previous = ctx.project.clone();
    let date_order = a
        .date_order
        .as_deref()
        .map(kalq_engine::DateOrder::parse)
        .transpose()
        .map_err(|e| OpError::usage(e.to_string()))?;
    // The date order only applies where Kalq converts text dates itself: local CSV, TSV and
    // Excel files. Anywhere else it is refused rather than saved and echoed with no effect.
    const DATE_ORDER_SCOPE: &str = "--date-order applies only to local CSV, TSV and Excel files";
    if date_order.is_some() && is_url(&a.path) {
        return Err(OpError::usage(format!(
            "{DATE_ORDER_SCOPE}, not to URLs (dates in remote files are typed as they are read)"
        )));
    }
    if !is_url(&a.path) {
        let format = a.format.as_deref().map(parse_format).transpose()?;
        let format = match format {
            Some(format) => format,
            None => kalq_io::sniff_format(Path::new(&a.path))?,
        };
        if date_order.is_some() && !matches!(format, Format::Csv | Format::Tsv | Format::Xlsx) {
            return Err(OpError::usage(format!(
                "{DATE_ORDER_SCOPE}, not to {} files",
                format!("{format:?}").to_lowercase()
            )));
        }
        if format == Format::Sqlite {
            #[cfg(feature = "db-connect")]
            return import::database(ctx, a, table);
            #[cfg(not(feature = "db-connect"))]
            return Err(kalq_core::Error::DatabaseUnavailable.into());
        }
    }
    if table.is_some() {
        return Err(OpError::usage(
            "--table requires a local SQLite or DuckDB database",
        ));
    }
    if !is_url(&a.path) {
        let format = a.format.as_deref().map(parse_format).transpose()?;
        check_tabular(Path::new(&a.path), format)?;
        check_utf8(Path::new(&a.path), format)?;
    }
    let name = a
        .name
        .clone()
        .unwrap_or_else(|| default_table_name(&a.path));
    let fmt_override = a.format.as_deref().map(parse_format).transpose()?;
    let def = if is_url(&a.path) {
        let format = match fmt_override {
            Some(f) => f,
            None => {
                let clean = a.path.split(['?', '#']).next().unwrap_or(&a.path);
                clean
                    .rsplit_once('.')
                    .and_then(|(_, e)| Format::from_extension(e))
                    .unwrap_or(Format::Csv)
            }
        };
        let def = TableDef {
            name: name.clone(),
            source: CoreSource {
                url: Some(a.path.clone()),
                ..Default::default()
            },
            format,
            options: date_order
                .map(|o| {
                    [(
                        kalq_engine::DATE_ORDER_OPTION.to_string(),
                        Value::from(o.as_str()),
                    )]
                    .into()
                })
                .unwrap_or_default(),
            schema: a.namespace.clone(),
        };
        ctx.project.add_table(def.clone())?;
        ctx.project.save()?;
        def
    } else {
        let mode = if a.link {
            kalq_io::ImportMode::Link
        } else {
            kalq_io::ImportMode::Copy
        };
        let mut def = if database_path && fmt_override.is_some() {
            kalq_io::import_file_with_format(
                &mut ctx.project,
                Path::new(&a.path),
                &name,
                mode,
                fmt_override,
            )?
        } else {
            kalq_io::import_file_with(&mut ctx.project, Path::new(&a.path), &name, mode)?
        };
        if fmt_override.is_some() || a.namespace.is_some() || date_order.is_some() {
            // The table just added (a table of this name may exist in another namespace).
            if let Some(t) = ctx
                .project
                .tables
                .iter_mut()
                .rev()
                .find(|t| t.name.eq_ignore_ascii_case(&name) && t.schema.is_none())
            {
                if let Some(f) = fmt_override {
                    t.format = f;
                }
                if a.namespace.is_some() {
                    t.schema = a.namespace.clone();
                }
                // Saved with the table, so refreshes and snapshot rebuilds read dates the same way.
                if let Some(o) = date_order {
                    t.options.insert(
                        kalq_engine::DATE_ORDER_OPTION.into(),
                        Value::from(o.as_str()),
                    );
                }
                def = t.clone();
            }
            ctx.project.save()?;
        }
        def
    };
    let namespace = def.schema.clone();
    // ASCII case folding for both parts, as in `RegistrationFailure::is_for`.
    let is_new = move |t: &TableDef| {
        t.name.eq_ignore_ascii_case(&name)
            && match (&t.schema, &namespace) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            }
    };
    let rollback = |ctx: &mut Ctx| {
        ctx.project.tables.retain(|t| !is_new(t));
        let _ = ctx.project.save();
    };
    let mut def = def;
    // Inspect the chosen source on an engine that can read only that file, or through the
    // typed remote operations (the network engine never leaves kalq-engine).
    let staged = def.source.path.as_ref().map(|p| ctx.project.resolve(p));
    let extensions = inspection_extensions(def.format);
    let inspected = match &staged {
        Some(p) => Engine::open_inspection_with(&[p.as_path()], &extensions, &ctx.cfg)
            .and_then(|e| e.inspect_import(&ctx.project, &def)),
        None => RemoteTable::parse(&def)
            .and_then(|remote| kalq_engine::remote::inspect_import(&ctx.project, &remote)),
    };
    let inspected = match inspected {
        Ok(i) => i,
        Err(e) => {
            rollback(ctx);
            return Err(e.into());
        }
    };
    if inspected.types_checked {
        // Saved with the table, so a later open does not check the whole file again.
        def.options = inspected.def.options.clone();
        if let Some(t) = ctx.project.tables.iter_mut().find(|t| is_new(t)) {
            t.options = def.options.clone();
        }
        let _ = ctx.project.save();
    }
    let mut warnings = inspected.warnings;
    let registration = match register_imported(ctx, &ctx.project, &def, &mut warnings) {
        Ok(r) => r,
        Err(e) => {
            rollback(ctx);
            return Err(e);
        }
    };
    let info = inspected.info;
    let dates = inspected.dates;
    warnings.extend(ctx.engine.take_warnings());
    if registration == Registration::AfterReopen {
        reopen_and_verify(ctx, previous, std::slice::from_ref(&def))?;
    }
    ctx.warnings.extend(warnings.clone());
    ctx.refresh_calc();
    tables::restore_tables(ctx);
    Ok(ImportOut {
        warnings,
        date_order: date_order.unwrap_or_default(),
        dates,
        table: def.name,
        format: def.format,
        source: def.source.path.or(def.source.url).unwrap_or_default(),
        columns: info.columns,
        row_count: info.row_count,
    })
}

/// Extensions an import inspection engine loads for a source of `format`.
pub(crate) fn inspection_extensions(format: Format) -> Vec<LocalExtension> {
    if format == Format::Xlsx {
        vec![LocalExtension::Excel]
    } else {
        vec![]
    }
}

/// Where an imported table became available to project SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Registration {
    /// Registered on the live catalog.
    Live,
    /// Inside the project but outside `data/`: available once the catalog is rebuilt.
    AfterReopen,
    /// Outside the project: kept in the manifest, unavailable to project SQL.
    External,
}

fn register_imported(
    ctx: &Ctx,
    project: &Project,
    table: &TableDef,
    warnings: &mut Vec<String>,
) -> Result<Registration> {
    let source = table.source.path.as_ref().map(|p| project.resolve(p));
    match source {
        Some(p) if contain_path(&project.dir, &p).is_ok() => {
            if ctx.engine.allows_path(&p) {
                ctx.engine.register_table(project, table)?;
                Ok(Registration::Live)
            } else {
                Ok(Registration::AfterReopen)
            }
        }
        _ => {
            warnings.push(format!(
                "table '{}' has an external source and is unavailable to project SQL",
                table.name
            ));
            Ok(Registration::External)
        }
    }
}

/// Rebuild the catalog so it may read newly linked project files, and require each new table
/// to register there. On failure the previous project is restored and the error returned, as
/// for a failed registration inside `data/`.
fn reopen_and_verify(ctx: &mut Ctx, previous: Project, defs: &[TableDef]) -> Result<()> {
    reopen_and_verify_with(ctx, previous, defs, Ctx::reopen)
}

/// [`reopen_and_verify`] with the catalog rebuild passed in (tests inject failures).
fn reopen_and_verify_with(
    ctx: &mut Ctx,
    previous: Project,
    defs: &[TableDef],
    mut reopen: impl FnMut(&mut Ctx) -> Result<()>,
) -> Result<()> {
    let seen = ctx.warnings.len();
    // `rebuilt`: the catalog now reflects the new manifest and must be rebuilt on rollback.
    let (error, rebuilt) = match reopen(ctx) {
        // The session still holds its previous catalog.
        Err(e) => (e, false),
        Ok(()) => {
            let failures: Vec<String> = ctx
                .registration_failures
                .iter()
                .filter(|f| defs.iter().any(|d| f.is_for(d.schema.as_deref(), &d.name)))
                .map(|f| format!("table '{}': {}", f.qualified_name(), f.error))
                .collect();
            if failures.is_empty() {
                return Ok(());
            }
            (OpError::new("engine", failures.join("; ")), true)
        }
    };
    // Unwind. Each step that fails is reported with the import error, never instead of it.
    let mut incomplete = vec![];
    let saved = previous.save();
    ctx.project = previous;
    if let Err(e) = &saved {
        incomplete.push(format!(
            "project.yaml could not be restored ({e}) and still lists the failed import"
        ));
    }
    if rebuilt {
        if saved.is_err() {
            // A rebuild would load the unrestored manifest again.
            incomplete.push(
                "the catalog was not rebuilt and still holds the failed import until the project is reopened"
                    .into(),
            );
        } else if let Err(e) = reopen(ctx) {
            incomplete.push(format!(
                "the catalog could not be rebuilt ({e}) and still holds the failed import until the project is reopened"
            ));
        }
    }
    // Warnings as they were before the import: each rebuild repeats the open-time warnings.
    ctx.warnings.truncate(seen);
    if incomplete.is_empty() {
        return Err(error);
    }
    let rollback = format!("import rollback incomplete: {}", incomplete.join("; "));
    ctx.warnings.push(rollback.clone());
    Err(OpError::new(
        &error.code,
        format!("{}; {rollback}", error.message),
    ))
}

// ---------------------------------------------------------------- tables / describe / head

#[derive(Debug, Serialize)]
pub struct TableSummary {
    pub name: String,
    pub namespace: Option<String>,
    pub format: Format,
    pub source: String,
    pub columns: usize,
    /// True for the `<table>__calc` views produced by saved row formulas.
    pub calculated: bool,
}

pub fn tables(ctx: &Ctx) -> Result<Vec<TableSummary>> {
    let mut out = vec![];
    for t in &ctx.project.tables {
        let shown = ctx.display_table(&t.name);
        let cols = ctx
            .engine
            .table_columns(
                if shown == t.name {
                    t.schema.as_deref()
                } else {
                    None
                },
                &shown,
            )
            .map(|c| c.len())
            .unwrap_or(0);
        out.push(TableSummary {
            name: t.name.clone(),
            namespace: t.schema.clone(),
            format: t.format,
            source: t
                .source
                .path
                .clone()
                .or_else(|| t.source.url.clone())
                .or_else(|| t.source.db.clone())
                .unwrap_or_default(),
            columns: cols,
            calculated: false,
        });
    }
    for v in ctx.calc_views() {
        let cols = ctx
            .engine
            .table_columns(None, &v)
            .map(|c| c.len())
            .unwrap_or(0);
        out.push(TableSummary {
            name: v,
            namespace: None,
            format: Format::Csv,
            source: "(calculated columns from project.yaml formulas)".into(),
            columns: cols,
            calculated: true,
        });
    }
    out.extend(tables::derived_summaries(ctx)?);
    Ok(out)
}

#[derive(Debug, Serialize)]
pub struct DescribeOut {
    #[serde(flatten)]
    pub info: kalq_engine::TableInfo,
    pub source: Option<String>,
    pub format: Option<Format>,
}

pub fn describe(ctx: &Ctx, table: &str) -> Result<DescribeOut> {
    let shown = ctx.display_table(table);
    let info = ctx.engine.describe(&shown)?;
    let def = ctx.project.table(eval::base_table_name(table));
    Ok(DescribeOut {
        info,
        source: def.and_then(|d| d.source.path.clone().or_else(|| d.source.url.clone())),
        format: def.map(|d| d.format),
    })
}

// ---------------------------------------------------------------- display formats

#[derive(Debug, Serialize)]
pub struct FormatsOut {
    /// Explicit formats saved in `project.yaml`.
    pub formats: std::collections::BTreeMap<String, kalq_core::ColumnFormat>,
    /// Suggestions for numeric columns named like amount / price / revenue / cost.
    pub suggested: std::collections::BTreeMap<String, kalq_core::ColumnFormat>,
}

fn is_numeric_duck(t: &str) -> bool {
    let u = t.to_ascii_uppercase();
    !u.starts_with("INTERVAL")
        && (u.contains("INT")
            || u.starts_with("DECIMAL")
            || u.starts_with("DOUBLE")
            || u.starts_with("FLOAT")
            || u.starts_with("REAL")
            || u.starts_with("NUMERIC"))
}

fn money_like(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["amount", "price", "revenue", "cost"]
        .iter()
        .any(|k| n.contains(k))
}

fn project_table_name(ctx: &Ctx, table: &str) -> Result<String> {
    let base = ctx.display_table(table);
    let base = base.strip_suffix("__calc").unwrap_or(&base).to_string();
    ctx.project
        .table(&base)
        .map(|t| t.name.clone())
        .ok_or_else(|| OpError::new("not_found", format!("table '{table}'")))
}

/// Saved display formats of a table plus name-based suggestions (display only).
pub fn formats(ctx: &Ctx, table: &str) -> Result<FormatsOut> {
    let name = project_table_name(ctx, table)?;
    let cols = ctx
        .engine
        .table_columns(None, &ctx.display_table(&name))
        .or_else(|| {
            let ns = ctx.project.table(&name).and_then(|t| t.schema.clone());
            ctx.engine.table_columns(ns.as_deref(), &name)
        })
        .unwrap_or_default();
    let mut suggested = std::collections::BTreeMap::new();
    for (c, ty) in &cols {
        if is_numeric_duck(ty) && money_like(c) {
            suggested.insert(
                c.clone(),
                kalq_core::ColumnFormat {
                    kind: kalq_core::FormatKind::Currency,
                    decimals: Some(2),
                    thousands: true,
                    currency: Some("USD".into()),
                },
            );
        }
    }
    Ok(FormatsOut {
        formats: ctx.project.formats.get(&name).cloned().unwrap_or_default(),
        suggested,
    })
}

/// Set (or clear with `None`) the display format of one column; persisted in `project.yaml`.
pub fn set_format(
    ctx: &mut Ctx,
    table: &str,
    column: &str,
    format: Option<kalq_core::ColumnFormat>,
) -> Result<FormatsOut> {
    ctx.ensure_writable("changing display formats")?;
    let name = project_table_name(ctx, table)?;
    let cols = ctx
        .engine
        .table_columns(None, &ctx.display_table(&name))
        .or_else(|| {
            let ns = ctx.project.table(&name).and_then(|t| t.schema.clone());
            ctx.engine.table_columns(ns.as_deref(), &name)
        })
        .unwrap_or_default();
    let real = cols
        .iter()
        .find(|c| c.0.eq_ignore_ascii_case(column))
        .map(|c| c.0.clone())
        .ok_or_else(|| OpError::new("not_found", format!("column '{column}' in '{name}'")))?;
    if let Some(f) = &format {
        if f.decimals.is_some_and(|d| d > 10) {
            return Err(OpError::invalid("decimals must be between 0 and 10"));
        }
        if let Some(c) = &f.currency {
            if c.len() != 3 || !c.chars().all(|ch| ch.is_ascii_alphabetic()) {
                return Err(OpError::invalid(
                    "currency must be a 3-letter code such as USD",
                ));
            }
        }
    }
    match format {
        Some(f) => {
            ctx.project
                .formats
                .entry(name.clone())
                .or_default()
                .insert(real, f);
        }
        None => {
            if let Some(m) = ctx.project.formats.get_mut(&name) {
                m.remove(&real);
                if m.is_empty() {
                    ctx.project.formats.remove(&name);
                }
            }
        }
    }
    ctx.project.save()?;
    formats(ctx, &name)
}

#[derive(Debug, Serialize)]
pub struct QueryOut {
    pub warnings: Vec<String>,
    pub columns: Vec<kalq_engine::Column>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
}

fn run_limited(ctx: &Ctx, sql: &str, limit: usize) -> Result<QueryOut> {
    let sql = sql.trim().trim_end_matches(';').trim();
    let r = match ctx.engine.query_limit(sql, limit.saturating_add(1)) {
        Ok(r) => r,
        // statements that cannot be wrapped in a subselect (SHOW, PRAGMA, ...)
        Err(_) => ctx.engine.query(sql)?,
    };
    Ok(limited(r, limit, ctx.calc_error_warnings(sql)))
}

/// At most `limit` rows of `r` (which was asked for `limit + 1` to detect truncation).
fn limited(mut r: kalq_engine::QueryResult, limit: usize, warnings: Vec<String>) -> QueryOut {
    eval::render_errors(&mut r);
    let truncated = r.rows.len() > limit;
    let mut rows = r.rows;
    rows.truncate(limit);
    QueryOut {
        warnings,
        columns: r.columns,
        row_count: rows.len(),
        rows,
        truncated,
    }
}

pub fn head(ctx: &Ctx, table: &str, n: usize) -> Result<QueryOut> {
    let sql = ctx.source_sql(Some(table), None)?;
    run_limited(ctx, &sql, n)
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RowFilter {
    pub column: String,
    /// One of: contains, eq, neq, gt, gte, lt, lte, starts_with, is_null, not_null
    #[serde(default = "default_filter_op")]
    pub op: String,
    #[serde(default)]
    pub value: Option<String>,
}

fn default_filter_op() -> String {
    "contains".into()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RowsArgs {
    pub table: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub sort_col: Option<String>,
    #[serde(default)]
    pub sort_dir: Option<String>,
    #[serde(default)]
    pub filters: Vec<RowFilter>,
}

#[derive(Debug, Serialize)]
pub struct RowsOut {
    pub warnings: Vec<String>,
    pub columns: Vec<kalq_engine::Column>,
    pub rows: Vec<Vec<Value>>,
    pub total_rows: u64,
    pub filtered_rows: u64,
    pub offset: u64,
    pub limit: usize,
}

/// `col op number` as SQL. A whole number of 16 to 32 digits is compared digit for digit: as a
/// DOUBLE, 9007199254740993 also equals 9007199254740992. Cells that do not fit fall back.
fn compare(col: &str, op: &str, val: &str, n: f64) -> String {
    let approx = format!("TRY_CAST({col} AS DOUBLE) {op} {n}");
    let v = val.trim();
    let digits = v.strip_prefix(['-', '+']).unwrap_or(v);
    if (16..=32).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
        return format!(
            "COALESCE(TRY_CAST({col} AS DECIMAL(38,6)) {op} CAST({} AS DECIMAL(38,6)), {approx})",
            kalq_engine::quote_lit(v)
        );
    }
    approx
}

fn build_filter_clause(f: &RowFilter, col_exists: &dyn Fn(&str) -> bool) -> Result<String> {
    if !col_exists(&f.column) {
        return Err(OpError::invalid(format!(
            "unknown filter column '{}'",
            f.column
        )));
    }
    let col = quote_ident(&f.column);
    let op = f.op.to_ascii_lowercase();
    let val = f.value.as_deref().unwrap_or("");
    let clause = match op.as_str() {
        "is_null" => format!("{col} IS NULL"),
        "not_null" => format!("{col} IS NOT NULL"),
        "contains" => {
            let pat = format!("%{}%", val.replace('%', "\\%").replace('_', "\\_"));
            format!(
                "CAST({col} AS VARCHAR) ILIKE {} ESCAPE '\\'",
                kalq_engine::quote_lit(&pat)
            )
        }
        "starts_with" => {
            let pat = format!("{}%", val.replace('%', "\\%").replace('_', "\\_"));
            format!(
                "CAST({col} AS VARCHAR) ILIKE {} ESCAPE '\\'",
                kalq_engine::quote_lit(&pat)
            )
        }
        "eq" | "=" => {
            if let Ok(n) = val.parse::<f64>() {
                if n.is_finite() {
                    format!(
                        "({} OR CAST({col} AS VARCHAR) = {})",
                        compare(&col, "=", val, n),
                        kalq_engine::quote_lit(val)
                    )
                } else {
                    format!("CAST({col} AS VARCHAR) = {}", kalq_engine::quote_lit(val))
                }
            } else {
                format!("CAST({col} AS VARCHAR) = {}", kalq_engine::quote_lit(val))
            }
        }
        "neq" | "!=" => {
            if let Ok(n) = val.parse::<f64>() {
                if n.is_finite() {
                    format!(
                        "({} AND CAST({col} AS VARCHAR) != {})",
                        compare(&col, "!=", val, n),
                        kalq_engine::quote_lit(val)
                    )
                } else {
                    format!("CAST({col} AS VARCHAR) != {}", kalq_engine::quote_lit(val))
                }
            } else {
                format!("CAST({col} AS VARCHAR) != {}", kalq_engine::quote_lit(val))
            }
        }
        "gt" | ">" | "gte" | ">=" | "lt" | "<" | "lte" | "<=" => {
            let sql_op = match op.as_str() {
                "gt" | ">" => ">",
                "gte" | ">=" => ">=",
                "lt" | "<" => "<",
                _ => "<=",
            };
            if let Ok(n) = val.parse::<f64>() {
                if n.is_finite() {
                    compare(&col, sql_op, val, n)
                } else {
                    format!(
                        "CAST({col} AS VARCHAR) {sql_op} {}",
                        kalq_engine::quote_lit(val)
                    )
                }
            } else {
                format!(
                    "CAST({col} AS VARCHAR) {sql_op} {}",
                    kalq_engine::quote_lit(val)
                )
            }
        }
        other => {
            return Err(OpError::usage(format!("unknown filter operator '{other}'")));
        }
    };
    Ok(clause)
}

/// Server-side paged, sorted, and filtered table rows (pushes WHERE/ORDER BY/LIMIT/OFFSET to DuckDB).
pub fn rows(ctx: &Ctx, a: &RowsArgs) -> Result<RowsOut> {
    let mut a = a.clone();
    a.table = ctx.display_table(&a.table);
    let a = &a;
    let cols = ctx
        .engine
        .table_columns(None, &a.table)
        .or_else(|| {
            let ns = ctx
                .engine
                .tables()
                .into_iter()
                .find(|t| t.name.eq_ignore_ascii_case(&a.table))
                .and_then(|t| t.schema);
            ctx.engine.table_columns(ns.as_deref(), &a.table)
        })
        .ok_or_else(|| OpError::new("not_found", format!("table '{}'", a.table)))?;

    let col_exists = |name: &str| cols.iter().any(|c| c.0.eq_ignore_ascii_case(name));
    let resolve_col = |name: &str| {
        cols.iter()
            .find(|c| c.0.eq_ignore_ascii_case(name))
            .map(|c| c.0.clone())
    };

    let tbl = ctx.table_ref(&a.table);
    let limit = a.limit.unwrap_or(100).clamp(1, 5000);

    let mut where_parts = Vec::with_capacity(a.filters.len());
    for f in &a.filters {
        let mut f_resolved = f.clone();
        if let Some(real) = resolve_col(&f.column) {
            f_resolved.column = real;
        }
        where_parts.push(build_filter_clause(&f_resolved, &col_exists)?);
    }
    let where_sql = if where_parts.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", where_parts.join(" AND "))
    };

    let order_sql = match &a.sort_col {
        Some(sc) if !sc.is_empty() => {
            let real = resolve_col(sc)
                .ok_or_else(|| OpError::invalid(format!("unknown sort column '{sc}'")))?;
            let dir = match a
                .sort_dir
                .as_deref()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("desc") => "DESC",
                _ => "ASC",
            };
            format!(" ORDER BY {} {dir} NULLS LAST", quote_ident(&real))
        }
        _ => String::new(),
    };

    let total_r = ctx
        .engine
        .query(&format!("SELECT COUNT(*) AS n FROM {tbl}"))?;
    let total_rows = total_r
        .rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let filtered_rows = if where_sql.is_empty() {
        total_rows
    } else {
        let fr = ctx
            .engine
            .query(&format!("SELECT COUNT(*) AS n FROM {tbl}{where_sql}"))?;
        fr.rows
            .first()
            .and_then(|r| r.first())
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
    };

    let data_sql = format!(
        "SELECT * FROM {tbl}{where_sql}{order_sql} LIMIT {limit} OFFSET {}",
        a.offset
    );
    let mut r = ctx.engine.query(&data_sql)?;
    eval::render_errors(&mut r);
    Ok(RowsOut {
        warnings: ctx.calc_error_warnings(&data_sql),
        columns: r.columns,
        rows: r.rows,
        total_rows,
        filtered_rows,
        offset: a.offset,
        limit,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct QueryArgs {
    pub sql: String,
    pub limit: Option<usize>,
    pub out: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct QueryResultOut {
    #[serde(flatten)]
    pub result: Option<QueryOut>,
    pub exported: Option<ExportOut>,
}

pub const DEFAULT_LIMIT: usize = 1000;

pub fn query(ctx: &Ctx, a: &QueryArgs) -> Result<QueryResultOut> {
    if let Some(out) = &a.out {
        let e = export(
            ctx,
            &ExportArgs {
                table: None,
                sql: Some(a.sql.clone()),
                out: out.clone(),
            },
        )?;
        return Ok(QueryResultOut {
            result: None,
            exported: Some(e),
        });
    }
    if ctx.read_only {
        return query_checked(ctx, a);
    }
    let r = run_limited(ctx, &a.sql, a.limit.unwrap_or(DEFAULT_LIMIT))
        .map_err(|e| plugin_error(ctx, &a.sql, e))?;
    Ok(QueryResultOut {
        result: Some(r),
        exported: None,
    })
}

/// [`query`] for SQL from someone who may only read (a read-only project, an MCP client):
/// validated by [`validate_read_only_sql`], then run only through the engine's checked
/// execution ([`kalq_engine::Engine::query_checked`]), which refuses anything DuckDB does not
/// parse as exactly one read statement, whatever the validation said.
pub fn query_checked(ctx: &Ctx, a: &QueryArgs) -> Result<QueryResultOut> {
    // A checked query only returns rows; it never writes a file (export has its own entry).
    if a.out.is_some() {
        return Err(OpError::read_only("writing query results to a file (out)"));
    }
    validate_read_only_sql(&ctx.engine, &a.sql)?;
    let sql = a.sql.trim().trim_end_matches(';').trim();
    let limit = a.limit.unwrap_or(DEFAULT_LIMIT);
    let r = match ctx.engine.query_limit_checked(sql, limit.saturating_add(1)) {
        Ok(r) => r,
        // Statements that cannot be wrapped in a subselect (SHOW TABLES, ...): still checked.
        Err(_) => ctx
            .engine
            .query_checked(sql)
            .map_err(|e| plugin_error(ctx, &a.sql, e.into()))?,
    };
    Ok(QueryResultOut {
        result: Some(limited(r, limit, ctx.calc_error_warnings(sql))),
        exported: None,
    })
}

/// Ask DuckDB to parse the whole SQL and require exactly one statement that is a read: its root
/// query node and every query node below it in [`READ_QUERY_NODES`], and no write in a
/// statement-leading position. DuckDB's parse of the entire input is the decision; nothing is
/// sliced out of it, so what was checked is exactly what runs.
fn parse_single_select(engine: &Engine, sql: &str) -> Result<Value> {
    let r = engine.query(&format!(
        "SELECT json_serialize_sql({})",
        kalq_engine::quote_lit(sql)
    ))?;
    let text = r
        .rows
        .first()
        .and_then(|r| r.first())
        .and_then(Value::as_str)
        .unwrap_or("");
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let statements = v.get("statements").and_then(Value::as_array);
    let parsed = v.get("error").and_then(Value::as_bool) == Some(false);
    // Only whitespace and comments, as DuckDB reads them.
    if parsed && statements.is_some_and(|s| s.is_empty()) {
        return Err(OpError::invalid("empty SQL"));
    }
    let one = statements.is_some_and(|s| s.len() == 1);
    if parsed && one {
        // The statement itself must be a read (a SELECT, set operation or CTE node).
        let root = v["statements"][0]["node"]["type"].as_str().unwrap_or("");
        if !READ_QUERY_NODES.contains(&root) {
            return Err(OpError::read_only(&format!(
                "SQL other than one SELECT statement ({})",
                if root.is_empty() { "no query" } else { root }
            )));
        }
        // DuckDB (2.x) parses a data-changing CTE (`WITH d AS (DELETE ... RETURNING *) SELECT
        // ...`) as one SELECT and would run the change: refuse any query node that is not a
        // read, and (as a second, parser-independent check) any write in a leading position.
        if let Some(node) = write_query_node(&v) {
            return Err(OpError::read_only(&format!(
                "SQL that changes data ({node} inside the query)"
            )));
        }
        if has_write_intent(sql) {
            return Err(OpError::read_only("SQL that changes data inside the query"));
        }
        return Ok(v);
    }
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    // Write intent is classified first: anything with more than one statement or a write
    // keyword keeps its `read_only` refusal, whatever else DuckDB or the PIVOT check says.
    if !has_write_intent(sql) {
        // Not SQL at all: say so, with DuckDB's own position-bearing message.
        if text("error_type") == "parser" {
            return Err(OpError::new(
                "invalid_sql",
                format!("SQL syntax error: {}", text("error_message")),
            ));
        }
        // DuckDB plans a PIVOT without an `IN` list as several statements (it first reads the
        // distinct values), so it is not one SELECT. Still refused, but say what to change.
        if text("error_type") == "not implemented" && is_dynamic_pivot(sql) {
            return Err(OpError::new("invalid_sql", DYNAMIC_PIVOT_MESSAGE));
        }
    }
    let why = match text("error_message") {
        "" => "unparseable",
        m => m,
    };
    Err(OpError::read_only(&format!(
        "SQL other than one SELECT statement ({why})"
    )))
}

/// Query node types of a parsed read: any other `*_NODE` (`DELETE_QUERY_NODE`,
/// `INSERT_QUERY_NODE`, `UPDATE_QUERY_NODE`, `MERGE_INTO_QUERY_NODE`, a wrapped `STATEMENT_NODE`,
/// or a node type a later DuckDB adds) or `*_STATEMENT` type anywhere in the tree is refused, and
/// the statement's root must be one of these.
const READ_QUERY_NODES: &[&str] = &[
    "SELECT_NODE",
    "SET_OPERATION_NODE",
    "RECURSIVE_CTE_NODE",
    "CTE_NODE",
];

/// The first query node type in DuckDB's serialized tree `v` that is not a read (see
/// [`READ_QUERY_NODES`]), anywhere: in CTE bodies, subqueries and set operations alike.
fn write_query_node(v: &Value) -> Option<String> {
    match v {
        Value::Array(a) => a.iter().find_map(write_query_node),
        Value::Object(map) => {
            if let Some(t) = map.get("type").and_then(Value::as_str) {
                if (t.ends_with("_NODE") || t.ends_with("_STATEMENT"))
                    && !READ_QUERY_NODES.contains(&t)
                {
                    return Some(t.to_owned());
                }
            }
            map.values().find_map(write_query_node)
        }
        _ => None,
    }
}

const DYNAMIC_PIVOT_MESSAGE: &str = "PIVOT needs an explicit IN (...) list in saved charts, views \
     and dashboards: name the values that become columns, for example \
     `PIVOT Sales ON Region IN ('East', 'West') USING sum(Amount) GROUP BY Product`. \
     (A PIVOT without IN still runs in the notebook and in `kalq query`.)";

/// Keywords that, leading a statement, make it more than a read: it changes data, the schema,
/// the session or the catalog, or runs other statements. Only the statement-leading position
/// counts (see [`statement_verbs`]); the same spelling as an unquoted table, column or alias
/// name elsewhere (`SELECT comment, transaction FROM t`) is not write intent.
/// (`replace` is left out: it is also a common string function, and `CREATE OR REPLACE` /
/// `INSERT OR REPLACE` already lead with a write word.)
const WRITE_INTENT_WORDS: &[&str] = &[
    "abort",
    "alter",
    "analyze",
    "attach",
    "begin",
    "call",
    "checkpoint",
    "comment",
    "commit",
    "copy",
    "create",
    "deallocate",
    "delete",
    "detach",
    "drop",
    "end",
    "execute",
    "export",
    "force",
    "grant",
    "import",
    "insert",
    "install",
    "load",
    "merge",
    "pragma",
    "prepare",
    "reset",
    "revoke",
    "rollback",
    "set",
    "start",
    "transaction",
    "truncate",
    "update",
    "upsert",
    "use",
    "vacuum",
];

/// The data-changing verbs that can follow a `WITH` list or open a CTE body. When a `WITH` list
/// cannot be followed (unbalanced parentheses, no `AS`), any of these anywhere is taken as
/// write intent, so a malformed write never loses its `read_only` refusal.
const CTE_WRITE_VERBS: &[&str] = &["delete", "insert", "merge", "update", "upsert"];

/// Whether `sql` is one read-only query statement (SELECT, WITH, FROM, PIVOT or `(` first, and no
/// write intent) that uses the PIVOT keyword outside literals, quoted names and comments. Only
/// used to word a refusal: write intent is classified first, so anything that writes keeps its
/// `read_only` refusal.
fn is_dynamic_pivot(sql: &str) -> bool {
    if has_write_intent(sql) {
        return false;
    }
    let Some(words) = sql_words(sql) else {
        return false;
    };
    matches!(
        words.first().map(String::as_str),
        Some("select" | "with" | "from" | "pivot" | "pivot_wider" | "(")
    ) && words.iter().any(|w| w == "pivot" || w == "pivot_wider")
}

/// More than one statement, or a write-intent keyword in a statement-leading position: the
/// statement's first keyword, the statement after a `WITH` list, the first keyword of each CTE
/// body (nested `WITH`s included), each behind any opening `(` and `EXPLAIN [ANALYZE]`. Decided
/// from statement structure, so it holds whether or not DuckDB can parse the SQL.
fn has_write_intent(sql: &str) -> bool {
    let Some(t) = sql_tokens(sql) else {
        return true;
    };
    let mut verbs = vec![];
    let mut i = 0;
    match statement_verbs(&t, &mut i, &mut verbs) {
        Some(()) => verbs.iter().any(|v| WRITE_INTENT_WORDS.contains(v)),
        None => {
            verbs.iter().any(|v| WRITE_INTENT_WORDS.contains(v))
                || t.iter().any(|w| CTE_WRITE_VERBS.contains(&w.as_str()))
        }
    }
}

/// Collect into `verbs` the leading keyword of the statement starting at `t[*i]` and of every
/// CTE body in its `WITH` list. `None` if a `WITH` list does not have the shape
/// `WITH [RECURSIVE] name [(cols)] [USING KEY (cols)] AS [[NOT] MATERIALIZED] (body), ...`.
fn statement_verbs<'a>(t: &'a [String], i: &mut usize, verbs: &mut Vec<&'a str>) -> Option<()> {
    let at = |k: usize| t.get(k).map(String::as_str);
    loop {
        match at(*i) {
            None => return Some(()),
            Some("(") => *i += 1,
            Some("explain") => {
                *i += 1;
                if at(*i) == Some("analyze") {
                    *i += 1;
                }
            }
            Some("with") => {
                *i += 1;
                if at(*i) == Some("recursive") {
                    *i += 1;
                }
                loop {
                    match at(*i) {
                        Some("(" | ")" | ",") | None => return None,
                        Some(_) => *i += 1,
                    }
                    if at(*i) == Some("(") {
                        *i = after_group(t, *i)?;
                    }
                    if at(*i) == Some("using") && at(*i + 1) == Some("key") {
                        *i += 2;
                        if at(*i) != Some("(") {
                            return None;
                        }
                        *i = after_group(t, *i)?;
                    }
                    if at(*i) != Some("as") {
                        return None;
                    }
                    *i += 1;
                    if at(*i) == Some("not") {
                        *i += 1;
                    }
                    if at(*i) == Some("materialized") {
                        *i += 1;
                    }
                    if at(*i) != Some("(") {
                        return None;
                    }
                    let end = after_group(t, *i)?;
                    // The body, without its closing `)`.
                    let mut j = *i + 1;
                    statement_verbs(&t[..end - 1], &mut j, verbs)?;
                    *i = end;
                    if at(*i) == Some(",") {
                        *i += 1;
                    } else {
                        break;
                    }
                }
            }
            Some(w) => {
                verbs.push(w);
                return Some(());
            }
        }
    }
}

/// The index just after the `)` that closes the `(` at `t[open]`; `None` if it is not closed.
fn after_group(t: &[String], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, w) in t.iter().enumerate().skip(open) {
        match w.as_str() {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// [`sql_tokens`] without `)`, `,` and the `"` that stands for a quoted name.
fn sql_words(sql: &str) -> Option<Vec<String>> {
    sql_tokens(sql).map(|t| {
        t.into_iter()
            .filter(|w| !matches!(w.as_str(), ")" | "," | "\""))
            .collect()
    })
}

/// Lower-case words, `(`, `)` and `,` of `sql` with string literals (`'...'`, `E'...'` with
/// backslash escapes, `$tag$...$tag$`) and comments (`--`, nested `/* */`) removed and each
/// quoted identifier replaced by `"`;
/// `$` inside a word stays part of it. `None` if there is more than one statement (anything but
/// whitespace or comments after a `;`).
fn sql_tokens(sql: &str) -> Option<Vec<String>> {
    let c: Vec<char> = sql.chars().collect();
    let n = c.len();
    let mut words: Vec<String> = vec![];
    let mut cur = String::new();
    let mut ended = false;
    let mut i = 0;
    let word_char = |ch: char| ch.is_alphanumeric() || ch == '_';
    while i < n {
        let ch = c[i];
        // `$` continues a word (foo$pivot) and starts a parameter or a dollar-quoted string.
        if word_char(ch) || (ch == '$' && !cur.is_empty()) {
            if ended {
                return None;
            }
            cur.push(ch);
            i += 1;
            continue;
        }
        // E'...' (and e'...'): a string with backslash escapes.
        let escape_string = ch == '\'' && cur.eq_ignore_ascii_case("e");
        if !cur.is_empty() && !escape_string {
            words.push(std::mem::take(&mut cur).to_ascii_lowercase());
        }
        cur.clear();
        match ch {
            '\'' | '"' if ended => return None,
            '\'' | '"' => {
                // Doubled quotes stay inside; an unterminated one runs to the end.
                i += 1;
                while i < n {
                    if escape_string && c[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if c[i] == ch {
                        if i + 1 < n && c[i + 1] == ch {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                i += 1;
                // A quoted name still holds its place (a CTE name, say): `"` stands for it.
                if ch == '"' {
                    words.push("\"".into());
                }
            }
            '$' => {
                // `$tag$ ... $tag$` (tag may be empty); otherwise a `$1` / `$name` parameter.
                let mut j = i + 1;
                while j < n && word_char(c[j]) {
                    j += 1;
                }
                if j < n && c[j] == '$' && !c[i + 1..j].first().is_some_and(|d| d.is_ascii_digit())
                {
                    if ended {
                        return None;
                    }
                    let delim: Vec<char> = c[i..=j].to_vec();
                    let mut k = j + 1;
                    while k < n && !c[k..].starts_with(&delim) {
                        k += 1;
                    }
                    i = (k + delim.len()).min(n);
                } else {
                    if ended {
                        return None;
                    }
                    cur.push('$');
                    i += 1;
                }
            }
            '-' if c.get(i + 1) == Some(&'-') => {
                // DuckDB ends a line comment at `\n` or `\r`.
                while i < n && c[i] != '\n' && c[i] != '\r' {
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                // DuckDB block comments nest.
                let mut depth = 0usize;
                while i < n {
                    if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            ';' => {
                ended = true;
                i += 1;
            }
            '(' | ')' | ',' => {
                if ended {
                    return None;
                }
                words.push(ch.into());
                i += 1;
            }
            w if w.is_whitespace() => i += 1,
            _ if ended => return None,
            _ => i += 1,
        }
    }
    if !cur.is_empty() {
        words.push(cur.to_ascii_lowercase());
    }
    Some(words)
}

/// Whether the database has this table or view. An empty `catalog` or `schema` is unspecified; a
/// lone `schema` may also name a database, meaning its `main` schema.
fn in_catalog(engine: &Engine, catalog: &str, schema: &str, table: &str) -> Result<bool> {
    let lit = |v: &str| format!("lower({})", kalq_engine::quote_lit(v));
    let (c, sc, t) = (lit(catalog), lit(schema), lit(table));
    let qualified = if !catalog.is_empty() {
        format!("lower(table_catalog) = {c} AND lower(table_schema) = {sc}")
    } else if !schema.is_empty() {
        format!(
            "(lower(table_schema) = {sc} OR \
             (lower(table_catalog) = {sc} AND table_schema = 'main'))"
        )
    } else {
        // Unqualified, so only what DuckDB would find without a schema; else it reads a file.
        "lower(table_schema) = lower(current_schema())".into()
    };
    let r = engine.query(&format!(
        "SELECT 1 FROM information_schema.tables WHERE lower(table_name) = {t} \
         AND {qualified} LIMIT 1"
    ))?;
    Ok(!r.rows.is_empty())
}

/// `in_catalog` for a written name: `table` or `schema.table`, optionally double-quoted.
fn in_catalog_name(engine: &Engine, name: &str) -> Result<bool> {
    match name_parts(name).as_deref() {
        Some([t]) => in_catalog(engine, "", "", t),
        Some([s, t]) => in_catalog(engine, "", s, t),
        _ => Ok(false),
    }
}

/// The identifiers in a dotted SQL name, unquoted as DuckDB reads them; `None` if malformed.
fn name_parts(name: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut chars = name.trim().chars().peekable();
    loop {
        let mut part = String::new();
        if chars.next_if_eq(&'"').is_some() {
            loop {
                let c = chars.next()?;
                if c == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                part.push(c);
            }
        } else {
            while let Some(c) = chars.next_if(|&c| c != '.') {
                if c == '"' || c.is_whitespace() {
                    return None;
                }
                part.push(c);
            }
        }
        if part.is_empty() {
            return None;
        }
        parts.push(part);
        match chars.next() {
            None => return Some(parts),
            Some('.') => {}
            Some(_) => return None,
        }
    }
}

/// Built-in functions refused by name even though DuckDB lists them as plain scalar functions or
/// macros: they write (sequences, the seed, the log), or reveal settings, variables, the
/// environment, the running query text, configured secrets, or view/constraint definitions
/// (which hold absolute host paths). Everything else must pass [`check_functions`].
const PRIVATE_OR_WRITING: [&str; 14] = [
    "nextval",
    "currval",
    "setseed",
    "current_setting",
    "getvariable",
    "current_query",
    "write_log",
    "which_secret",
    "getenv",
    "pg_get_viewdef",
    "pg_get_constraintdef",
    "pg_get_expr",
    "get_block_size",
    "duckdb_secrets",
];

/// The schema a function call names (`s.f(...)`), else its catalog, lower-case; empty when
/// unqualified.
fn qualifier(m: &serde_json::Map<String, Value>) -> String {
    let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
    if s("schema").is_empty() {
        s("catalog")
    } else {
        s("schema")
    }
    .to_lowercase()
}

/// Whether a call to `name` qualified by `schema` is DuckDB's own pure built-in of that name
/// ([`PURE_TABLE_FUNCTIONS`]): unqualified or in `main`, and with no project or user function or
/// macro of the same name anywhere in the catalog that could be bound instead.
fn is_builtin_pure(engine: &Engine, schema: &str, name: &str) -> Result<bool> {
    if !matches!(schema, "" | "main") || !PURE_TABLE_FUNCTIONS.contains(&name) {
        return Ok(false);
    }
    let r = engine.query(&format!(
        "SELECT count(*) FROM duckdb_functions() WHERE lower(function_name) = {} \
         AND (NOT internal OR function_type IN ('macro', 'table_macro'))",
        kalq_engine::quote_lit(name)
    ))?;
    Ok(r.rows
        .first()
        .and_then(|r| r.first())
        .and_then(Value::as_i64)
        == Some(0))
}

/// DuckDB function kinds a read may call (with [`PRIVATE_OR_WRITING`] refused by name). Macros
/// are expanded and checked; table functions, table macros and pragmas are never allowed here.
const CALLABLE_FUNCTION_TYPES: [&str; 3] = ["scalar", "aggregate", "window"];

/// How deep macro definitions are expanded before the check gives up (and refuses).
const MAX_MACRO_DEPTH: usize = 8;

/// The functions called in `tree` (not the table functions in FROM, which [`check_tree`]
/// allowlists), as lower-case `(schema, name)`.
fn called_functions(v: &Value, out: &mut std::collections::BTreeSet<(String, String)>) {
    match v {
        Value::Array(a) => a.iter().for_each(|n| called_functions(n, out)),
        Value::Object(m) => {
            let s = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("");
            let table_function = s("type") == "TABLE_FUNCTION";
            if !s("function_name").is_empty() {
                out.insert((qualifier(m), s("function_name").to_lowercase()));
            }
            for (k, n) in m {
                if table_function && k == "function" {
                    // Its arguments are expressions like any other; the name is not a call here.
                    if let Some(c) = n.get("children") {
                        called_functions(c, out);
                    }
                } else {
                    called_functions(n, out);
                }
            }
        }
        _ => {}
    }
}

/// Allowlist the functions `tree` calls against DuckDB's own catalog (`duckdb_functions()`):
/// each must be a scalar, aggregate or window function, or a macro whose definition passes the
/// same check (expanded, with its table references, at most [`MAX_MACRO_DEPTH`] deep); names in
/// [`PRIVATE_OR_WRITING`] and names DuckDB does not know are refused.
fn check_functions(
    engine: &Engine,
    tree: &Value,
    seen: &mut std::collections::BTreeSet<(String, String)>,
    depth: usize,
) -> Result<()> {
    let mut calls = std::collections::BTreeSet::new();
    called_functions(tree, &mut calls);
    calls.retain(|c| !seen.contains(c));
    // `unnest(...)` in a select list is bound specially by DuckDB (and is pure, like the other
    // allowlisted table functions); its catalog entry is only the table function. Exempt only
    // DuckDB's own built-in: a qualified call into another schema or a same-named project macro
    // goes through the checks below.
    let mut exempt = vec![];
    for c in &calls {
        if is_builtin_pure(engine, &c.0, &c.1)? {
            exempt.push(c.clone());
        }
    }
    calls.retain(|c| !exempt.contains(c));
    if calls.is_empty() {
        return Ok(());
    }
    if depth > MAX_MACRO_DEPTH {
        return Err(OpError::read_only("functions nested too deeply in macros"));
    }
    if let Some((_, f)) = calls
        .iter()
        .find(|(_, f)| PRIVATE_OR_WRITING.contains(&f.as_str()))
    {
        return Err(OpError::read_only(&format!("function '{f}'")));
    }
    let names = calls
        .iter()
        .map(|(_, f)| kalq_engine::quote_lit(f))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let rows = engine
        .query(&format!(
            "SELECT DISTINCT lower(function_name), lower(schema_name), function_type, \
             coalesce(macro_definition, '') FROM duckdb_functions() \
             WHERE lower(function_name) IN ({names})"
        ))?
        .rows;
    let col = |r: &Vec<Value>, i: usize| r.get(i).and_then(Value::as_str).unwrap_or("").to_owned();
    for call in &calls {
        let (schema, name) = call;
        seen.insert(call.clone());
        // In an expression DuckDB resolves a name to a scalar, aggregate or window function or
        // a scalar macro; a table function or pragma of the same name (`version`) is not called.
        let defs: Vec<&Vec<Value>> = rows
            .iter()
            .filter(|r| &col(r, 0) == name && (schema.is_empty() || &col(r, 1) == schema))
            .filter(|r| {
                let t = col(r, 2);
                CALLABLE_FUNCTION_TYPES.contains(&t.as_str()) || t == "macro"
            })
            .collect();
        if defs.is_empty() {
            return Err(OpError::read_only(&format!("unknown function '{name}'")));
        }
        for r in defs {
            match col(r, 2).as_str() {
                t if CALLABLE_FUNCTION_TYPES.contains(&t) => {}
                "macro" => {
                    // DuckDB's parser does not expand macros, so check the definition itself.
                    let body = parse_single_select(engine, &format!("SELECT {}", col(r, 3)))
                        .map_err(|_| {
                            OpError::read_only(&format!(
                                "macro '{name}' (definition not checkable)"
                            ))
                        })?;
                    check_tree(engine, &body)?;
                    check_functions(engine, &body, seen, depth + 1)?;
                }
                t => {
                    return Err(OpError::read_only(&format!(
                        "function '{name}' ({t}) in an expression"
                    )))
                }
            }
        }
    }
    Ok(())
}

/// The file reads Kalq itself writes into saved definitions: pasted CSV and materialised parquet.
const OWN_READS: [(&str, &str, &str); 2] = [
    ("SELECT * FROM read_csv_auto('", "', header=true)", ".csv"),
    ("SELECT * FROM read_parquet('", "')", ".parquet"),
];

/// Whether `sql` is exactly one of `OWN_READS`, on a file inside the project.
fn is_own_read(project_dir: &Path, sql: &str) -> bool {
    OWN_READS.iter().any(|(head, tail, ext)| {
        sql.strip_prefix(head)
            .and_then(|s| s.strip_suffix(tail))
            .is_some_and(|lit| {
                // Every quote inside the literal must be doubled, or it is not one literal.
                // The `data` prefix also rules out `~` and URLs, which DuckDB would expand.
                let path = lit.replace("''", "'");
                !lit.replace("''", "").contains(['\'', '*', '?', '['])
                    && lit.ends_with(ext)
                    && Path::new(&path).starts_with(project_dir.join("data"))
                    // Checked on the text: Windows `\\?\` paths do not report `..` as ParentDir.
                    && !path.split(['/', '\\']).any(|c| c == "..")
                    // Contained in data/ itself, so a symlink cannot lead elsewhere in the project.
                    && contain_path(&project_dir.join("data"), Path::new(&path)).is_ok()
                    // ... and data/ itself may be a link someone else put there.
                    && contain_path(project_dir, Path::new(&path)).is_ok()
            })
    })
}

/// Guard for SQL stored in a project's own definitions, which may come from someone else.
pub(crate) fn validate_saved_sql(ctx: &Ctx, sql: &str) -> Result<()> {
    if is_own_read(&ctx.project.dir, sql) {
        parse_single_select(&ctx.engine, sql).map(|_| ())
    } else {
        validate_read_only_sql(&ctx.engine, sql)
    }
}

/// Table reference kinds a read may use (see [`check_sources`]).
const TABLE_REF_TYPES: &[&str] = &[
    "BASE_TABLE",
    "SUBQUERY",
    "JOIN",
    "TABLE_FUNCTION",
    "EXPRESSION_LIST",
    "EMPTY",
    "PIVOT",
    "SHOW_REF",
];

/// Table functions that only compute from their arguments.
const PURE_TABLE_FUNCTIONS: [&str; 3] = ["range", "generate_series", "unnest"];

/// Walk a `json_serialize_sql` tree and refuse anything that reaches outside the database: other
/// table functions (`read_text`, `glob`, ...), names DuckDB would resolve as a file path, and
/// `nextval`, which writes.
fn check_sources(engine: &Engine, node: &Value) -> Result<()> {
    check_tree(engine, node)?;
    check_functions(engine, node, &mut Default::default(), 0)
}

/// The structural part of [`check_sources`]: table references, table functions, SHOW forms and
/// functions refused by name, everywhere in the tree.
fn check_tree(engine: &Engine, node: &Value) -> Result<()> {
    let map = match node {
        Value::Array(a) => return a.iter().try_for_each(|n| check_tree(engine, n)),
        Value::Object(map) => map,
        _ => return Ok(()),
    };
    let text = |k: &str| map.get(k).and_then(Value::as_str).unwrap_or("");
    match text("type") {
        "TABLE_FUNCTION" => {
            let function = map.get("function").and_then(Value::as_object);
            let f = function
                .and_then(|f| f.get("function_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            let schema = function.map(qualifier).unwrap_or_default();
            // Only DuckDB's own built-in, not a same-named or schema-qualified table macro.
            if !is_builtin_pure(engine, &schema, &f)? {
                return Err(OpError::read_only(&format!("table function '{f}'")));
            }
        }
        "BASE_TABLE" => {
            let parts = [
                text("catalog_name"),
                text("schema_name"),
                text("table_name"),
            ];
            // A plain name is a table or CTE. A dotted or qualified one (`secret.csv`) falls back
            // to a file read unless the catalog has it, and path characters are never allowed.
            let plain = parts[0].is_empty() && parts[1].is_empty() && !parts[2].contains('.');
            if parts.iter().any(|p| p.contains(['/', '\\']))
                || !(plain || in_catalog(engine, parts[0], parts[1], parts[2])?)
            {
                return Err(OpError::read_only(&format!(
                    "reading '{}' as a table",
                    parts[2]
                )));
            }
        }
        "SHOW_REF" => {
            let name = text("table_name");
            let has_query = map.get("query").is_some_and(|q| !q.is_null());
            if text("show_type") == "SHOW_SPECIAL" {
                // `SHOW TABLES` / `SHOW ALL TABLES` only (not databases, variables, ...).
                if !matches!(name, "\"tables\"" | "__show_tables_expanded") {
                    return Err(OpError::read_only("this SHOW form"));
                }
            } else if !name.is_empty() {
                // DESCRIBE / SUMMARIZE / SHOW of a name, which DuckDB would also resolve as a
                // file.
                if !in_catalog_name(engine, name)? {
                    return Err(OpError::read_only(&format!("describing '{name}'")));
                }
            } else if !has_query {
                return Err(OpError::read_only("this DESCRIBE/SUMMARIZE/SHOW form"));
            }
            // A described query is walked below like any other.
        }
        _ => {}
    }
    // Every table reference (FROM, both sides of a JOIN, a PIVOT source) must be of a known
    // kind; anything a later DuckDB adds is refused until it is reviewed.
    let mut refs: Vec<&Value> = map.get("from_table").into_iter().collect();
    match text("type") {
        "JOIN" => refs.extend(["left", "right"].iter().filter_map(|k| map.get(*k))),
        "PIVOT" => refs.extend(map.get("source")),
        _ => {}
    }
    for r in refs {
        let t = r.get("type").and_then(Value::as_str).unwrap_or("");
        if !TABLE_REF_TYPES.contains(&t) {
            return Err(OpError::read_only(&format!(
                "table reference of type '{t}'"
            )));
        }
    }
    let f = text("function_name").to_ascii_lowercase();
    if PRIVATE_OR_WRITING.contains(&f.as_str()) {
        return Err(OpError::read_only(&format!("function '{f}'")));
    }
    map.values().try_for_each(|n| check_tree(engine, n))
}

/// Central guard for untrusted SQL: DuckDB must parse the whole input as exactly one read
/// statement (SELECT / WITH / FROM / VALUES / TABLE / PIVOT, and DESCRIBE / SUMMARIZE / SHOW
/// TABLES, which DuckDB itself turns into a SELECT over a `SHOW_REF`), and every part of that
/// one parse tree must pass [`check_sources`]. The decision never rests on a piece cut out of
/// the input: the tree checked is the whole input, which is what runs.
///
/// EXPLAIN is refused: DuckDB cannot serialize it, so accepting it would mean checking a hand-cut
/// inner statement instead of what runs, and EXPLAIN ANALYZE executes that statement.
pub fn validate_read_only_sql(engine: &Engine, sql: &str) -> Result<()> {
    let tree = parse_single_select(engine, sql)?;
    check_sources(engine, &tree)
}

/// `<project>/<parts...>` as plain directories, created one level at a time if missing, through
/// [`kalq_engine::project_subdir`]: each part must be one plain folder name (no `..`, no
/// separator), every level is opened without following links (on Unix from the previous
/// level's directory handle, `O_NOFOLLOW`), so nothing is ever created through a link, and a
/// link at any level, even one pointing inside the project, is refused.
pub fn project_subdir(project_dir: &Path, parts: &[&str]) -> Result<PathBuf> {
    let root = kalq_core::paths::canonical(project_dir)?;
    kalq_engine::project_subdir(&root, parts).map_err(|e| {
        // Name the first offending level relative to the (canonical) project folder.
        let mut dir = root.clone();
        let mut shown = PathBuf::new();
        for part in parts {
            dir.push(part);
            shown.push(part);
            if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
                break;
            }
        }
        match e.kind() {
            std::io::ErrorKind::InvalidInput => OpError::new(
                "forbidden",
                format!("{parts:?} must name plain folders inside the project"),
            ),
            std::io::ErrorKind::Other => OpError::new(
                "forbidden",
                format!(
                    "'{}' must be a plain folder inside the project",
                    shown.display()
                ),
            ),
            _ => OpError::new(
                "io",
                format!("cannot create '{}' in the project: {e}", shown.display()),
            ),
        }
    })
}

/// Resolve `p` (relative to the project dir) and require the result to stay inside the project
/// directory, following symlinks of the deepest existing ancestor and of the target itself.
pub fn contain_path(project_dir: &Path, p: &Path) -> Result<PathBuf> {
    use std::path::Component;
    let root = kalq_core::paths::canonical(project_dir)?;
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    let mut norm = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }
    // canonicalise the deepest existing ancestor (resolves symlinks), re-append the rest
    let mut existing = norm.clone();
    let mut tail: Vec<std::ffi::OsString> = vec![];
    while !existing.exists() && existing.symlink_metadata().is_err() {
        match existing.file_name() {
            Some(n) => tail.push(n.to_os_string()),
            None => break,
        }
        existing.pop();
    }
    let mut resolved = kalq_core::paths::canonical(&existing)?;
    for t in tail.into_iter().rev() {
        resolved.push(t);
    }
    if !resolved.starts_with(&root) {
        return Err(OpError::new(
            "forbidden",
            format!("path {} is outside the project directory", p.display()),
        ));
    }
    Ok(resolved)
}

// ---------------------------------------------------------------- export / bundle

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ExportArgs {
    pub table: Option<String>,
    pub sql: Option<String>,
    pub out: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct ExportOut {
    /// Failed calculated rows behind the exported values. The file itself has no warning text.
    pub warnings: Vec<String>,
    pub out: String,
    pub format: String,
    pub rows: u64,
}

pub fn export(ctx: &Ctx, a: &ExportArgs) -> Result<ExportOut> {
    ctx.ensure_writable("export")?;
    let ext = a
        .out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    let fmt = kalq_io::ExportFormat::from_extension(&ext).ok_or_else(|| {
        OpError::usage(format!(
            "cannot infer export format from '{}' (use .csv .tsv .parquet .json .ndjson .xlsx .arrow)",
            a.out.display()
        ))
    })?;
    let sql = ctx.source_sql(a.table.as_deref(), a.sql.as_deref())?;
    // Every caller gets the same guard: the SQL is one read-only SELECT over the catalog.
    if a.sql.is_some() {
        validate_read_only_sql(&ctx.engine, &sql)?;
    }
    if let Some(p) = a.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    let path = std::path::absolute(&a.out)?;
    // The catalog writes only inside data/ and .cache/. Stage the file in the project cache
    // and let the host copy the completed file to the chosen destination.
    let cache = contain_path(&ctx.project.dir, &ctx.project.cache_dir())?;
    std::fs::create_dir_all(&cache)?;
    let stage = tempfile::tempdir_in(cache)?;
    let staged = stage.path().join(format!("export.{ext}"));
    let rows = kalq_io::export(&ctx.engine, &sql, fmt, &staged)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    std::io::copy(&mut std::fs::File::open(staged)?, &mut output)?;
    output.persist(&path).map_err(|err| err.error)?;
    Ok(ExportOut {
        warnings: ctx.calc_error_warnings(&sql),
        out: a.out.display().to_string(),
        format: ext.to_ascii_lowercase(),
        rows,
    })
}

#[derive(Debug, Serialize)]
pub struct BundleOut {
    pub out: String,
    pub files: usize,
    pub charts: usize,
    /// Outside files copied into the project first (`bundle --copy-outside`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub copied: Vec<CopiedSource>,
}

/// A project table whose local source file is outside the project folder (a path out of it,
/// or a link that leaves it). Bundles never read such a file in place.
#[derive(Debug, Clone, Serialize)]
pub struct OutsideSource {
    pub table: String,
    pub namespace: Option<String>,
    /// The source as written in project.yaml.
    pub source: String,
    /// The file it resolves to (links followed): what a copy would read.
    pub resolved: String,
}

/// An outside file copied into `data/` by [`copy_outside_sources`].
#[derive(Debug, Clone, Serialize)]
pub struct CopiedSource {
    pub table: String,
    pub namespace: Option<String>,
    /// The previous source, as written in project.yaml.
    pub from: String,
    /// The copy, relative to the project folder (`data/<file>`).
    pub to: String,
}

/// The local file a bundle reads for `t` (`source.db` for SQLite, else `source.path`), or
/// `None` when the bundle reads it over the network (or it is a server database).
fn bundle_local_source(t: &TableDef) -> Option<&str> {
    let url =
        |s: &str| s.starts_with("http://") || s.starts_with("https://") || s.starts_with("s3://");
    if matches!(t.format, Format::Postgres | Format::Mysql)
        || t.source.url.is_some()
        || t.source.path.as_deref().is_some_and(url)
    {
        return None;
    }
    match (t.format, &t.source.db, &t.source.path) {
        (Format::Sqlite, Some(d), _) => Some(d),
        (_, _, Some(p)) => Some(p),
        _ => None,
    }
}

/// Tables whose local source resolves outside the project (see [`OutsideSource`]).
pub fn outside_sources(ctx: &Ctx) -> Vec<OutsideSource> {
    let Ok(root) = kalq_core::paths::canonical(&ctx.project.dir) else {
        return vec![];
    };
    ctx.project
        .tables
        .iter()
        .filter_map(|t| {
            let src = bundle_local_source(t)?;
            // A missing file is reported by the bundle itself.
            let canon = kalq_core::paths::canonical(&ctx.project.resolve(src)).ok()?;
            (!canon.starts_with(&root)).then(|| OutsideSource {
                table: t.name.clone(),
                namespace: t.schema.clone(),
                source: src.to_owned(),
                resolved: canon.display().to_string(),
            })
        })
        .collect()
}

/// Copy every outside source file ([`outside_sources`]) into the project's `data/` folder as a
/// new plain file, point its table at the copy, save the project and rebuild the catalog so the
/// tables become available to project SQL. Each file is read once, to copy it; nothing reads it
/// in place afterwards. On failure the project and the catalog are restored and the copies
/// removed.
pub fn copy_outside_sources(ctx: &mut Ctx) -> Result<Vec<CopiedSource>> {
    ctx.ensure_writable("copy outside files into the project")?;
    let outside = outside_sources(ctx);
    if outside.is_empty() {
        return Ok(vec![]);
    }
    let data = project_subdir(&ctx.project.dir, &["data"])?;
    let previous = ctx.project.clone();
    let mut copied = vec![];
    let mut made: Vec<PathBuf> = vec![];
    let mut changed = vec![];
    let res = (|| -> Result<()> {
        for o in &outside {
            let from = kalq_core::paths::canonical(&ctx.project.resolve(&o.source))?;
            if !from.is_file() {
                return Err(OpError::invalid(format!(
                    "table '{}': {} is not a file",
                    o.table, o.source
                )));
            }
            let (dest, name, mut file) = new_file_in(&data, &from)?;
            made.push(dest);
            std::io::copy(&mut std::fs::File::open(&from)?, &mut file)?;
            file.sync_all()?;
            let to = format!("data/{name}");
            let t = ctx
                .project
                .tables
                .iter_mut()
                .find(|t| t.name == o.table && t.schema == o.namespace)
                .ok_or_else(|| OpError::new("not_found", format!("table '{}'", o.table)))?;
            if t.format == Format::Sqlite && t.source.db.is_some() {
                t.source.db = Some(to.clone());
            } else {
                t.source.path = Some(to.clone());
            }
            changed.push(t.clone());
            copied.push(CopiedSource {
                table: o.table.clone(),
                namespace: o.namespace.clone(),
                from: o.source.clone(),
                to,
            });
        }
        ctx.project.save()?;
        Ok(())
    })();
    let res = res.and_then(|()| reopen_and_verify(ctx, previous.clone(), &changed));
    if let Err(e) = res {
        // `reopen_and_verify` restores on its own failures; this covers the copy and save.
        ctx.project = previous;
        let _ = ctx.project.save();
        for f in made {
            let _ = std::fs::remove_file(f);
        }
        return Err(e);
    }
    Ok(copied)
}

/// A new, empty plain file in `dir` named after `src` (`name.ext`, then `name-2.ext`, ...),
/// created exclusively so an existing entry (a link included) is never reused.
fn new_file_in(dir: &Path, src: &Path) -> Result<(PathBuf, String, std::fs::File)> {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>()
            .trim_start_matches('.')
            .to_owned()
    };
    let stem = src
        .file_stem()
        .map(|s| clean(&s.to_string_lossy()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "table".into());
    let ext = src
        .extension()
        .map(|e| format!(".{}", clean(&e.to_string_lossy())))
        .unwrap_or_default();
    for i in 1..1000 {
        let name = if i == 1 {
            format!("{stem}{ext}")
        } else {
            format!("{stem}-{i}{ext}")
        };
        let p = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(f) => return Ok((p, name, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(OpError::new(
        "conflict",
        format!("no free file name for {} in data/", src.display()),
    ))
}

/// The CLI's way to accept the copy, appended to the `outside_sources` refusal. The studio
/// strips it ([`OUTSIDE_SOURCES_CLI_HINT`]) and asks its own question instead.
pub const OUTSIDE_SOURCES_CLI_HINT: &str = " Copy them into the project's data folder first: \
     `kalq bundle --copy-outside --out project.zip` (or accept the copy offer in Studio)";

/// `src` as the user best recognises it: an absolute path that shares a folder with the project
/// is shown relative to the project (`../shared/x.csv`); anything else as written.
fn display_source(project_dir: &Path, src: &str) -> String {
    use std::path::Component;
    let p = Path::new(src);
    let Ok(root) = kalq_core::paths::canonical(project_dir) else {
        return src.to_owned();
    };
    if !p.is_absolute() {
        return src.to_owned();
    }
    let a: Vec<Component> = root.components().collect();
    let b: Vec<Component> = p.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Only the root (or a drive) in common, or too far up to read easily: keep it absolute.
    let ups = a.len() - common;
    if common <= 1
        || ups > 3
        || b[common..]
            .iter()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return src.to_owned();
    }
    let mut rel = PathBuf::new();
    for _ in 0..ups {
        rel.push("..");
    }
    rel.extend(&b[common..]);
    rel.display().to_string()
}

/// Bundle refusal for tables that read files outside the project, with the offer to copy them.
fn outside_sources_error(project_dir: &Path, outside: &[OutsideSource]) -> OpError {
    let list = outside
        .iter()
        .map(|o| {
            let mut src = display_source(project_dir, &o.source);
            // A link (or anything else that does not resolve where it reads): show the file the
            // copy would really read, so the consent is given with the target in view.
            let resolved = display_source(project_dir, &o.resolved);
            if resolved != src {
                src = format!("{src} -> {resolved}");
            }
            match &o.namespace {
                Some(ns) => format!("'{ns}.{}' ({src})", o.table),
                None => format!("'{}' ({src})", o.table),
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    OpError::new(
        "outside_sources",
        format!(
            "{} table(s) read files outside the project: {list}. Bundles include only project \
             files and never read outside files in place.{OUTSIDE_SOURCES_CLI_HINT}",
            outside.len()
        ),
    )
}

pub fn bundle(ctx: &Ctx, out: &Path) -> Result<BundleOut> {
    bundle_with_overwrite(ctx, out, true)
}

pub fn bundle_with_overwrite(ctx: &Ctx, out: &Path, overwrite: bool) -> Result<BundleOut> {
    ctx.ensure_writable("bundle")?;
    let outside = outside_sources(ctx);
    if !outside.is_empty() {
        return Err(outside_sources_error(&ctx.project.dir, &outside));
    }
    let exists = || {
        OpError::new(
            "exists",
            format!(
                "{} already exists (pass overwrite=true to replace it)",
                out.display()
            ),
        )
    };
    if !overwrite && out.exists() {
        return Err(exists());
    }
    let mut pages = vec![];
    let names: Vec<String> = ctx.project.charts.iter().map(|c| c.name.clone()).collect();
    let mut rendered = vec![];
    for n in &names {
        let (spec, rows, _) = chart::render_saved_meta(ctx, n)?;
        pages.push((
            n.clone(),
            kalq_viz::html::render_html_with_order(&spec, &rows.data, &rows.intent),
        ));
        rendered.push((spec, rows));
    }
    if !rendered.is_empty() {
        let items: Vec<_> = rendered
            .iter()
            .map(|(spec, rows)| kalq_viz::DashboardItem::Chart(spec, &rows.data))
            .collect();
        let order = rendered.iter().map(|(_, rows)| rows.intent.as_slice());
        pages.push((
            "dashboard".into(),
            kalq_viz::html::render_dashboard_items_html_with_order(
                &ctx.project.name,
                &items,
                order,
            ),
        ));
    }
    let m = kalq_io::export_bundle_with_overwrite(
        &ctx.project,
        out,
        &kalq_io::BundleExtras { html_pages: pages },
        overwrite,
    )
    .map_err(|e| match e {
        kalq_io::Error::Io(ref io_err)
            if !overwrite && io_err.kind() == std::io::ErrorKind::AlreadyExists =>
        {
            exists()
        }
        other => other.into(),
    })?;
    Ok(BundleOut {
        out: out.display().to_string(),
        files: m.files.len(),
        charts: names.len(),
        copied: vec![],
    })
}

/// Copy outside source files into the project ([`copy_outside_sources`]), then bundle.
pub fn bundle_copying_outside(ctx: &mut Ctx, out: &Path, overwrite: bool) -> Result<BundleOut> {
    ctx.ensure_writable("bundle")?;
    let copied = copy_outside_sources(ctx)?;
    let mut b = bundle_with_overwrite(ctx, out, overwrite)?;
    b.copied = copied;
    Ok(b)
}

#[derive(Debug, Serialize)]
pub struct VerifyOut {
    pub ok: bool,
    pub checked: usize,
    pub mismatched: Vec<String>,
    pub missing: Vec<String>,
    pub unlisted: Vec<String>,
}

pub fn verify_bundle(path: &Path) -> Result<VerifyOut> {
    let r = kalq_io::verify_bundle(path)?;
    Ok(VerifyOut {
        ok: r.is_ok(),
        checked: r.checked,
        mismatched: r.mismatched,
        missing: r.missing,
        unlisted: r.unlisted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_inspection_loads_excel_for_xlsx_only() {
        assert_eq!(inspection_extensions(Format::Xlsx), [LocalExtension::Excel]);
        assert!(inspection_extensions(Format::Csv).is_empty());
    }

    #[test]
    fn default_names() {
        assert_eq!(default_table_name("/a/b/Sales Data.csv"), "Sales_Data");
        assert_eq!(default_table_name("2024.csv"), "t_2024");
        assert_eq!(default_table_name("https://x.org/a/b.parquet?x=1"), "b");
    }

    #[test]
    fn read_only_guard() {
        let e = Engine::open_memory().unwrap();
        for ok in [
            "SELECT 1;",
            "with a as (select 1) select * from a",
            "FROM range(3)",
            "VALUES (1)",
            "-- c\nSELECT 'a;b'",
            "DESCRIBE SELECT 1",
            "SHOW TABLES",
            "SHOW ALL TABLES",
        ] {
            assert!(validate_read_only_sql(&e, ok).is_ok(), "{ok}");
        }
        for bad in [
            "COPY (SELECT 1) TO 'x'",
            "select 1; drop table t",
            "SELECT 1; COPY (SELECT 42) TO '/tmp/x'",
            "attach 'x'",
            "INSTALL httpfs",
            "PRAGMA version",
            "SET threads=1",
            "WITH a AS (SELECT 1) INSERT INTO t SELECT * FROM a",
            "EXPLAIN ANALYZE COPY (SELECT 1) TO 'x'",
            // EXPLAIN is refused outright; DuckDB cannot serialize it, so it could
            // only be checked on a hand-cut inner statement (the b7f3d33 bypass).
            "EXPLAIN SELECT 1",
            "",
        ] {
            assert!(validate_read_only_sql(&e, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn read_only_guard_blocks_file_access() {
        let e = Engine::open_memory().unwrap();
        e.exec("CREATE TABLE t AS SELECT 1 AS x").unwrap();
        for ok in [
            "SELECT * FROM t",
            "SELECT * FROM range(3)",
            "SELECT unnest([1,2]) AS u",
            "WITH a AS (SELECT * FROM t) SELECT * FROM a",
            "DESCRIBE t",
            "SUMMARIZE main.t",
            "FROM (DESCRIBE t)",
        ] {
            assert!(validate_read_only_sql(&e, ok).is_ok(), "{ok}");
        }
        for bad in [
            "SELECT * FROM read_text('/etc/passwd')",
            "SELECT * FROM read_csv('/etc/passwd')",
            "SELECT * FROM glob('/home/*')",
            "SELECT * FROM '/etc/passwd.csv'",
            "SELECT * FROM \"secret.csv\"",
            "SELECT * FROM secret.csv",
            "SELECT (SELECT content FROM read_text('/etc/passwd'))",
            "WITH a AS (FROM read_blob('x')) SELECT * FROM a",
            "SELECT 1 WHERE EXISTS (SELECT * FROM duckdb_secrets())",
            "SELECT * FROM sqlite_scan('x.db', 't')",
            "SELECT nextval('s')",
            "EXPLAIN SELECT * FROM read_text('/etc/passwd')",
            "DESCRIBE SELECT * FROM '/etc/passwd.csv'",
            "DESCRIBE secret.csv",
            "SUMMARIZE \"secret.csv\"",
            "SUMMARIZE '/etc/passwd.csv'",
            "FROM (DESCRIBE '/etc/passwd.csv')",
            "SELECT * FROM (SUMMARIZE secret.csv)",
            "SELECT * FROM other.main.t",
            "SELECT 1; SELECT 2",
            "SELECT current_setting('home_directory')",
            "SELECT getvariable('k')",
            "SELECT setseed(0.5)",
        ] {
            assert!(validate_read_only_sql(&e, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_quoted_dotted_name_is_one_name_not_schema_dot_table() {
        let e = Engine::open_memory().unwrap();
        e.exec("CREATE TABLE csv AS SELECT 1 AS x").unwrap();
        assert!(validate_read_only_sql(&e, "DESCRIBE main.csv").is_ok());
        for bad in [
            "DESCRIBE \"main.csv\"",
            "SUMMARIZE \"main.csv\"",
            "FROM (DESCRIBE \"main.csv\")",
            "SELECT * FROM (SUMMARIZE \"main.csv\")",
        ] {
            assert!(validate_read_only_sql(&e, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_are_unquoted_as_duckdb_reads_them() {
        let parts = |s| name_parts(s).map(|p| p.join("|"));
        assert_eq!(parts("main.t"), Some("main|t".into()));
        assert_eq!(parts("\"main.csv\""), Some("main.csv".into()));
        assert_eq!(parts("\"\"\"foo.csv\""), Some("\"foo.csv".into()));
        assert_eq!(parts("\"a\"\"b.csv\""), Some("a\"b.csv".into()));
        for bad in ["\"csv", "csv\"", "a\"b", "\"a\"b", "a..b", "a b", ""] {
            assert_eq!(parts(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_table_in_another_schema_does_not_vouch_for_a_bare_name() {
        let e = Engine::open_memory().unwrap();
        e.exec("CREATE SCHEMA other").unwrap();
        e.exec("CREATE TABLE other.\"foo.csv\" AS SELECT 1 AS x")
            .unwrap();
        assert!(validate_read_only_sql(&e, "DESCRIBE \"foo.csv\"").is_err());
        assert!(validate_read_only_sql(&e, "DESCRIBE other.\"foo.csv\"").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_data_is_not_an_own_read() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir(&data).unwrap();
        std::fs::write(d.path().join("x.csv"), "a\n1\n").unwrap();
        std::os::unix::fs::symlink(d.path().join("x.csv"), data.join("link.csv")).unwrap();
        let sql = format!(
            "SELECT * FROM read_csv_auto('{}', header=true)",
            data.join("link.csv").display()
        );
        assert!(!is_own_read(d.path(), &sql));
    }

    #[test]
    fn only_project_files_count_as_own_reads() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("data")).unwrap();
        let csv = |p: &str| {
            let sql = format!("SELECT * FROM read_csv_auto('{p}', header=true)");
            is_own_read(d.path(), &sql)
        };
        assert!(csv(&d.path().join("data/paste-a.csv").to_string_lossy()));
        assert!(!csv("/etc/passwd.csv"));
        assert!(!csv("data/../../x.csv"));
        assert!(!csv("data/*.csv"));
        assert!(!csv("~/data/a.csv"));
        assert!(!csv("https://example.org/a.csv"));
        assert!(!csv("data/a.csv"));
        assert!(!csv(&d.path().join("data/../x.csv").to_string_lossy()));
        assert!(!csv(&d.path().join("a.csv").to_string_lossy()));
        assert!(!csv(
            "data/a.csv', header=true) UNION SELECT * FROM read_text('x.csv"
        ));
        assert!(!is_own_read(
            d.path(),
            "SELECT * FROM read_parquet('/tmp/x.parquet')"
        ));
    }

    #[test]
    fn contain_path_rules() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert!(contain_path(p, Path::new("a/b.html")).is_ok());
        assert!(contain_path(p, Path::new("../victim")).is_err());
        assert!(contain_path(p, Path::new("/etc/passwd")).is_err());
        assert!(contain_path(p, Path::new("a/../../x")).is_err());
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(outside.path(), p.join("link")).unwrap();
            assert!(contain_path(p, Path::new("link/x.html")).is_err());
            std::fs::write(outside.path().join("f"), "x").unwrap();
            std::os::unix::fs::symlink(outside.path().join("f"), p.join("flink")).unwrap();
            assert!(contain_path(p, Path::new("flink")).is_err());
        }
    }

    #[test]
    fn format_parse() {
        assert_eq!(parse_format("Parquet").unwrap(), Format::Parquet);
        assert!(parse_format("zzz").is_err());
    }

    #[test]
    fn rows_paging_sort_filter_and_chart_option() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path(), Some("tproj")).unwrap();
        let csv_path = dir.path().join("sales.csv");
        std::fs::write(
            &csv_path,
            "Region,Category 1,Money Amount\nNorth,YES,100\nSouth,NO,50\nEast,YES,250\nWest,YES,150\n",
        )
        .unwrap();
        let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
        import(
            &mut ctx,
            &ImportArgs {
                path: csv_path.display().to_string(),
                name: Some("Sales".into()),
                ..Default::default()
            },
        )
        .unwrap();

        let paged = rows(
            &ctx,
            &RowsArgs {
                table: "Sales".into(),
                offset: 1,
                limit: Some(2),
                sort_col: Some("Money Amount".into()),
                sort_dir: Some("desc".into()),
                filters: vec![RowFilter {
                    column: "Category 1".into(),
                    op: "eq".into(),
                    value: Some("YES".into()),
                }],
            },
        )
        .unwrap();
        assert_eq!(paged.total_rows, 4);
        assert_eq!(paged.filtered_rows, 3);
        assert_eq!(paged.rows.len(), 2);
        assert_eq!(paged.rows[0][0], serde_json::json!("West"));
        assert_eq!(paged.rows[1][0], serde_json::json!("North"));

        let co = chart::chart_option(
            &mut ctx,
            &chart::ChartArgs {
                table: Some("Sales".into()),
                mark: Some("bar".into()),
                x: Some("Region".into()),
                y: Some("Money Amount".into()),
                agg: Some("sum".into()),
                save: Some("by_region".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(co.rows, 4);
        assert!(co.option.get("series").is_some());
        assert_eq!(co.saved.as_deref(), Some("by_region"));

        let html = chart::dashboard_html(&ctx, None, Some("Test Dash")).unwrap();
        assert!(html.contains("Test Dash"));
        assert!(html.contains("echarts"));
    }
}

/// `reopen_and_verify` when the rollback itself fails.
#[cfg(all(test, unix))]
mod kalq12_rollback_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A session over a project with table `A` in `data/`, plus a new manifest that adds `L`
    /// (its file is missing, so `L` fails to register on the rebuilt catalog).
    fn session() -> (tempfile::TempDir, Ctx, Project, TableDef) {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path(), Some("t")).unwrap();
        std::fs::write(dir.path().join("data/a.csv"), "x\n1\n2\n").unwrap();
        let mut ctx = Ctx::open(dir.path(), &EngineConfig::default(), false).unwrap();
        import(
            &mut ctx,
            &ImportArgs {
                path: dir.path().join("data/a.csv").display().to_string(),
                name: Some("A".into()),
                ..Default::default()
            },
        )
        .unwrap();
        ctx.warnings.push("earlier warning".into());
        let previous = ctx.project.clone();
        let def = TableDef {
            name: "L".into(),
            source: kalq_core::Source {
                path: Some("data/missing.csv".into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: None,
        };
        ctx.project.add_table(def.clone()).unwrap();
        ctx.project.save().unwrap();
        (dir, ctx, previous, def)
    }

    fn yaml(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(kalq_core::PROJECT_FILE)).unwrap()
    }

    /// The rebuild after a rollback fails: the caller gets the import error and the rollback
    /// failure together, and the session warns that its catalog still holds the import.
    #[test]
    fn failed_rollback_rebuild_is_reported() {
        let (dir, mut ctx, previous, def) = session();
        let before = ctx.warnings.clone();
        let mut calls = 0;
        let err = reopen_and_verify_with(&mut ctx, previous, &[def], |c: &mut Ctx| {
            calls += 1;
            if calls == 1 {
                c.reopen()
            } else {
                Err(OpError::new("io", "rebuild broke"))
            }
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(err.message.contains("table 'L'"), "{err}");
        assert!(err.message.contains("rebuild broke"), "{err}");
        assert!(ctx.project.table("L").is_none());
        assert!(!yaml(dir.path()).contains("missing.csv"));
        assert_eq!(ctx.warnings[..before.len()], before[..]);
        assert_eq!(ctx.warnings.len(), before.len() + 1, "{:?}", ctx.warnings);
        assert!(
            ctx.warnings.last().unwrap().contains("rebuild broke"),
            "{:?}",
            ctx.warnings
        );
    }

    /// project.yaml cannot be restored: the import error is kept (not replaced by the save
    /// error), the session's project is the previous one, and the warnings are unwound.
    #[test]
    fn failed_manifest_restore_is_reported() {
        let (dir, mut ctx, previous, def) = session();
        let before = ctx.warnings.clone();
        let root = dir.path().to_path_buf();
        let lock = |mode: u32| {
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        let mut calls = 0;
        let res = reopen_and_verify_with(&mut ctx, previous, &[def], |c: &mut Ctx| {
            calls += 1;
            let r = c.reopen();
            if calls == 1 {
                // project.yaml can no longer be written (atomic write needs the folder).
                lock(0o555);
            }
            r
        });
        lock(0o755);
        let err = res.unwrap_err();
        assert!(err.message.contains("table 'L'"), "{err}");
        assert!(err.message.contains("project.yaml"), "{err}");
        assert!(ctx.project.table("L").is_none());
        assert_eq!(ctx.warnings[..before.len()], before[..]);
        assert_eq!(ctx.warnings.len(), before.len() + 1, "{:?}", ctx.warnings);
        assert!(
            ctx.warnings.last().unwrap().contains("project.yaml"),
            "{:?}",
            ctx.warnings
        );
    }

    /// write intent is classified before the PIVOT hint, and the tokenizer does
    /// not expose `pivot` from nested comments, dollar-quoted strings, E-strings or `$` names.
    #[test]
    fn pivot_hint_only_for_read_queries() {
        for sql in [
            "PIVOT Sales ON Region USING sum(Amount)",
            "WITH s AS (SELECT * FROM Sales) PIVOT s ON Region USING sum(Amount)",
            "SELECT replace(x, 'a', 'b') FROM (PIVOT Sales ON Region USING sum(Amount))",
        ] {
            assert!(is_dynamic_pivot(sql), "{sql}");
            assert!(!has_write_intent(sql), "{sql}");
        }
        for sql in [
            "WITH p AS (PIVOT Sales ON Region USING sum(Amount)) DELETE FROM Sales",
            "WITH pivot AS (SELECT 1) DELETE FROM Sales",
            "WITH s AS (SELECT 1) INSERT INTO pivot VALUES (1)",
            "WITH s AS (SELECT 1) UPDATE Sales SET pivot = 1",
            "PIVOT Sales ON Region USING sum(Amount); DELETE FROM Sales",
        ] {
            assert!(!is_dynamic_pivot(sql), "{sql}");
            assert!(has_write_intent(sql), "{sql}");
        }
        for sql in [
            "SELECT 1 /* a /* nested */ pivot */",
            "SELECT $$ pivot $$",
            "SELECT $tag$ pivot $ $tag$",
            "SELECT 1 AS foo$pivot",
            "SELECT E'it\\'s pivot'",
            "SELECT 'pivot', \"pivot\" -- pivot",
        ] {
            assert!(!is_dynamic_pivot(sql), "{sql}: {:?}", sql_words(sql));
        }
        // A comment or string after the last `;` is still one statement.
        assert!(sql_words("SELECT 1; -- done").is_some());
        assert!(sql_words("SELECT 1; SELECT 2").is_none());
        assert_eq!(
            sql_words("SELECT $1, x$y").unwrap(),
            ["select", "$1", "x$y"]
        );
    }

    /// write intent comes from where a word stands (the statement's
    /// leading keyword, after any `WITH` list, in a CTE body, behind `EXPLAIN [ANALYZE]`), not
    /// from an unquoted name that happens to be spelled like a keyword.
    #[test]
    fn write_intent_is_structural() {
        for sql in [
            "PIVOT transaction ON Region USING sum(Amount)",
            "PIVOT Sales ON Region USING count(comment) GROUP BY Product",
            "SELECT comment, transaction FORM Sales",
            "SELECT update, set, delete, insert, merge FORM Sales",
            "WITH x AS (SELECT 1 AS delete) SELEC * FROM x",
            "WITH x (update, set) AS (SELECT 1, 2) PIVOT x ON update USING count(*)",
            "SELECT * FROM (PIVOT reset ON Region USING sum(Amount)) AS use",
            "EXPLAIN SELECT load FROM copy",
            "FROM Sales SELECT call, use",
            "  -- set\n/* delete */ SELECT 1",
            "WITH \"delete\" AS (SELECT 1) PIVOT \"delete\" ON a USING count(*)",
        ] {
            assert!(!has_write_intent(sql), "{sql}");
        }
        for sql in [
            "DELETE FORM Sales",
            "(DELETE FROM Sales)",
            "COMMENT ON TABLE Sales IS 'x'",
            "SET threads = 1",
            "START TRANSACTION",
            "FORCE CHECKPOINT",
            "ABORT",
            "END",
            "EXPLAIN ANALYZE DELETE FROM Sales",
            "WITH s AS (SELECT 1) DELETE FROM Sales",
            "WITH RECURSIVE r(n) AS (SELECT 1) UPDATE Sales SET Amount = 1",
            "WITH s AS MATERIALIZED (SELECT 1), t AS NOT MATERIALIZED (SELECT 2) INSERT INTO x",
            "WITH a AS (SELECT 1), b AS (DELETE FROM Sales RETURNING *) SELECT * FROM b",
            "WITH a AS (WITH b AS (SELECT 1) MERGE INTO x USING y ON true) SELECT 1",
            "WITH s AS (SELECT 1) (UPSERT INTO x VALUES (1))",
            "WITH RECURSIVE t(n) USING KEY (n) AS (SELECT 1) DELETE FROM x",
            "WITH \"pivot\" AS (SELECT 1), \"s\"(a) AS (SELECT 2) DELETE FROM x",
            // A WITH list that cannot be followed: any data-changing verb is taken as a write.
            "WITH s AS (SELECT 1 DELETE FROM Sales",
            "WITH AS (SELECT 1) UPDATE x SET y = 1",
            "SELECT 1; SELECT 2",
        ] {
            assert!(has_write_intent(sql), "{sql}");
        }
    }
}
