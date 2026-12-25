# Plugins

kalq plugins are WebAssembly modules that add numeric functions. They run inside a sandbox (wasmtime) with no network access and no ambient filesystem, and they work on whole batches of table columns rather than row by row. The binary interface is specified in [`crates/plugins/ABI.md`](../../crates/plugins/ABI.md); this page summarises it for plugin authors and users.

Status: the finance example includes a prebuilt `plugin.wasm`. Installing it and running `SELECT discount(100, 0.05, 3)` returns `86.3837598531476` (see [Installing](#installing)).

## Commands

```sh
kalq plugin new my_plugin              # scaffold a manifest, vectorised WAT function and README
kalq plugin list                       # installed plugins and their functions
```

- `kalq plugin install DIR` validates a plugin directory and copies it into the project's `plugins/` folder.

- `kalq plugin list` on a project with nothing installed prints `(no plugins - use kalq plugin install <dir>)`.
- `kalq plugin call PLUGIN FUNCTION --table TABLE --args COLUMNS` runs a function over table columns. Argument columns are given in the function's argument order, and the result goes to a new column named by `--out` (default: the function name). `-n` limits the rows printed. The full option list is in [the CLI reference](../reference/cli.md#kalq-plugin-call). The finance example is included in `crates/plugins/examples/finance-udf/`.

## Plugin directory

A plugin is a directory with two files:

```text
my-plugin/
  plugin.toml     manifest
  plugin.wasm     compiled module
```

### Manifest

Here is the manifest for the example finance plugin in `crates/plugins/examples/finance-udf/plugin.toml`:

```toml
name = "finance"
version = "0.1.0"
description = "Batch finance functions"
licence = "Apache-2.0"
api_version = 1
functions = [
  { name = "npv_rate", example = "SELECT npv_rate(0.05, 105)", args = ["f64", "f64"], returns = "f64", vectorised = true },
  { name = "discount", example = "SELECT discount(100, 0.05, 3)", args = ["f64", "f64", "i64"], returns = "f64", vectorised = true },
]

[permissions]
fs_read = []
fs_write = []
net = false
env = []
```

Function entries may also include optional `description` and `example` strings, displayed in the Studio function catalog.

Rules the loader enforces:

- `name` is an identifier (letters, digits and underscores). `version` and `licence` are required.
- `api_version` must be `1`.
- Every function name is an identifier, unique within the plugin, and must be `vectorised = true`. Row-at-a-time functions are rejected.
- Unknown keys are errors.
- `net = true` is rejected. Network access is not part of ABI v1.

Argument and return types in the manifest are `f64`, `i64`, `bool` and `str`, but ABI v1 only carries numeric columns. Use `f64` and `i64` for now.

## The ABI in brief

- **Batch calls.** kalq calls each function once per batch of rows, never once per row. Each input column is a contiguous array of little-endian `f64` or `i64` values. Direct batch calls reject nulls; SQL and formula calls propagate NULL inputs as NULL results.
- **Exports.** The module exports `memory`, `kalq_alloc(len) -> ptr`, `kalq_free(ptr, len)`, and one function per manifest entry named `fn_<name>(in_ptr, n_rows, n_args, out_ptr) -> status`. Status `0` is success.
- **Isolation.** Each batch runs in a fresh instance. A trap or non-zero status makes kalq discard the instance and return an error.
- **Limits.** Defaults are 1,000,000,000 fuel units, 256 MiB of linear memory, a 5-second epoch deadline, and a cap on table size. Calls on one registry are serialised.

Compile a Rust or C plugin to `wasm32` core-module WebAssembly that matches this ABI, or write WAT and compile it with `wat2wasm`, as the example does.

## Permissions

Permissions default to empty, which means no filesystem, no environment variables and no network.

| Field | Effect |
|---|---|
| `fs_read` | Directories (relative to the plugin, or absolute; exact paths, not globs) the module can read, mounted read-only. |
| `fs_write` | Directories the module can write. Each path must also be listed in `fs_read`; write-only requests fail when the function is called. |
| `env` | Environment variables to copy into the module. Nothing else is inherited. |
| `net` | Must be `false`. |

Standard WASI clock and random services remain available. There are no stdio, command-line arguments or sockets.

## Installing

`kalq plugin install` validates the manifest and accepts either `plugin.wasm` or `plugin.wat`. When only WAT is present, it compiles the module with the bundled WAT parser and writes `plugin.wasm` into the installed copy under the project's `plugins/` folder. The source directory is unchanged. The finance example includes both source and a prebuilt module.

## Security notes

- A plugin cannot reach the network, read files outside the directories it was granted, or see environment variables it was not granted.
- Plugins run inside the `kalq` process under wasmtime. The sandbox limits what a plugin can touch and how long it runs, but it is not a substitute for trust: install only plugins you trust, and review `plugin.toml` before installing.

## Studio

Open **Plugins** in the sidebar, select a folder containing `plugin.toml` and
`plugin.wasm` or `plugin.wat`, then choose **Review plugin folder**. Review the
manifest and every requested permission. All consent checkboxes start unchecked;
select each request and the trust acknowledgement, then press **Install**.
Reading directories has medium risk; writing directories and reading environment
variables have high risk because they can change data or expose secrets.

The panel lists installed versions, licences, signatures, descriptions, examples
and permissions. Enable and disable take effect on the running SQL engine and
formula catalog immediately. Uninstall asks for confirmation and lists saved
formulas/calculated columns and charts that mention the functions or derived
columns. Saved definitions remain available to restore after reinstalling.

Choose **Create a plugin** for the guide and ABI reference. `kalq plugin new NAME`
also works outside a project and never overwrites an existing folder. Its identity
example copies a whole numeric column per batch; production plugins should respect
the host memory/fuel limits and provide their own domain validation.
