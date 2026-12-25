//! Import helpers: format sniffing and adding files to a project.

use crate::Result;
use kalq_core::{Error, Format, Project, Source, TableDef};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Copy the file into `<project>/data/`.
    Copy,
    /// Reference the file in place by absolute path.
    Link,
}

/// Sniff a file's format by extension, falling back to content.
pub fn sniff_format(path: &Path) -> Result<Format> {
    if let Some(f) = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension)
    {
        // `.db`/`.txt` are ambiguous: confirm by content.
        let ambiguous = matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .map(str::to_lowercase)
                .as_deref(),
            Some("db") | Some("txt")
        );
        if !ambiguous {
            return Ok(f);
        }
    }
    let mut buf = vec![0u8; 64 * 1024];
    let n = std::fs::File::open(path)?.read(&mut buf)?;
    buf.truncate(n);
    sniff_bytes(&buf)
        .ok_or_else(|| Error::Unsupported(format!("cannot determine format of {}", path.display())))
}

fn sniff_bytes(b: &[u8]) -> Option<Format> {
    if b.starts_with(b"PAR1") {
        return Some(Format::Parquet);
    }
    if b.starts_with(b"PK\x03\x04") {
        return Some(Format::Xlsx);
    }
    if b.starts_with(b"ARROW1") {
        return Some(Format::Arrow);
    }
    // Both database file types use the database adapter; DuckDB is selected by
    // the persisted database_type option when registering its tables.
    if b.get(8..12) == Some(b"DUCK") {
        return Some(Format::Sqlite);
    }
    if b.starts_with(b"SQLite format 3\0") {
        return Some(Format::Sqlite);
    }
    let text = std::str::from_utf8(b)
        .or_else(|e| std::str::from_utf8(&b[..e.valid_up_to()]))
        .ok()?;
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.is_empty() {
        return None;
    }
    if t.starts_with('[') {
        return Some(Format::Json);
    }
    if t.starts_with('{') {
        let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
        let multi = lines.len() > 1 && lines[1].trim_start().starts_with('{');
        return Some(if multi { Format::Ndjson } else { Format::Json });
    }
    let first = t.lines().next().unwrap_or("");
    let tabs = first.matches('\t').count();
    let commas = first.matches(',').count();
    Some(if tabs > commas {
        Format::Tsv
    } else {
        Format::Csv
    })
}

/// Copy `path` into the project's `data/` folder and register it as table `name`.
pub fn import_file(project: &mut Project, path: &Path, name: &str) -> Result<TableDef> {
    import_file_with(project, path, name, ImportMode::Copy)
}

pub fn import_file_with(
    project: &mut Project,
    path: &Path,
    name: &str,
    mode: ImportMode,
) -> Result<TableDef> {
    import_file_with_format(project, path, name, mode, None)
}

/// Import a file with an explicitly declared format, before suffix detection.
/// Existing auto-detection callers use `import_file_with`.
pub fn import_file_with_format(
    project: &mut Project,
    path: &Path,
    name: &str,
    mode: ImportMode,
    format_override: Option<Format>,
) -> Result<TableDef> {
    let database_format = format_override
        .is_some_and(|f| matches!(f, Format::Sqlite | Format::Postgres | Format::Mysql));
    let source = path.to_string_lossy();
    let database_path = kalq_core::database_path(&source);
    if database_format
        || (format_override.is_none() && database_path)
        || kalq_core::database_uri(&source)
    {
        kalq_core::refuse_database_connections()?;
    }
    if !path.is_file() {
        return Err(Error::NotFound(format!("file {}", path.display())));
    }
    let format = match format_override {
        Some(format) => format,
        None => sniff_format(path)?,
    };
    if matches!(format, Format::Sqlite | Format::Postgres | Format::Mysql) {
        kalq_core::refuse_database_connections()?;
    }
    // Validate the name before touching the filesystem.
    let probe = TableDef {
        name: name.to_string(),
        source: Source {
            path: Some("x".into()),
            ..Default::default()
        },
        format,
        options: Default::default(),
        schema: None,
    };
    {
        let mut tmp = project.clone();
        tmp.add_table(probe)?;
    }
    let source_path = stage_file(project, path, mode)?;
    let def = TableDef {
        name: name.to_string(),
        source: Source {
            path: Some(source_path),
            ..Default::default()
        },
        format,
        options: Default::default(),
        schema: None,
    };
    project.add_table(def.clone())?;
    project.save()?;
    Ok(def)
}

/// Copy or link one source file without registering a table or saving the project.
pub fn stage_file(project: &Project, path: &Path, mode: ImportMode) -> Result<String> {
    Ok(match mode {
        ImportMode::Link => kalq_core::paths::canonical(path)?
            .to_string_lossy()
            .into_owned(),
        ImportMode::Copy => {
            let data = project.dir.join("data");
            std::fs::create_dir_all(&data)?;
            let fname = path
                .file_name()
                .ok_or_else(|| Error::Invalid("file has no name".into()))?;
            let dest = unique_dest(&data, Path::new(fname), path)?;
            if !dest.exists() {
                std::fs::copy(path, &dest)?;
            }
            format!("data/{}", dest.file_name().unwrap().to_string_lossy())
        }
    })
}

fn files_equal(a: &Path, b: &Path) -> Result<bool> {
    if std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut fa = std::fs::File::open(a)?;
    let mut fb = std::fs::File::open(b)?;
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    loop {
        let na = fa.read(&mut ba)?;
        if na == 0 {
            return Ok(true);
        }
        fb.read_exact(&mut bb[..na])?;
        if ba[..na] != bb[..na] {
            return Ok(false);
        }
    }
}

/// Pick a destination filename: reuse if identical content, else add `-N`.
fn unique_dest(dir: &Path, fname: &Path, src: &Path) -> Result<PathBuf> {
    let first = dir.join(fname);
    if !first.exists() {
        return Ok(first);
    }
    if files_equal(&first, src)? {
        return Ok(first);
    }
    let stem = fname.file_stem().unwrap().to_string_lossy().into_owned();
    let ext = fname.extension().map(|e| e.to_string_lossy().into_owned());
    for i in 1.. {
        let cand = match &ext {
            Some(e) => format!("{stem}-{i}.{e}"),
            None => format!("{stem}-{i}"),
        };
        let p = dir.join(cand);
        if !p.exists() {
            return Ok(p);
        }
    }
    unreachable!()
}
