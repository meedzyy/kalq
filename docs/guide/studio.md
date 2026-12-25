# Kalq Studio

Kalq Studio is the graphical front end. `kalq-studio` starts a local web server on your machine and tries to open the app in your browser. It reads and writes the same project folder as the `kalq` CLI, so anything you do in Studio is visible to `kalq`, and the other way round.

```sh
cd sales-demo
kalq-studio
```

Studio prints a local address of the form `http://127.0.0.1:<port>/?token=...` and tries to open it. Keep the address private. The token is required. The server listens only on `127.0.0.1`.

## Options

| Option | Meaning |
|---|---|
| `--project DIR` | Project to open. Defaults to the current directory, searching parent folders for `project.yaml`. |
| `--port N` | Port on `127.0.0.1`. The default `0` picks a free port. |
| `--no-open` | Print the address without opening a browser. |
| `--read-only` | Open the project without allowing changes. |

Full list: [CLI reference](../reference/cli.md#kalq-studio).

## Workspace views

Studio has six tabs. Use **Table**, **Notebook**, **Chart builder** and **Dashboard** for analysis and presentation. **Clean** profiles and transforms columns. **Model** manages relationships. The left sidebar lists tables, saved charts and dashboards, and has a drop zone for importing CSV, Parquet or XLSX files.

### Table

An Excel-like grid over a table, with a formula bar at the top.

![Table view with a calculated column, row preview and the formula bar](../../crates/server/tests/e2e/screenshots/01-table-sheet.png)

- Type a formula in the formula bar (`=[@Money Amount]*2`), name the column and press **Run** to preview the values. A row preview shows the first few results before anything is saved.
- **Save column** stores the formula as a calculated column (the same thing `kalq eval --save` does).
- Click a cell to see its value in the formula bar.
- The **Export** menu (top right) saves the current table as CSV, Parquet, Excel or JSON, and offers the dashboard HTML and the checksummed bundle.

The formulas themselves are described in [formulas](formulas.md).

### Notebook

A list of cells that run in order, with **Run All** at the top. The screenshot shows SQL and formula cells; you can add SQL, Formula, Python and JavaScript cells from the toolbar. Cmd/Ctrl+Enter runs the focused cell.

![Notebook view with a SQL cell, a formula cell and a Python cell](../../crates/server/tests/e2e/screenshots/02b-notebook-python.png)

Each cell shows its result below it: a table, a scalar value, or a **Quick Chart**. Python cells need the same Python setup as `kalq run --lang python`; see [languages](languages.md).

The notebook view with SQL and formula cells is shown here:

![Notebook view with SQL and formula cells](../../crates/server/tests/e2e/screenshots/02-notebook.png)

### Chart builder

Build a chart by dragging fields onto shelves, or by picking them from the dropdowns. Choose the table and mark on the left; the shelves are X, Y, Color, Size, Time and Facet on the right. Name it and select **Save Chart** to store it, so it appears in *Saved charts* and can be used on a dashboard.

![Chart builder with a bar chart of Money Amount by Region](../../crates/server/tests/e2e/screenshots/03-chart-builder.png)

The same charts can be made from the command line with `kalq chart`; see [charts](charts.md).

### Dashboard

Saved charts arranged on one page. Each card has an **Edit** link that opens the chart in the builder. The top bar has **Refresh**, **Export HTML** (a standalone page) and **Export Bundle (.zip)** (a checksummed bundle, the same as `kalq bundle`).

![Dashboard with one saved chart and Export buttons](../../crates/server/tests/e2e/screenshots/04-dashboard.png)

## Read-only mode

`kalq-studio --read-only` refuses writes (the server answers them with an error), so the project can be browsed and charted but not changed. Use it when someone should only look.

## Limits

- Studio is local-only. It is not a hosted service, and there are no accounts or multi-user editing.
- The portable archives run Studio in a browser. The separate Tauri desktop shell has its own build.
- The screenshots come from the `DemoSales` project used by the end-to-end tests, not from real data.
