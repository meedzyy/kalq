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

Tauri's build configuration enables `bundled`, forwarding to kalq-server/bundled for static DuckDB and self-contained bundles. This builds DuckDB C++ and can take 10–20 minutes. Use `--bundles dmg`, `nsis`, or `deb,appimage` on the matching OS. The `Desktop bundles` workflow (`.github/workflows/desktop.yml`) builds unsigned bundles only when someone starts it by hand; no tag starts it, and no release includes the desktop app yet. It fetches the Tauri command-line tool from npm at run time, in the version named in the workflow. On Windows it then installs Kalq, starts it, reads tables and removes it again (`packaging/windows/app_smoke.py`). Signing and notarization need credentials that this repository does not have.

**Not released.** The desktop app is not part of any release. Its own library list (`src-tauri/Cargo.lock`) has to follow the main one: inside `app/desktop/src-tauri` run `cargo update -p <library> --precise <version>` with the versions of the main `Cargo.lock`, never edit the file by hand.

**The Windows installer** installs for one user, without administrator rights, into that user's `AppData\Local\Kalq`, and downloads nothing. If an earlier Kalq that opens in the browser is installed (`AppData\Local\Programs\Kalq`), it says so and stops (`src-tauri/installer-hooks.nsh`). If Microsoft's WebView2 is missing, Kalq says so when it starts. The example project is in the folder `Kalq` in the person's own folder (`C:\Users\<name>\Kalq`); other projects are where the person made them. Removing Kalq in Windows' list of apps leaves them all where they are. (Trial builds before 26 December 2026 kept the example in `AppData\Roaming\org.kalq.studio`; they were never handed out for Windows. Move such a project before removing Kalq.) The tick box "delete the application data" there removes only the list of recent projects and the window's own cache.

**Licences.** `THIRD-PARTY.md` lists the libraries of the three command-line programs only. The desktop app has its own dependencies (`src-tauri/Cargo.lock`, among them Tauri and, on Linux, some libraries under MPL or LGPL terms) that are not listed there. They must be listed before any desktop bundle is released.

The native dialog plugin is used from Rust only: no remote IPC capabilities are granted. Navigation is restricted to the active server's exact loopback origin, popups are denied, and server responses enforce a same-origin CSP. Inline scripts/styles are allowed for the existing Studio UI. No remote scripts, frames or connections are permitted.

Recent projects are stored in `recent-projects.json` in the OS app config directory. A second start brings the first window forward. First launch creates Getting Started in the folder `Kalq` in the home folder, always as a new folder, and imports the included sales fixture (Money Amount and Category 1 columns, matching the CLI sales demo). New Project asks for an empty folder and initializes it with kalq_cli::ops::init. Failed project opens leave the current server running.

The editable `K` monogram is `assets/icon.svg`. Regenerate icons from the committed 1024px PNG source:

```sh
npx --yes @tauri-apps/cli@2 icon assets/icon.png --output src-tauri/icons
```
