//! `kalq-studio`: local web server binary for Kalq Studio.
#![forbid(unsafe_code)]

use clap::Parser;
use kalq_cli::ops::Ctx;
use kalq_engine::EngineConfig;
use kalq_server::{build_router, generate_token, AppState};
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "kalq-studio", about = "Local GUI server for Kalq Studio")]
struct Cli {
    /// Project directory (defaults to current directory; searches parents for project.yaml).
    #[arg(long, default_value = ".")]
    project: PathBuf,

    /// Port to bind on 127.0.0.1 (0 picks an available ephemeral port).
    #[arg(long, default_value_t = 0)]
    port: u16,

    /// Do not automatically open the browser.
    #[arg(long)]
    no_open: bool,

    /// Open project in read-only mode.
    #[arg(long)]
    read_only: bool,
}

fn main() {
    // Windows gives the main thread 1 MiB; the work runs on 8 MiB as on Mac and Linux, and so
    // do the runtime's own worker threads.
    kalq_core::run_on_big_stack(|| {
        tokio::runtime::Builder::new_multi_thread()
            .thread_stack_size(kalq_core::MAIN_STACK_BYTES)
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(real_main());
    });
}

async fn real_main() {
    let cli = Cli::parse();

    let ctx = match Ctx::open(&cli.project, &EngineConfig::default(), cli.read_only) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };

    let token = generate_token();
    let state = AppState::new(ctx, token.clone());
    let app = build_router(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], cli.port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                eprintln!(
                    "Kalq could not start: port {} is already in use. \
                     Another copy of Kalq may still be open: close it, or start Kalq again \
                     without choosing a port. ({e})",
                    cli.port
                );
            } else {
                eprintln!("error: failed to bind {addr}: {e}");
            }
            std::process::exit(1);
        }
    };
    let bound = listener.local_addr().expect("bound local addr");
    let url = format!("http://127.0.0.1:{}/?token={token}", bound.port());
    println!("{url}");
    let _ = std::io::stdout().flush();

    if !cli.no_open {
        let _ = open::that(&url);
    }

    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
