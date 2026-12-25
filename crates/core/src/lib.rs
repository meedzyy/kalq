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
    Io(#[from] std::io::Error),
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
}

pub type Result<T> = std::result::Result<T, Error>;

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

/// Write `bytes` to `path` atomically (temp file in the same dir + rename).
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let dir = dir.unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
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
        let name = dir
            .canonicalize()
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
