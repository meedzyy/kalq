# Getting started

This guide takes you from a source checkout to a formula, a chart, a bundle and Studio. Allow extra time for the first build.

kalq is pre-alpha. Commands and file formats may change.

## 1. Build

kalq is a Rust workspace. Use current stable Rust and a native linker. For release downloads, see the [step-by-step guide](how-to.md).

```sh
cargo build
export PATH="$PWD/target/debug:$PATH"   # so `kalq`, `kalq-mcp` and `kalq-studio` are found
kalq --version
```

## 2. Create a project

A project is a folder with a `project.yaml`, a `data/` folder for imported files, and optionally `charts/` and `plugins/`. Plain text, so you can put it in git.

```sh
mkdir sales-demo && cd sales-demo
kalq init
```

`kalq` finds the project by looking for `project.yaml` in the current folder and its parents. Use `--project DIR` to point elsewhere.

## 3. Import a table

Save this as `Sales.csv` in the project folder:

```csv
Date,Product,Category 1,Money Amount
2026-01-03,Widget,YES,120.50
2026-01-04,Gadget,NO,75.00
2026-01-05,Widget,YES,99.99
2026-02-11,Gizmo,NO,310.25
2026-02-14,Gadget,YES,42.10
2026-03-01,Widget,NO,18.00
```

Then import it:

```sh
kalq import Sales.csv
kalq tables
kalq describe Sales
kalq head Sales -n 3
```

`kalq import` copies the file into `data/` and registers it as a table named after the file (`Sales`). Use `--name` to choose a different name, `--link` for a file kept inside the project, and `--format` if the extension is wrong. CSV, TSV, Parquet, JSON, NDJSON, XLSX and Arrow are supported, but HTTP and S3 imports can require an extra extension. We have not verified a successful remote import. [Database connections](database-connections.md) are unavailable in Kalq 0.1 and arrive in a later version.

Text dates such as `03/04/2026` are read day-first (3 April 2026), unless a column can only be month-first (it holds a value such as `04/13/2026`). ISO dates (`2026-04-03`) always work. Use `--date-order mdy` (or `dmy`, `ymd`, `auto`) to choose the order yourself. Kalq saves the choice with the table, and the import output lists each date column with the order it used.

## 4. Use a formula

```sh
kalq eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")'
# 262.59
```

Structured references (`Sales[Money Amount]`) name a column in a table. Text criteria such as `"YES"` are case-insensitive, as in Excel. More in [formulas](formulas.md).

Add a calculated column to every row:

```sh
kalq eval '=[@Money Amount]*2' --table Sales --save double_amount -n 3
kalq tables     # Sales__calc is now a view with the new column
```

## 5. Use SQL

```sh
kalq query 'SELECT Product, SUM("Money Amount") AS total FROM Sales GROUP BY Product ORDER BY total DESC'
kalq query 'SELECT * FROM Sales WHERE "Category 1" = '\''YES'\''' --out yes.csv
```

`--out` writes the full result to a file; the format comes from the extension (`.csv`, `.parquet`, `.json`, `.xlsx`, and so on).

## 6. Make a chart

```sh
kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum \
  --title "Sales by product" --save sales_by_product --out chart.html
```

Open `chart.html` in a browser. `--save` also stores the chart spec under `charts/`, so it can be used on a dashboard:

```sh
kalq dashboard --out dashboard.html
```

More in [charts](charts.md).

## 7. Bundle the project

```sh
kalq bundle --out sales.zip
kalq verify-bundle sales.zip
```

A bundle is a zip of the project data, formulas and saved charts rendered as HTML, with a checksummed manifest. `kalq verify-bundle` checks the checksums.

## 8. Open Studio

```sh
kalq-studio
```

Studio prints a private local address and tries to open it in your browser. Its six views are Table, Notebook, Chart builder, Dashboard, Clean and Model. See [Studio](studio.md).

## 9. Add machine-readable output or an agent

Every command accepts `--json`:

```sh
kalq --json eval '=SUMIFS(Sales[Money Amount], Sales[Category 1], "YES")'
```

To let an AI agent drive the project, see [MCP](mcp.md).

## Next steps

- [Formulas](formulas.md): functions, cross-file references, criteria and errors
- [Charts](charts.md): marks, encodings, animation and dashboards
- [Languages](languages.md): `kalq run` with Python and JavaScript
- [Plugins](plugins.md): sandboxed WASM functions
- [CLI reference](../reference/cli.md): commands and options
