# Known limits of Kalq 0.1.0-alpha.1

This is an early version. Try it with the samples or with copies of your files.

## Before you start

- **Studio has not been tried in Safari.** It has been opened in Chrome on a Mac.
- **These Mac builds have no verified developer signature.** macOS may warn you. You can stop.
- **We tried Chrome on a Mac with an Apple chip.** We have not tried Intel Mac, macOS 12 or either Linux archive.
- **Clicking a bar in an exported dashboard doesn't filter the other charts.**
- **A file linked from outside the project can become unavailable when you reopen it.** Run `kalq bundle --copy-outside --out project.zip`, or import the file without `--link`.
- **R and Julia have not been tried.** A local HTTP import needed an extra extension. We have not verified HTTPS or S3 imports.
- **There is no desktop app.** `kalq-studio` runs on your computer and tries to open your web browser.
- **Keep your own backups.** Work on copies of any file that matters.

## Not in this version

- **Connecting to a live database** (PostgreSQL, MySQL and similar). The standard build refuses these addresses. Import a file instead.
- **Opening Power BI files** (`.pbix`) or running Excel macros.
- **A stable format.** Commands, options and project files can change in the next version.

## Things that may surprise you

- **Dates are read day first.** `03/04/2026` becomes 3 April 2026, unless the column can only be month first.
- **Excel dates can stay as text offline.** Local XLSX import and export worked offline. Without the Excel extension the built-in reader can leave dates as text even with `--date-order`. Save as CSV if date order matters.
- **Some web addresses are refused by mistake.** An address with no path, and a database-style name after the `?`, is treated as a database. Download the file and import it from your computer.
- **Imports from a web address may need the internet**, to reach the file and to download a DuckDB extension.
- **Mixed dates stay as text.** If one column mixes formats such as `2026-01-05` and `Feb 03, 2026`, Kalq does not guess.
- **Large files are not proven.** Handling 100 million rows or more is a goal, not a measured result.
- **Kernels run real code.** Python, R, Julia and JavaScript steps in a project run on your computer. Only open projects you trust.

## Tell us what broke

Open an issue with your operating system, what you did, and what you saw. Please don't attach private data. For security problems, follow [SECURITY.md](../SECURITY.md).

Build targets are Ubuntu 22.04 (glibc 2.35), macOS 12 or later and 64-bit Windows. **Windows is new.** Nobody has tried Kalq on a Windows computer. A workflow is written to start the programs on a Windows machine at GitHub with the internet blocked for them, but we have not seen it pass yet. We have not seen the Windows warnings and don't know the oldest Windows version that works. The Windows programs can't open SQLite files, and Windows keeps no extra protection for the project's cache folders that Mac and Linux have (details in the source, `crates/engine/src/snapshot.rs`).

## Formula errors

- Saved formula exports retain numeric `$err` companion columns. Do not discard them.
  Explicit SQL projections that select only values can still display NULL for errors.
- Shared query (including MCP), rows, chart and measure results carry error warnings.
  Saved SQL views are followed recursively with a loop guard. Matching is conservative
  and can produce extra warnings. Counts cover all rows, not only filtered rows.
  Each calculated view is scanned once per request, however many dashboard tiles read it.
  Studio's grid, notebook, charts and dashboard tiles show the warnings (the Clean screen does
  not: a failed row looks like an empty cell there), and so do exported
  pages. PNG, SVG, CSV and Excel files do not
  carry the warning text, though `kalq export` and `kalq query --out` print it. Notebook cells
  in Python, JavaScript, R or Julia that read a calculated view do not show it either.
