//! Reproducible bundles: a zip with project.yaml, chart specs, data as Parquet,
//! HTML pages and a hashed manifest.

use crate::{export::copy_to, hex, Result};
use kalq_core::{Error, Format, Project, Source, TableDef};
use kalq_engine::remote::{self, RemoteTable};
use kalq_engine::{quote_ident, DbConn, Engine, LocalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, Clone, Default)]
pub struct BundleExtras {
    /// (page name, HTML) written to `pages/<name>.html`.
    pub html_pages: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub tool: String,
    pub version: String,
    pub created_at: String,
    pub files: Vec<FileEntry>,
    pub run_order: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub checked: usize,
    pub mismatched: Vec<String>,
    pub missing: Vec<String>,
    /// Files present in the zip but not listed in the manifest.
    pub unlisted: Vec<String>,
}

impl VerifyReport {
    pub fn is_ok(&self) -> bool {
        self.mismatched.is_empty() && self.missing.is_empty() && self.unlisted.is_empty()
    }
}

fn zerr(e: zip::result::ZipError) -> Error {
    Error::Engine(format!("zip: {e}"))
}

fn safe_component(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let t = t.trim_matches('.').to_string();
    if t.is_empty() {
        "_".into()
    } else {
        t
    }
}

struct Zw {
    zip: ZipWriter<std::fs::File>,
    files: Vec<FileEntry>,
}

impl Zw {
    fn add_bytes(&mut self, path: &str, bytes: &[u8], rows: Option<u64>) -> Result<()> {
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        self.zip.start_file(path, opts).map_err(zerr)?;
        self.zip.write_all(bytes)?;
        self.files.push(FileEntry {
            path: path.to_string(),
            sha256: hex(&Sha256::digest(bytes)),
            bytes: bytes.len() as u64,
            rows,
        });
        Ok(())
    }

    fn add_file(&mut self, path: &str, file: &Path, rows: Option<u64>) -> Result<()> {
        // Parquet is already compressed: store, don't deflate.
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        self.zip.start_file(path, opts).map_err(zerr)?;
        let mut f = std::fs::File::open(file)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            self.zip.write_all(&buf[..n])?;
            total += n as u64;
        }
        self.files.push(FileEntry {
            path: path.to_string(),
            sha256: hex(&h.finalize()),
            bytes: total,
            rows,
        });
        Ok(())
    }
}

/// Write one project table to `out` as zstd Parquet on an engine confined to that table's
/// source: a local source file (and its database sidecars) plus `out`, or the network with no
/// local file system. Nothing else the source refers to (a stored view's file, say) is readable.
/// The canonical path of a table's local source, which must stay inside the project (as on
/// the project catalog): no `..` or absolute path out, and no symlink that leaves it.
fn contained_source(project: &Project, table: &str, source: &str) -> Result<PathBuf> {
    let root = kalq_core::paths::canonical(&project.dir)?;
    let path = project.resolve(source);
    let canon = kalq_core::paths::canonical(&path)
        .map_err(|e| Error::NotFound(format!("table '{table}' source {}: {e}", path.display())))?;
    if !canon.starts_with(&root) {
        return Err(Error::Invalid(format!(
            "table '{table}' reads {}, which is outside the project; bundles include only project files",
            path.display()
        )));
    }
    Ok(canon)
}

/// `CREATE TABLE __kalq_bundle (...)` for the columns `DESCRIBE` reported. The type text can
/// come from a remote source (struct field names, enum labels), so each type is parsed against
/// the DuckDB type grammar and rebuilt ([`kalq_engine::checked_type`]); a type that does not
/// parse refuses the bundle instead of reaching SQL. Names are quoted identifiers.
pub(crate) fn bundle_table_sql(rows: &[Vec<serde_json::Value>]) -> Result<String> {
    if rows.is_empty() {
        return Err(Error::Invalid(
            "a bundled table needs at least one column".into(),
        ));
    }
    let cols = rows
        .iter()
        .map(|r| {
            let ty =
                kalq_engine::checked_type(r.get(1).and_then(|v| v.as_str()).unwrap_or("VARCHAR"))?;
            Ok(format!(
                "{} {ty}",
                quote_ident(r.first().and_then(|v| v.as_str()).unwrap_or_default())
            ))
        })
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    Ok(format!("CREATE TABLE __kalq_bundle ({cols})"))
}

fn materialize_table(project: &Project, t: &TableDef, out: &Path) -> Result<u64> {
    let relation = format!(
        "{}.{}",
        quote_ident(t.schema.as_deref().unwrap_or("main")),
        quote_ident(&t.name)
    );
    let sql = format!("SELECT * FROM {relation}");
    // Write `out` in place: the engine may not create DuckDB's temporary sibling file.
    let opts = "FORMAT parquet, COMPRESSION zstd, USE_TMP_FILE false";
    let duckdb_file = t.options.get("database_type").and_then(|v| v.as_str()) == Some("duckdb");
    if remote::is_remote(t) {
        // A remote table (URL or database server) is read by the typed remote operation: the
        // network engine never leaves kalq-engine, the table must pass the network policy
        // (no `file:`, no local path, no SQLite, no Arrow), and no local file is opened here.
        let remote = RemoteTable::parse(t)?;
        // The writer may create only `out`.
        std::fs::File::create(out)?;
        let read = remote::read_table(project, &remote)?;
        // `CREATE TABLE __kalq_bundle` runs on `writer`: a local, locked inspection engine
        // (external access off, configuration locked, installs closed). Its column list is
        // rebuilt from the parsed types below.
        let writer = Engine::open_inspection(&[out], &[])?;
        writer.exec(&bundle_table_sql(&read.describe.rows)?)?;
        writer
            .with_connection(|c| {
                let mut app = c.appender("__kalq_bundle")?;
                for b in read.data.to_arrow() {
                    app.append_record_batch(b)?;
                }
                app.flush()
            })
            .map_err(|e| Error::Engine(e.to_string()))?;
        return copy_to(&writer, "SELECT * FROM __kalq_bundle", out, opts);
    }
    let mut extensions = vec![];
    match t.format {
        Format::Xlsx => extensions.push(LocalExtension::Excel),
        Format::Sqlite if !duckdb_file => extensions.push(LocalExtension::Sqlite),
        _ => {}
    }
    // The writer may create only `out`.
    std::fs::File::create(out)?;
    let source = match (&t.source.db, &t.source.path) {
        (Some(d), _) if t.format == Format::Sqlite => d,
        (_, Some(p)) => p,
        _ => {
            return Err(Error::Invalid(format!(
                "table '{}' has no local source",
                t.name
            )))
        }
    };
    let source = contained_source(project, &t.name, source)?;
    // Register the checked canonical file, not the raw `source` text resolved again (which a
    // link swapped in meanwhile could point elsewhere).
    let canonical = source
        .to_str()
        .ok_or_else(|| Error::Invalid(format!("table '{}': source path must be UTF-8", t.name)))?
        .to_owned();
    let mut checked = t.clone();
    if t.format == Format::Sqlite && t.source.db.is_some() {
        checked.source.db = Some(canonical);
    } else {
        checked.source.path = Some(canonical);
    }
    let engine = Engine::open_inspection(&[source.as_path(), out], &extensions)?;
    engine.register_table(project, &checked)?;
    copy_to(&engine, &sql, out, opts)
}

/// Write a reproducible bundle of `project` to `out_zip`.
/// Tables are materialised as zstd Parquet; the bundled `project.yaml` points at them.
pub fn export_bundle(project: &Project, out_zip: &Path, extras: &BundleExtras) -> Result<Manifest> {
    export_bundle_with_overwrite(project, out_zip, extras, true)
}

/// Publish the completed bundle, requiring a new destination when `overwrite` is false.
pub fn export_bundle_with_overwrite(
    project: &Project,
    out_zip: &Path,
    extras: &BundleExtras,
    overwrite: bool,
) -> Result<Manifest> {
    for table in &project.tables {
        kalq_core::refuse_database(table)?;
    }
    if let Some(p) = out_zip.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    let dir = out_zip
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let scratch = tempfile::tempdir_in(dir)?;

    let mut bundled = project.clone();
    bundled.tables.clear();
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    let mut zw = Zw {
        zip: ZipWriter::new(tmp.reopen()?),
        files: vec![],
    };
    let mut run_order = vec![];
    let mut used = BTreeSet::new();

    // data
    for (i, t) in project.tables.iter().enumerate() {
        let mut rel = match &t.schema {
            Some(s) => format!(
                "data/{}/{}.parquet",
                safe_component(s),
                safe_component(&t.name)
            ),
            None => format!("data/{}.parquet", safe_component(&t.name)),
        };
        if !used.insert(rel.to_lowercase()) {
            rel = rel.replace(".parquet", &format!("-{i}.parquet"));
            used.insert(rel.to_lowercase());
        }
        let tmp = scratch.path().join(format!("t{i}.parquet"));
        let rows = materialize_table(project, t, &tmp)?;
        zw.add_file(&rel, &tmp, Some(rows))?;
        run_order.push(format!("table:{}", t.name));
        bundled.tables.push(TableDef {
            name: t.name.clone(),
            source: Source {
                path: Some(rel),
                ..Default::default()
            },
            format: Format::Parquet,
            options: Default::default(),
            schema: t.schema.clone(),
        });
    }

    // chart specs
    let mut chart_used = BTreeSet::new();
    for c in &mut bundled.charts {
        let src = project.resolve(&c.spec_path);
        let bytes = std::fs::read(&src)
            .map_err(|e| Error::NotFound(format!("chart spec {}: {e}", src.display())))?;
        let rel = if !Path::new(&c.spec_path).is_absolute()
            && !c.spec_path.split('/').any(|p| p == "..")
        {
            c.spec_path.clone()
        } else {
            let fname = Path::new(&c.spec_path)
                .file_name()
                .map(|f| safe_component(&f.to_string_lossy()))
                .unwrap_or_else(|| "chart.json".into());
            format!("charts/{fname}")
        };
        if chart_used.insert(rel.clone()) {
            zw.add_bytes(&rel, &bytes, None)?;
        }
        c.spec_path = rel;
    }
    for f in &project.formulas {
        run_order.push(format!("formula:{}", f.name));
    }
    for c in &project.charts {
        run_order.push(format!("chart:{}", c.name));
    }

    // pages
    for (name, html) in &extras.html_pages {
        zw.add_bytes(
            &format!("pages/{}.html", safe_component(name)),
            html.as_bytes(),
            None,
        )?;
        run_order.push(format!("page:{name}"));
    }

    // project.yaml (formulas and chart defs live inside it)
    let yaml = serde_yaml::to_string(&bundled)?;
    zw.add_bytes("project.yaml", yaml.as_bytes(), None)?;

    let mut files = std::mem::take(&mut zw.files);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest = Manifest {
        tool: "kalq".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        created_at: kalq_core::now_rfc3339(),
        files,
        run_order,
    };
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zw.zip.start_file("manifest.json", opts).map_err(zerr)?;
    zw.zip
        .write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
    zw.zip.finish().map_err(zerr)?.sync_all()?;
    if overwrite {
        tmp.persist(out_zip)
    } else {
        tmp.persist_noclobber(out_zip)
    }
    .map_err(|e| e.error)?;
    Ok(manifest)
}

/// Re-hash every file listed in the manifest and report discrepancies.
pub fn verify_bundle(zip_path: &Path) -> Result<VerifyReport> {
    let mut ar = ZipArchive::new(std::fs::File::open(zip_path)?).map_err(zerr)?;
    let manifest: Manifest = {
        let mut f = ar
            .by_name("manifest.json")
            .map_err(|_| Error::Invalid("bundle has no manifest.json".into()))?;
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    let mut rep = VerifyReport::default();
    let listed: BTreeMap<&str, &FileEntry> = manifest
        .files
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    for e in listed.values() {
        match ar.by_name(&e.path) {
            Err(_) => rep.missing.push(e.path.clone()),
            Ok(mut f) => {
                let mut h = Sha256::new();
                std::io::copy(&mut f, &mut h)?;
                rep.checked += 1;
                if hex(&h.finalize()) != e.sha256 {
                    rep.mismatched.push(e.path.clone());
                }
            }
        }
    }
    for i in 0..ar.len() {
        let name = ar
            .by_index(i)
            .map_err(zerr)?
            .name()
            .map_err(zerr)?
            .to_string();
        if name != "manifest.json" && !name.ends_with('/') && !listed.contains_key(name.as_str()) {
            rep.unlisted.push(name);
        }
    }
    Ok(rep)
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn bundle_publication_honors_overwrite_option() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("report.zip");
        let p = Project::new("test", d.path());
        let extras = BundleExtras::default();

        export_bundle_with_overwrite(&p, &out, &extras, false).unwrap();
        let original = std::fs::read(&out).unwrap();
        let error = export_bundle_with_overwrite(&p, &out, &extras, false).unwrap_err();
        assert!(matches!(error, Error::Io(e) if e.kind() == std::io::ErrorKind::AlreadyExists));
        assert_eq!(std::fs::read(&out).unwrap(), original);

        export_bundle_with_overwrite(&p, &out, &extras, true).unwrap();
        assert!(verify_bundle(&out).unwrap().is_ok());
    }

    #[test]
    fn review_failed_export_preserves_bundle() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("good.zip");
        let mut p = Project::new("test", d.path());
        export_bundle(&p, &out, &BundleExtras::default()).unwrap();
        let original = std::fs::read(&out).unwrap();
        p.charts.push(kalq_core::ChartDef {
            name: "missing".into(),
            spec_path: "missing.json".into(),
        });
        assert!(export_bundle(&p, &out, &BundleExtras::default()).is_err());
        assert_eq!(std::fs::read(out).unwrap(), original);
    }
}
