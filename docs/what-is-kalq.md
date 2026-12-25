# What is Kalq?

Kalq is a free, open-source app for turning tables of data into answers, charts and reports. You can work in a browser on your computer or type commands that repeat the same steps next month.

## Six purchases, one question

Which product earned the most? In the included Sales example, each purchase is one row. A product can appear more than once. Add up the Amount column for each product and the picture becomes clear.

- Widget **120**
- Gadget **60**
- Gizmo **50**

Widget earned more than the other two combined. All six rows add up to **230**. Try filtering to the East region and the total becomes **140**. These are fictional sales, so you can explore without touching your own records.

## Who is it for?

**Spreadsheet users** can write familiar formulas over whole columns. When a new file arrives, there is no need to drag a formula down thousands of rows.

**Report builders** can use the same tables for several charts, inspect the calculations behind them and share a snapshot that opens in a browser.

**Analysts and developers** can keep project definitions beside their code, compare revisions and run the same instructions on another computer with the same data and software.

## From a folder to a report

1. **Project folder.** A small text file called `project.yaml` records the tables, formulas and other project settings. Keep the folder together when you move it.
2. **Data.** Import a CSV or Excel file as a table. Kalq normally copies the input. If you link a file, keep it inside the project folder.
3. **Calculations.** Use `=SUM(Sales[Amount])` to add the column. Use SQL, a language for asking questions of tables, to group purchases by product or match product names to categories. DuckDB runs the queries locally.
4. **Charts and dashboards.** Choose a bar chart to compare products. Save the chart settings and put several charts together on a dashboard. In Studio, a bar click can filter another chart. An exported HTML dashboard is a snapshot. The same click does not filter the other charts there.
5. **Bundle.** A ZIP can carry the project, data snapshots and rendered charts. Verify its checksums before passing it on. Check the contents for private or restricted data first.

## Why start with commands?

Kalq is CLI-first. The command-line interface lets you write down exactly what to run. From the extracted folder, this command answers the first question on macOS or Linux.

```sh
./kalq --project example-projects/sales query "SELECT Product, sum(Amount) AS Total FROM Sales GROUP BY Product ORDER BY Total DESC"
```

For a visual tour, run `./kalq-studio --project example-projects/sales` in the extracted folder. Studio tries to open your browser. If it stays closed, use the full address printed in the terminal and keep it private. Click Sales to inspect the rows, then select by_product under Saved charts. Keep the terminal open while you work.

## Automation and AI agents

Scripts can request structured results with `--json`. An optional program called `kalq-mcp` connects an AI assistant through the Model Context Protocol (MCP). An agent can ask for the table names and calculate a total using the same engine. No AI account is needed to use Kalq itself.

Start the agent connection with `--read-only`. Without that flag the server also offers actions such as importing files and running code. Your chosen assistant may send results to its provider. Use sample data until you understand what it shares.

## Is it ready for my work?

**Pre-alpha.** Commands, project files and results can change. Keep originals and check important totals independently. Kalq imports data from workbooks. It does not recreate macros, formatting or every Excel formula. There is no hosted reporting service, automatic refresh schedule or row-level access control.

To try it, open the README in the download. For a walkthrough, look for `docs/guide/how-to.md`. The Excel and Power BI guides in the same folder show how familiar tasks translate.
