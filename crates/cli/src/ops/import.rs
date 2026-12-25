//! Database files expose all source tables through one file namespace.

use super::{Ctx, ImportArgs, ImportOut};
use crate::error::{OpError, Result};
use kalq_core::{Format, Source, TableDef};
use kalq_engine::{quote_ident, Engine, LocalExtension};
use std::io::Read;
use std::path::Path;

pub(super) fn database(ctx: &mut Ctx, a: &ImportArgs, selected: Option<&str>) -> Result<ImportOut> {
    kalq_core::refuse_database_connections()?;
    let path = kalq_core::paths::canonical(Path::new(&a.path))?;
    let mut header = [0; 12];
    std::fs::File::open(&path)?.read_exact(&mut header)?;
    let native = &header[8..12] == b"DUCK";
    let namespace = a.namespace.clone().unwrap_or_else(|| {
        Path::new(&a.path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    });
    let extensions: &[LocalExtension] = if native {
        &[]
    } else {
        &[LocalExtension::Sqlite]
    };
    // Inspect the chosen file on an engine that can read nothing else. Importing everything
    // takes the base tables; a view is imported only when selected, and then runs on the
    // restricted engine below.
    let relations = Engine::open_inspection_with(&[&path], extensions, &ctx.cfg)?
        .database_relations(&path, !native)?;
    let mut tables: Vec<(String, String)> = relations
        .iter()
        .filter(|(_, _, view)| selected.is_some() || !view)
        .map(|(schema, table, _)| (schema.clone(), table.clone()))
        .collect();
    if let Some(selected) = selected {
        tables.retain(|(_, table)| table.eq_ignore_ascii_case(selected));
        if tables.is_empty() {
            return Err(OpError::new(
                "not_found",
                format!("database table '{selected}'"),
            ));
        }
    }
    if tables.is_empty() {
        return Err(OpError::invalid("database has no tables"));
    }
    if a.name.is_some() && tables.len() > 1 {
        return Err(OpError::usage(
            "--name requires --table when the database has multiple tables",
        ));
    }
    // Validate every target before copying the source or modifying the live engine.
    let mut project = ctx.project.clone();
    let mut defs = Vec::with_capacity(tables.len());
    for (schema, table) in tables {
        let mut options = std::collections::BTreeMap::new();
        options.insert("table".into(), table.clone().into());
        options.insert("remote_schema".into(), schema.into());
        if native {
            // The project model's database adapter is Sqlite; this option selects
            // DuckDB's native ATTACH rather than loading the SQLite extension.
            options.insert("database_type".into(), "duckdb".into());
        }
        let def = TableDef {
            name: a.name.clone().unwrap_or(table),
            source: Source {
                path: Some(path.to_string_lossy().into_owned()),
                ..Default::default()
            },
            format: Format::Sqlite,
            options,
            schema: Some(namespace.clone()),
        };
        project.add_table(def.clone())?;
        defs.push(def);
    }
    let mode = if a.link {
        kalq_io::ImportMode::Link
    } else {
        kalq_io::ImportMode::Copy
    };
    let source = kalq_io::stage_file(&project, &path, mode)?;
    for def in &mut defs {
        def.source.path = Some(source.clone());
    }
    let staged = project.resolve(&source);
    let import_engine = Engine::open_inspection_with(&[&staged], extensions, &ctx.cfg)?;
    let offset = project.tables.len() - defs.len();
    project.tables[offset..].clone_from_slice(&defs);
    let mut row_count = 0;
    let mut columns = Vec::new();
    let mut registered: Vec<&TableDef> = Vec::new();
    let mut reopen = false;
    let mut warnings = Vec::new();
    let result = (|| {
        for def in &defs {
            import_engine.register_table(&project, def)?;
            let info = import_engine.describe_in(def.schema.as_deref(), &def.name)?;
            match super::register_imported(ctx, &project, def, &mut warnings)? {
                super::Registration::Live => registered.push(def),
                super::Registration::AfterReopen => reopen = true,
                super::Registration::External => {}
            }
            row_count += info.row_count;
            if defs.len() == 1 {
                columns = info.columns;
            }
        }
        project.save()?;
        Ok::<_, OpError>(())
    })();
    if let Err(error) = result {
        for def in registered {
            let _ = ctx.engine.exec(&format!(
                "DROP VIEW IF EXISTS {}.{}",
                quote_ident(&namespace),
                quote_ident(&def.name)
            ));
            ctx.engine.forget_unloaded(Some(&namespace), &def.name);
        }
        return Err(error);
    }
    let previous = std::mem::replace(&mut ctx.project, project);
    if reopen {
        // A file inside the project but outside data/: rebuild the catalog so it may read it.
        super::reopen_and_verify(ctx, previous, &defs)?;
    }
    ctx.warnings.extend(warnings.clone());
    ctx.refresh_calc();
    Ok(ImportOut {
        warnings,
        table: if defs.len() == 1 {
            defs[0].name.clone()
        } else {
            namespace
        },
        format: Format::Sqlite,
        source,
        columns,
        row_count,
        date_order: Default::default(),
        dates: vec![],
    })
}
