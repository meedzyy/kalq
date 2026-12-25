//! Sandboxed WASM plugins: install, list, call, and registration as DuckDB scalar functions.
//!
//! Layout: `<project>/plugins/<name>/{plugin.toml,plugin.wasm}`. Every plugin function with a
//! numeric signature of 1-4 arguments is registered on engine open as a DuckDB scalar function of
//! the same name (and is therefore callable from formulas too).

use super::Ctx;
use crate::error::{OpError, Result};
use kalq_engine::arrow::array::{Array, ArrayRef, Float64Array, Int64Array};
use kalq_engine::arrow::compute::concat;
use kalq_formula::UdfSig;
use kalq_plugins::{Limits, Manifest, PluginRegistry, ValueType};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const PLUGINS_DIR: &str = "plugins";

fn perr(e: impl std::fmt::Display) -> OpError {
    OpError::new("plugin", format!("{e:#}"))
}

#[derive(Debug, Serialize)]
pub struct PluginFn {
    pub description: String,
    pub example: String,
    pub name: String,
    pub args: Vec<String>,
    pub returns: String,
}

#[derive(Debug, Serialize)]
pub struct PluginInfo {
    pub enabled: bool,
    pub dependencies: Vec<String>,
    pub name: String,
    pub version: String,
    pub description: String,
    pub licence: String,
    pub functions: Vec<PluginFn>,
    pub permissions: Value,
    /// Functions registered as SQL / formula functions in the current session.
    pub sql_functions: Vec<String>,
}

fn ty(t: &ValueType) -> String {
    format!("{t:?}").to_lowercase()
}

fn info_of(m: &Manifest, registered: &[UdfSig]) -> PluginInfo {
    PluginInfo {
        enabled: true,
        dependencies: vec![],
        name: m.name.clone(),
        version: m.version.clone(),
        description: m.description.clone(),
        licence: m.licence.clone(),
        functions: m
            .functions
            .iter()
            .map(|f| PluginFn {
                description: if f.description.is_empty() {
                    m.description.clone()
                } else {
                    f.description.clone()
                },
                example: if f.example.is_empty() {
                    format!(
                        "SELECT {}({})",
                        f.name,
                        f.args
                            .iter()
                            .enumerate()
                            .map(|(i, t)| if matches!(t, ValueType::I64) {
                                "3"
                            } else if i == 0 {
                                "100"
                            } else if i == 1 {
                                "0.05"
                            } else {
                                "3"
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                } else {
                    f.example.clone()
                },
                name: f.name.clone(),
                args: f.args.iter().map(ty).collect(),
                returns: ty(&f.returns),
            })
            .collect(),
        permissions: json!({
            "fs_read": m.permissions.fs_read,
            "fs_write": m.permissions.fs_write,
            "net": m.permissions.net,
            "env": m.permissions.env,
        }),
        sql_functions: m
            .functions
            .iter()
            .filter(|f| {
                registered
                    .iter()
                    .any(|u| u.name.eq_ignore_ascii_case(&f.name))
            })
            .map(|f| f.name.clone())
            .collect(),
    }
}

fn plugin_dirs(ctx: &Ctx) -> Vec<PathBuf> {
    let root = ctx.project.dir.join(PLUGINS_DIR);
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join("plugin.toml").is_file())
        .collect();
    v.sort();
    v
}

fn read_manifest(dir: &Path) -> Result<Manifest> {
    let text = std::fs::read_to_string(dir.join("plugin.toml")).map_err(|e| {
        OpError::new(
            "io",
            format!("cannot read {}/plugin.toml: {e}", dir.display()),
        )
    })?;
    Manifest::parse(&text).map_err(perr)
}

impl Ctx {
    /// Load the project's plugins and register their functions with the engine. Failures are
    /// recorded as warnings (a broken plugin must not make the project unopenable).
    pub fn load_plugins(&mut self) {
        self.load_plugins_impl();
    }

    /// Rebind every enabled plugin to one current registry without replacing the engine.
    fn load_plugins_impl(&mut self) {
        for binding in self.plugin_bindings.values() {
            binding.disable();
        }
        self.udfs.clear();
        self.plugins = None;
        let dirs: Vec<_> = plugin_dirs(self)
            .into_iter()
            .filter(|d| !d.join(".disabled").exists())
            .collect();
        if dirs.is_empty() {
            return;
        }

        let mut reg = match PluginRegistry::new(Limits::default()) {
            Ok(r) => r,
            Err(e) => {
                self.warnings.push(format!("plugins unavailable: {e:#}"));
                return;
            }
        };
        let mut loaded: Vec<Manifest> = vec![];
        for d in dirs {
            match read_manifest(&d).and_then(|m| {
                reg.load_dir(&d).map_err(perr)?;
                Ok(m)
            }) {
                Ok(m) => loaded.push(m),
                Err(e) => self
                    .warnings
                    .push(format!("plugin {}: {}", d.display(), e.message)),
            }
        }
        let reg = Arc::new(reg);
        let mut udfs = vec![];
        let mut warns = vec![];
        self.engine.with_connection(|conn| {
            for m in &loaded {
                for f in &m.functions {
                    match crate::udf::register_function(
                        conn,
                        &reg,
                        &m.name,
                        f,
                        self.plugin_bindings.get(&f.name.to_lowercase()),
                    ) {
                        Ok(binding) => {
                            self.plugin_bindings.insert(f.name.to_lowercase(), binding);
                            udfs.push(UdfSig {
                                name: f.name.clone(),
                                arity: f.args.len(),
                            });
                        }
                        Err(e) => warns.push(format!("plugin '{}': {e}", m.name)),
                    }
                }
            }
        });
        self.warnings.extend(warns);
        self.plugins = Some(reg);
        self.udfs = udfs;
    }
}

pub fn plugin_list(ctx: &Ctx) -> Result<Vec<PluginInfo>> {
    let mut out = vec![];
    for d in plugin_dirs(ctx) {
        let m = read_manifest(&d)?;
        let mut info = info_of(&m, &ctx.udfs);
        info.enabled = !d.join(".disabled").exists();
        info.dependencies = plugin_dependencies(ctx, &m);
        out.push(info);
    }
    Ok(out)
}

/// Validate and copy a plugin directory into `<project>/plugins/<name>/`.
pub fn plugin_install(ctx: &mut Ctx, dir: &Path) -> Result<PluginInfo> {
    ctx.ensure_writable("plugin install")?;
    let manifest = read_manifest(dir)?;
    let wasm = dir.join("plugin.wasm");
    let bytes = if wasm.is_file() {
        std::fs::read(&wasm)?
    } else {
        wat::parse_file(dir.join("plugin.wat")).map_err(perr)?
    };
    let dest = ctx.project.dir.join(PLUGINS_DIR).join(&manifest.name);
    if dest.exists() {
        return Err(OpError::new(
            "exists",
            format!("plugin '{}' is already installed", manifest.name),
        ));
    }
    std::fs::create_dir_all(dest.parent().unwrap())?;
    std::fs::create_dir(&dest)?;
    // Validate the installed copy, keeping WAT compilation out of the source directory.
    let result = (|| {
        std::fs::copy(dir.join("plugin.toml"), dest.join("plugin.toml"))?;
        std::fs::write(dest.join("plugin.wasm"), &bytes)?;
        if dir.join("plugin.wat").is_file() {
            std::fs::copy(dir.join("plugin.wat"), dest.join("plugin.wat"))?;
        }
        let mut probe = PluginRegistry::new(Limits::default()).map_err(perr)?;
        probe.load_dir(&dest).map_err(perr)?;
        Ok::<_, OpError>(())
    })();
    if let Err(error) = result {
        std::fs::remove_dir_all(&dest)?;
        return Err(error);
    }
    ctx.load_plugins();
    ctx.refresh_calc();
    Ok(info_of(&manifest, &ctx.udfs))
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PluginCallArgs {
    pub plugin: String,
    pub function: String,
    pub table: String,
    /// Argument columns, in the function's argument order.
    pub args: Vec<String>,
    /// Output column name (default: the function name).
    pub out: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct PluginCallOut {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    pub row_count: usize,
    pub truncated: bool,
}

pub fn plugin_call(ctx: &Ctx, a: &PluginCallArgs) -> Result<PluginCallOut> {
    let reg = ctx.plugins.as_ref().ok_or_else(|| {
        OpError::new(
            "not_found",
            "no plugins installed (use `kalq plugin install`)",
        )
    })?;
    let dir = plugin_dirs(ctx)
        .into_iter()
        .find(|d| {
            read_manifest(d)
                .map(|m| m.name == a.plugin)
                .unwrap_or(false)
        })
        .ok_or_else(|| OpError::new("not_found", format!("plugin '{}'", a.plugin)))?;
    let m = read_manifest(&dir)?;
    let f = m
        .functions
        .iter()
        .find(|f| f.name == a.function)
        .ok_or_else(|| {
            OpError::new(
                "not_found",
                format!("function '{}' in plugin '{}'", a.function, a.plugin),
            )
        })?;
    if f.args.len() != a.args.len() {
        return Err(OpError::usage(format!(
            "Plugin '{}': expected {}({}) -> {}; takes {} argument column(s), got {}",
            m.name,
            f.name,
            f.args.iter().map(ty).collect::<Vec<_>>().join(", "),
            ty(&f.returns),
            f.args.len(),
            a.args.len()
        )));
    }
    let sel: Vec<String> = a
        .args
        .iter()
        .zip(&f.args)
        .map(|(c, t)| {
            let sql_ty = if matches!(t, ValueType::I64) {
                "BIGINT"
            } else {
                "DOUBLE"
            };
            format!("CAST({} AS {sql_ty})", kalq_engine::quote_ident(c))
        })
        .collect();
    let sql = format!("SELECT {} FROM {}", sel.join(", "), ctx.table_ref(&a.table));
    let r = ctx
        .engine
        .query(&sql)
        .map_err(|e| plugin_error(ctx, &format!("{}(", f.name), e.into()))?;
    let batches = r.to_arrow();
    let mut cols: Vec<ArrayRef> = vec![];
    for (j, arg) in f.args.iter().enumerate().take(a.args.len()) {
        let parts: Vec<&dyn Array> = batches.iter().map(|b| b.column(j).as_ref()).collect();
        let col = if parts.is_empty() {
            match *arg {
                ValueType::I64 => Arc::new(Int64Array::from(Vec::<i64>::new())) as ArrayRef,
                _ => Arc::new(Float64Array::from(Vec::<f64>::new())) as ArrayRef,
            }
        } else {
            concat(&parts).map_err(|e| OpError::new("arrow", e.to_string()))?
        };
        cols.push(col);
    }
    let out = reg
        .call(&a.plugin, &a.function, &cols)
        .map_err(|e| plugin_error(ctx, &format!("{}(", f.name), perr(e)))?;
    let limit = a.limit.unwrap_or(20);
    let n = out.len();
    let out_name = a.out.clone().unwrap_or_else(|| f.name.clone());
    let mut columns: Vec<String> = a.args.clone();
    columns.push(out_name);
    let rows: Vec<Vec<Value>> = (0..n.min(limit))
        .map(|i| {
            let mut row: Vec<Value> = cols.iter().map(|c| cell(c, i)).collect();
            row.push(cell(&out, i));
            row
        })
        .collect();
    Ok(PluginCallOut {
        columns,
        row_count: n,
        truncated: n > limit,
        rows,
    })
}

fn cell(a: &ArrayRef, i: usize) -> Value {
    if let Some(x) = a.as_any().downcast_ref::<Float64Array>() {
        json!(x.value(i))
    } else if let Some(x) = a.as_any().downcast_ref::<Int64Array>() {
        json!(x.value(i))
    } else {
        Value::Null
    }
}

/// Saved objects that mention a plugin function (including charts using calculated columns).
fn plugin_dependencies(ctx: &Ctx, manifest: &Manifest) -> Vec<String> {
    let uses = |text: &str| {
        manifest
            .functions
            .iter()
            .any(|f| mentions_function(text, &f.name))
    };
    let formulas: Vec<_> = ctx
        .project
        .formulas
        .iter()
        .filter(|f| uses(&f.expr))
        .collect();
    let mut out: Vec<String> = formulas
        .iter()
        .map(|f| format!("Calculated column/formula: {}", f.name))
        .collect();
    for c in &ctx.project.charts {
        let text = std::fs::read_to_string(ctx.project.resolve(&c.spec_path)).unwrap_or_default();
        if uses(&text) || formulas.iter().any(|f| text.contains(&f.name)) {
            out.push(format!("Chart: {}", c.name));
        }
    }
    out
}

fn installed_dir(ctx: &Ctx, name: &str) -> Result<PathBuf> {
    plugin_dirs(ctx)
        .into_iter()
        .find(|d| read_manifest(d).is_ok_and(|m| m.name == name))
        .ok_or_else(|| OpError::new("not_found", format!("plugin '{name}'")))
}

/// Change the live SQL registrations and formula catalog under the caller's context lock.
pub fn plugin_set_enabled(ctx: &mut Ctx, name: &str, enabled: bool) -> Result<Vec<PluginInfo>> {
    ctx.ensure_writable("plugin enable/disable")?;
    let dir = installed_dir(ctx, name)?;
    let was_enabled = !dir.join(".disabled").exists();
    if was_enabled == enabled {
        return plugin_list(ctx);
    }
    if enabled {
        std::fs::remove_file(dir.join(".disabled"))?;
        ctx.load_plugins();
    } else {
        let m = read_manifest(&dir)?;
        for f in &m.functions {
            if let Some(binding) = ctx.plugin_bindings.get(&f.name.to_lowercase()) {
                binding.disable();
            }
        }
        std::fs::write(dir.join(".disabled"), b"")?;
        ctx.udfs.retain(|u| {
            !m.functions
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case(&u.name))
        });
        ctx.load_plugins();
    }
    ctx.refresh_calc();
    plugin_list(ctx)
}

pub fn plugin_uninstall(ctx: &mut Ctx, name: &str) -> Result<Vec<PluginInfo>> {
    ctx.ensure_writable("plugin uninstall")?;
    let dir = installed_dir(ctx, name)?;
    plugin_set_enabled(ctx, name, false)?;
    std::fs::remove_dir_all(dir)?;
    plugin_list(ctx)
}

/// Scaffold a small, vectorised ABI-v1 plugin without modifying an existing directory.
pub fn plugin_new(parent: &Path, name: &str) -> Result<PathBuf> {
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(OpError::invalid(
            "plugin name must contain only letters, digits and underscores",
        ));
    }
    let dest = parent.join(name);
    std::fs::create_dir(&dest)?;
    let result = (|| -> Result<()> {
        std::fs::write(
            dest.join("plugin.toml"),
            format!(
                r#"name = "{name}"
version = "0.1.0"
description = "Vectorised identity example"
licence = "Apache-2.0"
api_version = 1
functions = [{{ name = "{name}_identity", args = ["f64"], returns = "f64", vectorised = true }}]
[permissions]
fs_read = []
fs_write = []
env = []
net = false
"#
            ),
        )?;
        std::fs::write(
            dest.join("plugin.wat"),
            format!(
                r#"(module
  (memory (export "memory") 1)
  (global $heap (mut i32) (i32.const 1024))
  (func (export "kalq_alloc") (param $n i32) (result i32) (local $p i32)
    global.get $heap local.tee $p local.get $n i32.add global.set $heap
    global.get $heap memory.size i32.const 65536 i32.mul i32.gt_u
    if global.get $heap i32.const 65535 i32.add i32.const 65536 i32.div_u
      memory.size i32.sub memory.grow i32.const -1 i32.eq if unreachable end
    end local.get $p)
  (func (export "kalq_free") (param i32 i32))
  (func (export "fn_{name}_identity") (param $in i32) (param $rows i32) (param $args i32) (param $out i32) (result i32)
    local.get $out local.get $in local.get $rows i32.const 8 i32.mul memory.copy
    i32.const 0))
"#
            ),
        )?;
        std::fs::write(dest.join("README.md"), format!("# {name}\n\nInstall: `kalq plugin install {name}`. Call: `SELECT {name}_identity(42)`.\nABI v1 uses contiguous numeric columns, one invocation per batch; NULL/text are unsupported.\nThe bump allocator grows memory per batch; production modules must respect host memory and fuel limits.\nSee docs/guide/plugins.md and crates/plugins/ABI.md. Permissions default to none.\n"))?;
        Ok(())
    })();
    if let Err(e) = result {
        std::fs::remove_dir_all(&dest)?;
        return Err(e);
    }
    Ok(dest)
}

/// Inspect a manifest without loading executable code or granting its permissions.
pub fn plugin_review(dir: &Path) -> Result<PluginInfo> {
    let m = read_manifest(dir)?;
    if !dir.join("plugin.wasm").is_file() && !dir.join("plugin.wat").is_file() {
        return Err(OpError::invalid("plugin.wasm or plugin.wat is required"));
    }
    Ok(info_of(&m, &[]))
}

/// Attach manifest ownership and the expected ABI signature to plugin call failures.
pub fn plugin_error(ctx: &Ctx, source: &str, mut error: OpError) -> OpError {
    if let Ok(plugins) = plugin_list(ctx) {
        let source = source.to_lowercase();
        for p in plugins {
            for f in p.functions {
                if mentions_function(&source, &f.name) {
                    error.message = format!("Plugin '{}': expected {}({}) -> {}. Numeric arguments required; SQL/formula NULL inputs return NULL; direct batch calls reject NULL. {}", p.name, f.name, f.args.join(", "), f.returns, error.message);
                }
            }
        }
    }
    error
}

fn mentions_function(source: &str, name: &str) -> bool {
    let source = source.to_lowercase();
    let name = name.to_lowercase();
    source.match_indices(&name).any(|(i, _)| {
        let before = source[..i].chars().next_back();
        let after = source[i + name.len()..]
            .trim_start_matches('"')
            .trim_start();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && after.starts_with('(')
    })
}

#[cfg(test)]
mod round_c_tests {
    use super::*;
    #[test]
    fn round_c_example() {
        let m = Manifest::parse(
            r#"name="finance"
version="1.0.0"
description="Finance"
licence="Apache-2.0"
api_version=1
functions=[{name="compound",args=["f64","f64","f64"],returns="f64",vectorised=true}]
"#,
        )
        .unwrap();
        assert_eq!(
            info_of(&m, &[]).functions[0].example,
            "SELECT compound(100, 0.05, 3)"
        );
        let mut authored = m;
        authored.functions[0].example = "SELECT compound(250, 0.1, 5)".into();
        assert_eq!(
            info_of(&authored, &[]).functions[0].example,
            "SELECT compound(250, 0.1, 5)"
        );
    }
}
