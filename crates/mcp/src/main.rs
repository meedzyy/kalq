#![forbid(unsafe_code)]
use kalq_engine::EngineConfig;
use kalq_mcp::Server;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!("usage: kalq-mcp [--project DIR] [--read-only] [--threads N] [--memory-limit SIZE]\n       (project defaults to $KALQ_PROJECT, then the current directory)");
    std::process::exit(2);
}

fn main() {
    // Windows gives the main thread 1 MiB; the work runs on 8 MiB as on Mac and Linux.
    kalq_core::run_on_big_stack(real_main);
}

fn real_main() {
    let mut project: Option<PathBuf> = std::env::var_os("KALQ_PROJECT").map(PathBuf::from);
    let mut read_only = false;
    let mut cfg = EngineConfig::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--project" => {
                project = Some(args.next().map(PathBuf::from).unwrap_or_else(|| usage()))
            }
            "--read-only" => read_only = true,
            "--threads" => {
                cfg.threads = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or_else(|| usage()),
                )
            }
            "--memory-limit" => cfg.memory_limit = Some(args.next().unwrap_or_else(|| usage())),
            "--version" | "-V" => {
                println!("kalq-mcp {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => usage(),
        }
    }
    let project = project.unwrap_or_else(|| std::env::current_dir().expect("cwd"));
    let mut server = Server::new(project, cfg, read_only);
    let stdin = std::io::stdin();
    if let Err(e) = server.serve(stdin.lock(), std::io::stdout().lock()) {
        eprintln!("kalq-mcp: {e}");
        std::process::exit(1);
    }
}
