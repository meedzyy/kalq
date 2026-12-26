//! kalq-engine: DuckDB-backed query engine. Every project table is registered as a
//! VIEW; file namespaces map to DuckDB schemas. Local text sources (CSV/TSV/JSON/NDJSON/
//! XLSX) are parsed once into a cached Parquet snapshot (`.cache/snapshots/`) that the
//! view reads; Parquet, Arrow, remote and database sources are read in place.

mod convert;
mod dates;
mod excel_cells;
mod extensions;
mod long;
#[cfg(test)]
mod network_tests;
mod register;
pub mod remote;
mod snapshot;
mod sqltype;
#[cfg(test)]
mod tests;

pub use convert::{arrow_type_name, batches_to_rows};
pub use dates::{DateColumn, DateOrder, DATE_ORDER_OPTION};
pub use duckdb::arrow;
pub use duckdb::arrow::datatypes::SchemaRef;
pub use duckdb::arrow::record_batch::RecordBatch;
pub use duckdb::InterruptHandle;
// The DuckDB items other crates need, so that none of them depends on the `duckdb` crate
// (checked by `only_kalq_engine_depends_on_duckdb`). The `Connection` type itself is not
// re-exported: other crates get the constructor-free [`Conn`] handle.
pub use duckdb::{vscalar, Appender, Error as DbError, Params, Result as DbResult, Row, Statement};
pub use kalq_core::{paths, Error, Result, DATABASE_UNAVAILABLE, MAIN_STACK_BYTES};
pub use long::compare_sql;
pub use register::is_url;
pub use snapshot::project_subdir;
pub use sqltype::checked_type;

use duckdb::Connection;
use kalq_core::{Format, Project, TableDef};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Quote a SQL identifier.
pub fn quote_ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Quote a SQL string literal.
pub fn quote_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Prefix of every refusal from the checked-execution path (see [`check_single_read_on`]).
pub const CHECKED_REFUSAL: &str = "read-only check:";

/// Query node types of one read statement.
const READ_QUERY_NODES: [&str; 4] = [
    "SELECT_NODE",
    "SET_OPERATION_NODE",
    "RECURSIVE_CTE_NODE",
    "CTE_NODE",
];

/// Refuse unless DuckDB's parser reads `sql` as exactly one statement whose root and every
/// query node below it are reads (`SELECT_NODE`, `SET_OPERATION_NODE`, `RECURSIVE_CTE_NODE`,
/// `CTE_NODE`; DESCRIBE / SUMMARIZE / SHOW TABLES parse as SELECTs) and no `*_STATEMENT` type
/// appears. DuckDB's `json_serialize_sql` serializes SELECT statements only, so anything else
/// (DDL, DML, SET, PRAGMA, EXPLAIN, COPY ...) fails here. This uses the same DuckDB parser that
/// splits statements on execution, so when it sees one statement, preparing `sql` runs exactly
/// that one statement and no other. It does not depend on any validation done earlier: it is
/// the execution-time guard of [`Engine::query_checked`].
pub fn check_single_read_on(conn: &impl DbConn, sql: &str) -> Result<()> {
    let text: String = conn
        .query_row("SELECT json_serialize_sql(?)", [sql], |r| r.get(0))
        .map_err(emap)?;
    check_single_read_json(&text)
}

fn check_single_read_raw(conn: &Connection, sql: &str) -> Result<()> {
    let text: String = conn
        .query_row("SELECT json_serialize_sql(?)", [sql], |r| r.get(0))
        .map_err(emap)?;
    check_single_read_json(&text)
}

/// The decision of [`check_single_read_on`] on the text DuckDB's `json_serialize_sql` returned.
fn check_single_read_json(text: &str) -> Result<()> {
    let refuse = |why: &str| Err(Error::Unsupported(format!("{CHECKED_REFUSAL} {why}")));
    let v: serde_json::Value = serde_json::from_str(text)?;
    if v.get("error").and_then(serde_json::Value::as_bool) != Some(false) {
        let msg = v
            .get("error_message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("not a single SELECT statement");
        return refuse(&format!("not one read statement ({msg})"));
    }
    let n = v
        .get("statements")
        .and_then(serde_json::Value::as_array)
        .map_or(0, Vec::len);
    if n != 1 {
        return refuse(&format!(
            "{n} statements, exactly one read statement is allowed"
        ));
    }
    let root = v["statements"][0]["node"]["type"].as_str().unwrap_or("");
    if !READ_QUERY_NODES.contains(&root) {
        return refuse(&format!("statement of type '{root}'"));
    }
    if let Some(t) = non_read_node(&v) {
        return refuse(&format!("'{t}' inside the query"));
    }
    Ok(())
}

/// The first `*_NODE` type outside [`READ_QUERY_NODES`], or any `*_STATEMENT` type, in `v`.
fn non_read_node(v: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    match v {
        Value::Array(a) => a.iter().find_map(non_read_node),
        Value::Object(m) => {
            if let Some(t) = m.get("type").and_then(Value::as_str) {
                if (t.ends_with("_NODE") || t.ends_with("_STATEMENT"))
                    && !READ_QUERY_NODES.contains(&t)
                {
                    return Some(t.to_owned());
                }
            }
            m.values().find_map(non_read_node)
        }
        _ => None,
    }
}

pub(crate) fn emap(e: duckdb::Error) -> Error {
    Error::Engine(e.to_string())
}

mod sealed {
    /// Empty on purpose: it only makes [`super::DbConn`] unimplementable outside this crate. It
    /// has no method, so a generic `T: DbConn` bound reaches nothing of `duckdb`.
    pub trait Sealed {}
}

/// An owned DuckDB connection handle ([`Engine::read_conn`]). It has no public constructor and
/// no way back to the raw `duckdb::Connection`, so code outside this crate cannot open a
/// connection of its own (only `kalq-engine` depends on the `duckdb` crate; see
/// `only_kalq_engine_depends_on_duckdb`). Only the operations the other crates need are
/// forwarded, through [`DbConn`]. It keeps the engine's private extension directory alive
/// (the handle drops its connection first, then releases the directory), so a `Conn` can
/// outlive its [`Engine`] without the directory disappearing under it.
///
/// ```compile_fail,E0423
/// // No constructor: the fields are private.
/// let _ = kalq_engine::Conn;
/// ```
pub struct Conn(Connection, Arc<extensions::ExtGuard>);

/// A borrowed handle to the engine's own connection ([`Engine::with_connection`]).
///
/// ```compile_fail,E0423
/// // No constructor: the fields are private.
/// let _ = kalq_engine::ConnRef;
/// ```
pub struct ConnRef<'a>(&'a Connection, &'a Arc<extensions::ExtGuard>);

impl sealed::Sealed for Conn {}
impl sealed::Sealed for ConnRef<'_> {}

/// The connection operations other crates may use. Sealed: it cannot be implemented outside
/// this crate. The supertrait is empty and every method is written out on the two concrete
/// types, so no bound, method call or path reaches a `duckdb::Connection`.
///
/// ```compile_fail,E0599
/// // A generic bound elaborates the (empty) supertrait and nothing else.
/// fn leak<T: kalq_engine::DbConn>(c: &T) {
///     let _ = c.raw();
/// }
/// ```
///
/// Twin: the same shape compiles with a method that exists, so the test above fails for the
/// missing accessor and for no other reason.
///
/// ```
/// fn ok<T: kalq_engine::DbConn>(c: &T) {
///     let _ = c.execute_batch("SELECT 1");
/// }
/// ```
///
/// ```compile_fail,E0599
/// // Nor does a method call on the concrete type, with the trait in scope.
/// use kalq_engine::DbConn;
/// fn leak(c: &kalq_engine::Conn) {
///     let _ = c.raw();
/// }
/// ```
///
/// ```
/// use kalq_engine::DbConn;
/// fn ok(c: &kalq_engine::Conn) {
///     let _ = c.execute_batch("SELECT 1");
/// }
/// ```
///
/// ```compile_fail,E0277
/// // Sealed: no other type can implement it. Every required method is written out, so the
/// // only error is the missing `Sealed` supertrait impl (without `: sealed::Sealed` on the
/// // trait this compiles).
/// use kalq_engine::{Appender, Conn, DbConn, DbResult, Params, Row, Statement};
/// struct X;
/// impl DbConn for X {
///     fn prepare(&self, _: &str) -> DbResult<Statement<'_>> { todo!() }
///     fn appender(&self, _: &str) -> DbResult<Appender<'_>> { todo!() }
///     fn execute_batch(&self, _: &str) -> DbResult<()> { todo!() }
///     fn query_row<T, P, F>(&self, _: &str, _: P, _: F) -> DbResult<T>
///     where
///         P: Params,
///         F: FnOnce(&Row<'_>) -> DbResult<T>,
///     { todo!() }
///     fn try_clone(&self) -> DbResult<Conn> { todo!() }
///     fn register_scalar_function_with_state<S: kalq_engine::vscalar::VScalar>(
///         &self,
///         _: &str,
///         _: &S::State,
///     ) -> DbResult<()>
///     where
///         S::State: Clone,
///     { todo!() }
/// }
/// ```
///
/// Doctest error-code pins (`,E0277`) are not enforced by this rustdoc (1.100.1 stable only
/// checks that the block fails to compile): the pin documents the expected error, it does not
/// prove it. What proves the block tests the sealing is the `sealed_removed` mutation: with
/// `: sealed::Sealed` deleted from the trait, this block compiles and the doctest fails.
pub trait DbConn: sealed::Sealed {
    fn prepare(&self, sql: &str) -> DbResult<Statement<'_>>;
    fn appender(&self, table: &str) -> DbResult<Appender<'_>>;
    fn execute_batch(&self, sql: &str) -> DbResult<()>;
    fn query_row<T, P, F>(&self, sql: &str, params: P, f: F) -> DbResult<T>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> DbResult<T>;
    /// A second connection to the same database. It holds the engine's extension directory
    /// open for as long as it lives.
    fn try_clone(&self) -> DbResult<Conn>;
    fn register_scalar_function_with_state<S: vscalar::VScalar>(
        &self,
        name: &str,
        state: &S::State,
    ) -> DbResult<()>
    where
        S::State: Clone;
}

/// `DbConn` for a type whose first field is the `Connection` (or a reference to it) and whose
/// second is the `Arc<ExtGuard>` (or a reference to it).
macro_rules! impl_db_conn {
    ($ty:ty) => {
        impl DbConn for $ty {
            fn prepare(&self, sql: &str) -> DbResult<Statement<'_>> {
                self.0.prepare(sql)
            }
            fn appender(&self, table: &str) -> DbResult<Appender<'_>> {
                self.0.appender(table)
            }
            fn execute_batch(&self, sql: &str) -> DbResult<()> {
                self.0.execute_batch(sql)
            }
            fn query_row<T, P, F>(&self, sql: &str, params: P, f: F) -> DbResult<T>
            where
                P: Params,
                F: FnOnce(&Row<'_>) -> DbResult<T>,
            {
                self.0.query_row(sql, params, f)
            }
            fn try_clone(&self) -> DbResult<Conn> {
                self.0.try_clone().map(|c| Conn(c, Arc::clone(&self.1)))
            }
            fn register_scalar_function_with_state<S: vscalar::VScalar>(
                &self,
                name: &str,
                state: &S::State,
            ) -> DbResult<()>
            where
                S::State: Clone,
            {
                self.0.register_scalar_function_with_state::<S>(name, state)
            }
        }
    };
}
impl_db_conn!(Conn);
impl_db_conn!(ConnRef<'_>);

#[derive(Debug, Clone, Default)]
pub struct EngineConfig {
    /// Explicit root of the shipped `<version>/<platform>` layout, subject to the embedded pins.
    /// With `None`, use the extension directory beside the executable.
    pub sqlite_extension_dir: Option<PathBuf>,
    pub threads: Option<usize>,
    /// e.g. "4GB"
    pub memory_limit: Option<String>,
    /// Spill directory for out-of-core execution. Defaults to `<project>/.cache/tmp`.
    pub temp_directory: Option<PathBuf>,
    /// Use a database file under `.cache/` instead of an in-memory database.
    pub persist: bool,
    /// `SET preserve_insertion_order`; `Some(false)` lowers memory use for big aggregations.
    pub preserve_insertion_order: Option<bool>,
    /// IANA time zone override. Default: the project's `timezone`, else `UTC` (never the host's).
    pub timezone: Option<String>,
}

/// Parse DuckDB's human-readable size ("6.4 GiB", "512.0 MB") into bytes.
fn parse_size(s: &str) -> Option<f64> {
    let mut it = s.split_whitespace();
    let n: f64 = it.next()?.parse().ok()?;
    let mul = match it.next()?.to_ascii_lowercase().as_str() {
        "bytes" | "b" => 1.0,
        "kib" => 1024.0,
        "mib" => 1024f64.powi(2),
        "gib" => 1024f64.powi(3),
        "tib" => 1024f64.powi(4),
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        _ => return None,
    };
    Some(n * mul)
}

fn project_spill_path(root: &Path, path: &Path) -> Result<PathBuf> {
    if !path.components().any(|c| c == Component::ParentDir) {
        for ancestor in path.ancestors() {
            match ancestor.symlink_metadata() {
                Ok(_) => {
                    let resolved = paths::canonical(ancestor)?;
                    if resolved.starts_with(root) {
                        return Ok(resolved.join(path.strip_prefix(ancestor).unwrap()));
                    }
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    Err(Error::Invalid(
        "spill directory must be inside the project".into(),
    ))
}

/// Files a database engine may open next to `file`: DuckDB's `.wal`, or SQLite's `-wal`,
/// `-shm` and `-journal`.
fn sidecars(file: &Path, sqlite: bool) -> Vec<PathBuf> {
    let suffixes: &[&str] = if sqlite {
        &["-wal", "-shm", "-journal"]
    } else {
        &[".wal"]
    };
    suffixes
        .iter()
        .map(|s| PathBuf::from(format!("{}{s}", file.display())))
        .collect()
}

/// Accept only plain IANA-style zone names or offsets (`Area/City`, `UTC`, `Etc/GMT+10`).
fn check_timezone(tz: &str) -> Result<()> {
    let ok = !tz.is_empty()
        && tz.len() <= 64
        && tz
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        && tz
            .split('/')
            .all(|p| !p.is_empty() && p.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()));
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!("invalid time zone '{tz}'")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredTable {
    pub name: String,
    pub schema: Option<String>,
    pub format: Format,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableInfo {
    pub name: String,
    pub schema: Option<String>,
    pub columns: Vec<Column>,
    pub row_count: u64,
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<serde_json::Value>>,
    schema: SchemaRef,
    batches: Vec<RecordBatch>,
}

impl QueryResult {
    /// Arrow record batches (cheap clone; buffers are reference counted).
    pub fn to_arrow(&self) -> Vec<RecordBatch> {
        self.batches.clone()
    }
    pub fn arrow_schema(&self) -> SchemaRef {
        self.schema.clone()
    }
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }
}

/// The local scanner extensions an inspection engine may load, a closed list: it names no
/// network extension, so no caller can ask a public engine for `httpfs`, `postgres` or `mysql`.
///
/// ```compile_fail,E0599
/// // There is no variant for a network extension.
/// let _ = kalq_engine::LocalExtension::Httpfs;
/// ```
///
/// ```compile_fail,E0308
/// // And no free-form text: `open_inspection` takes this enum, not strings.
/// let _ = kalq_engine::Engine::open_inspection(&[], &["httpfs"]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalExtension {
    /// DuckDB's SQLite scanner (`sqlite`).
    Sqlite,
    /// DuckDB's Excel reader (`excel`).
    Excel,
}

impl LocalExtension {
    fn name(self) -> &'static str {
        match self {
            LocalExtension::Sqlite => "sqlite",
            LocalExtension::Excel => "excel",
        }
    }
}

/// Which local paths an engine may read. One explicit value per engine, fixed when it opens:
/// there is no "no root, so anything goes" default.
#[derive(Debug, Clone)]
pub(crate) enum PathPolicy {
    /// Every path. Exists only for the test-only unlocked constructors (`cfg(test)` or the
    /// `unlocked-engines` feature).
    #[cfg(any(test, feature = "unlocked-engines"))]
    Unrestricted,
    /// The network engine: no local path at all, for DuckDB or for Kalq's own file readers.
    Network,
    /// A restricted inspection engine: exactly the files it was opened with (and their sidecars).
    Files,
    /// The locked project catalog: the canonical project root, with `allowed` directories and
    /// `allowed_files` inside it.
    Rooted(PathBuf),
}

pub struct Engine {
    #[cfg(feature = "db-connect")]
    sqlite_extension_dir: Option<PathBuf>,
    conn: Mutex<Connection>,
    interrupt: Arc<InterruptHandle>,
    tables: Mutex<Vec<RegisteredTable>>,
    pub(crate) state: Mutex<register::State>,
    #[cfg(feature = "db-connect")]
    pub(crate) attach_lock: Mutex<()>,
    /// Which paths this engine's Rust-side file readers and [`Engine::allows_path`] may use.
    policy: PathPolicy,
    /// Directories and individual files the locked project catalog may read.
    allowed: Vec<PathBuf>,
    allowed_files: Vec<PathBuf>,
    /// Whether local text sources may be cached as columnar snapshots in the project's
    /// `.cache`. Off for the restricted inspection engines, which can read only their sources.
    pub(crate) snapshots: bool,
    /// Private empty extension directory this engine points DuckDB at (removed on drop).
    pub(crate) ext_guard: Arc<extensions::ExtGuard>,
    /// Set on the one network-enabled engine (see [`remote`]): URL and database-server reads only,
    /// and no Rust-side file reader (Arrow IPC, the XLSX fallback) may run on it.
    pub(crate) network: bool,
    /// Set once a locked or inspection engine has finished opening: `ensure_ext` then never
    /// runs `INSTALL`.
    pub(crate) installs_closed: std::sync::atomic::AtomicBool,
    /// Project tables that could not be loaded when the project was opened: name as written
    /// and the reason. A query that then names such a table is told why it is missing.
    pub(crate) unloaded: Mutex<Vec<(Option<String>, String, String)>>,
    /// Whether links that lead out of the project are looked for (see `check_links` and
    /// `register::check_way`). On for Windows only; tests can switch it on elsewhere.
    pub(crate) link_checks: std::sync::atomic::AtomicBool,
}

/// A project table that did not register on a catalog, identified by namespace and name.
#[derive(Debug)]
pub struct RegistrationFailure {
    /// The table's namespace (`None` for the default schema).
    pub schema: Option<String>,
    pub name: String,
    pub error: Error,
}

impl RegistrationFailure {
    /// Whether this failure is for `name` in `schema`. Namespace and name both compare with
    /// ASCII case folding (one rule for both parts).
    pub fn is_for(&self, schema: Option<&str>, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
            && match (self.schema.as_deref(), schema) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            }
    }

    /// `ns.name` (or `name` in the default namespace), for messages.
    pub fn qualified_name(&self) -> String {
        match &self.schema {
            Some(s) => format!("{s}.{}", self.name),
            None => self.name.clone(),
        }
    }
}

impl Engine {
    /// Open an in-memory engine and register all project tables (strict).
    ///
    /// **Test-only: compiled only under `cfg(test)` or the `unlocked-engines` Cargo feature.**
    /// The workspace enables that feature through dev-dependencies only (checked by
    /// `unlocked_constructors_exist_only_for_tests`), and `cargo check --workspace --lib --bins`
    /// compiles the production targets without it. The feature is public, though: a crate or a
    /// `--all-features` build that turns it on gets the unlocked constructors, so it must never
    /// be enabled for a shipped binary.
    ///
    /// **Unlocked engine.** SQL run here can `SET`/`RESET` extension settings, `LOAD '<path>'`
    /// a file, or `INSTALL` an extension (into this engine's private directory, unless that SQL first repoints `extension_directory`). Use it only for
    /// trusted SQL; untrusted or saved SQL belongs on `open_locked`.
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub fn open(project: &Project) -> Result<Engine> {
        Self::open_with(project, &EngineConfig::default())
    }

    /// Like `open`, with explicit runtime settings. Test-only, behind the same
    /// `cfg(test)` / `unlocked-engines` gate as `open`.
    ///
    /// **Unlocked engine.** SQL run here can `SET`/`RESET` extension settings, `LOAD '<path>'`
    /// a file, or `INSTALL` an extension (into this engine's private directory, unless that SQL first repoints `extension_directory`). Use it only for
    /// trusted SQL; untrusted or saved SQL belongs on `open_locked`.
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub fn open_with(project: &Project, cfg: &EngineConfig) -> Result<Engine> {
        let (e, errs) = Self::open_lenient(project, cfg)?;
        if let Some(f) = errs.into_iter().next() {
            return Err(Error::Engine(format!(
                "table '{}': {}",
                f.qualified_name(),
                f.error
            )));
        }
        Ok(e)
    }

    /// Like `open_with` but table registration failures are returned, not fatal.
    /// Crate-private: outside callers use `open_with` or `open_locked_lenient`. Unlocked, like
    /// `open_with`, and behind the same test-only gate.
    ///
    /// ```compile_fail,E0624
    /// let _ = kalq_engine::Engine::open_lenient;
    /// ```
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub(crate) fn open_lenient(
        project: &Project,
        cfg: &EngineConfig,
    ) -> Result<(Engine, Vec<RegistrationFailure>)> {
        for table in &project.tables {
            crate::refuse_database(table)?;
        }
        let cache = project.cache_dir();
        let conn = if cfg.persist {
            std::fs::create_dir_all(&cache)?;
            Connection::open(cache.join("engine.duckdb")).map_err(emap)?
        } else {
            Connection::open_in_memory().map_err(emap)?
        };
        let engine = Self::from_conn(conn, cfg, PathPolicy::Unrestricted)?;
        engine.configure_project(project, cfg, &cache)?;
        let errors = engine.register_project_tables(project);
        Ok((engine, errors))
    }

    /// Open a project for saved or untrusted SQL. The catalog and its clones share
    /// a locked configuration. The database stays in memory even in persist mode.
    ///
    /// File access is limited to `data/`, `.cache/` and the individual project table files
    /// stored elsewhere inside the project. The configuration is locked before any project
    /// table is registered.
    pub fn open_locked_lenient(
        project: &Project,
        cfg: &EngineConfig,
    ) -> Result<(Engine, Vec<(String, Error)>)> {
        let (engine, failures) = Self::open_locked(project, cfg)?;
        Ok((
            engine,
            failures.into_iter().map(|f| (f.name, f.error)).collect(),
        ))
    }

    /// `open_locked_lenient` with each registration failure's namespace and name.
    pub fn open_locked(
        project: &Project,
        cfg: &EngineConfig,
    ) -> Result<(Engine, Vec<RegistrationFailure>)> {
        for table in &project.tables {
            crate::refuse_database(table)?;
        }
        let root = paths::canonical(&project.dir)?;
        let cache = project_spill_path(&root, &root.join(".cache"))?;
        let mut cfg = cfg.clone();
        let temp = cfg
            .temp_directory
            .as_deref()
            .map(|p| root.join(p))
            .unwrap_or_else(|| cache.join("tmp"));
        cfg.temp_directory = Some(project_spill_path(&root, &temp)?);
        let tz = cfg
            .timezone
            .clone()
            .unwrap_or_else(|| project.timezone().to_string());
        check_timezone(&tz)?;
        cfg.timezone = Some("UTC".into());

        let mut engine = Self::from_conn(
            Connection::open_in_memory().map_err(emap)?,
            &cfg,
            PathPolicy::Rooted(root.clone()),
        )?;
        engine.exec(
            "SET autoinstall_known_extensions=false; SET autoload_known_extensions=false; \
             SET allow_persistent_secrets=false; SET allow_unredacted_secrets=false; \
             SET allow_community_extensions=false",
        )?;
        engine.configure(&cfg, Some(&cache))?;
        engine
            .exec(&format!("SET TimeZone = {}", quote_lit(&tz)))
            .map_err(|_| Error::Invalid(format!("unknown time zone '{tz}'")))?;
        // DuckDB falls back silently for some unknown zones; require the exact setting.
        let set = engine.query("SELECT current_setting('TimeZone')")?;
        if set.rows.first().and_then(|r| r[0].as_str()) != Some(tz.as_str()) {
            return Err(Error::Invalid(format!("unknown time zone '{tz}'")));
        }

        // A writable project can import SQLite later. Load the installed scanner now,
        // because DuckDB disables LOAD once external access is off. The scanner honours
        // `allowed_directories` (tests/sqlite_scope.rs).
        let _ = engine.ensure_ext("sqlite");
        // Nothing more is ever installed for a project engine.
        engine.ext_guard.set_writable(false)?;
        engine
            .installs_closed
            .store(true, std::sync::atomic::Ordering::SeqCst);

        let mut dirs = vec![cache];
        let data = root.join("data");
        engine.check_links(&root, &data)?;
        let outside = || {
            engine.state.lock().unwrap().warnings.push(
                "the project's data folder links outside the project; its files are unavailable"
                    .into(),
            )
        };
        match data.symlink_metadata() {
            // No data folder yet: allow the path where Kalq will create it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => dirs.push(data),
            Err(e) => return Err(e.into()),
            // A link (even a dangling one) must resolve inside the project.
            Ok(_) => match paths::canonical(&data) {
                Ok(d) if d.starts_with(&root) => dirs.push(d),
                Ok(_) => outside(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => outside(),
                Err(e) => return Err(e.into()),
            },
        }
        let mut files = vec![];
        for t in &project.tables {
            let sqlite = t.format == Format::Sqlite
                && t.options.get("database_type").and_then(|v| v.as_str()) != Some("duckdb");
            let mut add = |p: &str| {
                if let Ok(f) = paths::canonical(&project.resolve(p)) {
                    if f.starts_with(&root) && f.is_file() && !dirs.iter().any(|d| f.starts_with(d))
                    {
                        files.extend(sidecars(&f, sqlite));
                        files.push(f);
                    }
                }
            };
            if let Some(p) = &t.source.path {
                add(p);
            }
            if let (Format::Sqlite, Some(d)) = (t.format, &t.source.db) {
                add(d);
            }
        }
        let list = |v: &[PathBuf], slash: bool| -> Result<String> {
            v.iter()
                .map(|p| {
                    let s = p
                        .to_str()
                        .ok_or_else(|| Error::Invalid("project paths must be UTF-8".into()))?;
                    let sep = std::path::MAIN_SEPARATOR;
                    Ok(if slash && !s.ends_with(sep) {
                        quote_lit(&format!("{s}{sep}"))
                    } else {
                        quote_lit(s)
                    })
                })
                .collect::<Result<Vec<_>>>()
                .map(|v| v.join(", "))
        };
        engine.exec(&format!(
            "SET allowed_directories=[{}]; SET allowed_paths=[{}]; \
             SET enable_external_access=false; SET lock_configuration=true",
            list(&dirs, true)?,
            list(&files, false)?
        ))?;
        engine.allowed = dirs;
        engine.allowed_files = files;
        // Registration runs on the locked catalog, like every later import in a session.
        let errs = engine.register_project_tables(project);
        Ok((engine, errs))
    }

    /// Restricted engine for inspecting user-chosen import sources: extension autoload and
    /// autoinstall off, persistent secrets off, and file access limited to `paths` (plus their
    /// `.wal` files). `extensions` are loaded before access is restricted. The configuration is
    /// locked, and external access is off. The extensions are a closed list of local scanners
    /// ([`LocalExtension`]): nothing here can load `httpfs`, `postgres`, `mysql` or any other
    /// network extension, under any spelling. URL and database sources use [`remote`].
    pub fn open_inspection(paths: &[&Path], extensions: &[LocalExtension]) -> Result<Engine> {
        Self::open_inspection_with(paths, extensions, &EngineConfig::default())
    }

    /// Open a restricted inspection engine. Only `cfg.sqlite_extension_dir` is honoured;
    /// other runtime settings use defaults. Inspection limits
    /// still apply. Extensions such as `excel` are downloaded while the engine opens, even for a
    /// local file.
    pub fn open_inspection_with(
        paths: &[&Path],
        extensions: &[LocalExtension],
        cfg: &EngineConfig,
    ) -> Result<Engine> {
        if extensions.contains(&LocalExtension::Sqlite) {
            crate::refuse_database_connections()?;
        }
        let names: Vec<&str> = extensions.iter().map(|e| e.name()).collect();
        Self::inspection(paths, &names, false, cfg)
    }

    /// Restricted engine for URL and database-server sources: network reads, no local file
    /// access, locked configuration. Pass `httpfs` (and any format extension) in `extensions`.
    ///
    /// **Crate-private, and never returned or lent outside this crate.** The typed operations in
    /// [`remote`] open it, run only engine-generated SQL on it and drop it before they return;
    /// there is no public function, type or closure that hands out a network-enabled `Engine`,
    /// `Conn` or `ConnRef`.
    ///
    /// **Engine-generated SQL only; never run untrusted SQL here.** Network reads need external
    /// access, which DuckDB cannot combine with refusing `INSTALL x FROM 'https://...'` or a
    /// `LOAD` of a downloaded file. Configuration changes are locked and the default extension
    /// repository is neutralised, but that is not a sandbox for untrusted SQL.
    pub(crate) fn open_network(extensions: &[&str]) -> Result<Engine> {
        Self::inspection(&[], extensions, true, &EngineConfig::default())
    }

    fn inspection(
        paths: &[&Path],
        extensions: &[&str],
        network: bool,
        cfg: &EngineConfig,
    ) -> Result<Engine> {
        let policy = if network {
            PathPolicy::Network
        } else {
            PathPolicy::Files
        };
        let mut engine = Self::from_conn(Connection::open_in_memory().map_err(emap)?, cfg, policy)?;
        engine.network = network;
        // An inspection engine may read only its sources: it reads text in place and never
        // writes a snapshot (the project catalog builds those inside its own `.cache`).
        engine.snapshots = false;
        engine.exec(
            "SET autoinstall_known_extensions=false; SET autoload_known_extensions=false; \
             SET allow_persistent_secrets=false; SET allow_unredacted_secrets=false; \
             SET allow_community_extensions=false",
        )?;
        engine.configure(&EngineConfig::default(), None)?;
        for ext in extensions {
            // A failure is cached; callers that need the extension report it, others fall back.
            let _ = engine.ensure_ext(ext);
        }
        // Everything this inspection needs is loaded; make the directory read-only (an error
        // here fails the open instead of leaving it writable).
        engine.ext_guard.set_writable(false)?;
        engine
            .installs_closed
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut files = vec![];
        let mut allowed_files = vec![];
        for p in paths {
            let f = paths::canonical(p)?;
            let s = f
                .to_str()
                .ok_or_else(|| Error::Invalid("source path must be UTF-8".into()))?
                .to_string();
            for side in sidecars(&f, extensions.contains(&"sqlite")) {
                files.push(quote_lit(&side.to_string_lossy()));
                allowed_files.push(side);
            }
            // DuckDB checks the literal glob expression before expanding it. Permit
            // only the escaped expression for this already canonical, approved file.
            let pattern = snapshot::reader_pattern(&s);
            if pattern != s {
                files.push(quote_lit(&pattern));
            }
            files.push(quote_lit(&s));
            allowed_files.push(f);
        }
        // Kalq's own file readers (`allows_path`) see the same list DuckDB is given.
        engine.allowed_files = allowed_files;
        if network {
            // Network inspection keeps external access, so DuckDB cannot refuse an INSTALL
            // outright. Point the default repository at a path inside the (read-only) private
            // directory so a plain `INSTALL x` has nothing to fetch. An explicit
            // `INSTALL x FROM 'https://...'` cannot be prevented: this engine runs
            // engine-generated SQL only.
            let repo = engine.ext_guard.path().join("no-repository");
            engine.exec(&format!(
                "SET custom_extension_repository={}",
                quote_lit(repo.to_str().ok_or_else(|| {
                    Error::Invalid("temporary directory path must be UTF-8".into())
                })?)
            ))?;
        }
        let restrict = if network {
            // Network reads need external access, and with external access on DuckDB ignores
            // the allowed lists. Turn the local file system off instead.
            "SET disabled_filesystems='LocalFileSystem'; ".to_string()
        } else {
            "SET enable_external_access=false; ".into()
        };
        engine.exec(&format!(
            "SET allowed_directories=[]; SET allowed_paths=[{}]; {restrict}\
             SET lock_configuration=true",
            files.join(", ")
        ))?;
        Ok(engine)
    }

    /// The canonical project root of the locked project catalog (`None` for every other engine).
    pub(crate) fn project_root(&self) -> Option<&PathBuf> {
        match &self.policy {
            PathPolicy::Rooted(root) => Some(root),
            _ => None,
        }
    }

    /// Whether this engine may read `path` with a file reader of Kalq's own, and whether the
    /// project catalog may read it: always true on an unlocked test engine, never on the network
    /// engine, and only the files and folders it was opened with on the others.
    pub fn allows_path(&self, path: &Path) -> bool {
        match &self.policy {
            #[cfg(any(test, feature = "unlocked-engines"))]
            PathPolicy::Unrestricted => return true,
            PathPolicy::Network => return false,
            PathPolicy::Files | PathPolicy::Rooted(_) => {}
        }
        match paths::canonical(path) {
            Ok(p) => {
                self.allowed.iter().any(|d| p.starts_with(d)) || self.allowed_files.contains(&p)
            }
            Err(_) => false,
        }
    }

    #[cfg(any(test, feature = "unlocked-engines"))]
    fn configure_project(&self, project: &Project, cfg: &EngineConfig, cache: &Path) -> Result<()> {
        let mut cfg = cfg.clone();
        if cfg.timezone.is_none() {
            cfg.timezone = Some(project.timezone().to_string());
        }
        self.configure(&cfg, Some(cache))
    }

    fn register_project_tables(&self, project: &Project) -> Vec<RegistrationFailure> {
        if self.project_root().is_some() {
            // The project catalog binds tables only once its configuration is locked.
            let locked = self
                .query("SELECT current_setting('lock_configuration')")
                .ok()
                .and_then(|r| r.rows.first().and_then(|r| r[0].as_bool()));
            if locked != Some(true) {
                return project
                    .tables
                    .iter()
                    .map(|t| RegistrationFailure {
                        schema: t.schema.clone(),
                        name: t.name.clone(),
                        error: Error::Invalid("project catalog is not locked".into()),
                    })
                    .collect();
            }
        }
        let failures: Vec<RegistrationFailure> = project
            .tables
            .iter()
            .filter_map(|table| {
                // The link check ran once for the whole pass (open_locked).
                self.register_checked(project, table)
                    .err()
                    .map(|error| RegistrationFailure {
                        schema: table.schema.clone(),
                        name: table.name.clone(),
                        error,
                    })
            })
            .collect();
        self.remember_unloaded(&failures);
        failures
    }

    /// Test-only: look for links that lead out of the project on this system too (the checks
    /// are on for Windows only). Lets Mac and Linux tests prove that registering a table runs
    /// the check of the way to its file.
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub fn set_link_checks(&self, on: bool) {
        self.link_checks
            .store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// The table now loads or is gone: its earlier failure at opening must not be reported any
    /// more. Called when a table registers successfully, and by whoever drops one.
    pub fn forget_unloaded(&self, schema: Option<&str>, name: &str) {
        let mut v = self.unloaded.lock().unwrap_or_else(|p| p.into_inner());
        v.retain(|(s, n, _)| {
            !(n.eq_ignore_ascii_case(name)
                && s.as_deref().map(str::to_lowercase) == schema.map(str::to_lowercase))
        });
    }

    /// Windows only, once per opening: one walk through the data folder. A link or junction that
    /// leads outside the project or cannot be followed refuses the opening (see
    /// `paths::outward_link` for why and for what it cannot see). A folder that could not be
    /// looked into is named in a warning and is no reason to refuse: the way to each table's file
    /// is checked on its own when the table is registered. On other systems DuckDB resolves
    /// links itself and this does nothing.
    fn check_links(&self, root: &Path, data: &Path) -> Result<()> {
        if self.link_checks.load(std::sync::atomic::Ordering::SeqCst) {
            let scan = paths::outward_link(root, data);
            if let Some(sentence) = scan.problem {
                return Err(Error::Plain(sentence));
            }
            for folder in scan.unreadable {
                self.state.lock().unwrap().warnings.push(format!(
                    "Kalq could not look inside the folder '{}', so it could not check it for links that lead outside the project; a table whose file lies there is still checked on its own.",
                    folder.display()
                ));
            }
        }
        Ok(())
    }

    fn remember_unloaded(&self, failures: &[RegistrationFailure]) {
        *self.unloaded.lock().unwrap_or_else(|p| p.into_inner()) = failures
            .iter()
            .map(|f| (f.schema.clone(), f.name.clone(), f.error.to_string()))
            .collect();
    }

    /// DuckDB says "Table with name X does not exist" for a table that is in the project but
    /// could not be loaded (a moved file, a path that is refused). Say that instead.
    fn explain_unloaded(&self, error: Error) -> Error {
        let lower = match &error {
            Error::Engine(message) => message.to_lowercase(),
            _ => return error,
        };
        let unloaded = self.unloaded.lock().unwrap_or_else(|p| p.into_inner());
        for (schema, name, reason) in unloaded.iter() {
            let n = name.to_lowercase();
            let needle = format!("table with name {n} does not exist");
            if !lower.contains(&needle) {
                continue;
            }
            // The namespace counts: a failed `s.t` explains `s.t` only, and a failed `t` in the
            // default namespace does not explain a missing `other.t`.
            let named_in_schema = |s: &str| {
                let s = s.to_lowercase();
                lower.contains(&format!("{s}.{n}")) || lower.contains(&format!("\"{s}\".\"{n}\""))
            };
            let qualified_elsewhere =
                lower.contains(&format!(".{n}")) || lower.contains(&format!(".\"{n}\""));
            let same_namespace = match schema {
                Some(s) => named_in_schema(s),
                None => !qualified_elsewhere,
            };
            if same_namespace {
                return Error::Plain(format!(
                    "table '{name}' could not be loaded when the project was opened, because: {reason}"
                ));
            }
        }
        error
    }

    /// Standalone in-memory engine with no project, behind the same test-only `cfg(test)` /
    /// `unlocked-engines` gate as `open`. Unlocked: SQL run
    /// here can still `SET`/`RESET` extension settings or `LOAD` a path. Untrusted SQL belongs on
    /// `open_locked`.
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub fn open_memory() -> Result<Engine> {
        Self::open_memory_with(&EngineConfig::default())
    }

    /// Open a standalone engine with explicit runtime settings. Test-only, behind the same
    /// `cfg(test)` / `unlocked-engines` gate as `open`.
    ///
    /// **Unlocked engine.** SQL run here can `SET`/`RESET` extension settings, `LOAD '<path>'`
    /// a file, or `INSTALL` an extension (into this engine's private directory, unless that SQL first repoints `extension_directory`). Use it only for
    /// trusted SQL; untrusted or saved SQL belongs on `open_locked`.
    #[cfg(any(test, feature = "unlocked-engines"))]
    pub fn open_memory_with(cfg: &EngineConfig) -> Result<Engine> {
        let e = Engine::from_conn(
            Connection::open_in_memory().map_err(emap)?,
            cfg,
            PathPolicy::Unrestricted,
        )?;
        e.configure(cfg, None)?;
        Ok(e)
    }

    fn from_conn(conn: Connection, _cfg: &EngineConfig, policy: PathPolicy) -> Result<Engine> {
        // Every engine connection is created here. Implicit extension autoload/autoinstall
        // would download or load sqlite_scanner from the DuckDB user cache, bypassing the
        // sha256 pin. Extensions load only explicitly (`ensure_sqlite`).
        // Autoload settings alone do not stop `ATTACH ... (TYPE sqlite)` from loading a known
        // extension out of the extension directory, so `extension_directory` is also pointed at
        // an engine-owned, empty, private directory (see `ExtGuard`), never `$HOME/.duckdb`.
        // Explicit `LOAD '<path>'` of the verified private copy is unaffected.
        let guard = extensions::ExtGuard::create()?;
        conn.execute_batch(&format!(
            "SET autoinstall_known_extensions=false; SET autoload_known_extensions=false; \
             SET allow_community_extensions=false; SET allow_unsigned_extensions=false; \
             SET extension_directory={};",
            quote_lit(guard.path().to_str().ok_or_else(|| {
                Error::Invalid("temporary directory path must be UTF-8".into())
            })?)
        ))
        .map_err(emap)?;
        let interrupt = conn.interrupt_handle();
        Ok(Engine {
            #[cfg(feature = "db-connect")]
            sqlite_extension_dir: _cfg.sqlite_extension_dir.clone(),
            conn: Mutex::new(conn),
            interrupt,
            tables: Mutex::new(vec![]),
            state: Mutex::new(register::State::default()),
            #[cfg(feature = "db-connect")]
            attach_lock: Mutex::new(()),
            policy,
            allowed: vec![],
            allowed_files: vec![],
            snapshots: true,
            ext_guard: Arc::new(guard),
            network: false,
            installs_closed: std::sync::atomic::AtomicBool::new(false),
            unloaded: Mutex::new(vec![]),
            link_checks: std::sync::atomic::AtomicBool::new(cfg!(windows)),
        })
    }

    fn configure(&self, cfg: &EngineConfig, cache: Option<&std::path::Path>) -> Result<()> {
        if let Some(t) = cfg.threads {
            self.exec(&format!("SET threads TO {}", t.max(1)))?;
        }
        match &cfg.memory_limit {
            Some(m) => self.exec(&format!("SET memory_limit = {}", quote_lit(m)))?,
            None => {
                // DuckDB defaults to 80% of RAM, which swaps on small machines.
                // DuckDB's default is 80%, so 30% of RAM = default * 3/8.
                let cur = self.query("SELECT current_setting('memory_limit')")?;
                if let Some(b) = cur
                    .rows
                    .first()
                    .and_then(|r| r[0].as_str())
                    .and_then(parse_size)
                {
                    let mb = ((b * 3.0 / 8.0) / 1e6).max(256.0) as u64;
                    self.exec(&format!("SET memory_limit = '{mb}MB'"))?;
                }
            }
        }
        let tz = cfg.timezone.as_deref().unwrap_or("UTC");
        self.exec(&format!("SET TimeZone = {}", quote_lit(tz)))?;
        if let Some(p) = cfg.preserve_insertion_order {
            self.exec(&format!("SET preserve_insertion_order = {p}"))?;
        }
        let tmp = cfg
            .temp_directory
            .clone()
            .or_else(|| cache.map(|c| c.join("tmp")))
            .unwrap_or_else(|| std::env::temp_dir().join("kalq-spill"));
        std::fs::create_dir_all(&tmp)?;
        self.exec(&format!(
            "SET temp_directory = {}",
            quote_lit(&tmp.to_string_lossy())
        ))?;
        Ok(())
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Run `f` with the underlying DuckDB connection (appenders, scalar-function registration).
    /// The connection lock is held for the duration of `f`, which must not call back into the engine.
    pub fn with_connection<R>(&self, f: impl FnOnce(&ConnRef<'_>) -> R) -> R {
        let guard = self.conn();
        f(&ConnRef(&guard, &self.ext_guard))
    }

    /// Open a cloned DuckDB connection sharing the same in-memory/attached database catalog so
    /// read-only queries can execute concurrently without blocking the main connection mutex.
    pub fn read_conn(&self) -> Result<Conn> {
        let cloned = self.conn().try_clone().map_err(emap)?;
        Ok(Conn(cloned, Arc::clone(&self.ext_guard)))
    }

    /// Cancel the currently running query (callable from any thread).
    pub fn interrupt(&self) {
        self.interrupt.interrupt();
    }

    pub fn interrupt_handle(&self) -> Arc<InterruptHandle> {
        self.interrupt.clone()
    }

    /// Execute a statement that returns no rows.
    pub fn exec(&self, sql: &str) -> Result<()> {
        self.conn().execute_batch(sql).map_err(emap)
    }

    pub(crate) fn set_registered(&self, t: &TableDef) {
        self.forget_unloaded(t.schema.as_deref(), &t.name);
        let mut v = self.tables.lock().unwrap_or_else(|p| p.into_inner());
        v.retain(|r| {
            !(r.name.eq_ignore_ascii_case(&t.name)
                && r.schema.as_deref().map(str::to_lowercase)
                    == t.schema.as_deref().map(str::to_lowercase))
        });
        v.push(RegisteredTable {
            name: t.name.clone(),
            schema: t.schema.clone(),
            format: t.format,
        });
    }

    /// Register (or replace) one table as a view.
    /// Database view replacement is atomic and requires no active SQL transaction.
    ///
    /// On Unix, locked and inspection engines refuse database files with multiple hard
    /// links. Database files must be regular, readable and have the requested format header.
    pub fn register_table(&self, project: &Project, t: &TableDef) -> Result<()> {
        // No walk through the data folder here (that happens once per opening): the way to this
        // table's own file is checked in `register::register`.
        self.register_checked(project, t)
    }

    fn register_checked(&self, project: &Project, t: &TableDef) -> Result<()> {
        register::register(self, project, t)?;
        self.set_registered(t);
        Ok(())
    }

    /// Text columns this engine converted to dates when it registered `schema.name`, with the
    /// order used (see [`DateOrder`]). Empty when none were converted.
    pub fn date_columns(&self, schema: Option<&str>, name: &str) -> Vec<DateColumn> {
        self.state
            .lock()
            .unwrap()
            .dates
            .get(&register::table_key(schema, name))
            .cloned()
            .unwrap_or_default()
    }

    /// Drain non-fatal import conversion warnings for the caller to display.
    pub fn take_warnings(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().warnings)
    }

    pub fn tables(&self) -> Vec<RegisteredTable> {
        self.tables
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn query(&self, sql: &str) -> Result<QueryResult> {
        let conn = self.conn();
        query_on(conn, sql).map_err(|e| self.explain_unloaded(e))
    }

    /// Like [`Engine::query`], but only for exactly one read statement as DuckDB parses it
    /// ([`check_single_read_on`]); anything else is refused before DuckDB prepares, so no other
    /// statement runs. The check and the run hold the same connection lock. Every path that
    /// runs checked (read-only, saved or untrusted) SQL uses this or [`Engine::check_single_read`].
    pub fn query_checked(&self, sql: &str) -> Result<QueryResult> {
        let conn = self.conn();
        check_single_read_raw(&conn, sql).map_err(|e| self.explain_unloaded(e))?;
        query_on(conn, sql).map_err(|e| self.explain_unloaded(e))
    }

    /// [`Engine::query_limit`] through [`Engine::query_checked`]: the wrapped string, which is
    /// what runs, is the one checked.
    pub fn query_limit_checked(&self, sql: &str, n: usize) -> Result<QueryResult> {
        let s = sql.trim().trim_end_matches(';').trim();
        self.query_checked(&format!("SELECT * FROM ({s}) AS __kalq_q LIMIT {n}"))
    }

    /// [`check_single_read_on`] on this engine's connection, for code that embeds checked SQL
    /// in a statement of its own (a temporary view, `COPY (...) TO`).
    pub fn check_single_read(&self, sql: &str) -> Result<()> {
        check_single_read_raw(&self.conn(), sql)
    }
}

fn query_on(conn: MutexGuard<'_, Connection>, sql: &str) -> Result<QueryResult> {
    let mut stmt = conn.prepare(sql).map_err(emap)?;
    let arrow = stmt.query_arrow([]).map_err(emap)?;
    let schema = arrow.get_schema();
    let batches: Vec<RecordBatch> = arrow.collect();
    drop(stmt);
    drop(conn);
    // An interrupted query yields a short/empty stream in some versions; the
    // error surfaces from `query_arrow` in others. Nothing further to check.
    let columns = schema
        .fields()
        .iter()
        .map(|f| Column {
            name: f.name().clone(),
            ty: arrow_type_name(f.data_type()),
        })
        .collect();
    let rows = batches_to_rows(&batches);
    Ok(QueryResult {
        columns,
        rows,
        schema,
        batches,
    })
}

impl Engine {
    /// Stream Arrow batches to `f` without materialising the full result.
    /// Holds the connection lock for the duration; `f` must not call back into the engine.
    pub fn stream_arrow<F>(&self, sql: &str, mut f: F) -> Result<SchemaRef>
    where
        F: FnMut(&SchemaRef, &RecordBatch) -> Result<()>,
    {
        let conn = self.conn();
        let mut stmt = conn.prepare(sql).map_err(emap)?;
        let arrow = stmt.query_arrow([]).map_err(emap)?;
        let schema = arrow.get_schema();
        for b in arrow {
            f(&schema, &b)?;
        }
        Ok(schema)
    }

    /// Run `sql` returning at most `n` rows.
    pub fn query_limit(&self, sql: &str, n: usize) -> Result<QueryResult> {
        let s = sql.trim().trim_end_matches(';').trim();
        self.query(&format!("SELECT * FROM ({s}) AS __kalq_q LIMIT {n}"))
    }

    pub fn explain(&self, sql: &str) -> Result<String> {
        let s = sql.trim().trim_end_matches(';');
        let r = self.query(&format!("EXPLAIN {s}"))?;
        Ok(r.rows
            .iter()
            .filter_map(|row| row.last().and_then(|v| v.as_str()).map(str::to_owned))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Describe a registered table (by name; schema is looked up from the registry).
    pub fn describe(&self, table: &str) -> Result<TableInfo> {
        let schema = self
            .tables()
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(table))
            .and_then(|t| t.schema);
        self.describe_in(schema.as_deref(), table)
    }

    pub fn describe_in(&self, schema: Option<&str>, table: &str) -> Result<TableInfo> {
        let cols = self
            .table_columns(schema, table)
            .ok_or_else(|| Error::NotFound(format!("table '{table}'")))?;
        let (rs, rt) = self.resolve_name(schema, table)?;
        let fq = format!("{}.{}", quote_ident(&rs), quote_ident(&rt));
        let n = self.query(&format!("SELECT COUNT(*) FROM {fq}"))?;
        let row_count = n
            .rows
            .first()
            .and_then(|r| r.first())
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Ok(TableInfo {
            name: rt,
            schema: schema.map(str::to_owned),
            columns: cols
                .into_iter()
                .map(|(name, ty)| Column { name, ty })
                .collect(),
            row_count,
        })
    }

    /// Resolve the real (schema, table) names case-insensitively.
    fn resolve_name(&self, schema: Option<&str>, table: &str) -> Result<(String, String)> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT table_schema, table_name FROM information_schema.tables \
                 WHERE table_catalog = current_database() \
                 AND lower(table_schema) = lower(?) AND lower(table_name) = lower(?) LIMIT 1",
            )
            .map_err(emap)?;
        let mut rows = stmt
            .query([schema.unwrap_or("main"), table])
            .map_err(emap)?;
        match rows.next().map_err(emap)? {
            Some(r) => Ok((r.get(0).map_err(emap)?, r.get(1).map_err(emap)?)),
            None => Err(Error::NotFound(format!("table '{table}'"))),
        }
    }

    /// Columns `(name, type)` of a table/view; schema defaults to `main`.
    /// Table, schema and (callers' column) matching is case-insensitive.
    pub fn table_columns(
        &self,
        schema: Option<&str>,
        table: &str,
    ) -> Option<Vec<(String, String)>> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT column_name, data_type FROM information_schema.columns \
                 WHERE table_catalog = current_database() \
                 AND lower(table_schema) = lower(?) AND lower(table_name) = lower(?) \
                 ORDER BY ordinal_position",
            )
            .ok()?;
        let rows = stmt
            .query_map([schema.unwrap_or("main"), table], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .ok()?;
        let v: Vec<_> = rows.filter_map(|r| r.ok()).collect();
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    }
}

// The engine feature forwards to core, but core can also be enabled independently.
// Dispatch must refuse whenever this engine has no compiled connector arms.
fn refuse_database(table: &TableDef) -> Result<()> {
    if !cfg!(feature = "db-connect") && kalq_core::database_source(table) {
        return Err(Error::DatabaseUnavailable);
    }
    kalq_core::refuse_database(table)
}

fn refuse_database_connections() -> Result<()> {
    if !cfg!(feature = "db-connect") {
        return Err(Error::DatabaseUnavailable);
    }
    kalq_core::refuse_database_connections()
}
