//! kalq-core: project model (`project.yaml`), shared error type, atomic writes.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const PROJECT_FILE: &str = "project.yaml";

/// Shared error type for all kalq crates.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{DATABASE_UNAVAILABLE}")]
    DatabaseUnavailable,
    #[error("io error: {0}")]
    Io(std::io::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("engine error: {0}")]
    Engine(String),
    #[error("invalid project: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("cancelled")]
    Cancelled,
    /// A sentence Kalq wrote for a person (a path that is too long, a link that leads out of
    /// the project, a table that could not be loaded). Shown as it is, with no prefix.
    #[error("{0}")]
    Plain(String),
}

impl From<std::io::Error> for Error {
    /// A refusal made by [`paths`] is Kalq's own sentence and gets no "io error:" in front of
    /// it; every other I/O failure keeps the prefix.
    fn from(e: std::io::Error) -> Self {
        if paths::is_refusal(&e) {
            Error::Plain(e.to_string())
        } else {
            Error::Io(e)
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// The stack Kalq's programs give their work: 8 MiB, what Mac and Linux give a main thread.
/// Windows gives 1 MiB, which the deepest commands (and every test build, which has no
/// optimisation) overflow.
pub const MAIN_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Run `work` (the whole of a program's `main`) in a thread with [`MAIN_STACK_BYTES`] and
/// return its result. The thread is named `main`, so a panic message reads as before; a panic
/// ends the process with exit code 101 as a panic in the real main thread does; `exit` calls
/// inside `work` end the process as before; Ctrl+C is handled by whatever `work` installs.
pub fn run_on_big_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let spawned = std::thread::Builder::new()
        .name("main".into())
        .stack_size(MAIN_STACK_BYTES)
        .spawn(work);
    match spawned {
        Ok(handle) => match handle.join() {
            Ok(value) => value,
            // The panic message was printed by the panic hook in the thread.
            Err(_) => std::process::exit(101),
        },
        Err(e) => {
            eprintln!("error: could not start the main thread: {e}");
            std::process::exit(1);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    #[default]
    Csv,
    Tsv,
    Parquet,
    Json,
    Ndjson,
    Xlsx,
    Arrow,
    #[serde(alias = "sqlite3", alias = "duckdb")]
    Sqlite,
    #[serde(alias = "postgresql")]
    Postgres,
    Mysql,
    HttpJson,
}

impl Format {
    pub fn from_extension(ext: &str) -> Option<Format> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "csv" | "txt" => Format::Csv,
            "tsv" | "tab" => Format::Tsv,
            "parquet" | "pq" => Format::Parquet,
            "json" => Format::Json,
            "ndjson" | "jsonl" => Format::Ndjson,
            "xlsx" | "xlsm" => Format::Xlsx,
            "arrow" | "ipc" | "feather" => Format::Arrow,
            "sqlite" | "sqlite3" | "db" => Format::Sqlite,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Source {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableDef {
    pub name: String,
    pub source: Source,
    #[serde(default)]
    pub format: Format,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, serde_json::Value>,
    /// Optional file namespace (DuckDB schema) the table lives in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Syntax {
    #[default]
    Excel,
    Sql,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormulaDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub expr: String,
    #[serde(default)]
    pub syntax: Syntax,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartDef {
    pub name: String,
    pub spec_path: String,
}

/// A named, persistent SQL view (`views:` in `project.yaml`), registered in the engine on open.
/// Views are chart/notebook sources: a notebook result saved as a view shows up next to the tables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDef {
    pub name: String,
    pub sql: String,
}

/// How a numeric column is *displayed* (never changes the data).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FormatKind {
    #[default]
    Number,
    Currency,
    Percent,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnFormat {
    #[serde(default)]
    pub kind: FormatKind,
    /// Fraction digits (`None`: 2 for currency, up to 4 otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Thousands separators.
    #[serde(default = "default_true")]
    pub thousands: bool,
    /// ISO 4217 code for `currency` (default `USD`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelationshipEnd {
    pub table: String,
    pub column: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Relationship {
    #[serde(default)]
    pub id: String,
    pub from: RelationshipEnd,
    pub to: RelationshipEnd,
    #[serde(default = "d_card")]
    pub cardinality: String,
    #[serde(default = "d_cf")]
    pub cross_filter: String,
    #[serde(default = "d_true")]
    pub active: bool,
    #[serde(default)]
    pub detected: bool,
    /// Optional role name for role-playing dimensions (e.g. `ship_date` on `dim_date`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// A named, declarative data-cleansing query (`queries:` in `project.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryDef {
    pub name: String,
    pub source: String,
    #[serde(default)]
    pub materialize: bool,
    #[serde(default)]
    pub steps: Vec<serde_json::Value>,
}

/// A first-class semantic measure (`measures:` in `project.yaml`; see ADR-0007).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasureDef {
    pub name: String,
    pub table: String,
    pub formula: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ColumnFormat>,
}
fn d_card() -> String {
    "many_to_one".into()
}
fn d_cf() -> String {
    "single".into()
}
fn d_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ModelPosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<Relationship>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_layout: BTreeMap<String, ModelPosition>,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub tables: Vec<TableDef>,
    #[serde(default)]
    pub formulas: Vec<FormulaDef>,
    #[serde(default)]
    pub charts: Vec<ChartDef>,
    /// Saved SQL views (notebook results promoted to named sources).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<ViewDef>,
    /// Power Query-style cleansing pipelines (`queries:` in `project.yaml`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queries: Vec<QueryDef>,
    /// Semantic measures evaluated in chart/dashboard filter context (ADR-0007).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measures: Vec<MeasureDef>,
    /// IANA time zone for the engine session (`SET TimeZone`); `None` means UTC. Fixed per project
    /// so calendar functions give the same answer on every machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Per-table, per-column display formats: `formats: {Sales: {Amount: {kind: currency}}}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub formats: BTreeMap<String, BTreeMap<String, ColumnFormat>>,
    /// Directory the project was loaded from (not serialised).
    #[serde(skip)]
    pub dir: PathBuf,
}

fn default_version() -> u32 {
    1
}

/// How often and how long a save waits for a file that somebody else holds open (Windows
/// only): 10 tries, 100 ms apart, about a second in all.
const SAVE_TRIES: u32 = 10;
const SAVE_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// Windows refuses to replace a file that another program has open: "Access is denied"
/// (os error 5) or "being used by another process" (os error 32, a sharing violation). A
/// virus scanner or a sync program such as OneDrive holds a file like that for a moment. Only
/// these two errors, and only on Windows, count as "busy"; every other error is final at once.
fn is_busy(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5) | Some(32))
}

/// Run `op` until it succeeds, fails with an error that is not busy (returned at once), or
/// `tries` have been used up (the last busy error is returned). `wait` sleeps between tries.
fn retry_busy<T>(
    tries: u32,
    mut wait: impl FnMut(),
    busy: impl Fn(&std::io::Error) -> bool,
    mut op: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut attempt = 1;
    loop {
        match op() {
            Err(e) if busy(&e) && attempt < tries => {
                attempt += 1;
                wait();
            }
            other => return other,
        }
    }
}

/// Is the file there and marked read-only (write-protected)? On Windows that mark makes the
/// replacement fail with "Access is denied", and waiting does not help.
fn write_protected(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

/// The three plain sentences of a failed save.
fn protected_sentence(path: &Path) -> String {
    format!(
        "Kalq can't save '{}': the file is write-protected. Remove the write protection or save the project in another folder.",
        path.display()
    )
}

fn folder_sentence(dir: &Path) -> String {
    format!("You may not write in the folder '{}'.", dir.display())
}

fn unsure_sentence(path: &Path) -> String {
    format!(
        "Kalq couldn't save '{}'. Another program may have it open (a virus scanner, OneDrive), or you may not change it. Your old file is unchanged.",
        path.display()
    )
}

/// Write `bytes` to `path` atomically (temp file in the same dir + rename). If Windows
/// refuses the replacement with "access denied": a write-protected file is named as such at
/// once (no waiting); otherwise the save retries for about a second and then says only what is
/// certain. A folder in which the temp file cannot be made is named. The old file stays whole.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let dir = dir.unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = match tempfile::NamedTempFile::new_in(dir) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(Error::Plain(folder_sentence(dir)))
        }
        Err(e) => return Err(e.into()),
    };
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    let mut held = Some(tmp);
    let result = retry_busy(
        SAVE_TRIES,
        || std::thread::sleep(SAVE_WAIT),
        |e| is_busy(e) && !write_protected(path),
        || match held.take().expect("temp file").persist(path) {
            Ok(_) => Ok(()),
            Err(e) => {
                // Keep the temp file for the next try (or for its drop, which removes it).
                held = Some(e.file);
                Err(e.error)
            }
        },
    );
    match result {
        Ok(()) => Ok(()),
        Err(e) if is_busy(&e) && write_protected(path) => {
            Err(Error::Plain(protected_sentence(path)))
        }
        Err(e) if is_busy(&e) => Err(Error::Plain(unsure_sentence(path))),
        Err(e) => Err(e.into()),
    }
}

impl Project {
    pub fn new(name: impl Into<String>, dir: impl Into<PathBuf>) -> Project {
        Project {
            relationships: vec![],
            model_layout: BTreeMap::new(),
            name: name.into(),
            version: 1,
            tables: vec![],
            formulas: vec![],
            charts: vec![],
            views: vec![],
            queries: vec![],
            measures: vec![],
            timezone: None,
            formats: BTreeMap::new(),
            dir: dir.into(),
        }
    }

    /// Create a new project folder with an empty `project.yaml` and `data/`.
    pub fn init(dir: impl AsRef<Path>) -> Result<Project> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir.join("data"))?;
        if dir.join(PROJECT_FILE).exists() {
            return Err(Error::Invalid(format!(
                "{} already exists",
                dir.join(PROJECT_FILE).display()
            )));
        }
        let name = paths::canonical(dir)
            .ok()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "project".into());
        let p = Project::new(name, dir);
        p.save()?;
        Ok(p)
    }

    pub fn load(dir: impl AsRef<Path>) -> Result<Project> {
        let dir = dir.as_ref();
        let file = if dir.is_file() {
            dir.to_path_buf()
        } else {
            dir.join(PROJECT_FILE)
        };
        let text = fs::read_to_string(&file)
            .map_err(|e| Error::Invalid(format!("cannot read {}: {e}", file.display())))?;
        let mut p: Project = serde_yaml::from_str(&text)?;
        p.dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        p.validate()?;
        Ok(p)
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let text = serde_yaml::to_string(self)?;
        atomic_write(&self.dir.join(PROJECT_FILE), text.as_bytes())
    }

    pub fn validate(&self) -> Result<()> {
        for t in &self.tables {
            refuse_database(t)?;
        }
        let mut seen = std::collections::HashSet::new();
        for t in &self.tables {
            if t.name.trim().is_empty() {
                return Err(Error::Invalid("table with empty name".into()));
            }
            let key = (
                t.schema.clone().unwrap_or_default().to_lowercase(),
                t.name.to_lowercase(),
            );
            if !seen.insert(key) {
                return Err(Error::Invalid(format!("duplicate table '{}'", t.name)));
            }
            let s = &t.source;
            if s.path.is_none() && s.url.is_none() && s.db.is_none() {
                return Err(Error::Invalid(format!(
                    "table '{}' has no source (path|url|db)",
                    t.name
                )));
            }
        }
        Ok(())
    }

    /// Effective session time zone (default `UTC`).
    pub fn timezone(&self) -> &str {
        self.timezone.as_deref().unwrap_or("UTC")
    }

    /// Resolve a project-relative path.
    pub fn resolve(&self, rel: impl AsRef<Path>) -> PathBuf {
        let rel = rel.as_ref();
        if rel.is_absolute() {
            rel.to_path_buf()
        } else {
            self.dir.join(rel)
        }
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.dir.join(".cache")
    }

    pub fn table(&self, name: &str) -> Option<&TableDef> {
        self.tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }

    pub fn add_table(&mut self, t: TableDef) -> Result<()> {
        self.tables.push(t);
        if let Err(e) = self.validate() {
            self.tables.pop();
            return Err(e);
        }
        Ok(())
    }
}

/// Current UTC time as RFC 3339 (second precision), without extra deps.
pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_metadata_roundtrips_without_changing_legacy_yaml() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::init(d.path()).unwrap();
        let legacy = fs::read(d.path().join(PROJECT_FILE)).unwrap();
        let q = Project::load(d.path()).unwrap();
        assert!(q.relationships.is_empty());
        assert!(q.model_layout.is_empty());
        q.save().unwrap();
        assert_eq!(fs::read(d.path().join(PROJECT_FILE)).unwrap(), legacy);
        p.relationships = serde_json::from_value(serde_json::json!([{
            "id":"fact_dim", "from":{"table":"fact","column":"id"},
            "to":{"table":"dim","column":"id"}
        }]))
        .unwrap();
        p.model_layout
            .insert("fact".into(), ModelPosition { x: 42.0, y: 16.0 });
        p.save().unwrap();
        let q = Project::load(d.path()).unwrap();
        assert_eq!(p.relationships, q.relationships);
        assert_eq!(p.model_layout, q.model_layout);
    }

    #[test]
    #[cfg(unix)]
    fn review_symlink_clobber() {
        let d = tempfile::tempdir().unwrap();
        let victim = d.path().join("victim");
        fs::write(&victim, "safe").unwrap();
        std::os::unix::fs::symlink(
            &victim,
            d.path()
                .join(format!(".project.yaml.tmp.{}", std::process::id())),
        )
        .unwrap();
        Project::new("test", d.path()).save().unwrap();
        assert_eq!(fs::read_to_string(victim).unwrap(), "safe");
    }
    #[test]
    fn busy_retry_waits_only_for_busy_errors_and_stops_after_the_tries() {
        use std::io::{Error as E, ErrorKind};
        let busy = |e: &E| e.kind() == ErrorKind::PermissionDenied;
        // Busy twice, then fine: 3 calls, 2 waits.
        let (mut calls, mut waits) = (0, 0);
        let r = retry_busy(
            10,
            || waits += 1,
            busy,
            || {
                calls += 1;
                if calls < 3 {
                    Err(E::from(ErrorKind::PermissionDenied))
                } else {
                    Ok(calls)
                }
            },
        );
        assert_eq!((r.unwrap(), waits), (3, 2));
        // Busy forever: exactly 10 tries, 9 waits, the busy error comes back.
        let (mut calls, mut waits) = (0, 0);
        let r: std::io::Result<()> = retry_busy(
            10,
            || waits += 1,
            busy,
            || {
                calls += 1;
                Err(E::from(ErrorKind::PermissionDenied))
            },
        );
        assert!(r.is_err());
        assert_eq!((calls, waits), (10, 9));
        // Any other error is final at once.
        let (mut calls, mut waits) = (0, 0);
        let r: std::io::Result<()> = retry_busy(
            10,
            || waits += 1,
            busy,
            || {
                calls += 1;
                Err(E::from(ErrorKind::NotFound))
            },
        );
        assert!(r.is_err());
        assert_eq!((calls, waits), (1, 0));
    }

    #[test]
    fn only_the_two_windows_codes_count_as_busy_and_only_on_windows() {
        let denied = std::io::Error::from_raw_os_error(5);
        let sharing = std::io::Error::from_raw_os_error(32);
        let other = std::io::Error::from_raw_os_error(2);
        assert_eq!(is_busy(&denied), cfg!(windows));
        assert_eq!(is_busy(&sharing), cfg!(windows));
        assert!(!is_busy(&other));
    }

    /// Windows only: a program that holds the file open without allowing replacement.
    #[cfg(windows)]
    #[test]
    fn saving_over_an_open_file_waits_then_says_so_and_keeps_the_old_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("project.yaml");
        fs::write(&path, "old").unwrap();
        let holder = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let started = std::time::Instant::now();
        let err = atomic_write(&path, b"new").unwrap_err();
        assert!(started.elapsed() >= std::time::Duration::from_millis(800));
        let text = err.to_string();
        assert!(text.contains("Another program may have it open"), "{text}");
        assert!(text.contains("Your old file is unchanged."), "{text}");
        assert!(!text.contains("os error"), "{text}");
        drop(holder);
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        // No temp file is left behind.
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
        // Once the other program lets go, the same save works.
        atomic_write(&path, b"new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn the_three_save_sentences_are_exact() {
        let p = Path::new("C:/x/project.yaml");
        assert_eq!(
            protected_sentence(p),
            "Kalq can't save 'C:/x/project.yaml': the file is write-protected. Remove the write protection or save the project in another folder."
        );
        assert_eq!(
            folder_sentence(Path::new("C:/x")),
            "You may not write in the folder 'C:/x'."
        );
        assert_eq!(
            unsure_sentence(p),
            "Kalq couldn't save 'C:/x/project.yaml'. Another program may have it open (a virus scanner, OneDrive), or you may not change it. Your old file is unchanged."
        );
    }

    /// A folder that refuses a new file is named (on Unix, by its mode; skipped as root).
    #[cfg(unix)]
    #[test]
    fn a_folder_that_refuses_a_new_file_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("locked");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let probe = fs::File::create(dir.join("probe"));
        if probe.is_ok() {
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            return; // running as root: the folder cannot be made to refuse
        }
        let err = atomic_write(&dir.join("project.yaml"), b"x").unwrap_err();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(err.to_string(), folder_sentence(&dir));
    }

    /// Windows only: a write-protected file is named at once, without the second of waiting.
    #[cfg(windows)]
    #[test]
    fn saving_over_a_write_protected_file_says_so_at_once() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("project.yaml");
        fs::write(&path, "old").unwrap();
        let mut perm = fs::metadata(&path).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&path, perm).unwrap();
        let started = std::time::Instant::now();
        let err = atomic_write(&path, b"new").unwrap_err();
        let quick = started.elapsed() < std::time::Duration::from_millis(500);
        let mut perm = fs::metadata(&path).unwrap().permissions();
        perm.set_readonly(false);
        fs::set_permissions(&path, perm).unwrap();
        assert_eq!(err.to_string(), protected_sentence(&path));
        assert!(quick);
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    /// Windows only: the holder lets go during the retries, so the save succeeds.
    #[cfg(windows)]
    #[test]
    fn saving_succeeds_when_the_other_program_lets_go_within_a_second() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("project.yaml");
        fs::write(&path, "old").unwrap();
        let holder = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(holder);
        });
        atomic_write(&path, b"new").unwrap();
        t.join().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    }

    #[test]
    fn review_concurrent_writes() {
        let d = tempfile::tempdir().unwrap();
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let barrier = &barrier;
                    let path = d.path().join("project.yaml");
                    scope.spawn(move || {
                        let bytes = vec![b'a' + i; 1024 * 1024];
                        barrier.wait();
                        atomic_write(&path, &bytes)
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap().unwrap();
            }
        });
        let bytes = fs::read(d.path().join("project.yaml")).unwrap();
        assert_eq!(bytes.len(), 1024 * 1024);
        assert!(bytes.iter().all(|b| *b == bytes[0]));
    }

    fn tdef(name: &str, path: &str) -> TableDef {
        TableDef {
            name: name.into(),
            source: Source {
                path: Some(path.into()),
                ..Default::default()
            },
            format: Format::Csv,
            options: Default::default(),
            schema: None,
        }
    }

    #[test]
    fn init_creates_files() {
        let d = tempfile::tempdir().unwrap();
        let p = Project::init(d.path().join("proj")).unwrap();
        assert_eq!(p.name, "proj");
        assert!(d.path().join("proj/project.yaml").exists());
        assert!(d.path().join("proj/data").is_dir());
    }

    #[test]
    fn init_twice_fails() {
        let d = tempfile::tempdir().unwrap();
        Project::init(d.path()).unwrap();
        assert!(Project::init(d.path()).is_err());
    }

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::init(d.path()).unwrap();
        let mut t = tdef("Orders", "data/orders.csv");
        t.options.insert("delim".into(), serde_json::json!(";"));
        t.schema = Some("sales.csv".into());
        p.add_table(t).unwrap();
        p.formulas.push(FormulaDef {
            name: "total".into(),
            table: Some("Orders".into()),
            expr: "=SUM(Orders[Amount])".into(),
            syntax: Syntax::Excel,
        });
        p.charts.push(ChartDef {
            name: "c".into(),
            spec_path: "charts/c.json".into(),
        });
        p.save().unwrap();
        let q = Project::load(d.path()).unwrap();
        assert_eq!(q.tables, p.tables);
        assert_eq!(q.formulas, p.formulas);
        assert_eq!(q.charts, p.charts);
        assert_eq!(q.dir, d.path());
    }

    #[test]
    fn load_minimal_yaml_defaults() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join("project.yaml"),
            "name: x\ntables:\n  - name: t\n    source: {path: a.csv}\n",
        )
        .unwrap();
        let p = Project::load(d.path()).unwrap();
        assert_eq!(p.version, 1);
        assert_eq!(p.tables[0].format, Format::Csv);
        assert!(p.formulas.is_empty());
    }

    #[test]
    fn load_by_file_path() {
        let d = tempfile::tempdir().unwrap();
        Project::init(d.path()).unwrap();
        let p = Project::load(d.path().join("project.yaml")).unwrap();
        assert_eq!(p.dir, d.path());
    }

    #[test]
    fn load_missing_errors() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(Project::load(d.path()), Err(Error::Invalid(_))));
    }

    #[test]
    fn load_bad_yaml_errors() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("project.yaml"), "name: [unclosed").unwrap();
        assert!(Project::load(d.path()).is_err());
    }

    #[test]
    fn duplicate_tables_rejected() {
        let mut p = Project::new("p", ".");
        p.add_table(tdef("A", "a.csv")).unwrap();
        assert!(p.add_table(tdef("a", "b.csv")).is_err());
        assert_eq!(p.tables.len(), 1);
        let mut t = tdef("A", "b.csv");
        t.schema = Some("ns".into());
        p.add_table(t).unwrap();
    }

    #[test]
    fn missing_source_rejected() {
        let mut p = Project::new("p", ".");
        let mut t = tdef("A", "a.csv");
        t.source = Source::default();
        assert!(p.add_table(t).is_err());
    }

    #[test]
    fn empty_name_rejected() {
        let mut p = Project::new("p", ".");
        assert!(p.add_table(tdef(" ", "a.csv")).is_err());
    }

    #[test]
    fn main_work_runs_on_a_stack_bigger_than_windows_gives_a_main_thread() {
        fn deep(n: usize) -> usize {
            let buf = [0u8; 1024];
            let seen = std::hint::black_box(&buf);
            if n == 0 {
                seen[0] as usize
            } else {
                deep(n - 1) + seen[1] as usize
            }
        }
        // About 5 MiB of frames: more than the 1 MiB of a Windows main thread, less than 8 MiB.
        assert_eq!(run_on_big_stack(|| deep(5000)), 0);
        assert_eq!(
            run_on_big_stack(|| std::thread::current().name().map(String::from)),
            Some("main".to_string())
        );
    }

    #[test]
    fn resolve_paths() {
        let p = Project::new("p", "/tmp/proj");
        assert_eq!(
            p.resolve("data/a.csv"),
            PathBuf::from("/tmp/proj/data/a.csv")
        );
        assert_eq!(p.resolve("/abs/a.csv"), PathBuf::from("/abs/a.csv"));
        assert_eq!(p.cache_dir(), PathBuf::from("/tmp/proj/.cache"));
    }

    #[test]
    fn table_lookup_case_insensitive() {
        let mut p = Project::new("p", ".");
        p.add_table(tdef("Orders", "a.csv")).unwrap();
        assert!(p.table("orders").is_some());
        assert!(p.table("nope").is_none());
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        atomic_write(&f, b"one").unwrap();
        atomic_write(&f, b"two").unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "two");
        let n = fs::read_dir(d.path()).unwrap().count();
        assert_eq!(n, 1);
    }

    #[test]
    fn atomic_write_creates_parent_dirs() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x/y/a.txt");
        atomic_write(&f, b"hi").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"hi");
    }

    #[test]
    fn atomic_write_failure_keeps_original() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        atomic_write(&f, b"orig").unwrap();
        // target is a directory -> rename fails; temp must be cleaned
        let dir_target = d.path().join("sub");
        fs::create_dir(&dir_target).unwrap();
        fs::write(dir_target.join("k"), b"k").unwrap();
        assert!(atomic_write(&dir_target, b"x").is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), "orig");
        let leftovers: Vec<_> = fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn save_invalid_does_not_clobber() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::init(d.path()).unwrap();
        let before = fs::read_to_string(d.path().join("project.yaml")).unwrap();
        p.tables.push(tdef("A", "a.csv"));
        p.tables.push(tdef("A", "b.csv"));
        assert!(p.save().is_err());
        assert_eq!(
            fs::read_to_string(d.path().join("project.yaml")).unwrap(),
            before
        );
    }

    #[test]
    fn format_from_extension() {
        assert_eq!(Format::from_extension("CSV"), Some(Format::Csv));
        assert_eq!(Format::from_extension("jsonl"), Some(Format::Ndjson));
        assert_eq!(Format::from_extension("xlsx"), Some(Format::Xlsx));
        assert_eq!(Format::from_extension("zzz"), None);
    }

    #[test]
    fn format_serde_kebab() {
        let s = serde_yaml::to_string(&Format::HttpJson).unwrap();
        assert_eq!(s.trim(), "http-json");
        let f: Format = serde_yaml::from_str("ndjson").unwrap();
        assert_eq!(f, Format::Ndjson);
    }

    #[test]
    fn timezone_setting_roundtrips_and_defaults_to_utc() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::init(d.path()).unwrap();
        assert_eq!(p.timezone(), "UTC");
        assert!(!fs::read_to_string(d.path().join("project.yaml"))
            .unwrap()
            .contains("timezone"));
        p.timezone = Some("Asia/Tokyo".into());
        p.save().unwrap();
        let q = Project::load(d.path()).unwrap();
        assert_eq!(q.timezone(), "Asia/Tokyo");
    }

    #[test]
    fn column_formats_roundtrip_and_are_omitted_when_empty() {
        let d = tempfile::tempdir().unwrap();
        let mut p = Project::init(d.path()).unwrap();
        assert!(!fs::read_to_string(d.path().join("project.yaml"))
            .unwrap()
            .contains("formats"));
        p.formats.entry("Sales".into()).or_default().insert(
            "Amount".into(),
            ColumnFormat {
                kind: FormatKind::Currency,
                decimals: Some(2),
                thousands: true,
                currency: Some("EUR".into()),
            },
        );
        p.save().unwrap();
        let q = Project::load(d.path()).unwrap();
        let f = &q.formats["Sales"]["Amount"];
        assert_eq!(f.kind, FormatKind::Currency);
        assert_eq!(f.currency.as_deref(), Some("EUR"));
        assert_eq!(f.decimals, Some(2));
        let q2: Project =
            serde_yaml::from_str("name: x\nformats:\n  Sales:\n    Amount: {kind: currency}\n")
                .unwrap();
        assert!(
            q2.formats["Sales"]["Amount"].thousands,
            "thousands defaults to true"
        );
    }

    #[test]
    fn rfc3339_shape() {
        let s = now_rfc3339();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20") && s.ends_with('Z'));
    }
}

mod dashboard;
pub use dashboard::*;
pub mod paths;

/// Release-wide database-source refusal. Check before resolving any source location.
pub const DATABASE_UNAVAILABLE: &str =
    "Database connections are not available in Kalq 0.1; they arrive in a later version.";
/// Classify database sources independently of connector feature selection.
pub fn database_source(table: &TableDef) -> bool {
    matches!(
        table.format,
        Format::Sqlite | Format::Postgres | Format::Mysql
    ) || table.source.db.is_some()
        || table
            .source
            .path
            .iter()
            .chain(table.source.url.iter())
            .any(|s| database_uri(s))
}

pub fn refuse_database(table: &TableDef) -> Result<()> {
    if !cfg!(feature = "db-connect") && database_source(table) {
        return Err(Error::DatabaseUnavailable);
    }
    Ok(())
}

pub fn refuse_database_connections() -> Result<()> {
    if cfg!(feature = "db-connect") {
        Ok(())
    } else {
        Err(Error::DatabaseUnavailable)
    }
}

/// Identify database URIs without treating colon-containing local filenames as URIs.
pub fn database_uri(source: &str) -> bool {
    source.trim().split_once("://").is_some_and(|(scheme, _)| {
        matches!(
            scheme.to_ascii_lowercase().as_str(),
            "postgres" | "postgresql" | "mysql" | "sqlite" | "sqlite3" | "duckdb"
        )
    })
}

/// Detect a database suffix. URL query and fragment fields are not path components.
pub fn database_path(source: &str) -> bool {
    let source = source.trim();
    let path = if let Some((scheme, rest)) = source.split_once("://") {
        if matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "s3"
        ) {
            let rest = rest.split(['?', '#']).next().unwrap_or("");
            rest.find('/').map(|i| &rest[i..]).unwrap_or("")
        } else {
            source
        }
    } else {
        source
    };
    let suffix = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // A local name such as x.db?y retains its literal spelling, but is refused conservatively.
    matches!(
        suffix.split('?').next().unwrap_or(""),
        "db" | "db3" | "s3db" | "sl3" | "ddb" | "sqlite-bak" | "sqlite" | "sqlite3" | "duckdb"
    )
}
