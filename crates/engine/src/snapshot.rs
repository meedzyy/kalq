//! Columnar snapshots of local text sources (CSV/TSV/JSON/NDJSON/XLSX).
//!
//! Text files are parsed once into a zstd Parquet file under `<project>/.cache/snapshots/`
//! and the table view reads the snapshot. A snapshot is keyed on a fingerprint of the
//! source files (canonical path, size, mtime ns, inode), the table options, the session
//! time zone and [`SNAPSHOT_VERSION`]; a fresh snapshot costs one `stat` per source file.
//!
//! CSV typing is checked over the *whole* file while parsing it only once in the common
//! case: the sniffed (typed) read is copied straight to Parquet; only when it fails with a
//! conversion error is the offending column demoted to VARCHAR and the read retried.

use crate::dates::{self, DateColumn};
use crate::long;
use crate::register::{is_url, opt_args, READER_SKIP};
use crate::{quote_ident, quote_lit, Engine};
use kalq_core::{Error, Format, Project, Result, TableDef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Bump when the snapshot layout or the typing rules change.
pub(crate) const SNAPSHOT_VERSION: u32 = 4;
/// DuckDB's native row-group size: one row group per scan task.
const ROW_GROUP_SIZE: u32 = 122_880;
/// Error-driven column demotions before falling back to one whole-file type check.
const MAX_DEMOTE_RETRIES: usize = 4;
/// Leftover temp files (crashed builds) older than this are removed.
const STALE_TMP: Duration = Duration::from_secs(3600);
/// A replaced snapshot may still back a view in another open process (DuckDB reopens the file
/// on every scan), so it is only marked on replacement and deleted once this grace has passed.
const SUPERSEDED_GRACE: Duration = Duration::from_secs(24 * 3600);
const SUPERSEDED: &str = ".superseded";

/// Typing decisions recorded next to a snapshot (sidecar `.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Meta {
    /// column -> sniffed type that failed somewhere in the file (now VARCHAR)
    pub demoted: BTreeMap<String, String>,
    /// column -> type applied by the view (stored as text in the snapshot)
    #[serde(default)]
    pub casts: BTreeMap<String, String>,
    pub warnings: Vec<String>,
    /// Said on every opening, also for a table whose types were checked before.
    #[serde(default)]
    pub always: Vec<String>,
    /// Text columns converted to dates while building (informational: never read into SQL).
    #[serde(default)]
    pub dates: Vec<DateColumn>,
}

pub(crate) struct Snapshot {
    pub path: PathBuf,
    pub meta: Meta,
}

/// Local text sources are snapshotted unless `options: {snapshot: false}` or the engine is a
/// restricted inspection engine (which may not write to the project).
pub(crate) fn eligible(e: &Engine, t: &TableDef, loc: &str) -> bool {
    e.snapshots
        && matches!(
            t.format,
            Format::Csv | Format::Tsv | Format::Json | Format::Ndjson | Format::Xlsx
        )
        && t.source.url.is_none()
        && !is_url(loc)
        && t.options.get("snapshot") != Some(&Value::Bool(false))
}

/// DuckDB readers glob their path argument. A local file whose own name holds glob
/// characters (`report[2025].csv`, `a?.csv`) is escaped (`[[]`, `[?]`, `[*]`) so the reader
/// and the snapshot key see that one file, not whatever the text matches as a pattern.
pub(crate) fn reader_pattern(loc: &str) -> String {
    if !loc.contains(['*', '?', '[']) || is_url(loc) || std::fs::symlink_metadata(loc).is_err() {
        return loc.to_owned();
    }
    let mut out = String::with_capacity(loc.len() + 8);
    for c in loc.chars() {
        match c {
            '[' => out.push_str("[[]"),
            '?' => out.push_str("[?]"),
            '*' => out.push_str("[*]"),
            c => out.push(c),
        }
    }
    out
}

/// A glob pattern, unless `loc` names an existing file literally (`report[2025].csv`).
fn has_glob(loc: &str) -> bool {
    loc.contains(['*', '?', '[']) && std::fs::symlink_metadata(loc).is_err()
}

fn fnv64(data: &[u8], basis: u64) -> u64 {
    let mut h = basis;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn hash128(data: &[u8]) -> String {
    format!(
        "{:016x}{:016x}",
        fnv64(data, 0xcbf2_9ce4_8422_2325),
        fnv64(data, 0x8422_2325_cbf2_9ce4)
    )
}

/// Deterministic JSON (object keys sorted) so option order never changes the key.
fn canon(v: &Value, out: &mut String) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<_> = m.keys().collect();
            keys.sort();
            out.push('{');
            for k in keys {
                out.push_str(&Value::String(k.clone()).to_string());
                out.push(':');
                canon(&m[k], out);
                out.push(',');
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for x in a {
                canon(x, out);
                out.push(',');
            }
            out.push(']');
        }
        o => out.push_str(&o.to_string()),
    }
}

/// `(path, size, mtime_ns, inode)` of every source file, sorted.
fn source_files(e: &Engine, loc: &str) -> Result<Vec<(String, u64, u128, u64)>> {
    let paths: Vec<String> = if has_glob(loc) {
        e.query(&format!(
            "SELECT file FROM glob({}) ORDER BY file",
            quote_lit(loc)
        ))?
        .rows
        .iter()
        .filter_map(|r| r[0].as_str().map(str::to_owned))
        .collect()
    } else {
        vec![loc.to_owned()]
    };
    if paths.is_empty() {
        return Err(Error::Engine(format!(
            "IO Error: No files found that match the pattern \"{loc}\""
        )));
    }
    paths
        .into_iter()
        .map(|p| {
            let m = std::fs::metadata(&p).map_err(|er| {
                Error::Engine(format!(
                    "IO Error: No files found that match the pattern \"{p}\" ({er})"
                ))
            })?;
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            #[cfg(unix)]
            let ino = std::os::unix::fs::MetadataExt::ino(&m);
            #[cfg(not(unix))]
            let ino = 0u64;
            let canonical = crate::paths::canonical(Path::new(&p))
                .map(|c| c.to_string_lossy().into_owned())
                .unwrap_or(p);
            Ok((canonical, m.len(), mtime, ino))
        })
        .collect()
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(48)
        .collect()
}

/// File-name prefix unique to (schema, table); the key follows it.
fn table_prefix(t: &TableDef) -> String {
    let schema = t.schema.as_deref().unwrap_or("main");
    let id = format!("{schema}\0{}", t.name);
    format!(
        "{}__{}-{:08x}-",
        sanitize(schema),
        sanitize(&t.name),
        fnv64(id.as_bytes(), 0xcbf2_9ce4_8422_2325) as u32
    )
}

struct Key {
    dir: PathBuf,
    prefix: String,
    hash: String,
}

impl Key {
    fn parquet(&self) -> PathBuf {
        self.dir
            .join(format!("{}{}.parquet", self.prefix, self.hash))
    }
    fn meta(&self) -> PathBuf {
        self.dir.join(format!("{}{}.json", self.prefix, self.hash))
    }
}

/// `<project>/.cache/snapshots`. On the locked project catalog every component below the
/// (canonical) project root must be a real directory, never a symbolic link: see
/// [`project_subdir`] (on Unix each level is opened and created through the previous level's
/// directory handle without following links). A `.cache` or `snapshots` link (out of the
/// project, or into `data/`) is refused without writing anything.
fn snapshot_dir(e: &Engine, project: &Project) -> Result<PathBuf> {
    let Some(root) = e.project_root() else {
        return Ok(project.cache_dir().join("snapshots"));
    };
    let dir = project_subdir(root, &[".cache", "snapshots"]).map_err(|er| {
        Error::Invalid(format!(
            "snapshot directory must be a plain folder inside the project's .cache ({er})"
        ))
    })?;
    if !e.allowed.iter().any(|d| dir.starts_with(d)) {
        return Err(Error::Invalid(
            "snapshot directory must be inside the project's .cache".into(),
        ));
    }
    Ok(dir)
}

fn not_plain(p: &Path) -> std::io::Error {
    std::io::Error::other(format!("{} is not a plain directory", p.display()))
}

/// `root/<parts...>` as plain directories (no component a symbolic link), created if missing.
///
/// `root` must be canonical. Each part is one plain name: empty parts, `.`, `..` and path
/// separators are refused before anything is touched.
///
/// Unix: every level is opened from the previous level's directory handle with
/// `O_DIRECTORY | O_NOFOLLOW` and created with `mkdirat` on that handle, so a component
/// swapped for a link during the walk is refused and nothing is ever created through a link.
/// The returned path is then checked to still name the directory that was opened.
/// Other platforms: each component is checked with `symlink_metadata` before and after it is
/// created, and the whole path is re-verified at the end.
pub fn project_subdir(root: &Path, parts: &[&str]) -> std::io::Result<PathBuf> {
    for part in parts {
        if part.is_empty()
            || *part == "."
            || *part == ".."
            || part.contains(['/', '\\', '\0'])
            || Path::new(part).components().count() != 1
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("'{part}' is not a plain folder name"),
            ));
        }
    }
    project_subdir_checked(root, parts)
}

#[cfg(unix)]
fn project_subdir_checked(root: &Path, parts: &[&str]) -> std::io::Result<PathBuf> {
    use rustix::fs::{mkdirat, openat, Mode, OFlags, CWD};
    use rustix::io::Errno;
    use std::os::unix::fs::MetadataExt;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut dir = root.to_path_buf();
    let refused = |e: Errno, p: &Path| -> std::io::Error {
        // A link (ELOOP) or a non-directory (ENOTDIR) where a folder is expected.
        if e == Errno::LOOP || e == Errno::NOTDIR {
            not_plain(p)
        } else {
            e.into()
        }
    };
    let mut fd = openat(CWD, root, flags, Mode::empty()).map_err(|e| refused(e, root))?;
    for part in parts {
        dir.push(part);
        fd = match openat(&fd, *part, flags, Mode::empty()) {
            Ok(f) => f,
            Err(Errno::NOENT) => {
                match mkdirat(&fd, *part, Mode::from_raw_mode(0o777)) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(e) => return Err(refused(e, &dir)),
                }
                openat(&fd, *part, flags, Mode::empty()).map_err(|e| refused(e, &dir))?
            }
            Err(e) => return Err(refused(e, &dir)),
        };
    }
    // The path handed back must still name the folder that was opened: no component swapped
    // for a link (or renamed away) since the walk.
    let opened = std::fs::File::from(fd).metadata()?;
    let named = std::fs::metadata(&dir)?;
    if crate::paths::canonical(&dir)? != dir
        || opened.dev() != named.dev()
        || opened.ino() != named.ino()
    {
        return Err(not_plain(&dir));
    }
    Ok(dir)
}

/// Windows and other platforms: path checks before and after each create (no handle walk).
#[cfg(not(unix))]
fn project_subdir_checked(root: &Path, parts: &[&str]) -> std::io::Result<PathBuf> {
    let check = |p: &Path| -> std::io::Result<bool> {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_dir() => Ok(true),
            Ok(_) => Err(not_plain(p)),
            Err(er) if er.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(er) => Err(er),
        }
    };
    let mut dir = root.to_path_buf();
    for part in parts {
        dir.push(part);
        if !check(&dir)? {
            match std::fs::create_dir(&dir) {
                Ok(()) => {}
                Err(er) if er.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(er) => return Err(er),
            }
            if !check(&dir)? {
                return Err(not_plain(&dir));
            }
        }
    }
    // Re-verify the whole path after creation (a component swapped for a link meanwhile).
    if crate::paths::canonical(&dir)? != dir {
        return Err(not_plain(&dir));
    }
    Ok(dir)
}

fn key(e: &Engine, project: &Project, t: &TableDef, loc: &str) -> Result<Key> {
    let mut opts = serde_json::Map::new();
    for (k, v) in &t.options {
        if !READER_SKIP.contains(&k.as_str()) {
            opts.insert(k.clone(), v.clone());
        }
    }
    let tz = e
        .query("SELECT current_setting('TimeZone')")?
        .rows
        .first()
        .and_then(|r| r[0].as_str().map(str::to_owned))
        .unwrap_or_default();
    let mut s = format!("v{SNAPSHOT_VERSION}|{:?}|{tz}|{loc}|", t.format);
    canon(&Value::Object(opts), &mut s);
    for (p, size, mtime, ino) in source_files(e, loc)? {
        s.push_str(&format!("\n{p}|{size}|{mtime}|{ino}"));
    }
    Ok(Key {
        dir: snapshot_dir(e, project)?,
        prefix: table_prefix(t),
        hash: hash128(s.as_bytes()),
    })
}

/// Column types a snapshot view may apply with `CAST` (see [`build_csv`]).
const CAST_TYPES: &[&str] = &["BOOLEAN"];

/// A plain file (not a symbolic link, not a directory).
fn is_plain_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

/// Open an existing file for reading without following a link at its last component.
fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    o.open(path)
}

/// Create `path` as a new file (`O_EXCL`: fails on any existing entry, a dangling link
/// included), for temp files written next to snapshots.
fn create_new(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// The sidecar metadata: `Ok(None)` when absent, `Err` when it is a link, unreadable,
/// or names a cast type outside [`CAST_TYPES`] (the snapshot is then rebuilt).
fn read_meta(path: &Path) -> std::result::Result<Option<Meta>, ()> {
    match std::fs::symlink_metadata(path) {
        Err(er) if er.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.file_type().is_file() => {}
        _ => return Err(()),
    }
    let mut bytes = vec![];
    open_nofollow(path)
        .and_then(|mut f| std::io::Read::read_to_end(&mut f, &mut bytes))
        .map_err(|_| ())?;
    let meta: Meta = serde_json::from_slice(&bytes).map_err(|_| ())?;
    if meta
        .casts
        .values()
        .all(|ty| CAST_TYPES.contains(&ty.as_str()))
    {
        Ok(Some(meta))
    } else {
        Err(())
    }
}

/// Retire this table's snapshots for other keys and remove crashed temp files.
///
/// Superseded snapshots get a `<file>.superseded` marker first and are deleted by a later
/// collection once the marker is older than [`SUPERSEDED_GRACE`], so a process that still has a
/// view over the old file keeps working until it re-registers.
fn gc(k: &Key) {
    let Ok(rd) = std::fs::read_dir(&k.dir) else {
        return;
    };
    let keep_pq = format!("{}{}.parquet", k.prefix, k.hash);
    let keep_meta = format!("{}{}.json", k.prefix, k.hash);
    let now = SystemTime::now();
    // Never follow links: ages come from the entry itself, markers are created exclusively.
    let age = |p: &Path| {
        std::fs::symlink_metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| now.duration_since(m).ok())
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&k.prefix) else {
            continue;
        };
        if name == keep_pq || name == keep_meta {
            continue;
        }
        let path = ent.path();
        if let Some(target) = name.strip_suffix(SUPERSEDED) {
            // Orphaned marker (its snapshot is gone or became current again).
            if target == keep_pq
                || target == keep_meta
                || std::fs::symlink_metadata(k.dir.join(target)).is_err()
            {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        if rest.contains(".tmp-") {
            if age(&path).is_some_and(|a| a > STALE_TMP) {
                let _ = std::fs::remove_file(&path);
            }
            continue; // otherwise possibly another process building right now
        }
        if !(rest.ends_with(".parquet") || rest.ends_with(".json")) {
            continue;
        }
        let marker = k.dir.join(format!("{name}{SUPERSEDED}"));
        if std::fs::symlink_metadata(&marker).is_err() {
            // `create_new` (O_EXCL) fails on any existing entry, a dangling link included.
            let _ = create_new(&marker);
        } else if age(&marker).is_some_and(|a| a > SUPERSEDED_GRACE) {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(&marker);
        }
    }
}

fn tmp_name(p: &Path) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut s = p.as_os_str().to_owned();
    s.push(format!(".tmp-{}-{nanos}", std::process::id()));
    PathBuf::from(s)
}

/// `COPY` into `out`, which [`reserve`] created first; DuckDB writes it in place
/// (`USE_TMP_FILE false`) instead of creating a sibling temp file of its own.
fn copy_sql(select: &str, out: &Path) -> String {
    format!(
        "COPY ({select}) TO {} (FORMAT parquet, COMPRESSION zstd, ROW_GROUP_SIZE {ROW_GROUP_SIZE}, USE_TMP_FILE false)",
        quote_lit(&out.to_string_lossy())
    )
}

/// (Re)create the empty build target `out` exclusively, before DuckDB writes to it.
fn reserve(out: &Path) -> Result<()> {
    create_new(out)?;
    Ok(())
}

/// Return the fresh snapshot for `t`, building it (once) when missing or stale.
///
/// `loc` is the literal source (path or glob): it keys and fingerprints the snapshot. DuckDB
/// readers get [`reader_pattern`]`(loc)`, which escapes glob characters of a literal file.
pub(crate) fn ensure(e: &Engine, project: &Project, t: &TableDef, loc: &str) -> Result<Snapshot> {
    let k = key(e, project, t, loc)?;
    let path = k.parquet();
    // Reuse only a plain snapshot file with valid metadata; anything else (a link, tampered
    // metadata) is rebuilt, and publishing renames over it without following links.
    if is_plain_file(&path) {
        if let Ok(meta) = read_meta(&k.meta()) {
            gc(&k);
            return Ok(Snapshot {
                meta: meta.unwrap_or_default(),
                path,
            });
        }
    }
    if e.project_root().is_none() {
        // The locked project catalog's folder was created (link-safely) by `snapshot_dir`.
        std::fs::create_dir_all(&k.dir)?;
    }
    let tmp = tmp_name(&path);
    // Not ours to remove when the exclusive create fails.
    reserve(&tmp)?;
    let built = build(e, t, &reader_pattern(loc), &tmp);
    let meta = match built {
        Ok(m) => m,
        Err(er) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(er);
        }
    };
    let meta_tmp = tmp_name(&k.meta());
    let publish = (|| -> Result<()> {
        std::io::Write::write_all(&mut create_new(&meta_tmp)?, &serde_json::to_vec(&meta)?)?;
        std::fs::rename(&meta_tmp, k.meta())?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if let Err(er) = publish {
        let _ = std::fs::remove_file(&tmp);
        let _ = std::fs::remove_file(&meta_tmp);
        return Err(er);
    }
    e.state.lock().unwrap().snapshot_builds += 1;
    gc(&k);
    Ok(Snapshot { path, meta })
}

/// Make `snap` (built for some def) also serve `t` without a rebuild — used when the
/// caller persists the inferred `types` overrides, which yields an identical read.
pub(crate) fn alias(
    e: &Engine,
    project: &Project,
    snap: &Snapshot,
    t: &TableDef,
    loc: &str,
) -> Result<()> {
    let k = key(e, project, t, loc)?;
    let target = k.parquet();
    // Entries are never followed: an existing plain snapshot is kept, anything else at the
    // target (a link) is replaced by the rename, and only plain source files are copied.
    if target == snap.path || is_plain_file(&target) {
        return Ok(());
    }
    let src_meta = snap.path.with_extension("json");
    for (src, dst) in [(&src_meta, k.meta()), (&snap.path, target)] {
        if !is_plain_file(src) {
            continue;
        }
        let tmp = tmp_name(&dst);
        let staged = (|| -> std::io::Result<()> {
            // Both create `tmp` exclusively (a hard link fails on an existing entry too).
            if std::fs::hard_link(src, &tmp).is_err() {
                let mut from = open_nofollow(src)?;
                let mut to = create_new(&tmp)?;
                std::io::copy(&mut from, &mut to)?;
            }
            std::fs::rename(&tmp, &dst)
        })();
        if let Err(er) = staged {
            let _ = std::fs::remove_file(&tmp);
            return Err(er.into());
        }
    }
    Ok(())
}

fn build(e: &Engine, t: &TableDef, loc: &str, out: &Path) -> Result<Meta> {
    match t.format {
        Format::Csv | Format::Tsv => build_csv(e, t, loc, out),
        Format::Json | Format::Ndjson => {
            let fmt = if t.format == Format::Ndjson {
                "'newline_delimited'"
            } else {
                "'auto'"
            };
            let run = |def: &TableDef| -> Result<()> {
                let args = opt_args(def, READER_SKIP, &[("format", fmt)])?;
                let select = format!("SELECT * FROM read_json_auto({}{args})", quote_lit(loc));
                e.exec(&copy_sql(&e.exact_for_parquet(&select), out))
            };
            let meta = || -> Result<Meta> {
                Ok(Meta {
                    // Beyond 21 digits a DOUBLE is a measurement, not an identifier.
                    warnings: e
                        .long_doubles(&parquet_from(out), "1e21")?
                        .iter()
                        .map(|c| long::json_warning(&t.name, c))
                        .collect(),
                    ..Default::default()
                })
            };
            match run(t) {
                Ok(()) => meta(),
                // Sampled inference failed later in the file: infer over every record.
                Err(er)
                    if !t.options.contains_key("sample_size")
                        && !t.options.contains_key("columns") =>
                {
                    let _ = std::fs::remove_file(out);
                    reserve(out)?;
                    let mut def = t.clone();
                    def.options.insert("sample_size".into(), Value::from(-1));
                    run(&def).map_err(|_| er)?;
                    meta()
                }
                Err(er) => Err(er),
            }
        }
        Format::Xlsx => {
            let args = opt_args(t, READER_SKIP, &[])?;
            e.exec(&copy_sql(
                &format!("SELECT * FROM read_xlsx({}{args})", quote_lit(loc)),
                out,
            ))?;
            let mut meta = Meta::default();
            let cols = date_sample(e, t, &parquet_from(out), None)?;
            convert_dates(e, t, out, &cols, &mut meta)?;
            Ok(meta)
        }
        f => Err(Error::Unsupported(format!("snapshot of {f:?}"))),
    }
}

pub(crate) fn csv_defaults(t: &TableDef) -> &'static [(&'static str, &'static str)] {
    if t.format == Format::Tsv {
        &[("delim", "'\\t'")]
    } else {
        &[]
    }
}

fn parquet_from(p: &Path) -> String {
    format!("read_parquet({})", quote_lit(&p.to_string_lossy()))
}

/// Candidate text-date columns of the relation `from` for [`dates::plan`]: text columns whose
/// first [`dates::SAMPLE_ROWS`] rows hold only text dates, plus columns empty there whose
/// values in a screening pass are all text dates. The screening pass is one multi-column
/// aggregate over `from` (bounded to `window` rows when given). Columns with any non-date
/// value and columns with no value at all are never candidates. None when the table opts
/// out, and never columns the user typed explicitly.
pub(crate) fn date_sample(
    e: &Engine,
    t: &TableDef,
    from: &str,
    window: Option<usize>,
) -> Result<Vec<String>> {
    dates::DateOrder::of(t)?;
    if !dates::enabled(t) {
        return Ok(vec![]);
    }
    let sample = format!("(SELECT * FROM {from} LIMIT {})", dates::SAMPLE_ROWS);
    let s = dates::sample_columns(e, &sample)?;
    let mut out: Vec<String> = s
        .dates
        .into_iter()
        .filter(|c| !dates::explicit(t, c))
        .collect();
    let empty: Vec<String> = s
        .empty
        .into_iter()
        .filter(|c| !dates::explicit(t, c))
        .collect();
    let screen = match window {
        Some(n) => format!("(SELECT * FROM {from} LIMIT {n})"),
        None => from.to_owned(),
    };
    out.extend(dates::classify(e, &screen, &empty)?.dates);
    Ok(out)
}

/// Text-date columns of a CSV/TSV source.
#[derive(Debug, Default)]
pub(crate) struct DateCandidates {
    /// Read as text (never typed by DuckDB's sniffer) and converted by [`dates::plan`].
    pub text: Vec<String>,
    /// Empty in the first [`dates::WINDOW_ROWS`] rows: screened once the file is read into a
    /// snapshot (a columnar pass), and planned only when its values are text dates.
    pub late: Vec<String>,
}

impl DateCandidates {
    /// Whether any column is read as text for conversion (`late` columns are only screened
    /// later, in a snapshot build).
    pub fn has_text(&self) -> bool {
        !self.text.is_empty()
    }
}

/// [`DateCandidates`] from the raw text of a CSV/TSV source, in at most two bounded passes:
/// the first [`dates::SAMPLE_ROWS`] rows, then (only when some columns are empty there) one
/// multi-column pass over the first [`dates::WINDOW_ROWS`] rows for those columns. The window
/// covers DuckDB's default sniffer sample, so a sparse column the sniffer would type as a date
/// is read as text here and its order is Kalq's, never the sniffer's.
pub(crate) fn csv_date_sample(e: &Engine, t: &TableDef, loc: &str) -> Result<DateCandidates> {
    dates::DateOrder::of(t)?;
    if !dates::enabled(t) {
        return Ok(DateCandidates::default());
    }
    let raw_args = opt_args(
        t,
        &[
            READER_SKIP,
            &["auto_type_candidates", "all_varchar", "types"],
        ]
        .concat(),
        csv_defaults(t),
    )?;
    let raw = format!(
        "read_csv_auto({}{raw_args}, all_varchar=true)",
        quote_lit(loc)
    );
    let sample = format!("(SELECT * FROM {raw} LIMIT {})", dates::SAMPLE_ROWS);
    let s = dates::sample_columns(e, &sample)?;
    let mut out = DateCandidates {
        text: s
            .dates
            .into_iter()
            .filter(|c| !dates::explicit(t, c))
            .collect(),
        late: vec![],
    };
    let empty: Vec<String> = s
        .empty
        .into_iter()
        .filter(|c| !dates::explicit(t, c))
        .collect();
    if !empty.is_empty() {
        // Never less than the sniffer's own sample (`sample_size`; -1 is the whole file). A
        // `union_by_name` glob is screened whole: DuckDB sniffs each of its files on its own,
        // so a column first filled in a later file could otherwise be typed (and a date read
        // in the sniffer's order) past a window that the first file fills.
        let union_glob =
            t.options.get("union_by_name") == Some(&Value::Bool(true)) && has_glob(loc);
        let rows = match t.options.get("sample_size").and_then(Value::as_i64) {
            _ if union_glob => None,
            Some(n) if n < 0 => None,
            Some(n) => Some((n as usize).max(dates::WINDOW_ROWS)),
            None => Some(dates::WINDOW_ROWS),
        };
        let window = match rows {
            Some(n) => format!("(SELECT * FROM {raw} LIMIT {n})"),
            None => raw.clone(),
        };
        let w = dates::classify(e, &window, &empty)?;
        out.text.extend(w.dates);
        out.late = w.empty;
    }
    Ok(out)
}

/// Convert the planned text-date columns of the snapshot being built at `out` (rewritten in
/// place through a fresh temp file) and record them in `meta`.
fn convert_dates(
    e: &Engine,
    t: &TableDef,
    out: &Path,
    cols: &[String],
    meta: &mut Meta,
) -> Result<()> {
    let from = parquet_from(out);
    let (plan, warnings) = dates::plan(e, t, &from, cols)?;
    meta.warnings.extend(warnings);
    if plan.is_empty() {
        return Ok(());
    }
    let tmp = tmp_name(out);
    reserve(&tmp)?;
    let done = e
        .exec(&copy_sql(&dates::select(&from, &plan), &tmp))
        .and_then(|()| Ok(std::fs::rename(&tmp, out)?));
    if let Err(er) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(er);
    }
    for d in &plan {
        meta.demoted.remove(&d.column);
    }
    meta.dates = plan;
    Ok(())
}

/// Sniffed `(column, type)` for the reader as configured (sample only; cheap).
pub(crate) fn sniff(e: &Engine, t: &TableDef, loc: &str) -> Result<Vec<(String, String)>> {
    let args = opt_args(t, READER_SKIP, csv_defaults(t))?;
    let cols = e.query(&format!(
        "DESCRIBE SELECT * FROM read_csv_auto({}{args})",
        quote_lit(loc)
    ))?;
    Ok(cols
        .rows
        .iter()
        .filter_map(|r| Some((r[0].as_str()?.to_owned(), r[1].as_str()?.to_owned())))
        .collect())
}

/// SQL predicate: `col` holds a non-empty value that does not convert to `ty`.
fn fails(col: &str, ty: &str) -> String {
    let c = quote_ident(col);
    if ty == "BOOLEAN" {
        format!("{c} IS NOT NULL AND {c} <> '' AND lower(trim({c})) NOT IN ('true','false','t','f','1','0')")
    } else {
        format!("{c} IS NOT NULL AND {c} <> '' AND TRY_CAST({c} AS {ty}) IS NULL")
    }
}

/// One aggregate pass over `from` (VARCHAR columns): failures per candidate column.
pub(crate) fn count_failures(
    e: &Engine,
    from: &str,
    candidates: &[(String, String)],
) -> Result<Vec<u64>> {
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    // `ty` is DuckDB's own sniffed type; it is still rebuilt from the type grammar before it
    // reaches SQL, so nothing but a well-formed type can be interpolated.
    let counts = candidates
        .iter()
        .map(|(c, ty)| {
            Ok(format!(
                "COUNT(*) FILTER (WHERE {})",
                fails(c, &crate::checked_type(ty)?)
            ))
        })
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let r = e.query(&format!("SELECT {counts} FROM {from}"))?;
    Ok(r.rows[0].iter().map(|v| v.as_u64().unwrap_or(0)).collect())
}

pub(crate) fn lost_warning(table: &str, col: &str, ty: &str, n: u64) -> String {
    format!(
        "table '{table}', column '{col}': auto-typing as {ty} would lose {n} non-empty values; retained VARCHAR"
    )
}

/// Column named by a DuckDB CSV conversion error, if it is one of `candidates`.
fn failing_column<'a>(
    msg: &str,
    candidates: &'a [(String, String)],
) -> Option<&'a (String, String)> {
    let find = |marker: &str, end: &str| -> Option<String> {
        let i = msg.find(marker)? + marker.len();
        let rest = &msg[i..];
        Some(rest[..rest.find(end)?].to_owned())
    };
    let name =
        find("converting column \"", "\"").or_else(|| find("Column ", " is being converted"))?;
    candidates.iter().find(|(c, _)| *c == name)
}

fn build_csv(e: &Engine, t: &TableDef, loc: &str, out: &Path) -> Result<Meta> {
    let user_types = t.options.get("types");
    let explicit = user_types.and_then(Value::as_object);
    let can_demote = !t.options.contains_key("columns")
        && t.options.get("all_varchar") != Some(&Value::Bool(true))
        && !matches!(user_types, Some(v) if !v.is_object());
    // Text dates are read as text and converted by Kalq after the read (see `dates`).
    let date_text = csv_date_sample(e, t, loc)?;
    // Sniffed non-VARCHAR columns the user did not type explicitly (sample only; cheap).
    let candidates: Vec<(String, String)> = if can_demote {
        sniff(e, t, loc)?
            .into_iter()
            .filter(|(c, ty)| {
                ty != "VARCHAR"
                    && !explicit.is_some_and(|m| m.contains_key(c))
                    && !date_text.text.contains(c)
            })
            .collect()
    } else {
        vec![]
    };
    // BOOLEAN candidates are read as text and only typed when every value is a strict
    // boolean literal ('YES'/'Y' and the 'F'/'M' trap stay text).
    let bools: Vec<(String, String)> = candidates
        .iter()
        .filter(|(_, ty)| ty == "BOOLEAN")
        .cloned()
        .collect();
    let mut demoted: BTreeMap<String, String> = BTreeMap::new();
    let mut retries = 0;
    let mut checked = false;
    loop {
        let mut def = t.clone();
        if !demoted.is_empty() || !bools.is_empty() || !date_text.text.is_empty() {
            let mut types = explicit.cloned().unwrap_or_default();
            for c in demoted
                .keys()
                .chain(bools.iter().map(|(c, _)| c))
                .chain(date_text.text.iter())
            {
                types.insert(c.clone(), Value::from("VARCHAR"));
            }
            def.options.insert("types".into(), Value::Object(types));
        }
        let args = opt_args(&def, READER_SKIP, csv_defaults(t))?;
        let select = format!("SELECT * FROM read_csv_auto({}{args})", quote_lit(loc));
        let sql = copy_sql(&e.exact_for_parquet(&select), out);
        let err = match e.exec(&sql) {
            Ok(()) => break,
            Err(er) => er,
        };
        let _ = std::fs::remove_file(out);
        reserve(out)?;
        let open: Vec<(String, String)> = candidates
            .iter()
            .filter(|(c, ty)| ty != "BOOLEAN" && !demoted.contains_key(c))
            .cloned()
            .collect();
        if retries < MAX_DEMOTE_RETRIES {
            if let Some((c, ty)) = failing_column(&err.to_string(), &open) {
                demoted.insert(c.clone(), ty.clone());
                retries += 1;
                continue;
            }
        }
        if checked || open.is_empty() {
            return Err(err);
        }
        // Many bad columns or an unrecognised error: one whole-file check over raw text.
        checked = true;
        let raw_args = opt_args(
            t,
            &[
                READER_SKIP,
                &["auto_type_candidates", "all_varchar", "types"],
            ]
            .concat(),
            csv_defaults(t),
        )?;
        let raw = format!(
            "read_csv_auto({}{raw_args}, all_varchar=true)",
            quote_lit(loc)
        );
        let before = demoted.len();
        for ((c, ty), n) in open.iter().zip(count_failures(e, &raw, &open)?) {
            if n > 0 {
                demoted.insert(c.clone(), ty.clone());
            }
        }
        if demoted.len() == before {
            return Err(err);
        }
    }
    let mut meta = Meta {
        demoted,
        ..Default::default()
    };
    // Text dates: the sampled columns, columns empty in the screening window whose values (in
    // the columnar snapshot) are all text dates, and date/timestamp guesses that failed later
    // in the file. All-empty and non-date columns are never planned.
    let mut date_cols = date_text.text.clone();
    if !date_text.late.is_empty() {
        // Only columns still text in the snapshot: a column DuckDB typed itself (for example
        // in a later file of a `union_by_name` glob) is never screened as text.
        let text_cols: Vec<String> = e
            .query(&format!("DESCRIBE SELECT * FROM {}", parquet_from(out)))?
            .rows
            .iter()
            .filter(|r| r[1].as_str() == Some("VARCHAR"))
            .filter_map(|r| r[0].as_str().map(str::to_owned))
            .collect();
        let late: Vec<String> = date_text
            .late
            .iter()
            .filter(|c| text_cols.contains(c))
            .cloned()
            .collect();
        date_cols.extend(dates::classify(e, &parquet_from(out), &late)?.dates);
    }
    for (c, ty) in &meta.demoted {
        if (ty.starts_with("DATE") || ty.starts_with("TIMESTAMP")) && !date_cols.contains(c) {
            date_cols.push(c.clone());
        }
    }
    if dates::enabled(t) {
        convert_dates(e, t, out, &date_cols, &mut meta)?;
    }
    if candidates.iter().any(|(_, ty)| ty == "HUGEINT") {
        let now = e.query(&format!("DESCRIBE SELECT * FROM {}", parquet_from(out)))?;
        for (c, _) in candidates.iter().filter(|(c, ty)| {
            ty == "HUGEINT"
                && !meta.demoted.contains_key(c)
                && now
                    .rows
                    .iter()
                    .any(|r| r[0].as_str() == Some(c) && r[1].as_str() == Some("VARCHAR"))
        }) {
            meta.always.push(long::text_warning(&t.name, c));
        }
    }
    // Long whole numbers among decimal ones: the column is DOUBLE and rounds them. Say so.
    let doubles = e.long_doubles(&parquet_from(out), "1e300")?;
    if !doubles.is_empty() {
        let raw_args = opt_args(
            t,
            &[
                READER_SKIP,
                &["auto_type_candidates", "all_varchar", "types", "columns"],
            ]
            .concat(),
            csv_defaults(t),
        )?;
        let raw = format!(
            "read_csv_auto({}{raw_args}, all_varchar=true)",
            quote_lit(loc)
        );
        // Names the person gave with `columns` are not in the raw read: then nothing is said.
        if let Ok(counts) = e.count_rounded(&raw, &doubles) {
            for (c, n) in doubles.iter().zip(counts).filter(|(_, n)| *n > 0) {
                meta.warnings.push(long::rounded_warning(&t.name, c, n));
            }
        }
    }
    // One columnar pass over the text-read columns: strict-boolean check + lost values.
    let lossy: Vec<(String, String)> = meta
        .demoted
        .iter()
        .map(|(c, ty)| (c.clone(), ty.clone()))
        .chain(bools.iter().cloned())
        .collect();
    let from = format!("read_parquet({})", quote_lit(&out.to_string_lossy()));
    for ((c, ty), n) in lossy.iter().zip(count_failures(e, &from, &lossy)?) {
        if ty == "BOOLEAN" {
            if n == 0 {
                meta.casts.insert(c.clone(), ty.clone());
            } else {
                meta.demoted.insert(c.clone(), ty.clone());
            }
        } else if n > 0 {
            meta.warnings.push(lost_warning(&t.name, c, ty, n));
        }
    }
    Ok(meta)
}

/// `SELECT` over a snapshot, applying the recorded column casts.
pub(crate) fn select(snap: &Snapshot) -> String {
    let from = format!("read_parquet({})", quote_lit(&snap.path.to_string_lossy()));
    if snap.meta.casts.is_empty() {
        return format!("SELECT * FROM {from}");
    }
    let casts = snap
        .meta
        .casts
        .iter()
        // read_meta and build_csv admit only CAST_TYPES; never interpolate anything else.
        .filter(|(_, ty)| CAST_TYPES.contains(&ty.as_str()))
        .map(|(c, ty)| {
            let q = quote_ident(c);
            format!("CAST(NULLIF(trim({q}), '') AS {ty}) AS {q}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    if casts.is_empty() {
        return format!("SELECT * FROM {from}");
    }
    format!("SELECT * REPLACE ({casts}) FROM {from}")
}
