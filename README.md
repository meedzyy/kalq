# Kalq

Kalq is a free, open-source app that turns spreadsheet data into answers, charts and dashboards on your computer. Use Studio in your browser or run repeatable commands with spreadsheet formulas and SQL.

**Pre-alpha.** Use the included samples or copies of your data. The Mac programs have no verified developer signature and the commands and project format can change.

## Download and try it

Kalq v0.1.0-alpha.1 is planned as five portable archives, listed below. The first release has not been published yet, so the release page has no files until it is. We tested the Sales example in Chrome on a Mac with an Apple chip. We have not tested downloading and opening the public archive or responding to macOS warnings. **Windows is new:** a workflow at GitHub (`.github/workflows/windows.yml`) builds Kalq, starts it on a Windows computer with the internet blocked for it, and passes. Nobody has tried it by hand on a Windows computer yet.

macOS may show a warning the first time, because Apple cannot verify the developer. Try Kalq on your own computer, not one that work or school manages.

1. **Open [GitHub Releases](https://github.com/meedzyy/kalq/releases).** Find the newest Kalq pre-release and expand **Assets**. Pick the file for your computer from the table just below these steps. Its name starts with `kalq-v`. Skip the two **Source code** links.
2. **Extract the whole archive** into a folder you can write to, such as Documents. On Windows, right-click the zip file and choose **Extract All**. On Mac, double-click the archive. On Linux, use your file manager or `tar -xzf`. Open the new folder. If it holds only another folder with the same name, open that one too. You are in the right place when you see `example-projects` next to `kalq-studio`.
3. **Start the example.** First [check the archive checksum](docs/guide/how-to.md). Stop if it differs. To start Studio, type one line in a text window called a terminal. The steps for Windows, macOS and Linux are below the table. Studio tries to open your browser. The sample works offline. Click **Sales** to see six purchases, then **by_product** under **Saved charts**. Widget leads with 120. Keep the terminal window open while you use Kalq. To stop, click that window and press **Ctrl+C**, which means stop here, not copy.

Not sure which file to pick? On a Mac, open the Apple menu and choose **About This Mac** to see the chip.

| Computer | Filename ending |
|---|---|
| Windows on Intel or AMD | `x86_64-pc-windows-msvc.zip` |
| Mac with Apple chip (M1 or newer) | `aarch64-apple-darwin.tar.gz` |
| Mac with Intel processor | `x86_64-apple-darwin.tar.gz` |
| Linux on Intel or AMD | `x86_64-unknown-linux-gnu.tar.gz` |
| Linux on ARM64 | `aarch64-unknown-linux-gnu.tar.gz` |

**Windows.** In File Explorer, open the folder that contains `kalq-studio`. Click the address bar at the top, type `powershell` and press Enter. A text window opens. Paste this line and press Enter.

```powershell
.\kalq-studio.exe --project example-projects/sales
```

Windows usually shows **Windows protected your PC**, because these downloads are not signed. If the file came from the release page above and its checksum matches, choose **More info**, then **Run anyway**. On some computers Smart App Control blocks the file and there is no such button; then stop. Don't switch protection off. We have not seen these warnings on a real Windows computer, so the words may differ.

**macOS.** Press Command+Space, type `Terminal` and press Enter. Type `cd` and a space. Drag the folder that contains `kalq-studio` into the Terminal window and press Enter. Then run this line.

```sh
./kalq-studio --project example-projects/sales
```

Windows and macOS may block the first try. These downloads aren't signed by a developer Apple has checked, so macOS can't tell you who made them. That's a real warning, and you can stop here: nothing has been installed. To go on, first compare the archive you downloaded with its line in `SHA256SUMS`. If it differs, or you're unsure, stop. A match shows that the download is complete and unchanged, not who made it. If you then decide to trust it, open **System Settings → Privacy & Security** and scroll down to the line that names the file. **Open Anyway** allows that one file. Then press the Up arrow in Terminal and Enter to run the line again. The `kalq` command-line program may ask separately.

**Linux.** Open a terminal in the folder and run this line.

```sh
./kalq-studio --project example-projects/sales
```

Studio has been tried in Chrome on a Mac. Safari hasn't been tried yet, so use Chrome if something looks wrong.

If the browser stays closed, copy the full address printed in the terminal into your browser. The address works only on this computer. Keep it private because it gives access to this session.

If an error mentions `project.yaml`, or says `kalq-studio` is not recognized or not found, the terminal is probably in the wrong folder. Go back to step 2 and open the folder that contains `example-projects`.

**Using your own files.** For local CSV and TSV files, Kalq normally reads dates such as `03/04/2026` as day first: 3 April. If yours are month first, change **Text dates** under Studio's import box before you import, or add `--date-order mdy` to the `kalq import` command. Keep your own projects outside the folder you downloaded, so replacing Kalq later can't delete them.

**Databases.** This version can't open SQLite files or connect to databases on any computer. Save the table you need as CSV, then import that. The Intel/AMD Linux archive is built to include a SQLite reader, but this version doesn't use it.

**Prefer the command line?** From the same folder, try this on Mac or Linux. On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/sales query "SELECT Product, sum(Amount) AS Total FROM Sales GROUP BY Product ORDER BY Total DESC"
```

```text
Product  Total
-------  -----
Widget     120
Gadget      60
Gizmo       50
(3 rows)
```

Browse [all example projects](example-projects/INDEX.md). We use `example-projects/` in kebab-case because spaces in paths complicate copy-paste commands and scripts. Sales includes all inputs. Ten research projects include offline results. For the other five, bring your own data following each project’s README.

New here? Read [What is Kalq?](docs/what-is-kalq.md), open `docs/what-is-kalq.html` in your browser or follow the [step-by-step guide](docs/guide/how-to.md).

## Developer quickstart

The steps below are for developers with a source checkout, current stable Rust, a C++ compiler and a native linker. These build steps have not been retested for this release. Build the three programs and put them on your `PATH`.

```sh
cargo build --locked -p kalq-cli -p kalq-mcp -p kalq-server --features kalq-engine/bundled
export PATH="$PWD/target/debug:$PATH"
```

The default build compiles bundled DuckDB C++ from source (after dependencies are available locally, with `parquet`, `json` and `icu` built in). Allow extra time for the first build. Later builds can reuse compiled files in `target/`.

Then, in an empty folder:

```sh
mkdir sales-demo && cd sales-demo

cat > Sales.csv <<'EOF'
Date,Product,Category 1,Money Amount
2026-01-03,Widget,YES,120.50
2026-01-04,Gadget,NO,75.00
2026-01-05,Widget,YES,99.99
2026-02-11,Gizmo,NO,310.25
2026-02-14,Gadget,YES,42.10
2026-03-01,Widget,NO,18.00
EOF

kalq init                      # create project.yaml and data/
kalq import Sales.csv          # register the file as table "Sales"
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")'   # prints 262.59
kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum \
  --title "Sales by product" --save sales_by_product --out chart.html
kalq bundle --out sales.zip    # checksummed zip of data, formulas and charts
kalq-studio                    # open the GUI in your browser (Ctrl+C to stop)
```

Open `chart.html` in a browser to see the chart. `kalq-studio` prints a local URL and tries to open it.

Database connector integration tests require the optional `db-connect` feature. They do not describe Kalq 0.1 functionality.

## Features

What exists today, checked against `kalq --help` and the code:

- **Projects.** `kalq init` creates a folder with `project.yaml` and `data/`. Plain text, git-friendly.
- **Import.** Copy local CSV, TSV, Parquet, JSON, NDJSON, XLSX and Arrow/Feather files into a project. Use `--link` for files inside the project. A link outside it can fail when reopened. Web addresses (`http(s)://`, `s3://`) need an extra DuckDB extension, and we have not verified a successful import from one.
- **Formulas & Measures.** Excel syntax with structured references (`Sales[Money Amount]`, `[@Column]` for row formulas), 128 registered functions (`SUMIFS`, `XLOOKUP`, `LET`, `IFS`, windows, statistics, text and dates), Excel criteria strings, Excel-style error values, and reusable **Measures**. A full SQL query works too (`--syntax sql`). Cross-table and cross-file references are supported.
- **Data Model & Cleansing.** Persistent table relationships with grain-safe auto-joins, ambiguity detection, health checks, and Power Query-style cleansing pipelines (`kalq clean`) compiled to lazy DuckDB CTE views or materialized Parquet.
- **SQL.** `kalq query` runs DuckDB SQL over project tables and can write the result to CSV, Parquet, JSON, NDJSON, XLSX or Arrow.
- **Statistics, forecasting & actuarial.** Descriptive statistics, correlation, regression (HC0–HC3, Huber), t-tests, ANOVA, AutoETS/MSTL forecasting for equally spaced periods, anomaly detection, decomposition trees, key drivers, what-if (goal seek, 1D/2D data tables, tornado), seeded Monte Carlo, PCA/SVD, Lee–Carter, life tables, chain ladder, Mack, Bornhuetter-Ferguson, Cape Cod and curve fitting (`kalq analyze`).
- **Charts & Dashboards.** Chart types (bar, line, area, scatter, bubble, pie, donut, heatmap, histogram, boxplot, treemap, sankey, radar, funnel, gauge, candlestick, 3D scatter/bar, bar race, polar bar (`polar_bar`), calendar, ridgeline, parallel, scatter matrix, choropleth, geo-scatter, custom). Standalone HTML output, a time slider (`--time`), saved chart specs, and multi-page dashboards with slicers (in Studio, clicking a bar can also filter the other charts; an exported dashboard can't do that yet).
- **Language kernels.** Each `kalq run` starts a separate interpreter. Python needs pandas and PyArrow. JavaScript needs Node.js. Both can read and save project tables. R and Julia require extra packages and have not been tried here. See [Languages](docs/guide/languages.md).
- **Plugins.** A sandboxed WASM plugin host (wasmtime, deny-by-default permissions, vectorised numeric ABI v1). Install, list and call plugin functions over table columns.
- **Bundles.** `kalq bundle` writes a zip with the data, saved charts and a checksummed manifest; `kalq verify-bundle` checks it.
- **Use `--json` for CLI results.** Output is `{"ok": true, "data": ...}` or `{"ok": false, "error": ...}`.
- **MCP server.** `kalq-mcp` exposes tables, formulas, SQL, charts, dashboards, cleansing, model inspection, and analysis to AI agents over stdio (pass `--read-only` to restrict access).
- **Studio.** `kalq-studio` serves a local web app with a virtual table grid, notebook, chart builder, multi-page dashboards, cleansing workbench, and interactive data model.

Not in v0.1: headless CLI PDF/MP4/GIF export, Project Map lineage canvas (v0.2), Plugins v2 WIT ecosystem (v0.2), real-time collaboration, or a hosted service. See the [design spec](docs/design/2026-11-21-data-platform-design.md) for the intended scope.

## Use it from an AI agent (MCP)

`kalq-mcp` is a stdio [Model Context Protocol](https://modelcontextprotocol.io) server. Add it to Claude Code with a `.mcp.json` file like the one below. Use absolute paths. Other clients may need different settings.

```json
{
  "mcpServers": {
    "kalq": {
      "command": "/absolute/path/to/target/debug/kalq-mcp",
      "args": ["--project", "/absolute/path/to/your/project", "--read-only"]
    }
  }
}
```

Drop `--read-only` to let the agent import, export, run kernels and write bundles. Common tools and options: [docs/guide/mcp.md](docs/guide/mcp.md).

## Architecture

From the [design spec](docs/design/2026-11-21-data-platform-design.md), section 4:

```
            ┌───────────── Desktop app (Tauri + web UI) ─────────────┐
            │ Table sheets · Notebooks · Dashboards · shelves · AI   │
            └───────────────────────────┬────────────────────────────┘
   CLI (--json) ── MCP server ──────────┤  same Rust core API
                                        ▼
 ┌────────────────────────────── core (Rust) ──────────────────────────────┐
 │ project model · catalog · namespaces (cross-table / cross-file refs)    │
 │ formula: syntax frontends ──► shared expression IR ──► engine plan      │
 │ engine adapter (Arrow in/out; engine chosen in ADR-B)                   │
 │ io: importers/exporters · analysis libs · viz-spec (n-dim, time)        │
 │ plugin-host (WASM sandbox)   kernels (Python/R/Julia/JS via Arrow IPC)  │
 └─────────────────────────────────────────────────────────────────────────┘
```

The desktop app box is the intended design. Today the GUI is `kalq-studio`, a local web server; the CLI and MCP server both drive the same Rust core.

## Status

**Pre-alpha.** The features above have different levels of test coverage. Check these limits before use.

- command names, flags, JSON shapes and the project file format can change without notice;
- the portable archives are unsigned;
- the spec's performance goals (100M to 1B+ rows out of core) are targets, not measured results.

Don't rely on it for data you can't afford to lose or reproduce.

See [known limits](docs/known-limits.md) for more details.

## Documentation

- [Documentation index](docs/README.md)
- [What is Kalq?](docs/what-is-kalq.md) · [Self-contained HTML to download and open offline](docs/what-is-kalq.html)
- [Step-by-step guide](docs/guide/how-to.md) · [Offline how-to](docs/guide/how-to.html) · [For Excel users](docs/guide/kalq-vs-excel.md) · [For Power BI users](docs/guide/kalq-vs-power-bi.md)
- [Example projects](example-projects/INDEX.md) · [Prepare a USB copy from source](packaging/usb/README.md)
- [Numerical analysis](docs/guide/analysis.md)

- [Getting started](docs/guide/getting-started.md): install, first project, first chart
- [Formulas](docs/guide/formulas.md): functions, cross-table and cross-file references, criteria, errors
- [Charts](docs/guide/charts.md): marks, encodings, time animation, dashboards
- [Languages](docs/guide/languages.md): `kalq run`, kernels, `kalq.tables` and `kalq.output`
- [Plugins](docs/guide/plugins.md): WASM plugin ABI, manifest and permissions
- [Studio](docs/guide/studio.md): the GUI
- [MCP](docs/guide/mcp.md): agent setup and tools
- [CLI reference](docs/reference/cli.md): commands and options
- Design spec: [`docs/design/2026-11-21-data-platform-design.md`](docs/design/2026-11-21-data-platform-design.md)
- Architecture decisions: [`docs/adr/`](docs/adr/)
- Research: [`docs/research/`](docs/research/)
- Changelog: [`CHANGELOG.md`](CHANGELOG.md)
- Contributing and security: [`CONTRIBUTING.md`](CONTRIBUTING.md), [`SECURITY.md`](SECURITY.md)

## Licence

Licensed under the [Apache License, Version 2.0](LICENSE).

### Engine security in 0.1

Locked engines restrict SQL operations such as `SET`, `RESET`, `LOAD` and `INSTALL`.
Unlocked engine constructors are for trusted SQL only. HTTP and S3 can require the `httpfs` extension.
A local XLSX file can be read and written offline. Without the `excel` extension, dates can stay as text and Kalq can skip the snapshot. Save the sheet as CSV if the date order matters.
Only use trusted sources and explicitly permit network access when required.

Build targets are Ubuntu 22.04 (glibc 2.35), macOS 12 or later and 64-bit Windows (Intel or AMD; the Windows version needed is not yet established). We tried Apple silicon with Chrome. We have not tried Intel Mac, macOS 12, either Linux build, Safari, or anything by hand on Windows. On Windows, Kalq does not open a project whose full path is over 240 characters, and does not load a table file with such a path (move the project to a shorter folder, for example straight under `C:\`), and a link or junction in `data` that leads outside the project stops the whole project from opening (on Mac and Linux only that file is refused); a link made after the project is open is not noticed by that check. On every system a table is one file: a table file that is not there is named in the message, and if the missing name holds `*` or `?`, the message adds that several files must be added one by one (on Windows it says only that, in place of "can't find"). These Windows rules are written, not yet seen working; see `docs/known-limits.md`.
