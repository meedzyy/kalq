//! Embed a runtime library search path for the downloaded libduckdb (dev builds use duckdb's
//! `download-lib`). Copy-paste into any crate with a binary that links kalq-engine.
//! Skipped with the `bundled` feature (DuckDB is then statically linked) and on Windows
//! (the DLL sits next to the exe).
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_BUNDLED");
    println!("cargo:rerun-if-env-changed=DUCKDB_DOWNLOAD_LIB");
    if std::env::var_os("CARGO_FEATURE_BUNDLED").is_some() {
        return;
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os != "macos" && os != "linux" {
        return;
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default());
    // <target-dir>/<profile>/build/<pkg>-<hash>/out  ->  walk up to find <target-dir>/duckdb-download
    let found = out
        .ancestors()
        .map(|a| a.join("duckdb-download").join(&target))
        .find(|d| d.is_dir())
        .and_then(|d| lib_dir(&d));
    if let Some(dir) = found {
        // Absolute path, plus a re-run trigger so moving the repo re-runs this script
        // instead of reusing a stale absolute rpath.
        println!("cargo:rerun-if-changed={}", dir.display());
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{}", dir.display());
        // Relative paths survive moving the whole target dir: bins live in
        // <target>/<profile>/, test binaries in <target>/<profile>/deps/.
        if let Some(ver) = dir.file_name().and_then(|v| v.to_str()) {
            let origin = if os == "macos" {
                "@executable_path"
            } else {
                "$ORIGIN"
            };
            for up in ["..", "../.."] {
                println!(
                    "cargo:rustc-link-arg-bins=-Wl,-rpath,{origin}/{up}/duckdb-download/{target}/{ver}"
                );
            }
        }
    }
    // packaged layouts: dylib/so shipped next to the binary or in ../lib
    if os == "macos" {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path");
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path/../lib");
    } else {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN/../lib");
    }
}

/// `<target>/duckdb-download/<TARGET>/<version>/` holding the library (newest version dir).
fn lib_dir(base: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(base)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.pop().and_then(|d| d.canonicalize().ok())
}
