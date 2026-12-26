# Known limits of Kalq 0.1.0-alpha.1

This is an early version. Try it with the samples or with copies of your files.

## Before you start

- **Studio has not been tried in Safari.** It has been opened in Chrome on a Mac.
- **These Mac builds have no verified developer signature.** macOS may warn you. You can stop.
- **We tried Chrome on a Mac with an Apple chip.** We have not tried Intel Mac, macOS 12 or either Linux archive.
- **Clicking a bar in an exported dashboard doesn't filter the other charts.**
- **A file linked from outside the project can become unavailable when you reopen it.** Run `kalq bundle --copy-outside --out project.zip`, or import the file without `--link`.
- **R and Julia have not been tried.**
- **There is no desktop app.** `kalq-studio` runs on your computer and tries to open your web browser.
- **Keep your own backups.** Work on copies of any file that matters.

## Folders, paths and links on Windows

Automatic tests on a Windows computer pass. Nobody has tried it by hand yet.

- **A path over 240 characters is refused.** If the full path of the project folder is longer than 240 characters (a deep OneDrive folder is a common case), Kalq says so and does not open the project. If only the path of one table's file is that long, only that table is not loaded and the project opens; a query on it says why. Either way, move the project (or the file) to a shorter folder, for example straight under `C:\` or in your user folder, and open it there.
- **A link or junction in `data` that leads outside the project stops the whole project from opening on Windows.** The message names the folder. On Mac and Linux only that one file is refused. A link that cannot be followed (its target is gone) does the same. If the `data` folder itself is a link that leads outside, nothing in it is loaded. Remove the link, or copy the files into the project.
- **A link made after the project is open is not noticed by this check.** Windows then relies on the database engine's own check, which cannot follow a link in a path longer than 259 characters. We have not tried that case. Close and reopen the project after you add links.
- **One file per table, on every system.** A table reads one file. If that file is not there (moved, renamed, deleted), Kalq says "Kalq can't find the file '...'. Was it moved or renamed? One table is one file." and gives the file's name. If the missing name holds `*` or `?`, Kalq adds that several files cannot be one table: add them one by one (on Windows these two characters cannot be in a file name, so there it says only that). Square brackets mean nothing special inside `data`: a file or folder called `a[1].csv` is fine, and a moved `a[1].csv` is reported as not found.
- **No `[`, `*` or `?` in the name of the project folder or a folder above it.** In a project folder called `Reports [2026]`, CSV, TSV, JSON and Parquet tables do not load; the message names the folder. Rename it, for example to `Reports 2026`.

## Not in this version

- **Connecting to a live database** (PostgreSQL, MySQL and similar). The standard build refuses these addresses. Import a file instead.
- **Opening Power BI files** (`.pbix`) or running Excel macros.
- **A stable format.** Commands, options and project files can change in the next version.

## Things that may surprise you

- **A fitted curve is the best one near your starting values, not always the best there is.** From a poor start, a fit can end at a curve that is better than the ones Kalq tries around it and still wrong, such as a peak in the wrong place, an S-curve with a sudden step or, rarely, a flat line. Look at R² and at the picture, and try other starting values.
- **Dates are read day first.** `03/04/2026` becomes 3 April 2026, unless the column can only be month first.
- **Dates in Excel files.** Real Excel dates come in as dates. Dates typed as text follow the rules for CSV files: day first unless the column can only be month first, and `--date-order` changes that. Mixed ways of writing them stay text. A time of day without a date also stays text, and hours counted beyond a day (`[h]:mm`) come in as Excel stores them, in days: 1.5 is 36 hours. Kalq says so when it keeps a date as Excel stores it: a format that shows dates or numbers depending on the value, Excel's 29 February 1900, or a date outside the calendar.
- **Sums and averages of dates before 1 March 1900 are one day off** from Excel's, because Excel counts a 29 February 1900 that never was.
- **From a workbook, Kalq reads the first sheet and takes its first filled row as the headings.** It says so when there are more sheets or empty headings. An empty row inside the table comes in as an empty row, so compare the number of rows after an import. Formulas come in as the last results Excel saved; Kalq says how many have none and names the first. A formula whose result is an empty text (`""`) in a column of numbers comes in as an empty cell, with a note.
- **Very long numbers.** When Kalq reads a CSV column as whole numbers, it keeps their exact values as numbers if they all fit in 38 digits. One longer number can turn the whole column into text, which can change the sort order and which value is largest. Use text for codes with leading zeros. Long numbers can be rounded in a column with decimal numbers or a decimal type (even when only zeros follow the point), in JSON without quotes, in lists, in charts and KPI tiles, and in Excel formulas; the import says so where it notices. Excel files get whole-number columns beyond 9,007,199,254,740,992 as text, because Excel would round them. In your own SQL, show `BIGNUM` and `UHUGEINT` values with `CAST(… AS VARCHAR)`. For identifiers, text is always the safest type, and quotes in JSON.
- **Amounts typed as text stay text.** A real number shown as `$1,200` comes in as 1200. An amount typed or exported as the text `$1,200` or `1.234,56` is text to Kalq. In a workbook, one such cell (or an `N/A`) makes the whole column text, and SUM skips text, so the sum is 0 where Excel still adds up the other cells. Kalq names the column when a formula skips it.
- **A CSV file has to be saved as UTF-8.** Files from older Windows programs may not be; Kalq says so and does not import them.
- **TRIM also removes the hard space** (U+00A0) at the start and end of a text; web pages and some programs put it there. Excel's TRIM keeps it.
- **No import from web addresses in this version.** DuckDB would have to download a program part for it, and Kalq downloads none. Download the file with your browser and import it from your computer.
- **Mixed dates stay as text.** If one column mixes formats such as `2026-01-05` and `Feb 03, 2026`, Kalq does not guess.
- **Large files are not proven.** Handling 100 million rows or more is a goal, not a measured result.
- **Kernels run real code.** Python, R, Julia and JavaScript steps in a project run on your computer. Only open projects you trust.

## Tell us what broke

Open an issue with your operating system, what you did, and what you saw. Please don't attach private data. For security problems, follow [SECURITY.md](../SECURITY.md).

Build targets are Ubuntu 22.04 (glibc 2.35), macOS 12 or later and 64-bit Windows. **Windows is new.** GitHub builds all three Windows programs and runs the command line and Studio offline in the separate Windows kit, and that passes. Nobody has tried Kalq by hand on a Windows computer. We have not seen the Windows warnings and don't know the oldest Windows version that works. The Windows programs can't open SQLite files, and Windows keeps no extra protection for the project's cache folders that Mac and Linux have (details in the source, `crates/engine/src/snapshot.rs`).

## Text into numbers

- Clean reads `1,234.50`, `$450`, `(45.20)`, `45.20-` and, when the column proves it, a decimal
  comma (`1.234,50`, `12,75`). What isn't clearly a number, such as `1,204.50 DR`, becomes empty,
  and Clean says how many filled cells that were, with examples.
- A column in which some values prove a decimal comma and others a decimal point is not offered
  for conversion. Whole numbers of 16 or more digits stay text.
- A cleaned table saved with an earlier version keeps its old conversion until you open it in
  Clean and save it again.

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
