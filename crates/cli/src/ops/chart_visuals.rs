//! Custom visual types: built-ins embedded in `kalq-viz` plus project files `visuals/<name>.json`
//! (a sibling of `charts/`). A chart opts in with `mark: custom` + `visual: <name>`.

use super::Ctx;
use crate::error::{OpError, Result};
use kalq_viz::visual::{builtin_visual, builtin_visuals, valid_visual_name, VisualDef};
use kalq_viz::{ChartSpec, Mark};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `visuals/<name>.json`, resolved inside the project like saved chart reads (`contain_path`):
/// a `visuals` folder or file linked out of the project is refused.
fn visual_path(ctx: &Ctx, name: &str) -> Result<PathBuf> {
    super::contain_path(
        &ctx.project.dir,
        &Path::new("visuals").join(format!("{name}.json")),
    )
}

fn load_project_visual(ctx: &Ctx, name: &str) -> Result<Option<VisualDef>> {
    if !valid_visual_name(name) {
        return Ok(None);
    }
    let path = visual_path(ctx, name)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(OpError::new(
                "io",
                format!("cannot read visual '{name}': {e}"),
            ))
        }
    };
    let mut def: VisualDef = serde_json::from_str(&text)
        .map_err(|e| OpError::invalid(format!("visual '{name}' is not valid: {e}")))?;
    def.builtin = false;
    def.validate(Some(name))
        .map_err(|e| OpError::invalid(format!("visual '{name}' is not valid: {e}")))?;
    Ok(Some(def))
}

/// Every visual type: built-ins first, then valid project files sorted by name.
pub fn visual_list(ctx: &Ctx) -> Result<Vec<VisualDef>> {
    let mut out = builtin_visuals();
    // The folder itself is contained like each file: a `visuals` link out of the project is
    // refused, not listed. A missing folder lists the built-ins only.
    let dir = super::contain_path(&ctx.project.dir, Path::new("visuals"))?;
    let mut names: Vec<String> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let p = e.path();
                (p.extension().and_then(|x| x.to_str()) == Some("json"))
                    .then(|| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
                    .flatten()
            })
            .filter(|n| valid_visual_name(n) && builtin_visual(n).is_none())
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    for n in names {
        // A broken file must not hide the rest of the gallery.
        if let Ok(Some(def)) = load_project_visual(ctx, &n) {
            out.push(def);
        }
    }
    Ok(out)
}

/// One visual type (built-in or project file).
pub fn visual_get(ctx: &Ctx, name: &str) -> Result<VisualDef> {
    if let Some(def) = builtin_visual(name) {
        return Ok(def);
    }
    load_project_visual(ctx, name)?
        .ok_or_else(|| OpError::new("not_found", format!("visual '{name}'")))
}

/// Create or replace `visuals/<name>.json`. Built-in names are reserved (`conflict`).
pub fn visual_put(ctx: &mut Ctx, name: &str, body: &Value) -> Result<String> {
    ctx.ensure_writable("saving visuals")?;
    if !valid_visual_name(name) {
        return Err(OpError::invalid(
            "visual name must match ^[a-z][a-z0-9_-]{0,40}$ (lowercase letters, digits, '_' or '-')",
        ));
    }
    if builtin_visual(name).is_some() {
        return Err(OpError::new(
            "conflict",
            format!(
                "'{name}' is a built-in visual type and cannot be replaced; choose another name"
            ),
        ));
    }
    let mut def: VisualDef = serde_json::from_value(body.clone())
        .map_err(|e| OpError::invalid(format!("invalid visual definition: {e}")))?;
    def.builtin = false;
    def.validate(Some(name)).map_err(OpError::invalid)?;
    let path = visual_path(ctx, name)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut v = serde_json::to_value(&def)?;
    if let Some(o) = v.as_object_mut() {
        o.remove("builtin");
    }
    std::fs::write(&path, serde_json::to_string_pretty(&v)?)?;
    Ok(def.name)
}

/// Delete a project visual type (`not_found` for missing or built-in names).
pub fn visual_delete(ctx: &mut Ctx, name: &str) -> Result<()> {
    ctx.ensure_writable("removing visuals")?;
    if !valid_visual_name(name) || builtin_visual(name).is_some() {
        return Err(OpError::new("not_found", format!("visual '{name}'")));
    }
    let path = visual_path(ctx, name)?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(OpError::new("not_found", format!("visual '{name}'")))
        }
        Err(e) => Err(e.into()),
    }
}

/// Attach the definition of a `custom` chart's `visual` so SQL and option compilation can use it.
pub fn resolve_visual(ctx: &Ctx, spec: &mut ChartSpec) -> Result<()> {
    if spec.mark != Mark::Custom {
        return Ok(());
    }
    let Some(name) = spec.visual.clone().filter(|n| !n.trim().is_empty()) else {
        return Ok(());
    };
    match visual_get(ctx, &name) {
        Ok(def) => {
            spec.visual_def = Some(Box::new(def));
            Ok(())
        }
        Err(e) if e.code == "not_found" => Err(OpError::invalid(format!(
            "unknown visual type '{name}' (add visuals/{name}.json or pick a built-in)"
        ))),
        Err(e) => Err(e),
    }
}
