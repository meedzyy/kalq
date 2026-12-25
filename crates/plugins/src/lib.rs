//! Sandboxed, batch-oriented numeric core-module plugins. See ABI.md.
#![forbid(unsafe_code)]
use anyhow::{bail, ensure, Context, Result};
use kalq_engine::arrow::{
    array::{ArrayRef, Float64Array, Int64Array},
    buffer::{Buffer, ScalarBuffer},
    datatypes::DataType,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
    time::Duration,
};
use wasmtime::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{
    p1::{self, WasiP1Ctx},
    FsPerms, WasiCtxBuilder,
};

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ValueType {
    F64,
    I64,
    Bool,
    Str,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub example: String,
    pub name: String,
    pub args: Vec<ValueType>,
    pub returns: ValueType,
    pub vectorised: bool,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub fs_read: Vec<String>,
    pub fs_write: Vec<String>,
    pub net: bool,
    pub env: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub description: String,
    pub licence: String,
    pub api_version: u32,
    pub functions: Vec<Function>,
    #[serde(default)]
    pub permissions: Permissions,
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn validate_perm_path(rel: &str) -> Result<()> {
    ensure!(!rel.is_empty(), "plugin permission path must not be empty");
    let p = Path::new(rel);
    ensure!(
        !p.is_absolute(),
        "plugin permission path must be relative: {rel}"
    );
    for c in p.components() {
        ensure!(
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            ),
            "plugin permission path cannot traverse parent directories: {rel}"
        );
    }
    Ok(())
}

fn safe_preopen_dir(base: &Path, rel: &str) -> Result<std::path::PathBuf> {
    validate_perm_path(rel)?;
    let resolved = kalq_engine::paths::canonical(&base.join(rel))
        .with_context(|| format!("missing permitted directory '{rel}'"))?;
    ensure!(
        resolved.starts_with(base),
        "plugin permission path escapes plugin directory: {rel}"
    );
    Ok(resolved)
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self> {
        let m: Self = toml::from_str(text).context("invalid plugin.toml")?;
        ensure!(identifier(&m.name), "invalid plugin name");
        ensure!(
            !m.version.trim().is_empty() && !m.licence.trim().is_empty(),
            "version and licence required"
        );
        ensure!(m.api_version == 1, "unsupported api_version");
        ensure!(!m.functions.is_empty(), "no functions");
        let mut names = HashSet::new();
        for f in &m.functions {
            ensure!(
                identifier(&f.name) && names.insert(&f.name),
                "invalid or duplicate function"
            );
            ensure!(f.vectorised, "row-at-a-time functions are forbidden");
        }
        ensure!(
            !m.permissions.net,
            "network permissions unsupported in ABI v1"
        );
        for p in m.permissions.fs_read.iter().chain(&m.permissions.fs_write) {
            validate_perm_path(p)?;
        }
        Ok(m)
    }
}
#[derive(Clone, Debug)]
pub struct Limits {
    pub fuel: u64,
    pub memory_bytes: usize,
    pub timeout: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            fuel: 1_000_000_000,
            memory_bytes: 256 * 1024 * 1024,
            timeout: Duration::from_secs(5),
        }
    }
}
struct State {
    wasi: WasiP1Ctx,
    limits: StoreLimits,
}
struct Plugin {
    manifest: Manifest,
    module: Module,
    base: std::path::PathBuf,
}
pub struct PluginRegistry {
    engine: Engine,
    plugins: HashMap<String, Plugin>,
    limits: Limits,
    call_lock: std::sync::Mutex<()>,
}
impl PluginRegistry {
    pub fn new(limits: Limits) -> Result<Self> {
        ensure!(
            limits.fuel > 0 && limits.memory_bytes > 0 && !limits.timeout.is_zero(),
            "limits must be positive"
        );
        let mut config = Config::new();
        config.consume_fuel(true).epoch_interruption(true);
        Ok(Self {
            engine: Engine::new(&config)?,
            plugins: HashMap::new(),
            limits,
            call_lock: std::sync::Mutex::new(()),
        })
    }
    /// Load plugin.toml and plugin.wasm from one directory. Duplicate names fail.
    pub fn load_dir(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let base = kalq_engine::paths::canonical(path.as_ref())?;
        let manifest = Manifest::parse(&std::fs::read_to_string(base.join("plugin.toml"))?)?;
        ensure!(
            !self.plugins.contains_key(&manifest.name),
            "plugin already loaded"
        );
        let module = Module::from_file(&self.engine, base.join("plugin.wasm"))?;
        self.plugins.insert(
            manifest.name.clone(),
            Plugin {
                manifest,
                module,
                base,
            },
        );
        Ok(())
    }
    pub fn call(&self, plugin: &str, function: &str, columns: &[ArrayRef]) -> Result<ArrayRef> {
        self.call_inner(plugin, function, columns).with_context(|| {
            match self
                .plugins
                .get(plugin)
                .and_then(|p| p.manifest.functions.iter().find(|f| f.name == function))
            {
                Some(f) => format!(
                    "Plugin '{plugin}': expected {function}({:?}) -> {:?}",
                    f.args, f.returns
                ),
                None => format!("Plugin '{plugin}', function '{function}'"),
            }
        })
    }

    fn call_inner(&self, plugin: &str, function: &str, columns: &[ArrayRef]) -> Result<ArrayRef> {
        let _guard = self
            .call_lock
            .lock()
            .map_err(|_| anyhow::anyhow!("registry lock poisoned"))?;
        let p = self.plugins.get(plugin).context("unknown plugin")?;
        let f = p
            .manifest
            .functions
            .iter()
            .find(|f| f.name == function)
            .context("unknown function")?;
        ensure!(columns.len() == f.args.len(), "argument count mismatch");
        ensure!(
            matches!(f.returns, ValueType::F64 | ValueType::I64),
            "non-numeric ABI is future work"
        );
        let rows = columns.first().map_or(0, |c| c.len());
        for (c, t) in columns.iter().zip(&f.args) {
            ensure!(
                c.len() == rows && c.null_count() == 0,
                "length mismatch or null input"
            );
            ensure!(
                matches!(
                    (c.data_type(), t),
                    (DataType::Float64, ValueType::F64) | (DataType::Int64, ValueType::I64)
                ),
                "unsupported argument type"
            );
        }
        let output_len = rows.checked_mul(8).context("batch overflow")?;
        let input_len = output_len
            .checked_mul(columns.len())
            .context("batch overflow")?;
        ensure!(
            input_len
                .checked_add(output_len)
                .context("batch overflow")?
                <= self.limits.memory_bytes,
            "batch exceeds memory cap"
        );
        let mut wasi = WasiCtxBuilder::new();
        for key in &p.manifest.permissions.env {
            if let Some(value) = std::env::var_os(key) {
                wasi.env(key, value.to_str().context("non UTF-8 environment")?);
            }
        }
        let permissions = &p.manifest.permissions;
        let paths: HashSet<_> = permissions
            .fs_read
            .iter()
            .chain(&permissions.fs_write)
            .collect();
        for path in paths {
            ensure!(
                permissions.fs_read.contains(path),
                "write-only preopens unsupported by WASI provider; explicitly grant fs_read too"
            );
            let perms = if permissions.fs_write.contains(path) {
                FsPerms::ReadWrite
            } else {
                FsPerms::ReadOnly
            };
            let host_dir = safe_preopen_dir(&p.base, path)?;
            wasi.preopened_dir(host_dir, path, perms)?;
        }
        let state = State {
            wasi: wasi.build_p1(),
            limits: StoreLimitsBuilder::new()
                .memory_size(self.limits.memory_bytes)
                .table_elements(10_000)
                .memories(1)
                .instances(1)
                .tables(1)
                .build(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store.set_fuel(self.limits.fuel)?;
        store.set_epoch_deadline(1);
        // Serialized calls share an engine epoch; cancellation wakes the timer immediately.
        let (cancel, receive) = std::sync::mpsc::channel();
        let engine = self.engine.clone();
        let timeout = self.limits.timeout;
        let timer = std::thread::spawn(move || {
            if receive.recv_timeout(timeout).is_err() {
                engine.increment_epoch();
            }
        });
        let result = (|| {
            let mut linker = Linker::new(&self.engine);
            p1::add_to_linker_sync(&mut linker, |s: &mut State| &mut s.wasi)?;
            let instance = linker.instantiate(&mut store, &p.module)?;
            let memory = instance
                .get_memory(&mut store, "memory")
                .context("missing memory")?;
            // ABI v1 predates the Kalq rename. Accept the original allocator
            // names in installed modules; numeric argument layout is unchanged.
            let alloc_name = if instance.get_func(&mut store, "kalq_alloc").is_some() {
                "kalq_alloc"
            } else {
                "dp_alloc"
            };
            let free_name = if instance.get_func(&mut store, "kalq_free").is_some() {
                "kalq_free"
            } else {
                "dp_free"
            };
            let alloc = instance.get_typed_func::<i32, i32>(&mut store, alloc_name)?;
            let free = instance.get_typed_func::<(i32, i32), ()>(&mut store, free_name)?;
            let run = instance.get_typed_func::<(i32, i32, i32, i32), i32>(
                &mut store,
                &format!("fn_{function}"),
            )?;
            let il = i32::try_from(input_len)?;
            let ol = i32::try_from(output_len)?;
            let input = alloc.call(&mut store, il)?;
            let output = alloc.call(&mut store, ol)?;
            let ip = usize::try_from(input).context("negative pointer")?;
            let op = usize::try_from(output).context("negative pointer")?;
            let data = memory.data_mut(&mut store);
            let end = ip.checked_add(input_len).context("pointer overflow")?;
            let target = data.get_mut(ip..end).context("input out of bounds")?;
            for (j, c) in columns.iter().enumerate() {
                let bytes = &mut target[j * output_len..(j + 1) * output_len];
                if cfg!(target_endian = "little") {
                    let data = c.to_data();
                    let offset = data.offset() * 8;
                    bytes.copy_from_slice(
                        &data.buffers()[0].as_slice()[offset..offset + output_len],
                    );
                } else if let Some(a) = c.as_any().downcast_ref::<Float64Array>() {
                    // Indexed 8-byte writes: `as_chunks_mut` needs Rust 1.88 (MSRV is 1.80).
                    for (i, v) in a.values().iter().enumerate().take(bytes.len() / 8) {
                        bytes[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                    }
                } else if let Some(a) = c.as_any().downcast_ref::<Int64Array>() {
                    for (i, v) in a.values().iter().enumerate().take(bytes.len() / 8) {
                        bytes[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            ensure!(
                run.call(
                    &mut store,
                    (
                        input,
                        i32::try_from(rows)?,
                        i32::try_from(columns.len())?,
                        output
                    )
                )? == 0,
                "plugin returned error status"
            );
            let end = op.checked_add(output_len).context("pointer overflow")?;
            let bytes = memory
                .data(&store)
                .get(op..end)
                .context("output out of bounds")?;
            let result: ArrayRef = if cfg!(target_endian = "little") {
                let buffer = Buffer::from(bytes);
                match f.returns {
                    ValueType::F64 => {
                        Arc::new(Float64Array::new(ScalarBuffer::new(buffer, 0, rows), None))
                    }
                    ValueType::I64 => {
                        Arc::new(Int64Array::new(ScalarBuffer::new(buffer, 0, rows), None))
                    }
                    _ => bail!("unsupported result"),
                }
            } else {
                match f.returns {
                    // Indexed 8-byte reads: `as_chunks` needs Rust 1.88 (MSRV is 1.80).
                    ValueType::F64 => Arc::new(Float64Array::from(
                        (0..bytes.len() / 8)
                            .map(|i| {
                                f64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
                            })
                            .collect::<Vec<_>>(),
                    )),
                    ValueType::I64 => Arc::new(Int64Array::from(
                        (0..bytes.len() / 8)
                            .map(|i| {
                                i64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
                            })
                            .collect::<Vec<_>>(),
                    )),
                    _ => bail!("unsupported result"),
                }
            };
            free.call(&mut store, (output, ol))?;
            free.call(&mut store, (input, il))?;
            Ok(result)
        })();
        let _ = cancel.send(());
        let _ = timer.join();
        result
    }
}
