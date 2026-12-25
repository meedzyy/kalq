# Native desktop shell

The application name is configured in `src-tauri/tauri.conf.json`; native titles and About read it there. The embedded Studio UI is served by kalq-server, without a separate frontend build.

From `app/desktop/src-tauri`:

```sh
CARGO_BUILD_JOBS=4 cargo check
CARGO_BUILD_JOBS=4 cargo clippy -- -D warnings
CARGO_BUILD_JOBS=4 cargo test
CARGO_BUILD_JOBS=4 cargo run
```

For isolated debug smoke launches, set `KALQ_DESKTOP_TEST_DIR` to a temporary directory; config and sample data will be written there. Set `KALQ_DESKTOP_SMOKE_ONLY=1` as well to exercise the server worker without native window initialization in sandboxed CI. Release builds ignore both overrides and always use the OS application directories.

Direct Cargo development builds use the workspace's DuckDB `download-lib`; build.rs embeds its runtime library search path. On Windows, place the downloaded duckdb.dll beside the executable if the dependency build does not copy it there. A single `app/desktop/target` directory holds all desktop artifacts.

From `app/desktop`, package with:

```sh
CARGO_BUILD_JOBS=4 npx --yes @tauri-apps/cli@2 build --bundles app
```

Tauri's build configuration enables `bundled`, forwarding to kalq-server/bundled for static DuckDB and self-contained bundles. This builds DuckDB C++ and can take 10–20 minutes. Use `--bundles dmg`, `msi,nsis`, or `deb,appimage` on the matching OS. The `Desktop bundles` workflow (`.github/workflows/desktop.yml`) builds unsigned bundles only when someone starts it by hand; no tag starts it, and no release includes the desktop app yet. It fetches the Tauri command-line tool from npm at run time without a pinned version. Signing and notarization need credentials that this repository does not have.

**Not released, and its libraries are older.** The desktop app is not part of any release. Its own library list (`src-tauri/Cargo.lock`) has not been raised yet: it still holds the older calamine, rust_xlsxwriter, wasmtime and serde_json that the main programs have left behind because of known security reports. Raise it (`cargo update -p ... --precise`, with network) before any desktop bundle is built for others.

How to update it, on GitHub and not by hand: in a checkout with network access run, inside `app/desktop/src-tauri`,
`cargo update -p calamine -p rust_xlsxwriter -p wasmtime -p wasmtime-wasi -p serde_json` (add `--precise <version>` to
one library at a time to pin it), read the changed lines of `Cargo.lock`, and commit them in a pull request so that the
checks run. The file is never edited by hand, and `cargo build --locked` in that folder fails until it has been updated.

**Licences.** `THIRD-PARTY.md` lists the libraries of the three command-line programs only. The desktop app has its own dependencies (`src-tauri/Cargo.lock`, among them Tauri and, on Linux, some libraries under MPL or LGPL terms) that are not listed there. They must be listed before any desktop bundle is released.

The native dialog plugin is used from Rust only: no remote IPC capabilities are granted. Navigation is restricted to the active server's exact loopback origin, popups are denied, and server responses enforce a same-origin CSP. Inline scripts/styles are allowed for the existing Studio UI. No remote scripts, frames or connections are permitted.

Recent projects are stored in `recent-projects.json` in the OS app config directory. First launch creates Getting Started in the OS app data directory and imports the included sales fixture (Money Amount and Category 1 columns, matching the CLI sales demo). New Project asks for an empty folder and initializes it with kalq_cli::ops::init. Failed project opens leave the current server running.

The editable `K` monogram is `assets/icon.svg`. Regenerate icons from the committed 1024px PNG source:

```sh
npx --yes @tauri-apps/cli@2 icon assets/icon.png --output src-tauri/icons
```
