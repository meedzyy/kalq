# Changelog

This file lists what each version contains.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0-alpha.1] - RELEASE-DATE

### First public release

Kalq is pre-alpha. Start with a copy of your data. Commands and project formats may change.

This release is planned as five archives: Windows, two for Mac and two for Linux. It has not been published yet. We tested the Sales example in Chrome on an Apple chip Mac. We have not tried Intel Mac, macOS 12 or either Linux archive. The Windows archive is new and has not been tried. GitHub builds all three Windows programs and runs the command line and Studio offline in the separate Windows kit, and that passes, but nobody has tried Kalq by hand on Windows yet.

- Choose the archive for your computer. It holds the Kalq CLI, the Studio browser interface and the MCP server. There is no installer.
- Open the included README and try the six-row sales project. Ten research examples include offline results. Five require you to bring your own data.
- Import CSV or Excel data, calculate with spreadsheet formulas or DuckDB SQL, explore statistics, and export charts, dashboards and checked project bundles.
- This version can't open SQLite files or other databases on any computer. Save the table you need as CSV, then import that.
- Kalq normally reads `03/04/2026` as 3 April in local CSV and TSV files. A clearly month-first column uses month first.
- Studio has not been tried in Safari yet. Known gaps are listed in `docs/known-limits.md`.
- Read the offline overview in `docs/what-is-kalq.html` and follow the guides for Excel and Power BI users.

These archives are unsigned, so Windows and macOS show a warning. Compare your archive’s SHA-256 digest with its line in `SHA256SUMS`.

### Added

- **Windows (new, nobody has tried it by hand).** A zip for 64-bit Windows, built with the C runtime included so that no extra Microsoft package should be needed. `kalq-studio` now says in plain words when a chosen port is already in use. A `windows` workflow builds the programs and tries them on a Windows machine at GitHub, both examples included; it passes.
- **Garden example.** A second small example: five vegetables over six months.
- **Charts that filter each other, in Studio.** With cross-filtering on, click a bar to filter the other charts on the page. **Clear all** shows everything again. An exported dashboard can't do this yet.
- **Dashboard parameters.** Add single-choice and multi-choice controls that change the values a tile's query uses, such as the year or the measure. A play button can step through the values.
- **Offline dashboard export.** Save a dashboard as one HTML file. Its pages and charts work offline. Clicking a bar doesn't filter the other charts there. Check the filters you need before you share the file.
- **Visual editor and custom visuals.** The chart builder has a visual-type gallery and field wells you fill by dragging fields or double-clicking them. You can create your own visual types from an ECharts template with named slots, preview them live, and reuse them in any chart.
- **Maps.** Recognised country names or three-letter ISO codes draw as filled world maps, with a legend and zoom controls.
- **Faster repeat queries.** Kalq can cache local CSV, TSV and JSON sources as compressed snapshots in `.cache`. It rebuilds a snapshot when the source changes. The offline Excel reader can skip this step.
- **Uploads in Studio.** Choose a file in the browser to import it. Kalq copies it into the project.
- **Phone and tablet layouts for Studio.** On screens 960 px wide or narrower, the sidebar opens from a menu button. On phones, the view tabs move to their own row, and are 44 px tall. Some other buttons are smaller.
- **Day-first dates by default (for example 31/12/2026).** In local CSV and TSV files, Kalq normally reads `03/04/2026` as 3 April. A clear month-first column uses month first. Mixed orders stay as text with a warning. ISO dates also work. Choose `--date-order dmy|mdy|ymd|auto` or **Text dates** in Studio. Kalq saves the choice. Check the import summary. Local Excel also accepts this option, but without the Excel extension, text dates can stay as text. Other formats and URLs refuse the option.

### Limits and safeguards

- **Curve fits check their answer.** From a bad starting point a fit could stop on a flat stretch and show a curve that does not fit at all as its answer. It now says "did not converge" there. Three searches start from your values and the best one counts. Its answer is nudged and fitted again, and it is given only if none of these tries finds a better one. With very small values (around 0.000000000001) any start used to be called an answer; that is over. The other way round, a fit that had found its answer no longer gives up because of the last digit. A bad start can still lead to a poor curve, so look at R² (see known limits).
- **Windows paths and links (automatic tests on Windows passed; nobody has tried it by hand).** A project folder whose full path is over 240 characters is not opened, and a table file with such a path is not loaded (the project opens); the way out is a shorter folder. A link or junction in `data` that leads outside the project, or cannot be followed, stops the whole project from opening on Windows (on Mac and Linux only that file is refused; a `data` folder that is itself such a link loads nothing); a link made after opening is not noticed by that check. On every system a table is one file: a table file that is not there is named ("Kalq can't find the file '...'. Was it moved or renamed?"), and if the missing name holds `*` or `?` the message adds that several files must be added one by one (on Windows, where those characters cannot be in a file name, that sentence replaces the "can't find" one); square brackets in the names of files and folders inside `data` are ordinary characters, so `a[1].csv` works. If the project folder itself, or a folder above it, holds `[`, `*` or `?` in its name (`Reports [2026]`), its CSV, TSV, JSON, Parquet and (with the Excel extension) Excel tables do not load, and the message names the folder to rename. A query on a table that could not be loaded now says why, instead of "does not exist".
- **Saved SQL runs on a locked engine.** SQL saved in a project (views, charts, dashboards and formulas) can read the project's own tables and the files in its `data` folder. It cannot read other files, change engine settings, install or load extensions, or write files. These limits also apply to SQL that comes from someone else's project.
- **Imports are checked first.** Before importing, Kalq inspects a file on a separate, restricted engine that can read only that file.
- **Allowed folders.** Project SQL reads only the project's `data` and `.cache` folders and the table files the project lists inside its own folder. Links (symlinks) that lead outside the project, including a linked `data` or `.cache` folder, are refused.
- **Bundles never read outside files in place.** If a table reads a file outside the project, `kalq bundle` stops and says which tables. Run `kalq bundle --copy-outside --out project.zip` to copy those files into the project's `data` folder first. Studio asks before it copies anything. The original files are not changed.
- **Upload limits.** Studio limits the entire upload request to 2 GiB by default, including the form fields and file headers. The file itself must be smaller. Set `KALQ_MAX_UPLOAD_BYTES` to change the request limit.
- **Clearer error codes in Studio's API.** An upload over the limit is refused with HTTP 413 before anything is saved. A request the project does not allow, such as writing to a read-only project or uploading into a folder linked outside the project, is refused with HTTP 403.
- **A PIVOT in saved SQL needs an `IN` list.** Saved charts, views and dashboards refuse a PIVOT that takes its columns from the data, for example `PIVOT Sales ON Region USING sum(Amount)`. Name the columns instead: `PIVOT Sales ON Region IN ('East', 'West') USING sum(Amount)`. The error says this (code `invalid_sql`, HTTP 400). A PIVOT without `IN` still runs in the notebook and in `kalq query`.
- **Stricter read-only checks for saved SQL.** Kalq uses DuckDB's own parser to check the whole of a saved query, and runs it only if it is exactly one read statement. A query is refused (code `read_only`, HTTP 403) if any part of it would change data, including a `DELETE`, `INSERT` or `UPDATE` inside a `WITH` clause or subquery. Saved SQL may call only DuckDB's built-in functions, and functions that reveal settings, secrets or system details are refused. `EXPLAIN` isn't accepted in saved SQL. `DESCRIBE`, `SUMMARIZE` and `SHOW TABLES` work.
- **`kalq chart` without `--out`** writes the HTML file into the project's `.cache/charts` folder and prints the path.
- **Four libraries were raised because of known security reports.** The fallback Excel reader (calamine), the Excel writer (rust_xlsxwriter), the plugin runtime (wasmtime) and the JSON library (serde_json) are now on newer versions.
- The Sales files are in `example-projects/sales/data/`. Research examples with a `fetch.py` or `generate.py` use `example-projects/<example>/kalq-project/data/raw/` for raw inputs.
