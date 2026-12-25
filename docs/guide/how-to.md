# How to use Kalq

Build a shop report from two small CSV files. Along the way you will check a total, make a chart and give someone a report they can open without installing Kalq. Everything through the first dashboard works with the extracted files. Use a **copy** of any real data while Kalq is pre-alpha.

## 1. Get the programs

### From a release

Open [Releases](https://github.com/meedzyy/kalq/releases), expand **Assets** under the pre-release and choose the archive for your system. Macs use `apple-darwin.tar.gz` with `aarch64` for Apple chips or `x86_64` for Intel. Linux uses `unknown-linux-gnu.tar.gz` with `x86_64` for Intel/AMD or `aarch64` for ARM64.

Check the archive against the matching filename in **SHA256SUMS**. Use `shasum -a 256` on Mac, `sha256sum` on Linux or `Get-FileHash -Algorithm SHA256` in PowerShell on Windows, followed by the archive filename. If the digest differs, stop. Extract the entire folder. The [download walkthrough](../../README.md#download-and-try-it) explains unsigned app prompts.

Open a terminal **in the extracted folder**. On Mac, open Terminal, type `cd` and a space, drag the folder in and press Enter. On Windows, open the folder in File Explorer, click the address bar, type `powershell` and press Enter; the Windows commands in this guide have not been tried by hand.

Then paste this line, so you can type `kalq` from any folder. No message means it worked. Do this again each time you open a new terminal.

```sh
export PATH="$PWD:$PATH"
```

### From source instead

Use a checkout of the release tag, current stable Rust with Cargo and a native linker. The first build needs cached dependencies or network access, plus a C++ compiler for bundled DuckDB. From the repository root run the following in Bash or zsh.

```sh
cargo build --locked -p kalq-cli -p kalq-mcp -p kalq-server --features kalq-engine/bundled
export PATH="$PWD/target/debug:$PATH"
```

Building it yourself on Windows is untested. GitHub builds all three Windows programs and runs the command line and Studio offline in the separate Windows kit (`.github/workflows/windows.yml`), and that passes. The workflow for the release archives (`release.yml`) has not been run yet, and nobody has tried Kalq by hand on Windows.

### Check the installation

```sh
kalq --version
kalq --help
kalq --project example-projects/sales eval '=SUM(Sales[Amount])'
```

The first command prints `kalq 0.1.0-alpha.1` for this release. The last prints `230`. For a visual preview, run `kalq-studio --project example-projects/sales`, click **Sales** and **by_product**, then press Ctrl+C in the terminal before continuing.

### If you have the USB edition

Work in a local copy of Kalq-USB. From the folder for your computer, run the PATH command above, then run `cd ..` to return to Kalq-USB before using the sample commands. For Linux ARM64 start inside Linux/arm64 and go up two folders. You can also follow `START-HERE.html` on the drive to launch Studio without setting PATH.

## 2. Create your own project

Stay in the same terminal. Run each line once. Choose a fresh name if you already have a folder called shop.

```sh
kalq init shop
cd shop
kalq import ../example-projects/sales/data/Sales.csv
kalq import ../example-projects/sales/data/Products.csv
kalq tables
kalq describe Sales
kalq head Sales
```

This practice project sits inside the folder you downloaded. Make your real projects somewhere else, such as Documents, so replacing Kalq later can't delete them.

Kalq creates `project.yaml` and copies inputs into `data/`. The first file contains six transactions. The second maps three products to categories. The program looks for the project in your current folder and its parents. From elsewhere, pass `--project` followed by the path to the folder.

The header row supplies column names. Check the types in the import output. Kalq reads codes such as `00412` as text, so the leading zeroes stay. Dates such as `03/04/2026` are read day first, as 3 April. For month-first dates, add `--date-order mdy`. To import your own file, put its path in quotes if it contains spaces, such as `kalq import "Q1 Sales.csv"`. Use `--link` only for files you keep inside the project. For an existing outside link, run `kalq bundle --copy-outside --out project.zip` to copy the file into the project, update the link and write the ZIP.

## 3. Bring in a workbook

Try a round trip with the six sales. The second command also works with your own workbook if you replace the path and table name.

```sh
kalq export Sales --out Orders.xlsx
kalq import Orders.xlsx --name Orders
kalq describe Orders
```

Expect six rows. Check dates, identifiers and amounts after importing. Use a simple sheet with one header row. For a complicated workbook, save the required sheet as CSV first. Workbook macros, layouts and formulas do not become a Kalq application. The new Orders table duplicates the sample, so keep using Sales for the report.

## 4. Calculate a total and a price

```sh
kalq eval '=SUM(Sales[Amount])'
kalq eval '=[@Amount]/[@Units]' --table Sales --save Price
kalq query "SELECT Product, Price FROM Sales__calc ORDER BY Price, Product"
```

The first command prints **230**. `Sales[Amount]` means the entire column. The `@` in `[@Units]` selects units on the current row. Saving Price records the definition in the project. The calculated view is called `Sales__calc`. Widget sells for 20 per unit.

See [Formulas](formulas.md) for error values and [Excel recipes](kalq-vs-excel.md) for lookups and conditional sums.

## 5. Ask a question in SQL

Which region earned more? Group the rows before summing their amounts.

```sh
kalq query "SELECT Region, sum(Amount) AS Total FROM Sales GROUP BY Region ORDER BY Region"
```

```text
Region  Total
------  -----
East      140
West       90
(2 rows)
```

The two groups still add to 230. Save the result for a spreadsheet by adding `--out regional.csv` to that query. Use the [Power BI recipes](kalq-vs-power-bi.md) to combine the tables.

## 6. Make a chart and a dashboard

```sh
kalq chart Sales --mark bar --x Product --y Amount --agg sum --save products --out products.html
kalq chart Sales --mark bar --x Region --y Amount --agg sum --save regions --out regions.html
kalq dashboard --charts products,regions --title "Shop sales" --out dashboard.html
```

```text
wrote products.html (Bar, 3 data rows)
saved chart spec charts/products.yaml
wrote regions.html (Bar, 2 data rows)
saved chart spec charts/regions.yaml
wrote dashboard.html (2 charts)
```

Open `dashboard.html` in a browser. The first chart compares three products and the second compares two regions. `--save` keeps editable chart settings. `--out` writes a snapshot. Run the commands again to produce new HTML after changing inputs.

## 7. Work visually in Studio

```sh
kalq-studio
```

1. Keep the terminal open. If the browser does not open, paste the complete printed address into it. The address contains a private access token.
2. Select **Sales** in the sidebar. In **Table**, check the Amount column. Under **Saved charts**, select **products** to inspect the chart.
3. In **Chart builder**, choose Sales, a bar mark, Region on X and Amount on Y with Sum. Compare it with **regions**. Use **Dashboard** to arrange saved charts. A dashboard built in Studio and the HTML snapshot from step 6 are separate.
4. Explore **Clean** to inspect data quality and **Model** for relationships. Use **Notebook** to try a calculation alongside its output.
5. Press Ctrl+C in the terminal to stop Studio. Reopen it after external project edits.

## 8. Check the distribution

```sh
kalq analyze stats describe Sales Amount
```

```text
count: 6
kurtosis: -0.859171598
max: 60
mean: 38.333333333
median: 35
min: 20
q1: 30
q3: 47.5
skew: 0.41807152
std: 14.719601444
```

The typical purchase by median is 35. The largest is 60. Six fictional sales are enough to check arithmetic, too few for a useful forecast. See [Numerical analysis](analysis.md) for methods and assumptions.

## 9. Run code in a kernel (optional)

A kernel is a separate process that runs code in another language. Check for installed runtimes. With Node.js available, count the input rows in JavaScript.

```sh
kalq kernels
kalq run --lang js --input Sales "kalq.result(kalq.tables.Sales.length)"
```

The second command returns `6`. Only run code you trust. The download does not install Node, Python, R or Julia. Python table input requires pandas and pyarrow. See [Language kernels](languages.md) for setup and saving results.

## 10. Share a result

For someone who just needs to see the charts, share a reviewed copy of `dashboard.html`. For someone who needs the data too, create a bundle.

```sh
kalq bundle --out shop.zip
kalq verify-bundle shop.zip
```

A run with the three tables and two saved charts produced the following.

```text
wrote shop.zip (9 files, 2 charts)
OK: 9 files verified
```

The count can change if you add or remove tables or charts. Verification checks the manifest hashes. It cannot tell you whether a calculation is correct or whether data can be shared. Check the archive contents and source licences. Keep a separate backup of your original files.

## 11. Use structured results in a script

```sh
kalq --json query "SELECT sum(Amount) AS Total FROM Sales"
```

```json
{"data":{"columns":[{"name":"Total","type":"DECIMAL(38,0)"}],"exported":null,"row_count":1,"rows":[[230]],"truncated":false,"warnings":[]},"ok":true}
```

Check the exit status and `ok` before using `data.rows[0][0]`. On a command error inspect `error`. Read any `warnings`: they name calculated rows that failed and are missing from the total. Check `truncated` for large results and use file export when you need every row.

## 12. Connect an AI assistant (optional)

Choose an MCP client that supports local stdio servers. Configure it to start the downloaded `kalq-mcp`. For clients using this JSON format, replace both paths with absolute paths on your computer.

```json
{
  "mcpServers": {
    "kalq": {
      "command": "/path/to/kalq-mcp",
      "args": ["--project", "/path/to/shop", "--read-only"]
    }
  }
}
```

Restart the client and check its tool list for `kalq_tables` and `kalq_query`. Ask it to “List the tables, then total Amount by Region in Sales. Show the SQL.” Compare East 140 and West 90 to step 5. Keep `--read-only` explicit. The default also permits writes and kernel execution. Even read-only results may reach the assistant provider. Use only data you are prepared to disclose. See [MCP setup](mcp.md).

## Troubleshooting

| Symptom | What to do |
|---|---|
| Command not found | Return to the extracted folder and repeat the PATH step for this terminal. Confirm you downloaded the binary archive. |
| Permission denied on Mac or Linux | Copy the folder to a writable local disk. In that folder run `chmod +x kalq kalq-studio kalq-mcp` for trusted binaries. Check the chip type if the system reports a format error. |
| Project or table missing | Look for `project.yaml`, check the current folder and run `kalq tables`. For research examples, follow Try it or Get the data in the project README. Full dashboards depend on rebuilt inputs. |
| Workbook import fails | Check the workbook opens in Excel. Export one rectangular sheet to UTF-8 CSV and import that. |
| Browser asks for access | Use the complete fresh URL from the running terminal. A new session uses a new token. |
| Kernel missing | Install the language and packages described in the language guide, then restart the terminal. |
| Bundle verification fails | Keep the original project, create a new ZIP, transfer it again and recheck. |

The build targets are Ubuntu 22.04 (glibc 2.35) and macOS 12 or later. We tried Chrome on a Mac with an Apple chip. We have not tried macOS 12, Intel Mac, either Linux archive or Safari. The Windows archive is new: nobody has tried it on a Windows computer.

If a saved formula fails on some rows, those rows are left out of totals and Kalq says so beside the result. See [Formulas](formulas.md) for how to find them.
