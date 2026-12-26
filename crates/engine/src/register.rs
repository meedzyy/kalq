//! Registering project tables as DuckDB views (or tables for fallbacks).

use crate::{dates, emap, quote_ident, quote_lit, snapshot, Engine};
use duckdb::arrow::datatypes::{DataType, TimeUnit};
use kalq_core::{Error, Format, Project, Result, TableDef};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub(crate) struct State {
    /// Non-fatal type inference fallbacks awaiting caller disclosure.
    pub warnings: Vec<String>,
    /// extension name -> loaded ok
    exts: HashMap<String, std::result::Result<(), String>>,
    /// db source string -> alias
    #[cfg(feature = "db-connect")]
    attached: HashMap<String, String>,
    #[cfg(feature = "db-connect")]
    next_attach_id: u64,
    #[cfg(feature = "db-connect")]
    quarantined: std::collections::HashSet<String>,
    #[cfg(test)]
    #[cfg(feature = "db-connect")]
    fail_probe: bool,
    #[cfg(test)]
    #[cfg(feature = "db-connect")]
    fail_detach: bool,
    /// Columnar snapshots built (not reused) by this engine.
    pub snapshot_builds: usize,
    /// Whole-column date passes ([`dates::plan`] over at least one column) run by this engine.
    pub date_passes: usize,
    /// [`table_key`] -> text columns converted to dates at registration.
    pub dates: HashMap<String, Vec<dates::DateColumn>>,
}

/// Case-insensitive `schema.name` key for per-table registration records.
pub(crate) fn table_key(schema: Option<&str>, name: &str) -> String {
    format!(
        "{}\0{}",
        schema.unwrap_or("main").to_lowercase(),
        name.to_lowercase()
    )
}

fn record_dates(e: &Engine, t: &TableDef, cols: Vec<dates::DateColumn>) {
    let key = table_key(t.schema.as_deref(), &t.name);
    let mut st = e.state.lock().unwrap();
    if cols.is_empty() {
        st.dates.remove(&key);
    } else {
        st.dates.insert(key, cols);
    }
}

fn lit(v: &Value) -> Result<String> {
    Ok(match v {
        Value::String(s) => quote_lit(s),
        Value::Bool(b) => b.to_string().to_uppercase(),
        Value::Number(n) => n.to_string(),
        Value::Null => "NULL".into(),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(lit).collect::<Result<Vec<_>>>()?.join(", ")
        ),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| Ok(format!("{}: {}", quote_lit(k), lit(v)?)))
                .collect::<Result<Vec<_>>>()?
                .join(", ")
        ),
    })
}

/// Kalq-level table options that are never forwarded to DuckDB readers.
pub(crate) const READER_SKIP: &[&str] = &["types_checked", "snapshot"];

/// Kalq-level table options that are never forwarded to DuckDB readers but do change what a
/// table reads (so, unlike [`READER_SKIP`], they are part of a snapshot's key).
const KALQ_READ_OPTIONS: &[&str] = &[dates::DATE_ORDER_OPTION];

pub(crate) fn opt_args(t: &TableDef, skip: &[&str], defaults: &[(&str, &str)]) -> Result<String> {
    let mut out = String::new();
    for (k, v) in defaults {
        if !t.options.contains_key(*k) {
            out.push_str(&format!(", {k}={v}"));
        }
    }
    for (k, v) in &t.options {
        if skip.contains(&k.as_str()) || KALQ_READ_OPTIONS.contains(&k.as_str()) {
            continue;
        }
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(Error::Invalid(format!("bad option name '{k}'")));
        }
        out.push_str(&format!(", {k}={}", lit(v)?));
    }
    Ok(out)
}

/// Keep the descriptor alive through ATTACH. Restricted engines refuse hard links.
#[derive(Debug)]
#[cfg(feature = "db-connect")]
struct DatabaseFile {
    path: std::path::PathBuf,
    file: std::fs::File,
}

#[cfg(feature = "db-connect")]
impl DatabaseFile {
    fn check_header(&self, ty: &str) -> Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = self.file.try_clone()?;
        f.seek(SeekFrom::Start(0))?;
        let mut magic = [0u8; 16];
        let valid = f.read_exact(&mut magic).is_ok()
            && match ty {
                "sqlite" => &magic == b"SQLite format 3\0",
                "duckdb" => &magic[8..12] == b"DUCK",
                _ => false,
            };
        if valid {
            Ok(())
        } else {
            Err(Error::Invalid(
                "database file header does not match requested type".into(),
            ))
        }
    }

    fn confirm_identity(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let opened = self.file.metadata()?;
            let current = std::fs::symlink_metadata(&self.path)?;
            if !current.is_file() || opened.dev() != current.dev() || opened.ino() != current.ino()
            {
                return Err(Error::Invalid(
                    "database file changed during attachment".into(),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(feature = "db-connect")]
fn checked_database_file(e: &Engine, path: &Path) -> Result<DatabaseFile> {
    let refuse = || {
        Error::Invalid(format!(
            "database file '{}' must be a readable regular file allowed by PathPolicy",
            path.display()
        ))
    };
    if e.network {
        return Err(refuse());
    }
    let resolved = crate::paths::canonical(path).map_err(|_| refuse())?;
    if !e.allows_path(&resolved) {
        return Err(refuse());
    }
    // Reject caller-supplied symlinks below a trusted policy root, before using the
    // canonical path. System ancestors (for example macOS /var) are outside that root.
    if matches!(
        e.policy,
        crate::PathPolicy::Files | crate::PathPolicy::Rooted(_)
    ) {
        for ancestor in path.ancestors() {
            if std::fs::symlink_metadata(ancestor).is_ok_and(|m| m.file_type().is_symlink()) {
                let target = crate::paths::canonical(ancestor).map_err(|_| refuse())?;
                let under = e
                    .project_root()
                    .map(|p| p.as_path())
                    .into_iter()
                    .chain(e.allowed.iter().map(|p| p.as_path()))
                    .chain(e.allowed_files.iter().filter_map(|p| p.parent()))
                    .any(|root| target != root && target.starts_with(root));
                if under {
                    return Err(refuse());
                }
            }
        }
    }
    // Walk directories by descriptor, refusing symlinks on every component.
    #[cfg(unix)]
    let file = {
        use rustix::fs::{openat, Mode, OFlags, CWD};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut fd = openat(CWD, "/", flags, Mode::empty()).map_err(|_| refuse())?;
        let mut parts = resolved
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(p) => Some(p),
                _ => None,
            })
            .peekable();
        while let Some(part) = parts.next() {
            let options = if parts.peek().is_some() {
                flags
            } else {
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC
            };
            fd = openat(&fd, part, options, Mode::empty()).map_err(|_| refuse())?;
        }
        std::fs::File::from(fd)
    };
    #[cfg(not(unix))]
    let file = std::fs::File::open(&resolved).map_err(|_| refuse())?;
    let metadata = file.metadata().map_err(|_| refuse())?;
    if !metadata.is_file() {
        return Err(refuse());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if matches!(
            e.policy,
            crate::PathPolicy::Files | crate::PathPolicy::Rooted(_)
        ) && metadata.nlink() > 1
        {
            return Err(refuse());
        }
    }
    Ok(DatabaseFile {
        path: resolved,
        file,
    })
}

impl Engine {
    /// Inspect all user tables in a SQLite or DuckDB database without materializing rows.
    pub fn database_tables(
        &self,
        path: &std::path::Path,
        sqlite: bool,
    ) -> Result<Vec<(String, String)>> {
        Ok(self
            .database_relations(path, sqlite)?
            .into_iter()
            .filter(|(_, _, view)| !view)
            .map(|(schema, name, _)| (schema, name))
            .collect())
    }

    /// Tables and views `(schema, name, is_view)` of a SQLite or DuckDB database.
    ///
    /// On Unix, locked and inspection engines refuse database files with multiple hard
    /// links. The file must be regular, readable and have the requested format header.
    pub fn database_relations(
        &self,
        path: &std::path::Path,
        sqlite: bool,
    ) -> Result<Vec<(String, String, bool)>> {
        #[cfg(not(feature = "db-connect"))]
        {
            let _ = (path, sqlite);
            Err(Error::DatabaseUnavailable)
        }
        #[cfg(feature = "db-connect")]
        {
            crate::refuse_database_connections()?;
            let _serial = self.attach_lock.lock().unwrap();
            let path = checked_database_file(self, path)?;
            path.check_header(if sqlite { "sqlite" } else { "duckdb" })?;
            if sqlite {
                self.ensure_ext("sqlite")?;
            }
            let alias = next_alias(self);
            let alias = alias.as_str();
            let options = if sqlite {
                "TYPE sqlite, READ_ONLY"
            } else {
                "TYPE duckdb, READ_ONLY"
            };
            self.exec(&format!(
                "ATTACH {} AS {} ({options})",
                quote_lit(
                    path.path
                        .to_str()
                        .ok_or_else(|| Error::Invalid("database path must be UTF-8".into()))?
                ),
                quote_ident(alias)
            ))?;
            let conn = self.conn();
            let result = bounded_probe(self, || {
                path.confirm_identity()?;
                let mut stmt = conn.prepare(
                "SELECT table_schema, table_name, table_type = 'VIEW' FROM information_schema.tables WHERE table_catalog = ? AND table_type IN ('BASE TABLE', 'VIEW') ORDER BY table_schema, table_name"
            ).map_err(emap)?;
                let rows = stmt
                    .query_map([alias], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(emap)?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(emap)
            });
            drop(conn);
            let detached = self.exec(&format!("DETACH {}", quote_ident(alias)));
            match (result, detached) {
                (Ok(tables), Ok(())) => Ok(tables),
                (Err(err), Ok(())) => Err(err),
                (result, Err(cleanup)) => {
                    self.state
                        .lock()
                        .unwrap()
                        .quarantined
                        .insert(alias.to_owned());
                    Err(Error::Invalid(format!(
                        "{}; cleanup failed (alias quarantined): {cleanup}",
                        result
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "inspection completed".into())
                    )))
                }
            }
        }
    }

    /// Load the SQLite scanner extension once, verifying the pinned shipped file by SHA-256
    /// before `LOAD` (see `extensions.rs`). Result is cached on this engine.
    pub fn ensure_sqlite(&self) -> Result<()> {
        self.ensure_ext("sqlite")
    }

    /// INSTALL + LOAD an extension once; result cached.
    pub(crate) fn ensure_ext(&self, name: &str) -> Result<()> {
        // DuckDB resolves each of these spellings to the same native extension.
        let name = if ["sqlite", "sqlite3", "sqlite_scanner"]
            .iter()
            .any(|alias| name.eq_ignore_ascii_case(alias))
        {
            "sqlite"
        } else {
            name
        };
        if matches!(name, "sqlite" | "postgres" | "mysql") {
            crate::refuse_database_connections()?;
        }
        #[cfg(feature = "db-connect")]
        const ALLOWED: [&str; 7] = [
            "httpfs", "excel", "postgres", "mysql", "json", "parquet", "icu",
        ];
        #[cfg(not(feature = "db-connect"))]
        const ALLOWED: [&str; 5] = ["httpfs", "excel", "json", "parquet", "icu"];
        if name != "sqlite" && !ALLOWED.contains(&name) {
            // Never cached: arbitrary rejected names are not retained.
            return Err(Error::Engine(format!(
                "cannot load DuckDB extension '{name}': not permitted"
            )));
        }
        if let Some(r) = self.state.lock().unwrap().exts.get(name) {
            return r.clone().map_err(Error::Engine);
        }
        let r = {
            let c = self.conn();
            if name == "sqlite" {
                #[cfg(feature = "db-connect")]
                {
                    crate::extensions::load_sqlite(&c, self.sqlite_extension_dir.as_deref())
                }
                #[cfg(not(feature = "db-connect"))]
                {
                    return Err(Error::DatabaseUnavailable);
                }
            } else {
                // `INSTALL` (unlocked and still-opening inspection engines only) writes into
                // this engine's private extension directory, never `$HOME/.duckdb`; the
                // directory is never switched. Once a locked or inspection engine is ready
                // (`installs_closed`), nothing is installed any more.
                c.execute_batch(&format!("LOAD {name}"))
                    .or_else(|err| {
                        if self.project_root().is_some()
                            || self
                                .installs_closed
                                .load(std::sync::atomic::Ordering::SeqCst)
                        {
                            Err(err)
                        } else {
                            c.execute_batch(&format!("INSTALL {name}; LOAD {name};"))
                        }
                    })
                    .map_err(|e| format!("cannot load DuckDB extension '{name}': {e}"))
            }
        };
        self.state
            .lock()
            .unwrap()
            .exts
            .insert(name.to_string(), r.clone());
        r.map_err(Error::Engine)
    }
}

fn valid_url_authority(authority: &str) -> bool {
    let valid_port = |port: &str| {
        !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
    };
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(host, tail)| {
            host.parse::<std::net::Ipv6Addr>().is_ok()
                && (tail.is_empty() || tail.strip_prefix(':').is_some_and(valid_port))
        });
    }
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if valid_port(port) => host,
        Some(_) => return false,
        None => authority,
    };
    let host = host.strip_suffix('.').unwrap_or(host);
    !host.is_empty()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Whether `s` is a remote URL the network engine may read: `http://`, `https://` or `s3://`
/// (the scheme compares ASCII case-insensitively, as URL schemes do) followed by something.
/// `file:`, an empty string, a bare scheme, an empty host and a local path are not URLs.
pub fn is_url(s: &str) -> bool {
    ["http://", "https://", "s3://"].iter().any(|scheme| {
        s.len() > scheme.len()
            && s.is_char_boundary(scheme.len())
            && s[..scheme.len()].eq_ignore_ascii_case(scheme)
            // A host follows (not `https:///etc/passwd`, `https://?x` or `https://   `), and
            // no control character (NUL included) is anywhere in it.
            && !s[scheme.len()..].starts_with(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            && !s.chars().any(|c| c.is_control())
            && s[scheme.len()..].split(['/', '?', '#']).next().is_some_and(valid_url_authority)
    })
}

impl Engine {
    /// Validate inferred CSV/TSV column types against every non-empty value of the whole
    /// file (no size cap). Returns `(varchar_overrides, warnings)` so callers (e.g.
    /// `ops::import`) can persist overrides into `project.yaml`.
    ///
    /// Local files are checked by building their columnar snapshot (one parse); the
    /// snapshot is also keyed for the definition with the overrides persisted, so the
    /// following `register_table` reuses it instead of parsing the text again.
    pub fn validate_csv_types(
        &self,
        project: &Project,
        t: &TableDef,
    ) -> Result<(std::collections::BTreeMap<String, String>, Vec<String>)> {
        crate::refuse_database(t)?;
        let l = self.project_source(&resolve_loc(project, t)?)?;
        check_folder_name(self, &l)?;
        maybe_httpfs(self, &l)?;
        if snapshot::eligible(self, t, &l) {
            let snap = snapshot::ensure(self, project, t, &l)?;
            // Columns converted to dates are Kalq's to type, never persisted as text.
            let overrides: std::collections::BTreeMap<String, String> = snap
                .meta
                .demoted
                .keys()
                .filter(|c| !snap.meta.dates.iter().any(|d| &d.column == *c))
                .map(|c| (c.clone(), "VARCHAR".to_string()))
                .collect();
            if !overrides.is_empty() {
                let mut persisted = t.clone();
                persisted.options.insert(
                    "types".into(),
                    Value::Object(
                        overrides
                            .iter()
                            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                            .collect(),
                    ),
                );
                snapshot::alias(self, project, &snap, &persisted, &l)?;
            }
            return Ok((overrides, snap.meta.warnings));
        }
        // DuckDB readers glob their path: a literal file name is escaped for them.
        let rl = snapshot::reader_pattern(&l);
        // Text dates are read as text and converted by Kalq: they are not type candidates.
        let date_text = snapshot::csv_date_sample(self, t, &rl)?;
        let candidates: Vec<_> = snapshot::sniff(self, t, &rl)?
            .into_iter()
            .filter(|(c, ty)| ty != "VARCHAR" && !date_text.text.contains(c))
            .collect();
        let raw_args = opt_args(
            t,
            &[READER_SKIP, &["auto_type_candidates", "all_varchar"]].concat(),
            snapshot::csv_defaults(t),
        )?;
        let raw = format!(
            "read_csv_auto({}{raw_args}, all_varchar=true)",
            quote_lit(&rl)
        );
        let mut overrides = std::collections::BTreeMap::new();
        let mut warnings = Vec::new();
        // BIGNUM (40 digits and more) has no form of its own outside DuckDB: text, as in a snapshot.
        let (big, candidates): (Vec<_>, Vec<_>) =
            candidates.into_iter().partition(|(_, ty)| ty == "BIGNUM");
        overrides.extend(big.into_iter().map(|(c, _)| (c, "VARCHAR".to_string())));
        let failed = snapshot::count_failures(self, &raw, &candidates)?;
        for ((name, ty), count) in candidates.iter().zip(failed) {
            if count > 0 {
                overrides.insert(name.clone(), "VARCHAR".to_string());
                if ty != "BOOLEAN" {
                    warnings.push(snapshot::lost_warning(&t.name, name, ty, count));
                }
            }
        }
        let doubles: Vec<String> = candidates
            .iter()
            .filter(|(c, ty)| ty == "DOUBLE" && !overrides.contains_key(c))
            .map(|(c, _)| c.clone())
            .collect();
        if !doubles.is_empty() {
            let counts = self.count_rounded(&raw, &doubles)?;
            for (c, n) in doubles.iter().zip(counts).filter(|(_, n)| *n > 0) {
                warnings.push(crate::long::rounded_warning(&t.name, c, n));
            }
        }
        Ok((overrides, warnings))
    }

    fn project_source(&self, source: &str) -> Result<String> {
        if self.network && !is_url(source) {
            // The network engine reads remote sources only (local files are disabled in
            // DuckDB, and no Rust-side reader may open a path for it either).
            return Err(Error::Invalid(format!(
                "the network engine reads URLs only, not '{source}'"
            )));
        }
        let Some(root) = self.project_root() else {
            return Ok(if is_url(source) {
                crate::remote::normalised(source)
            } else {
                source.to_owned()
            });
        };
        if !is_url(source) {
            let path = match crate::paths::canonical(Path::new(source)) {
                Ok(path) => path,
                Err(e) => {
                    if let Some(sentence) = missing_file(source, root, &e) {
                        return Err(Error::Plain(sentence));
                    }
                    return Err(e.into());
                }
            };
            if path.starts_with(root) && path.is_file() {
                return path
                    .into_os_string()
                    .into_string()
                    .map_err(|_| Error::Invalid("project table path must be UTF-8".into()));
            }
        }
        Err(Error::Invalid(
            "saved SQL can only use local table files inside the project".into(),
        ))
    }
}

/// DuckDB's text, Parquet and Excel readers take their path as a pattern, so [`snapshot::reader_pattern`]
/// escapes `[`, `*` and `?`; the lock compares that text with the project's plain folder name. Below
/// the data folder this is fine. In the project folder's own path the two never match, and the lock
/// is not widened with a pattern: say which folder it is and what to do.
fn check_folder_name(e: &Engine, loc: &str) -> Result<()> {
    let Some(root) = e.project_root().filter(|_| !is_url(loc)) else {
        return Ok(());
    };
    let special = |c: &std::path::Component| {
        matches!(c, std::path::Component::Normal(_))
            && c.as_os_str().to_string_lossy().contains(['[', '*', '?'])
    };
    match root.components().find(special) {
        Some(folder) => Err(Error::Plain(format!(
            "Kalq can't open this table because the name of the folder '{}' holds [, * or ?. Rename the folder and open the project again.",
            folder.as_os_str().to_string_lossy()
        ))),
        None => Ok(()),
    }
}

/// Windows only: the folders from the project down to this table's file, and the file, must hold
/// no link or junction that leads outside the project or cannot be followed (`paths::outward_link_on_way`;
/// a few lookups, made before `windows_real_loc` resolves the links away). Elsewhere nothing.
fn check_way(e: &Engine, project: &Project, t: &TableDef) -> Result<()> {
    if !e.link_checks.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    let (Some(root), Some(p)) = (e.project_root(), t.source.path.as_deref()) else {
        return Ok(());
    };
    if is_url(p) {
        return Ok(());
    }
    match crate::paths::outward_link_on_way(root, &project.resolve(p)) {
        Some(sentence) => Err(Error::Plain(sentence)),
        None => Ok(()),
    }
}

/// What to tell a person when the file a project table names cannot be found. A project table
/// is one file, so the sentence says what is certain: the file is not there (moved, renamed,
/// deleted). `*` and `?` cannot be in a Windows file name, so on Windows they mean "several files
/// were meant" and the sentence says that; on Mac and Linux a file name may hold them, so the
/// sentence says both. A `[` alone proves nothing (`a[1].csv` is an ordinary name), so it is
/// never called a pattern. Only the part of the path that does not exist is looked at, and a
/// refusal made by `paths` (a path too long, a link) is not touched. `None` for any other
/// failure, which keeps its own text.
fn missing_file(source: &str, root: &Path, error: &std::io::Error) -> Option<String> {
    if crate::paths::is_refusal(error) {
        return None;
    }
    let path = Path::new(source);
    let tail = path
        .ancestors()
        .find(|a| a.exists())
        .and_then(|a| path.strip_prefix(a).ok())
        .and_then(Path::to_str)
        .unwrap_or("");
    // On Windows no name can hold `*` or `?`, and Windows itself takes `*\..` away before looking,
    // so the whole text counts there and not only the part that does not exist.
    let several = if cfg!(windows) {
        source
            .strip_prefix(r"\\?\")
            .unwrap_or(source)
            .contains(['*', '?'])
    } else {
        tail.contains(['*', '?'])
    };
    if !several && error.kind() != std::io::ErrorKind::NotFound {
        return None;
    }
    let shown = path
        .strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string();
    Some(match (several, cfg!(windows)) {
        (true, true) => format!(
            "Kalq opens one file per table; '{shown}' stands for several. Add them one by one."
        ),
        (true, false) => format!(
            "Kalq can't find the file '{shown}'. Was it moved or renamed? One table is one file; if several files were meant, add them one by one."
        ),
        (false, _) => format!(
            "Kalq can't find the file '{shown}'. Was it moved or renamed? One table is one file."
        ),
    })
}

/// Windows: DuckDB compares a path with the allowed folders as text, so the spelling must be the
/// real one (capital letters, no short `PROGRA~1` names, no `..`). The file goes through
/// `paths::canonical`; a path that cannot be given an ordinary form is refused there. A path whose
/// folder does not exist is left as it is when it holds no `.` or `..` part (the reader then fails
/// with its own message). A location with a wildcard that is not an existing file is passed on
/// as it is: a project table is one file, and `project_source` refuses it with a plain sentence.
#[cfg(windows)]
fn windows_real_loc(raw: String) -> Result<String> {
    use crate::paths::has_dot_parts;
    use std::io::ErrorKind::NotFound;
    let text = |p: std::path::PathBuf| {
        p.into_os_string()
            .into_string()
            .map_err(|_| Error::Invalid("project table path must be UTF-8".into()))
    };
    let unresolved = |raw: String| {
        if has_dot_parts(&raw) {
            Err(Error::Plain(format!(
                "the path '{raw}' holds '.' or '..' and does not lead to an existing folder, so Kalq cannot tell where it goes"
            )))
        } else {
            Ok(raw)
        }
    };
    let path = Path::new(&raw);
    if raw.contains(['*', '?', '[']) && !path.exists() {
        return Ok(raw);
    }
    match crate::paths::canonical(path) {
        Ok(c) => text(c),
        Err(e) if e.kind() == NotFound => match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) => match crate::paths::canonical(dir) {
                Ok(c) => {
                    let joined = text(c.join(name))?;
                    // A name made up later: the same rules as for a name that exists.
                    crate::paths::plain_windows(&joined).map_err(Error::Plain)?;
                    Ok(joined)
                }
                Err(e) if e.kind() == NotFound => unresolved(raw),
                Err(e) => Err(e.into()),
            },
            _ => unresolved(raw),
        },
        Err(e) => Err(e.into()),
    }
}

fn resolve_loc(project: &Project, t: &TableDef) -> Result<String> {
    if let Some(u) = &t.source.url {
        return Ok(u.clone());
    }
    if let Some(p) = &t.source.path {
        if is_url(p) {
            return Ok(p.clone());
        }
        let raw = project.resolve(p).to_string_lossy().into_owned();
        #[cfg(windows)]
        let raw = windows_real_loc(raw)?;
        return Ok(raw);
    }
    Err(Error::Invalid(format!(
        "table '{}' has no path/url",
        t.name
    )))
}

pub(crate) fn register(e: &Engine, project: &Project, t: &TableDef) -> Result<()> {
    crate::refuse_database(t)?;
    #[cfg(feature = "db-connect")]
    if matches!(t.format, Format::Sqlite | Format::Postgres | Format::Mysql) {
        ensure_no_transaction(&e.conn())?;
    }
    if let Some(ns) = &t.schema {
        e.exec(&format!("CREATE SCHEMA IF NOT EXISTS {}", quote_ident(ns)))?;
    }
    let target = format!(
        "{}.{}",
        quote_ident(t.schema.as_deref().unwrap_or("main")),
        quote_ident(&t.name)
    );

    // Re-registration: drop whatever object (view or table) currently has this name.
    if !matches!(t.format, Format::Sqlite | Format::Postgres | Format::Mysql) {
        let _ = e.exec(&format!("DROP VIEW IF EXISTS {target}"));
        let _ = e.exec(&format!("DROP TABLE IF EXISTS {target}"));
    }

    let loc = |t: &TableDef| -> Result<String> {
        check_way(e, project, t)?;
        e.project_source(&resolve_loc(project, t)?)
    };

    let view = |body: String| -> Result<()> {
        e.exec(&format!("CREATE OR REPLACE VIEW {target} AS {body}"))
    };

    // Local text sources: parse once into a columnar snapshot and view that.
    let snapshot_view = |l: &str| -> Result<()> {
        let snap = snapshot::ensure(e, project, t, l)?;
        if t.options.get("types_checked") != Some(&Value::Bool(true))
            && !snap.meta.warnings.is_empty()
        {
            e.state
                .lock()
                .unwrap()
                .warnings
                .extend(snap.meta.warnings.iter().cloned());
        }
        e.state
            .lock()
            .unwrap()
            .warnings
            .extend(snap.meta.always.iter().cloned());
        record_dates(e, t, snap.meta.dates.clone());
        view(snapshot::select(&snap))
    };

    match t.format {
        Format::Csv | Format::Tsv => {
            let l = loc(t)?;
            check_folder_name(e, &l)?;
            if snapshot::eligible(e, t, &l) {
                return snapshot_view(&l);
            }
            maybe_httpfs(e, &l)?;
            let rl = snapshot::reader_pattern(&l);
            // Text dates are read as text and converted by Kalq in the view (see `dates`).
            // Remote files are not sampled for them.
            let date_text = if is_url(&l) {
                snapshot::DateCandidates::default()
            } else {
                snapshot::csv_date_sample(e, t, &rl)?
            };
            let already_checked = t.options.contains_key("columns")
                || t.options.contains_key("types")
                || t.options.get("all_varchar") == Some(&Value::Bool(true))
                || t.options.get("types_checked") == Some(&Value::Bool(true));
            let mut overrides = serde_json::Map::new();
            // Snapshot opt-out: check the whole local file on every open (remote files
            // are not re-downloaded just to type-check them).
            if !already_checked && !is_url(&l) {
                let (map, warns) = e.validate_csv_types(project, t)?;
                if !warns.is_empty() {
                    e.state.lock().unwrap().warnings.extend(warns);
                }
                for (name, ty) in map {
                    overrides.insert(name, Value::String(ty));
                }
            }
            for c in &date_text.text {
                overrides.insert(c.clone(), Value::from("VARCHAR"));
            }
            let mut def = t.clone();
            if !overrides.is_empty() {
                let mut types = t
                    .options
                    .get("types")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                types.extend(overrides);
                def.options.insert("types".into(), Value::Object(types));
            }
            let args = opt_args(&def, READER_SKIP, snapshot::csv_defaults(t))?;
            let reader = format!("read_csv_auto({}{args})", quote_lit(&rl));
            if !date_text.has_text() {
                record_dates(e, t, vec![]);
                return view(format!("SELECT * FROM {reader}"));
            }
            let reader = format!("(SELECT * FROM {reader})");
            let (cols, warns) = dates::plan(e, t, &reader, &date_text.text)?;
            e.state.lock().unwrap().warnings.extend(warns);
            let body = dates::select(&reader, &cols);
            record_dates(e, t, cols);
            view(body)
        }
        Format::Parquet => {
            let l = loc(t)?;
            check_folder_name(e, &l)?;
            maybe_httpfs(e, &l)?;
            let args = opt_args(t, READER_SKIP, &[])?;
            view(format!(
                "SELECT * FROM read_parquet({}{args})",
                quote_lit(&snapshot::reader_pattern(&l))
            ))
        }
        Format::Json | Format::HttpJson | Format::Ndjson => {
            let l = loc(t)?;
            check_folder_name(e, &l)?;
            if snapshot::eligible(e, t, &l) {
                return snapshot_view(&l);
            }
            maybe_httpfs(e, &l)?;
            let fmt = match t.format {
                Format::Ndjson => "'newline_delimited'",
                _ => "'auto'",
            };
            let args = opt_args(t, READER_SKIP, &[("format", fmt)])?;
            view(format!(
                "SELECT * FROM read_json_auto({}{args})",
                quote_lit(&snapshot::reader_pattern(&l))
            ))
        }
        Format::Xlsx => {
            let l = loc(t)?;
            if e.ensure_ext("excel").is_ok() {
                check_folder_name(e, &l)?;
                if snapshot::eligible(e, t, &l) {
                    return snapshot_view(&l);
                }
                let args = opt_args(t, READER_SKIP, &[])?;
                let reader = format!(
                    "(SELECT * FROM read_xlsx({}{args}))",
                    quote_lit(&snapshot::reader_pattern(&l))
                );
                let cols = snapshot::date_sample(e, t, &reader, Some(dates::WINDOW_ROWS))?;
                let (cols, warns) = dates::plan(e, t, &reader, &cols)?;
                e.state.lock().unwrap().warnings.extend(warns);
                let body = dates::select(&reader, &cols);
                record_dates(e, t, cols);
                view(body)
            } else {
                load_xlsx_fallback(e, &target, &l, t)
            }
        }
        Format::Arrow => {
            let l = loc(t)?;
            load_arrow(
                e,
                &target,
                &l,
                t.schema.as_deref().unwrap_or("main"),
                &t.name,
            )
        }
        #[cfg(not(feature = "db-connect"))]
        Format::Sqlite | Format::Postgres | Format::Mysql => Err(Error::DatabaseUnavailable),
        #[cfg(feature = "db-connect")]
        Format::Sqlite | Format::Postgres | Format::Mysql => {
            let _serial = e.attach_lock.lock().unwrap();
            if e.project_root().is_some() && t.format != Format::Sqlite {
                return Err(Error::Invalid(
                    "saved SQL cannot use external databases".into(),
                ));
            }
            let (ext, ty, def_schema) = match t.format {
                Format::Sqlite
                    if t.options.get("database_type").and_then(Value::as_str) == Some("duckdb") =>
                {
                    ("", "duckdb", Some("main"))
                }
                Format::Sqlite => ("sqlite", "sqlite", Some("main")),
                Format::Postgres => ("postgres", "postgres", Some("public")),
                _ => ("mysql", "mysql", None),
            };
            let db = match (&t.source.db, &t.source.path) {
                (Some(d), _) => {
                    if t.format == Format::Sqlite {
                        project.resolve(d).to_string_lossy().into_owned()
                    } else {
                        d.clone()
                    }
                }
                (None, Some(p)) => project.resolve(p).to_string_lossy().into_owned(),
                _ => {
                    return Err(Error::Invalid(format!(
                        "table '{}' needs source.db",
                        t.name
                    )))
                }
            };
            let db = if e.network {
                // The network engine attaches a database server only: a connection string that
                // passed the strict parser, never a file (SQLite and DuckDB files are local).
                match crate::remote::checked_dsn(&db, t.format) {
                    Some(dsn) if t.format != Format::Sqlite => dsn,
                    _ => return Err(Error::Invalid(
                        "the network engine attaches only a Postgres or MySQL connection string"
                            .into(),
                    )),
                }
            } else if t.format == Format::Sqlite {
                db
            } else {
                e.project_source(&db)?
            };
            let file = if t.format == Format::Sqlite {
                let file = checked_database_file(e, Path::new(&db))?;
                file.check_header(ty)?;
                Some(file)
            } else {
                None
            };
            let db = if let Some(file) = &file {
                file.path
                    .to_str()
                    .ok_or_else(|| Error::Invalid("database path must be UTF-8".into()))?
                    .to_owned()
            } else {
                db
            };
            if !ext.is_empty() {
                e.ensure_ext(ext)?;
            }
            let alias = {
                let st = e.state.lock().unwrap();
                match st.attached.get(&format!("{ty}\0{db}")) {
                    Some(a) => (a.clone(), false),
                    None => {
                        drop(st);
                        let a = next_alias(e);
                        (a, true)
                    }
                }
            };
            if alias.1 {
                attach_database(e, &db, &alias.0, ty, || {
                    if let Some(file) = &file {
                        file.confirm_identity()?;
                    }
                    if t.format != Format::Sqlite {
                        return Ok(());
                    }
                    probe_query(e, &format!(
                        "SELECT table_name FROM information_schema.tables WHERE table_catalog = {} LIMIT 1",
                        quote_lit(&alias.0)
                    ))
                })?;
            }
            let remote = t
                .options
                .get("table")
                .and_then(|v| v.as_str())
                .unwrap_or(&t.name);
            let rschema = t
                .options
                .get("remote_schema")
                .and_then(|v| v.as_str())
                .or(def_schema);
            let from = match rschema {
                Some(s) => format!(
                    "{}.{}.{}",
                    quote_ident(&alias.0),
                    quote_ident(s),
                    quote_ident(remote)
                ),
                None => format!("{}.{}", quote_ident(&alias.0), quote_ident(remote)),
            };
            let result = if t.format == Format::Sqlite {
                probe_query(e, &format!("SELECT * FROM {from} LIMIT 1"))
            } else {
                Ok(())
            }
            .and_then(|_| replace_database_view(e, t, &target, &from));
            if let (Err(err), true) = (&result, alias.1) {
                let detached = e.exec(&format!("DETACH {}", quote_ident(&alias.0)));
                e.state
                    .lock()
                    .unwrap()
                    .attached
                    .remove(&format!("{ty}\0{db}"));
                if let Err(cleanup) = detached {
                    e.state.lock().unwrap().quarantined.insert(alias.0.clone());
                    return Err(Error::Invalid(format!("{err}; cleanup failed: {cleanup}")));
                }
            }
            result
        }
    }
}

#[cfg(feature = "db-connect")]
fn ensure_no_transaction(conn: &duckdb::Connection) -> Result<()> {
    // duckdb 1.20001.0's Rust is_autocommit() is a stub. Under the connection
    // lock, consecutive implicit transactions have distinct IDs; an explicit one
    // retains its ID. These read-only queries leave caller-owned work untouched.
    let id = || {
        conn.query_row("SELECT txid_current()", [], |row| row.get::<_, u64>(0))
            .map_err(emap)
    };
    if id()? == id()? {
        return Err(Error::Invalid(
            "database registration requires no active transaction".into(),
        ));
    }
    Ok(())
}

#[cfg(feature = "db-connect")]
fn replace_database_view(e: &Engine, t: &TableDef, target: &str, from: &str) -> Result<()> {
    let mut conn = e.conn();
    ensure_no_transaction(&conn)?;
    let transaction = conn.transaction().map_err(emap)?;
    let table: bool = transaction.query_row(
        "SELECT count(*) > 0 FROM duckdb_tables() WHERE database_name = current_database() AND lower(schema_name) = lower(?) AND lower(table_name) = lower(?)",
        [t.schema.as_deref().unwrap_or("main"), t.name.as_str()],
        |row| row.get(0),
    ).map_err(emap)?;
    if table {
        transaction
            .execute_batch(&format!("DROP TABLE {target}"))
            .map_err(emap)?;
    }
    transaction
        .execute_batch(&format!(
            "CREATE OR REPLACE VIEW {target} AS SELECT * FROM {from}"
        ))
        .map_err(emap)?;
    transaction.commit().map_err(emap)
}

#[cfg(feature = "db-connect")]
fn next_alias(e: &Engine) -> String {
    let mut st = e.state.lock().unwrap();
    let id = st.next_attach_id;
    st.next_attach_id = id.checked_add(1).expect("attachment counter exhausted");
    format!("__kalq_db{id}")
}

#[cfg(feature = "db-connect")]
fn probe_query(e: &Engine, sql: &str) -> Result<()> {
    // Start cancellation only after acquiring the connection: it must not target a
    // concurrent caller whose query is ahead of this probe in the mutex queue.
    let conn = e.conn();
    bounded_probe(e, || {
        let mut stmt = conn.prepare(sql).map_err(emap)?;
        let mut rows = stmt.query([]).map_err(emap)?;
        while rows.next().map_err(emap)?.is_some() {}
        Ok(())
    })
}

#[cfg(feature = "db-connect")]
fn bounded_probe<T>(e: &Engine, probe: impl FnOnce() -> Result<T>) -> Result<T> {
    let (done, wait) = std::sync::mpsc::channel();
    let handle = e.interrupt_handle();
    let timer = std::thread::spawn(move || {
        if wait.recv_timeout(std::time::Duration::from_secs(2))
            == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        {
            handle.interrupt();
        }
    });
    let result = probe();
    let _ = done.send(());
    let _ = timer.join();
    result
}

#[cfg(feature = "db-connect")]
fn attach_database(
    e: &Engine,
    db: &str,
    alias: &str,
    ty: &str,
    probe: impl FnOnce() -> Result<()>,
) -> Result<()> {
    e.exec(&format!(
        "ATTACH {} AS {} (TYPE {ty}, READ_ONLY)",
        quote_lit(db),
        quote_ident(alias)
    ))?;
    #[cfg(test)]
    let result = if e.state.lock().unwrap().fail_probe {
        Err(Error::Invalid("injected probe failure".into()))
    } else {
        probe()
    };
    #[cfg(not(test))]
    let result = probe();
    if let Err(err) = result {
        #[cfg(test)]
        let detached = if e.state.lock().unwrap().fail_detach {
            Err(Error::Invalid("injected detach failure".into()))
        } else {
            e.exec(&format!("DETACH {}", quote_ident(alias)))
        };
        #[cfg(not(test))]
        let detached = e.exec(&format!("DETACH {}", quote_ident(alias)));
        if let Err(cleanup) = detached {
            e.state.lock().unwrap().quarantined.insert(alias.to_owned());
            return Err(Error::Invalid(format!(
                "{err}; cleanup failed (alias quarantined): {cleanup}"
            )));
        }
        return Err(err);
    }
    e.state
        .lock()
        .unwrap()
        .attached
        .insert(format!("{ty}\0{db}"), alias.to_owned());
    Ok(())
}

fn maybe_httpfs(e: &Engine, loc: &str) -> Result<()> {
    if is_url(loc) {
        e.ensure_ext("httpfs")?;
    }
    Ok(())
}

// ---------------------------------------------------------------- XLSX fallback

/// The Rust-side file readers (the XLSX fallback and Arrow IPC) open `path` themselves, outside
/// DuckDB's file system and its allowed lists. They never run on the network engine, and never
/// for a URL: a source that is a URL cannot be read by them at all.
fn refuse_local_reader(e: &Engine, path: &str, what: &str) -> Result<()> {
    if e.network || is_url(path) {
        return Err(Error::Invalid(format!(
            "{what} cannot be read from a URL or on the network engine (it would open '{path}' as a local file)"
        )));
    }
    // Kalq's own file opener honours the same allowed paths as DuckDB's file system.
    if !e.allows_path(Path::new(path)) {
        return Err(Error::Invalid(format!(
            "{what} source '{path}' is outside the files this engine may read"
        )));
    }
    Ok(())
}

pub(crate) fn load_xlsx_fallback(e: &Engine, target: &str, path: &str, t: &TableDef) -> Result<()> {
    use crate::excel_cells::{self, Cell, Kind, Note};
    use calamine::{open_workbook_auto, Reader};
    refuse_local_reader(e, path, "xlsx")?;
    let mut wb = open_workbook_auto(path)
        .map_err(|er| Error::Engine(format!("cannot open xlsx '{path}': {er}")))?;
    let sheet = match t.options.get("sheet").and_then(|v| v.as_str()) {
        Some(s) => s.to_string(),
        None => wb
            .sheet_names()
            .first()
            .cloned()
            .ok_or_else(|| Error::Engine("xlsx has no sheets".into()))?,
    };
    let range = wb
        .worksheet_range(&sheet)
        .map_err(|er| Error::Engine(format!("sheet '{sheet}': {er}")))?;
    let mut rows = range.rows();
    let Some(first) = rows.next() else {
        return Err(Error::Engine("xlsx sheet is empty".into()));
    };
    // The formats and formulas only make the reading better: a file without them still loads.
    let styles = wb.worksheet_style(&sheet).ok();
    let formulas = wb.worksheet_formula(&sheet).ok();
    let (top, left) = range.start().unwrap_or((0, 0));
    let read = |y: usize, r: &[calamine::Data]| -> Vec<Option<Cell>> {
        r.iter()
            .enumerate()
            .map(|(x, c)| {
                let style = styles
                    .as_ref()
                    .and_then(|s| s.get((top + y as u32, left + x as u32)));
                let format = style
                    .and_then(|s| s.number_format.as_ref())
                    .map(|f| f.format_code.as_str());
                excel_cells::read(c, format)
            })
            .collect()
    };
    let first = read(0, first);
    let (header, renamed) = excel_cells::headings(&first);
    let data: Vec<Vec<Option<Cell>>> = rows.enumerate().map(|(y, r)| read(y + 1, r)).collect();
    // One type per column: the one all its cells share, else text.
    let mut kinds = vec![Kind::Unknown; header.len()];
    let mut has_date = vec![false; header.len()];
    let mut conditional = vec![false; header.len()];
    let mut no_date = vec![false; header.len()];
    let mut empty_text = vec![false; header.len()];
    for r in &data {
        for (i, c) in r.iter().enumerate().take(header.len()) {
            if let Some(c) = c {
                kinds[i] = kinds[i].merge(c.kind);
                has_date[i] |= matches!(c.kind, Kind::Date | Kind::Stamp);
                conditional[i] |= c.note == Some(Note::Conditional);
                no_date[i] |= c.note == Some(Note::NoDate);
                empty_text[i] |= c.text.is_empty();
            }
        }
    }

    // What a person would otherwise find out only from a wrong answer.
    let mut notes = vec![];
    let sheets = wb.sheet_names();
    if sheets.len() > 1 && !t.options.contains_key("sheet") {
        notes.push(format!(
            "table '{}': the workbook has {} sheets; Kalq read only '{sheet}'. Save another sheet as a file of its own to use it",
            t.name,
            sheets.len()
        ));
    }
    let blank = first
        .iter()
        .filter(|c| c.as_ref().is_none_or(|c| c.text.is_empty()))
        .count();
    if blank > 0 {
        notes.push(format!(
            "table '{}': Kalq takes the first filled row as the headings, and {blank} of its {} cells are empty. If your headings are further down, remove the rows above them and import again",
            t.name,
            header.len()
        ));
    }
    if first.iter().flatten().any(|c| c.note.is_some()) {
        notes.push(format!(
            "table '{}': Kalq cannot show one of the headings the way Excel does, and uses the value Excel stores",
            t.name
        ));
    }
    for (old, new) in renamed {
        notes.push(format!(
            "table '{}': the heading '{old}' appears more than once; one of them is now '{new}'",
            t.name
        ));
    }
    for (i, h) in header.iter().enumerate() {
        if has_date[i] && kinds[i] == Kind::Text {
            notes.push(format!(
                "table '{}': column '{h}' mixes dates with other values, so it stays text",
                t.name
            ));
        }
        if conditional[i] {
            notes.push(format!(
                "table '{}': some cells of column '{h}' show a date or a number depending on their value; Kalq keeps the number Excel stores",
                t.name
            ));
        }
        if empty_text[i] && kinds[i].sql() != "VARCHAR" {
            notes.push(format!(
                "table '{}': column '{h}' has empty texts from formulas; they come in as empty cells, so COUNTA leaves them out",
                t.name
            ));
        }
        if no_date[i] {
            notes.push(format!(
                "table '{}': column '{h}' has a date that Kalq cannot read; it stays as Excel stores it",
                t.name
            ));
        }
    }
    // A program other than Excel may write a formula without its result.
    if let Some(f) = &formulas {
        let (top, left) = f.start().unwrap_or((0, 0));
        let mut missing = f
            .used_cells()
            .map(|(y, x, _)| (top + y as u32, left + x as u32))
            .filter(|at| matches!(range.get_value(*at), None | Some(calamine::Data::Empty)));
        if let Some(at) = missing.next() {
            notes.push(format!(
                "table '{}': {} formulas have no saved result and come in empty, the first in cell {}. Open the file in your spreadsheet program, save it and import it again",
                t.name,
                1 + missing.count(),
                excel_cells::address(at)
            ));
        }
    }
    e.state.lock().unwrap().warnings.extend(notes);

    let cols: Vec<String> = header
        .iter()
        .zip(&kinds)
        .map(|(h, k)| format!("{} {}", quote_ident(h), k.sql()))
        .collect();
    e.exec(&format!(
        "CREATE OR REPLACE TABLE {target} ({})",
        cols.join(", ")
    ))?;
    let conn = e.conn();
    let schema = t.schema.as_deref().unwrap_or("main");
    let name = &t.name;
    let mut app = conn
        .appender_to_db(name, schema)
        .or_else(|_| conn.appender(name))
        .map_err(emap)?;
    for r in data {
        let params: Vec<Box<dyn duckdb::ToSql>> = kinds
            .iter()
            .enumerate()
            .map(|(i, k)| -> Box<dyn duckdb::ToSql> {
                match (r.get(i).and_then(Option::as_ref), k) {
                    (None, _) => Box::new(Option::<String>::None),
                    // Empty text (a formula's "") is a value only in a text column.
                    (Some(c), k) if c.text.is_empty() && k.sql() != "VARCHAR" => {
                        Box::new(Option::<String>::None)
                    }
                    (Some(c), Kind::Num) => Box::new(c.text.parse::<f64>().ok()),
                    (Some(c), Kind::Bool) => Box::new(c.text == "true"),
                    // DuckDB reads the ISO text of a DATE or TIMESTAMP column itself.
                    (Some(c), _) => Box::new(c.text.clone()),
                }
            })
            .collect();
        let refs: Vec<&dyn duckdb::ToSql> = params.iter().map(|b| b.as_ref()).collect();
        app.append_row(refs.as_slice()).map_err(emap)?;
    }
    app.flush().map_err(emap)?;
    Ok(())
}

// ---------------------------------------------------------------- Arrow IPC

fn duck_type(t: &DataType) -> Result<String> {
    Ok(match t {
        DataType::Timestamp(u, None) => match u {
            TimeUnit::Second => "TIMESTAMP_S",
            TimeUnit::Millisecond => "TIMESTAMP_MS",
            TimeUnit::Microsecond => "TIMESTAMP",
            TimeUnit::Nanosecond => "TIMESTAMP_NS",
        }
        .to_string(),
        DataType::Decimal128(..) => crate::arrow_type_name(t),
        DataType::Boolean
        | DataType::Int8
        | DataType::Int16
        | DataType::Int32
        | DataType::Int64
        | DataType::UInt8
        | DataType::UInt16
        | DataType::UInt32
        | DataType::UInt64
        | DataType::Float32
        | DataType::Float64
        | DataType::Utf8
        | DataType::LargeUtf8
        | DataType::Date32
        | DataType::Timestamp(..)
        | DataType::Binary => crate::arrow_type_name(t),
        o => return Err(Error::Unsupported(format!("arrow type {o} in IPC import"))),
    })
}

pub(crate) fn load_arrow(
    e: &Engine,
    target: &str,
    path: &str,
    schema_name: &str,
    table_name: &str,
) -> Result<()> {
    use arrow_ipc::reader::{FileReader, StreamReader};
    refuse_local_reader(e, path, "arrow")?;
    let open = || std::fs::File::open(path);
    let (schema, batches): (_, Vec<_>) = match FileReader::try_new(open()?, None) {
        Ok(r) => {
            let s = r.schema();
            let b = r
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|er| Error::Engine(er.to_string()))?;
            (s, b)
        }
        Err(_) => {
            let r = StreamReader::try_new(open()?, None)
                .map_err(|er| Error::Engine(format!("not an Arrow IPC file: {er}")))?;
            let s = r.schema();
            let b = r
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|er| Error::Engine(er.to_string()))?;
            (s, b)
        }
    };
    let cols = schema
        .fields()
        .iter()
        .map(|f| {
            Ok(format!(
                "{} {}",
                quote_ident(f.name()),
                duck_type(f.data_type())?
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    e.exec(&format!(
        "CREATE OR REPLACE TABLE {target} ({})",
        cols.join(", ")
    ))?;
    let conn = e.conn();
    let mut app = conn.appender_to_db(table_name, schema_name).map_err(emap)?;
    for b in batches {
        // arrow-ipc and duckdb must share the same arrow version for this to typecheck
        app.append_record_batch(b).map_err(emap)?;
    }
    app.flush().map_err(emap)?;
    Ok(())
}

#[cfg(test)]
mod fix12_tests {
    use super::*;

    #[test]
    #[cfg(feature = "db-connect")]
    fn register_file_checks_and_failed_replacement_preserve_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let e = Engine::open_memory().unwrap();
        let path = project.dir.join("data/real.db");
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 7 AS n; DETACH fixture",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        let mut t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/input.db".into()),
                ..Default::default()
            },
            options: [
                ("database_type".into(), Value::String("duckdb".into())),
                ("table".into(), Value::String("t".into())),
            ]
            .into_iter()
            .collect(),
        };
        let input = project.dir.join("data/input.db");
        let missing = e.register_table(&project, &t).unwrap_err().to_string();
        assert!(missing.contains("database file"));
        std::fs::create_dir(&input).unwrap();
        assert_eq!(
            missing,
            e.register_table(&project, &t).unwrap_err().to_string()
        );
        assert!(e.state.lock().unwrap().attached.is_empty());
        t.source.db = Some("data/real.db".into());
        e.register_table(&project, &t).unwrap();
        t.options
            .insert("table".into(), Value::String("missing_table".into()));
        assert!(e.register_table(&project, &t).is_err());
        e.query("SELECT * FROM registered WHERE n = 7").unwrap();
        e.query("SELECT * FROM information_schema.tables").unwrap();
        let fresh = Engine::open_memory().unwrap();
        assert!(fresh.register_table(&project, &t).is_err());
        assert!(fresh.state.lock().unwrap().attached.is_empty());
        fresh
            .query("SELECT * FROM information_schema.tables")
            .unwrap();
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn public_database_view_replaces_materialised_table_after_validation() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let path = project.dir.join("data/real.db");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!("ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 7 AS n; DETACH fixture; CREATE TABLE registered AS SELECT 9 AS n", quote_lit(path.to_str().unwrap()))).unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/real.db".into()),
                ..Default::default()
            },
            options: [
                ("database_type".into(), Value::String("duckdb".into())),
                ("table".into(), Value::String("t".into())),
            ]
            .into_iter()
            .collect(),
        };
        e.register_table(&project, &t).unwrap();
        e.query(
            "SELECT CASE WHEN n = 7 THEN n ELSE error('replacement failed') END FROM registered",
        )
        .unwrap();
        e.exec("BEGIN; CREATE TABLE pending AS SELECT 1 AS n")
            .unwrap();
        assert!(e
            .register_table(&project, &t)
            .unwrap_err()
            .to_string()
            .contains("active transaction"));
        e.query("SELECT * FROM pending").unwrap();
        e.exec("COMMIT").unwrap();
        e.query("SELECT * FROM pending").unwrap();
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn public_file_probe_interrupts_slow_rows_and_preserves_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let path = project.dir.join("data/slow.db");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE VIEW fixture.t AS SELECT sum(sin(i)) AS n FROM range(1000000000000) r(i); DETACH fixture",
            quote_lit(path.to_str().unwrap())
        )).unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/slow.db".into()),
                ..Default::default()
            },
            options: [
                ("database_type".into(), Value::String("duckdb".into())),
                ("table".into(), Value::String("t".into())),
            ]
            .into_iter()
            .collect(),
        };
        let start = std::time::Instant::now();
        let error = e.register_table(&project, &t).unwrap_err().to_string();
        assert!(error.to_lowercase().contains("interrupt"), "{error}");
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.query("SELECT * FROM information_schema.tables").unwrap();
        assert!(e.query("SELECT * FROM registered").is_err());
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn public_data_probe_failure_rolls_back_duckdb_attachment() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let path = project.dir.join("data/real.db");
        let csv = project.dir.join("data/input.csv");
        std::fs::write(&csv, "n\nnot_an_integer\n").unwrap();
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE VIEW fixture.t AS SELECT CAST(n AS BIGINT) AS n FROM read_csv({}, all_varchar=true); DETACH fixture",
            quote_lit(path.to_str().unwrap()), quote_lit(csv.to_str().unwrap())
        )).unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/real.db".into()),
                ..Default::default()
            },
            options: [
                ("database_type".into(), Value::String("duckdb".into())),
                ("table".into(), Value::String("t".into())),
            ]
            .into_iter()
            .collect(),
        };
        let error = e.register_table(&project, &t).unwrap_err().to_string();
        assert!(error.to_lowercase().contains("conversion"), "{error}");
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.query("SELECT * FROM information_schema.tables").unwrap();
        assert!(e.query("SELECT * FROM registered").is_err());
        std::fs::write(&csv, "n\n7\n").unwrap();
        e.register_table(&project, &t).unwrap();
        e.query("SELECT * FROM registered").unwrap();
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn public_probe_failure_cleans_up_and_quarantines_failed_detach() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let path = project.dir.join("data/real.db");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1; DETACH fixture",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/real.db".into()),
                ..Default::default()
            },
            options: [
                ("database_type".into(), Value::String("duckdb".into())),
                ("table".into(), Value::String("t".into())),
            ]
            .into_iter()
            .collect(),
        };
        for fail_detach in [false, true] {
            {
                let mut st = e.state.lock().unwrap();
                st.fail_probe = true;
                st.fail_detach = fail_detach;
            }
            let err = e.register_table(&project, &t).unwrap_err().to_string();
            assert!(err.contains("injected probe failure"));
            assert_eq!(err.contains("injected detach failure"), fail_detach);
            assert!(e.state.lock().unwrap().attached.is_empty());
            e.query("SELECT * FROM information_schema.tables").unwrap();
        }
        {
            let mut st = e.state.lock().unwrap();
            assert_eq!(st.next_attach_id, 2);
            assert!(st.quarantined.contains("__kalq_db1"));
            st.fail_probe = false;
            st.fail_detach = false;
        }
        // The quarantined catalog is real but healthy in this synthetic failure test.
        e.exec("DETACH __kalq_db1").unwrap();
        e.register_table(&project, &t).unwrap();
        assert!(e
            .state
            .lock()
            .unwrap()
            .attached
            .values()
            .any(|a| a == "__kalq_db2"));
    }

    #[cfg(unix)]
    #[test]
    #[cfg(feature = "db-connect")]
    fn public_paths_refuse_synthetic_outside_symlink_without_target_disclosure() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let outside = dir.path().join("outside.db");
        std::fs::write(&outside, b"synthetic fixture").unwrap();
        let path = project.dir.join("data/input.db");
        let e = Engine::inspection(
            &[project.dir.as_path()],
            &[],
            false,
            &crate::EngineConfig::default(),
        )
        .unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/input.db".into()),
                ..Default::default()
            },
            options: [("database_type".into(), Value::String("duckdb".into()))]
                .into_iter()
                .collect(),
        };
        let missing = e.register_table(&project, &t).unwrap_err().to_string();
        let discover_missing = e.database_relations(&path, false).unwrap_err().to_string();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert_eq!(
            missing,
            e.register_table(&project, &t).unwrap_err().to_string()
        );
        assert_eq!(
            discover_missing,
            e.database_relations(&path, false).unwrap_err().to_string()
        );
        assert!(!missing.contains("outside.db"));
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.query("SELECT * FROM information_schema.tables").unwrap();
    }

    #[cfg(unix)]
    #[test]
    #[cfg(feature = "db-connect")]
    fn restricted_public_paths_refuse_multiple_links() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let path = project.dir.join("data/real.db");
        let fixture = Engine::open_memory().unwrap();
        fixture
            .exec(&format!(
                "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1; DETACH fixture",
                quote_lit(path.to_str().unwrap())
            ))
            .unwrap();
        std::fs::hard_link(&path, project.dir.join("data/second.db")).unwrap();
        let e = Engine::inspection(
            &[path.as_path()],
            &[],
            false,
            &crate::EngineConfig::default(),
        )
        .unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/real.db".into()),
                ..Default::default()
            },
            options: [("database_type".into(), Value::String("duckdb".into()))]
                .into_iter()
                .collect(),
        };
        assert!(e
            .register_table(&project, &t)
            .unwrap_err()
            .to_string()
            .contains("allowed by PathPolicy"));
        assert!(e
            .database_relations(&path, false)
            .unwrap_err()
            .to_string()
            .contains("allowed by PathPolicy"));
        assert!(e.state.lock().unwrap().attached.is_empty());
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn concurrent_public_registration_reserves_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let e = Engine::open_memory().unwrap();
        for name in ["a", "b"] {
            let path = project.dir.join(format!("data/{name}.db"));
            e.exec(&format!(
                "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1 AS n; DETACH fixture",
                quote_lit(path.to_str().unwrap())
            ))
            .unwrap();
        }
        std::thread::scope(|scope| {
            for (name, db) in [("one", "a"), ("two", "b"), ("three", "a")] {
                let e = &e;
                let project = &project;
                scope.spawn(move || {
                    let t = TableDef {
                        name: name.into(),
                        schema: None,
                        format: Format::Sqlite,
                        source: kalq_core::Source {
                            db: Some(format!("data/{db}.db")),
                            ..Default::default()
                        },
                        options: [
                            ("database_type".into(), Value::String("duckdb".into())),
                            ("table".into(), Value::String("t".into())),
                        ]
                        .into_iter()
                        .collect(),
                    };
                    e.register_table(project, &t).unwrap();
                });
            }
        });
        let st = e.state.lock().unwrap();
        assert_eq!(st.attached.len(), 2);
        assert_eq!(st.next_attach_id, 2);
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn register_header_mismatch_is_rejected_before_scanner_load() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let e = Engine::open_memory().unwrap();
        let path = project.dir.join("data/real.db");
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1; DETACH fixture",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        let t = TableDef {
            name: "registered".into(),
            schema: None,
            format: Format::Sqlite,
            source: kalq_core::Source {
                db: Some("data/real.db".into()),
                ..Default::default()
            },
            options: Default::default(),
        };
        assert!(e
            .register_table(&project, &t)
            .unwrap_err()
            .to_string()
            .contains("header"));
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.query("SELECT * FROM information_schema.tables").unwrap();
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn file_refusals_are_uniform_on_public_inspection_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.db");
        let e = Engine::open_memory().unwrap();
        let missing = e.database_relations(&path, false).unwrap_err().to_string();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(
            missing,
            e.database_relations(&path, false).unwrap_err().to_string()
        );
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn failed_attach_does_not_record_alias() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.db");
        std::fs::write(&path, "invalid database").unwrap();
        let e = Engine::open_memory().unwrap();
        assert!(attach_database(&e, path.to_str().unwrap(), "bad", "duckdb", || Ok(())).is_err());
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.query("SELECT * FROM information_schema.tables").unwrap();
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn failed_probe_detaches_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("real.db");
        let e = Engine::open_memory().unwrap();
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1; DETACH fixture",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        let result = attach_database(&e, path.to_str().unwrap(), "probe", "duckdb", || {
            Err(Error::Invalid("probe failure".into()))
        });
        assert!(result.is_err());
        assert!(e.state.lock().unwrap().attached.is_empty());
        e.exec(&format!(
            "ATTACH {} AS probe (READ_ONLY); DETACH probe",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        e.query("SELECT * FROM information_schema.tables").unwrap();
    }

    #[test]
    fn shared_scheme_normalisation() {
        let e = Engine::open_memory().unwrap();
        assert_eq!(
            e.project_source("HTTPS://example.com/x").unwrap(),
            "https://example.com/x"
        );
    }

    #[test]
    #[cfg(feature = "db-connect")]
    fn missing_databases_preserve_catalog_and_allow_retry() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project::init(dir.path().join("p")).unwrap();
        let e = Engine::open_memory().unwrap();
        let path = project.dir.join("data/real.db");
        e.exec(&format!(
            "ATTACH {} AS fixture; CREATE TABLE fixture.t AS SELECT 1 AS n; DETACH fixture",
            quote_lit(path.to_str().unwrap())
        ))
        .unwrap();
        let inspection = Engine::inspection(
            &[path.as_path()],
            &[],
            false,
            &crate::EngineConfig::default(),
        )
        .unwrap();
        let (locked, errors) =
            Engine::open_locked_lenient(&project, &crate::EngineConfig::default()).unwrap();
        assert!(errors.is_empty());
        for e in [e, inspection, locked] {
            for duckdb in [false, true] {
                let mut options = std::collections::BTreeMap::new();
                if duckdb {
                    options.insert("database_type".into(), Value::String("duckdb".into()));
                }
                options.insert("table".into(), Value::String("t".into()));
                let mut t = TableDef {
                    name: "retry".into(),
                    schema: None,
                    format: Format::Sqlite,
                    source: kalq_core::Source {
                        db: Some("data/missing.db".into()),
                        ..Default::default()
                    },
                    options,
                };
                assert!(register(&e, &project, &t).is_err());
                assert!(
                    checked_database_file(&e, &project.dir.join("data/missing.db"))
                        .unwrap_err()
                        .to_string()
                        .contains("database file")
                );
                assert!(e.state.lock().unwrap().attached.is_empty());
                e.query("SELECT * FROM information_schema.tables").unwrap();
                assert!(e
                    .database_relations(&project.dir.join("data/missing.db"), !duckdb)
                    .is_err());
                // A real DuckDB file works on every host, including hosts without SQLite scanner.
                t.options
                    .insert("database_type".into(), Value::String("duckdb".into()));
                t.source.db = Some("data/real.db".into());
                register(&e, &project, &t).unwrap();
                e.query("SELECT * FROM retry").unwrap();
                // Restore this engine before testing the next source format.
                let alias = e
                    .state
                    .lock()
                    .unwrap()
                    .attached
                    .values()
                    .next()
                    .unwrap()
                    .clone();
                e.exec(&format!("DROP VIEW retry; DETACH {}", quote_ident(&alias)))
                    .unwrap();
                e.state.lock().unwrap().attached.clear();
            }
        }
    }
}
