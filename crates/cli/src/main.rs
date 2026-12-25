#![forbid(unsafe_code)]
fn main() {
    // Windows gives the main thread 1 MiB; the work runs on 8 MiB as on Mac and Linux.
    kalq_core::run_on_big_stack(|| {
        std::process::exit(kalq_cli::cli::run(std::env::args_os()));
    });
}
