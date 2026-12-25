//! Warm language kernels for kalq: persistent subprocesses (Python, R, Julia, JavaScript) that
//! exchange tables as Arrow IPC.
//!
//! Protocol: `u32` big-endian length-prefixed JSON frames on the child's stdin/stdout. The runner
//! scripts re-point the user's stdout/stdin so prints cannot corrupt the framing; user stdout is
//! returned per run, stderr goes to a temp file whose new tail is returned per run. Tables always
//! travel as Arrow IPC *files* in a per-run temp dir (memory-mapped by the kernel, so large tables
//! are not pushed through the pipe). The JavaScript kernel falls back to JSON row arrays when the
//! `apache-arrow` npm package is not resolvable (small tables only; int64 beyond 2^53 loses
//! precision, nested/binary types are not supported in that mode).
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kalq_engine::arrow::record_batch::RecordBatch;
use serde_json::{json, Value};
use tempfile::TempDir;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Python,
    R,
    Julia,
    JavaScript,
}

impl Language {
    pub const ALL: [Language; 4] = [
        Language::Python,
        Language::R,
        Language::Julia,
        Language::JavaScript,
    ];

    fn runner(self) -> (&'static str, &'static str) {
        match self {
            Language::Python => ("runner.py", include_str!("runners/runner.py")),
            Language::R => ("runner.R", include_str!("runners/runner.R")),
            Language::Julia => ("runner.jl", include_str!("runners/runner.jl")),
            Language::JavaScript => ("runner.js", include_str!("runners/runner.js")),
        }
    }

    fn env_var(self) -> &'static str {
        match self {
            Language::Python => "KALQ_PYTHON",
            Language::R => "KALQ_RSCRIPT",
            Language::Julia => "KALQ_JULIA",
            Language::JavaScript => "KALQ_NODE",
        }
    }

    fn install_hint(self) -> &'static str {
        match self {
            Language::Python => {
                "install Python 3 and `pip install pyarrow pandas`, or set KALQ_PYTHON"
            }
            Language::R => {
                "install R (Rscript) with the arrow and jsonlite packages, or set KALQ_RSCRIPT"
            }
            Language::Julia => "install Julia with the Arrow and JSON3 packages, or set KALQ_JULIA",
            Language::JavaScript => "install Node.js, or set KALQ_NODE",
        }
    }

    fn version_args(self) -> &'static [&'static str] {
        match self {
            Language::JavaScript => &["-v"],
            _ => &["--version"],
        }
    }

    fn launch_args(self) -> &'static [&'static str] {
        match self {
            Language::Python => &["-u"],
            Language::R => &["--vanilla"],
            Language::Julia => &["--startup-file=no"],
            Language::JavaScript => &[],
        }
    }
}

#[derive(Debug, Clone)]
pub struct KernelSpec {
    pub language: Language,
    /// Interpreter. `None` auto-detects (Python: `KALQ_PYTHON`, project `.venv`, `python3`;
    /// R: `Rscript`; Julia: `julia`; JavaScript: `node`; each also honours its `KALQ_*` env var).
    pub executable: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
}

impl KernelSpec {
    pub fn new(language: Language) -> Self {
        KernelSpec {
            language,
            executable: None,
            env: Vec::new(),
            timeout: Duration::from_secs(120),
        }
    }
}

#[derive(Debug)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub tables: Vec<(String, Vec<RecordBatch>)>,
    pub value: Option<Value>,
    pub duration: Duration,
}

#[derive(Debug, thiserror::Error)]
pub enum KernelError {
    #[error("{language:?} kernel unavailable: {message}")]
    Unavailable { language: Language, message: String },
    /// Exception raised by user code; the kernel stays alive.
    #[error("{message}")]
    User {
        message: String,
        traceback: String,
        stdout: String,
        stderr: String,
    },
    #[error("kernel run timed out after {0:?} (kernel killed; it restarts on the next run)")]
    Timeout(Duration),
    #[error("kernel crashed (restarts on the next run): {stderr}")]
    Crashed { stderr: String },
    #[error("kernel protocol error: {0}")]
    Protocol(String),
    #[error("kernel I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("arrow error: {0}")]
    Arrow(String),
}

fn arrow_err(e: impl std::fmt::Display) -> KernelError {
    KernelError::Arrow(e.to_string())
}

/// Resolve the interpreter for a spec (does not check that it exists).
pub fn resolve_executable(spec: &KernelSpec) -> PathBuf {
    if let Some(p) = &spec.executable {
        return p.clone();
    }
    if let Some(p) = std::env::var_os(spec.language.env_var()).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    match spec.language {
        Language::Python => {
            for rel in [".venv/bin/python", ".venv/Scripts/python.exe"] {
                let p = Path::new(rel);
                if p.is_file() {
                    return kalq_engine::paths::canonical(p).unwrap_or_else(|_| p.to_path_buf());
                }
            }
            PathBuf::from("python3")
        }
        Language::R => PathBuf::from("Rscript"),
        Language::Julia => PathBuf::from("julia"),
        Language::JavaScript => PathBuf::from("node"),
    }
}

struct Kernel {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Result<Value, String>>,
    dir: TempDir,
    stderr_path: PathBuf,
    fingerprint: (PathBuf, Vec<(String, String)>),
    next_id: u64,
    /// `true` when tables can use Arrow IPC (always except JS without `apache-arrow`).
    arrow: bool,
}

fn write_frame(w: &mut impl Write, v: &Value) -> std::io::Result<()> {
    let data = serde_json::to_vec(v)?;
    let mut buf = Vec::with_capacity(data.len() + 4);
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(&data);
    w.write_all(&buf)?;
    w.flush()
}

/// Hard cap on a single JSON-RPC framing payload from a kernel subprocess.
/// Tables travel as Arrow IPC files on disk, so control frames stay tiny.
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

fn read_frame(r: &mut impl Read) -> Result<Value, String> {
    let mut head = [0u8; 4];
    r.read_exact(&mut head).map_err(|e| e.to_string())?;
    let n = u32::from_be_bytes(head) as usize;
    if n > MAX_FRAME_BYTES {
        return Err(format!(
            "frame size {n} exceeds maximum allowed {MAX_FRAME_BYTES} bytes"
        ));
    }
    let mut body = vec![0u8; n];
    r.read_exact(&mut body).map_err(|e| e.to_string())?;
    serde_json::from_slice(&body).map_err(|e| format!("bad frame: {e}"))
}

impl Kernel {
    fn spawn(spec: &KernelSpec) -> Result<Kernel, KernelError> {
        let lang = spec.language;
        let exe = resolve_executable(spec);
        let dir = tempfile::Builder::new().prefix("kalq-kernel-").tempdir()?;
        let (name, src) = lang.runner();
        let script = dir.path().join(name);
        std::fs::write(&script, src)?;
        let stderr_path = dir.path().join("stderr.log");
        let mut cmd = Command::new(&exe);
        cmd.args(lang.launch_args())
            .arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(File::create(&stderr_path)?))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .envs(spec.env.iter().map(|(k, v)| (k, v)));
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                KernelError::Unavailable {
                    language: lang,
                    message: format!("`{}` not found; {}", exe.display(), lang.install_hint()),
                }
            } else {
                KernelError::Io(e)
            }
        })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let mut stdout =
            BufReader::with_capacity(1 << 16, child.stdout.take().expect("piped stdout"));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || loop {
            let msg = read_frame(&mut stdout);
            let stop = msg.is_err();
            if tx.send(msg).is_err() || stop {
                break;
            }
        });
        let mut k = Kernel {
            child,
            stdin,
            rx,
            dir,
            stderr_path,
            fingerprint: (exe, spec.env.clone()),
            next_id: 0,
            arrow: true,
        };
        let ready = match k.rx.recv_timeout(Duration::from_secs(90)) {
            Ok(Ok(v)) => v,
            Ok(Err(_)) | Err(_) => {
                let stderr = k.stderr_from(0);
                k.kill();
                return Err(KernelError::Unavailable {
                    language: lang,
                    message: format!("kernel failed to start: {}", stderr.trim()),
                });
            }
        };
        if let Some(e) = ready.get("error").and_then(Value::as_str) {
            k.kill();
            return Err(KernelError::Unavailable {
                language: lang,
                message: e.to_string(),
            });
        }
        // The interpreter has loaded the runner by now; it is no longer needed on disk.
        let _ = std::fs::remove_file(&script);
        if lang == Language::JavaScript {
            k.arrow = ready.get("arrow").and_then(Value::as_bool).unwrap_or(false);
        }
        Ok(k)
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn stderr_len(&self) -> u64 {
        std::fs::metadata(&self.stderr_path)
            .map(|m| m.len())
            .unwrap_or(0)
    }

    fn stderr_from(&self, pos: u64) -> String {
        let Ok(bytes) = std::fs::read(&self.stderr_path) else {
            return String::new();
        };
        let start = (pos as usize).min(bytes.len());
        String::from_utf8_lossy(&bytes[start..]).into_owned()
    }

    fn exec(
        &mut self,
        spec: &KernelSpec,
        code: &str,
        inputs: &[(String, Vec<RecordBatch>)],
    ) -> Result<RunOutput, KernelError> {
        let start = Instant::now();
        self.next_id += 1;
        let id = self.next_id;
        let run_dir = self.dir.path().join(format!("run{id}"));
        std::fs::create_dir_all(&run_dir)?;
        let result = self.exec_in(spec, code, inputs, id, &run_dir, start);
        let _ = std::fs::remove_dir_all(&run_dir);
        result
    }

    fn exec_in(
        &mut self,
        spec: &KernelSpec,
        code: &str,
        inputs: &[(String, Vec<RecordBatch>)],
        id: u64,
        run_dir: &Path,
        start: Instant,
    ) -> Result<RunOutput, KernelError> {
        let use_arrow = self.arrow;
        let mut headers = Vec::new();
        for (i, (name, batches)) in inputs.iter().enumerate() {
            let (file, format) = if use_arrow {
                (format!("in_{i}.arrow"), "ipc")
            } else {
                (format!("in_{i}.json"), "json")
            };
            let path = run_dir.join(file);
            if use_arrow {
                write_ipc(&path, batches)?;
            } else {
                write_json(&path, batches)?;
            }
            headers.push(json!({"name": name, "path": path, "format": format}));
        }
        let outdir = run_dir.join("out");
        std::fs::create_dir_all(&outdir)?;
        let req = json!({"op": "run", "id": id, "code": code, "inputs": headers,
                         "outdir": outdir, "arrow": use_arrow});
        let err_pos = self.stderr_len();
        if write_frame(&mut self.stdin, &req).is_err() {
            return Err(self.crashed(err_pos));
        }
        let deadline = start + spec.timeout;
        let resp = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Ok(v)) if v.get("id").and_then(Value::as_u64) == Some(id) => break v,
                Ok(Ok(_)) => continue,
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(self.crashed(err_pos))
                }
                Err(RecvTimeoutError::Timeout) => return Err(KernelError::Timeout(spec.timeout)),
            }
        };
        let stderr = self.stderr_from(err_pos);
        let stdout = resp["stdout"].as_str().unwrap_or("").to_string();
        if resp["ok"].as_bool() != Some(true) {
            return Err(KernelError::User {
                message: resp["error"]
                    .as_str()
                    .unwrap_or("unknown error")
                    .to_string(),
                traceback: resp["traceback"].as_str().unwrap_or("").to_string(),
                stdout,
                stderr,
            });
        }
        let mut tables = Vec::new();
        for o in resp["outputs"].as_array().into_iter().flatten() {
            let name = o["name"].as_str().unwrap_or("").to_string();
            let path = PathBuf::from(o["path"].as_str().unwrap_or(""));
            let batches = if o["format"] == "json" {
                read_json(&path)?
            } else {
                read_ipc(&path)?
            };
            tables.push((name, batches));
        }
        let value = match &resp["value"] {
            Value::Null => None,
            v => Some(v.clone()),
        };
        Ok(RunOutput {
            stdout,
            stderr,
            tables,
            value,
            duration: start.elapsed(),
        })
    }

    fn crashed(&mut self, err_pos: u64) -> KernelError {
        std::thread::sleep(Duration::from_millis(50));
        let stderr = self.stderr_from(err_pos);
        let tail: String = stderr
            .chars()
            .rev()
            .take(2000)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        KernelError::Crashed { stderr: tail }
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        let _ = write_frame(&mut self.stdin, &json!({"op": "shutdown"}));
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.kill();
    }
}

fn write_ipc(path: &Path, batches: &[RecordBatch]) -> Result<(), KernelError> {
    let schema = batches
        .first()
        .map(|b| b.schema())
        .unwrap_or_else(|| Arc::new(kalq_engine::arrow::datatypes::Schema::empty()));
    let mut w =
        arrow_ipc::writer::FileWriter::try_new(BufWriter::new(File::create(path)?), &schema)
            .map_err(arrow_err)?;
    for b in batches {
        w.write(b).map_err(arrow_err)?;
    }
    w.finish().map_err(arrow_err)?;
    w.into_inner().map_err(arrow_err)?.flush()?;
    Ok(())
}

fn read_ipc(path: &Path) -> Result<Vec<RecordBatch>, KernelError> {
    let bytes = std::fs::read(path)?;
    // File format first (what the runners write), stream format as a fallback (e.g. Arrow.jl).
    if let Ok(r) = arrow_ipc::reader::FileReader::try_new(std::io::Cursor::new(&bytes), None) {
        return r.collect::<Result<_, _>>().map_err(arrow_err);
    }
    let r = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(&bytes), None)
        .map_err(arrow_err)?;
    r.collect::<Result<_, _>>().map_err(arrow_err)
}

fn write_json(path: &Path, batches: &[RecordBatch]) -> Result<(), KernelError> {
    let mut w = arrow_json::ArrayWriter::new(BufWriter::new(File::create(path)?));
    let refs: Vec<&RecordBatch> = batches.iter().collect();
    w.write_batches(&refs).map_err(arrow_err)?;
    w.finish().map_err(arrow_err)?;
    w.into_inner().flush()?;
    Ok(())
}

fn read_json(path: &Path) -> Result<Vec<RecordBatch>, KernelError> {
    let rows: Vec<Value> = serde_json::from_slice(&std::fs::read(path)?)
        .map_err(|e| KernelError::Protocol(format!("bad JSON table: {e}")))?;
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let schema = arrow_json::reader::infer_json_schema_from_iterator(rows.iter().cloned().map(Ok))
        .map_err(arrow_err)?;
    let mut dec = arrow_json::ReaderBuilder::new(Arc::new(schema))
        .build_decoder()
        .map_err(arrow_err)?;
    dec.serialize(&rows).map_err(arrow_err)?;
    Ok(dec.flush().map_err(arrow_err)?.into_iter().collect())
}

/// Keeps one warm kernel per language and restarts it after a crash or timeout.
#[derive(Default)]
pub struct KernelManager {
    kernels: HashMap<Language, Kernel>,
}

impl KernelManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run `code` in the language's warm kernel (spawning it on first use). `inputs` become
    /// `kalq.tables[name]`; tables the code passes to `kalq.output(name, ..)` come back in
    /// [`RunOutput::tables`].
    pub fn run(
        &mut self,
        spec: &KernelSpec,
        code: &str,
        inputs: Vec<(String, Vec<RecordBatch>)>,
    ) -> Result<RunOutput, KernelError> {
        let want = (resolve_executable(spec), spec.env.clone());
        if let Some(k) = self.kernels.get_mut(&spec.language) {
            if !k.alive() || k.fingerprint != want {
                self.kernels.remove(&spec.language);
            }
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.kernels.entry(spec.language) {
            e.insert(Kernel::spawn(spec)?);
        }
        let k = self.kernels.get_mut(&spec.language).expect("just inserted");
        let res = k.exec(spec, code, &inputs);
        if matches!(
            res,
            Err(KernelError::Timeout(_)
                | KernelError::Crashed { .. }
                | KernelError::Protocol(_)
                | KernelError::Io(_))
        ) {
            self.kernels.remove(&spec.language);
        }
        res
    }

    /// Interpreters found on this machine with their version string (`None` = not runnable).
    pub fn available(&self) -> Vec<(Language, Option<String>)> {
        Language::ALL
            .iter()
            .map(|&l| {
                let spec = KernelSpec::new(l);
                let out = Command::new(resolve_executable(&spec))
                    .args(l.version_args())
                    .output()
                    .ok()
                    .filter(|o| o.status.success());
                let ver = out.and_then(|o| {
                    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
                    s.push_str(&String::from_utf8_lossy(&o.stderr));
                    s.lines()
                        .find(|l| !l.trim().is_empty())
                        .map(|l| l.trim().to_string())
                });
                (l, ver)
            })
            .collect()
    }

    /// Stop all kernels (also happens on drop).
    pub fn shutdown(&mut self) {
        self.kernels.clear();
    }
}
