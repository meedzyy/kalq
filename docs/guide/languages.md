# Languages and kernels

`kalq run` executes code in a language kernel with project tables loaded as inputs. Kernels are separate processes that exchange data with kalq as Arrow IPC, so a crash or hang in Python (or R, or Julia) does not take down the `kalq` process.

```sh
kalq kernels                 # which languages are available, and their versions
kalq run --lang python --input Sales "print(len(kalq.tables['Sales']))"
```

## Commands

```text
kalq run --lang <python|js|r|julia> [--input TABLE ...] [--save-output NAME] [--timeout SECONDS] [--file FILE | CODE]
```

| Option | Meaning |
|---|---|
| `--lang` | `python`, `js`, `r` or `julia`. |
| `CODE` or `--file FILE` | The code to run, inline or from a file. |
| `--input TABLE` | A project table to load. Repeatable. Use `file!Table` for a table in a file namespace. |
| `--save-output NAME` | Save the output tables you register with `kalq.output(...)` as Parquet under `data/` and register them as tables. |
| `--timeout SECONDS` | Kill the run after this many seconds. |
| `--json` | Machine-readable result. |

Each `kalq run` call starts a new interpreter, so variables do not carry over between CLI calls (a `counter` defined in one run was undefined in the next). A run killed by `--timeout` is restarted on the next run.

## Installing a kernel

`kalq kernels` shows the state of each language. In this release:

- **Python** needs Python 3 with `pyarrow` and `pandas`. kalq uses the interpreter in `KALQ_PYTHON`, otherwise a project `.venv`, otherwise `python3`. Without pyarrow, `kalq run` fails with `pyarrow is required for the kalq Python kernel; install it with: pip install pyarrow pandas`.
- **JavaScript** needs Node.js (`KALQ_NODE` overrides the path).
- **R** needs `Rscript` with the `arrow` and `jsonlite` packages (`KALQ_RSCRIPT`).
- **Julia** needs `julia` with the `Arrow` and `JSON3` packages (`KALQ_JULIA`).

Only Python and JavaScript were run end to end while writing this page. R and Julia are implemented but were not available to test.

## Python

Inputs appear as `kalq.tables["Name"]`, a pandas DataFrame. Calculated columns are included, so a table with saved formulas has those columns too.

Return values and tables:

- `kalq.result(value)` sets the value shown as the run's result. Without it, the value of the last expression is returned.
- `kalq.output("name", df)` registers a DataFrame as an output table. Add `--save-output name` to write it to `data/` as Parquet.

Worked examples, all run in testing:

```sh
kalq run --lang python --input Sales "print(kalq.tables['Sales'].shape)"
# (6, 5)

kalq run --lang python --input Sales "kalq.result({'total': float(kalq.tables['Sales']['Money Amount'].sum())})"
# {"total":665.84}

kalq run --lang python --input Sales --save-output big "df = kalq.tables['Sales']
out = df[df['Money Amount'] > 50]
kalq.output('big', out)
print(len(out))"
# 4
# saved output 'big' as table 'big'
```

After that last run, `big` is listed by `kalq tables` and can be queried, charted and used in formulas like any other table.

## JavaScript

Inputs appear as `kalq.tables.Name`, an array of row objects. Use `kalq.result(value)` for the result and `console.log` for output:

```sh
kalq run --lang js --input Sales "kalq.result(kalq.tables.Sales.length)"
# 6
```

## Limits and timeouts

```sh
kalq run --lang python --timeout 3 "import time; time.sleep(10)"
# error: kernel run timed out after 3s (kernel killed; it restarts on the next run)
```

Inputs are written out for the kernel to read, so loading a large table costs time even if the code only uses a few rows. Filter in SQL before `kalq run` when you can.

## Plugins and kernels

Kernels run code you write. Plugins run compiled WASM functions in a sandbox. See [plugins](plugins.md).
