# MCP server

`kalq-mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server that speaks JSON-RPC over stdio. It lets an AI agent (Claude Code or another client that supports local stdio servers) inspect a kalq project, evaluate formulas, run SQL, build charts and analyses, and, unless you ask it not to, import data, export data, run kernel code and write bundles.

The MCP server runs the same engine as the `kalq` CLI, so results match what you would get from the command line.

## Connecting an agent

Extract the release or build the workspace first (`cargo build`). Then add `kalq-mcp` to your client. For Claude Code, put this in `.mcp.json` at the root of the repository you work in, using absolute paths:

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

Most MCP clients accept the same `mcpServers` shape; check your client's documentation for where that file lives.

### Options

```text
kalq-mcp [--project DIR] [--read-only] [--threads N] [--memory-limit SIZE]
```

- `--project DIR` is the project to serve. If omitted, kalq-mcp uses the `KALQ_PROJECT` environment variable, then the current directory.
- `--read-only` removes the tools that write to the project or run arbitrary code (see below).
- `--threads` and `--memory-limit` set the engine's resources, as for the CLI.

`kalq mcp` runs the same server through the `kalq` binary, passing its arguments on to `kalq-mcp`:

```sh
kalq mcp --project /absolute/path/to/your/project --read-only
```

### Trying it by hand

You can drive the server from a shell to check it. Each line is one JSON-RPC message:

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"check","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  | kalq-mcp --project /absolute/path/to/your/project --read-only
```

## Tools

The default is read-write. Pass `--read-only` explicitly to remove `kalq_create_table`, `kalq_import`, `kalq_export`, `kalq_run` and `kalq_bundle` and restrict editing in other tools. The table below covers common tools. Use `tools/list` for the complete list, including measures, relationships, cleansing and forecasting.

| Tool | Read-only | What it does | Main arguments |
|---|---|---|---|
| `kalq_tables` | yes | Lists the tables in the project. | none |
| `kalq_describe` | yes | Column names, types and row count. | `table` |
| `kalq_head` | yes | First rows of a table. | `table`, `n` (default 20) |
| `kalq_query` | yes | One read-only SQL statement (DuckDB dialect). | `sql`, `limit` (default 1000) |
| `kalq_eval` | yes | Evaluates a formula. Scalar formulas return a value; row formulas need `table`. | `formula`, `table`, `syntax` (`excel` or `sql`), `show_sql`, `save`, `limit` |
| `kalq_chart` | yes | Returns standalone HTML inline in read-only mode. With write access it saves the HTML inside the project and returns its path. | `table` or `sql`, `mark`, `x`, `y`, `agg`, `color`, `size`, `time`, `title`, `out`, `save`, or a full `spec` object |
| `kalq_analyze` | yes | Runs an analysis. | `spec` with `kind` set to `describe`, `corr`, `regress`, `ttest`, `anova`, `montecarlo`, `lifetable`, `chainladder`, `mack`, `bf`, `capecod` or `fit`, plus the fields for that kind |
| `kalq_import` | no | Registers a file or URL as a table. Copies into `data/` unless `link` is true. | `path`, `name`, `format`, `namespace`, `link` |
| `kalq_export` | no | Exports a table or SQL result (format from the extension). | `out`, and `table` or `sql` |
| `kalq_run` | no | Runs code in a language kernel. Executes arbitrary code. | `lang` (`python`, `js`, `r`, `julia`), `code`, `inputs`, `save_output`, `timeout_secs` (default 120) |
| `kalq_bundle` | no | Writes a checksummed ZIP with saved charts rendered. The path must be inside the project. | `out`, `overwrite` |

`kalq_eval` with `save` persists a calculated column. Read-only mode disables `save` and ignores `out` for charts. With write access, `kalq_bundle` requires `overwrite: true` to replace an existing bundle.

### Examples of tool arguments

These calls were made against a `Sales` table from the [getting started](getting-started.md) guide. The results are trimmed.

```json
{"name": "kalq_eval", "arguments": {"formula": "=SUMIFS(Sales[Money Amount], Sales[Category 1], \"YES\")"}}
```
Returns a scalar of `262.59`.

```json
{"name": "kalq_query", "arguments": {"sql": "SELECT Product, SUM(\"Money Amount\") AS total FROM Sales GROUP BY Product ORDER BY total DESC", "limit": 10}}
```
Returns three rows: Gizmo 310.25, Widget 238.49, Gadget 117.1.

```json
{"name": "kalq_analyze", "arguments": {"spec": {"kind": "describe", "table": "Sales", "column": "Money Amount"}}}
```
Returns count, mean, median, quartiles and the other descriptive statistics.

```json
{"name": "kalq_run", "arguments": {"lang": "python", "code": "kalq.result(len(kalq.tables['Sales']))", "inputs": ["Sales"]}}
```
Returns `6`. This needs a Python kernel with pyarrow and pandas; see [languages](languages.md).

Tool results use the same JSON shape as the CLI's `--json` output (`{"ok": true, "data": ...}`), sent as text content.

During initialization, send `protocolVersion` as a string. The server supports
`2025-06-18` and `2025-03-26` and returns `2025-06-18` for any other version.
Invalid request envelopes receive JSON-RPC error `-32600`. Malformed tool
arguments receive `-32602`, while failures during tool execution appear in a
tool result with `isError: true`.

## Guidance for agents

- Start with `kalq_tables` and `kalq_describe` so you use real column names. Names with spaces go in brackets in formulas: `Sales[Money Amount]`.
- Prefer `kalq_eval` and `kalq_query` for answers, and `kalq_chart` for visuals.
- Use `--read-only` unless the task needs imports, exports, kernel code or bundles.
- Formula syntax and error codes are in [formulas](formulas.md).

## Limits

- The server speaks stdio only. There is no network transport.
- The tool list and argument names are pre-alpha and may change.
- `kalq_run` executes code with the permissions of the user running the server. Don't run an untrusted agent in write mode against a project you care about.
