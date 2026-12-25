#!/usr/bin/env bash
# Checks that a plain `cargo build` (no `--features` flag) succeeds offline, with an empty target
# directory and an empty HOME (no ~/.duckdb). It needs a filled Cargo registry (`cargo fetch`).
#
# Usage: scripts/check-offline-build.sh
#
# Optional environment variables:
#   JOBS                        Parallelism for cargo build (default: 4).
#   CARGO_TARGET_DIR            Reuse a specific target dir instead of a fresh temp dir.
#   KEEP_TMP=1                  Keep temporary target/HOME dirs on exit for inspection.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

if ! command -v unshare >/dev/null || ! unshare -rn true 2>/dev/null; then
    echo "error: unshare -rn is required to verify an offline build" >&2
    exit 2
fi

JOBS="${JOBS:-4}"
TMP_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/kalq-offline-build.XXXXXX")"
cleanup() {
    if [[ "${KEEP_TMP:-0}" != "1" ]]; then
        rm -rf "$TMP_ROOT"
    else
        echo "kept temp dir: $TMP_ROOT" >&2
    fi
}
trap cleanup EXIT

EMPTY_HOME="$TMP_ROOT/home"
mkdir -p "$EMPTY_HOME"

# Preserve existing CARGO_HOME (offline registry/vendor config) before replacing HOME so DuckDB
# sees an empty HOME (~/.duckdb absent) while Cargo keeps its offline crate source.
RESOLVED_CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
# Same for rustup: the cargo shim finds its toolchain through RUSTUP_HOME, not HOME.
RESOLVED_RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
RESOLVED_TARGET_DIR="${CARGO_TARGET_DIR:-$TMP_ROOT/target}"
mkdir -p "$RESOLVED_TARGET_DIR"

cd "$REPO_ROOT"

CMD=(
    env
    "HOME=$EMPTY_HOME"
    "CARGO_HOME=$RESOLVED_CARGO_HOME"
    "RUSTUP_HOME=$RESOLVED_RUSTUP_HOME"
    "CARGO_TARGET_DIR=$RESOLVED_TARGET_DIR"
    "CARGO_NET_OFFLINE=true"
    nice -n 10
    cargo build --offline --locked -j "$JOBS"
)

echo "running plain offline build inside unshare -rn (JOBS=$JOBS, target=$RESOLVED_TARGET_DIR)" >&2
unshare -rn -- "${CMD[@]}"
