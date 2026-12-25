# Charts

`kalq chart` builds a chart from a table or SQL query and writes a standalone HTML file that opens in any browser. `kalq dashboard` puts saved charts on one page. Charts are rendered with ECharts.

All examples below were run against a `Sales` table with `Product`, `Category 1`, `Date` and `Money Amount` columns.

## Basic usage

```sh
kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum \
  --title "Sales by product" --out chart.html
```

- The source is a table name (`Sales`) or a query: `kalq chart --sql 'SELECT ...' --mark ...`.
- `--mark` is required unless you pass `--spec`.
- Without `--out`, the file goes into the project's `.cache/charts/` folder, never the current folder, and is named after the chart: with `--save NAME` it becomes `NAME.html`, otherwise `chart.html`. The command prints the path.
- `--json` returns `{"ok": true, "data": {"mark", "out", "rows", "saved", "spec_path"}}`.

## Marks

`--mark` accepts these names (underscores and hyphens are both fine, so `bar-race` and `bar_race` work):

`bar`, `line`, `area`, `scatter`, `bubble`, `pie`, `donut`, `heatmap`, `histogram`, `boxplot`, `treemap`, `sankey`, `radar`, `funnel`, `gauge`, `candlestick`, `scatter3d`, `bar_race`.

All 18 marks were generated successfully from the test table. `histogram` takes a numeric `--x` and no `--y`:

```sh
kalq chart Sales --mark histogram --x "Money Amount" --out histogram.html
```

Unknown names fail with `error: unknown mark 'bogus'`.

## Encodings

Command-line flags map onto the spec's encodings:

| Flag | Encoding | Notes |
|---|---|---|
| `--x FIELD` | x axis | Category or numeric field. |
| `--y FIELD` | y axis | Usually paired with `--agg`. |
| `--agg AGG` | aggregate on y | `none`, `sum`, `mean` (also `avg` or `average`), `count`, `min`, `max`, `median`. |
| `--color FIELD` | colour | Splits series. |
| `--size FIELD` | size | Bubble and scatter size. |
| `--time FIELD` | time | Adds an animation timeline (see below). |
| `--title TEXT` | title | |

Some encodings are only reachable through a spec file, not flags: `z`, `shape`, `opacity`, `facet_row`, `facet_col`, `tooltip`, `sort` and `bin`. Plus the spec-only options `subtitle`, `theme` (`light`, `dark` or `auto`) and `palette`.

```sh
kalq chart Sales --mark bubble --x "Money Amount" --y Units \
  --size "Money Amount" --color Product --out bubble.html
```

### Spec files

`--spec FILE` reads a YAML or JSON spec. Flags override values in the file. Saved charts are stored as specs under `charts/`. For example, `kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum --save by_product` writes:

```yaml
mark: bar
encodings:
  x:
    field: Product
    aggregate: none
  y:
    field: Money Amount
    aggregate: sum
theme: auto
source:
  table: Sales
```

A spec can carry its own `source` (a table or `sql`). A saved chart can therefore be re-rendered without naming a table:

```sh
kalq chart --spec charts/by_product.yaml --out from_spec.html
```

A spec with no `source` needs the table on the command line (`kalq chart Sales --spec ...`), otherwise the command fails with `a table name or --sql is required`.

A spec with `color` and `facet_col` set was accepted and rendered in testing:

```yaml
mark: bar
title: Sales by product
encodings:
  x:
    field: Product
  y:
    field: Money Amount
    aggregate: sum
  color:
    field: Category 1
  facet_col:
    field: Category 1
```

```sh
kalq chart Sales --spec spec.yaml --out faceted.html
```

## Time animation

`--time FIELD` adds a timeline control to the HTML, so you can step through or play the values of that field:

```sh
kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum \
  --time Date --color "Category 1" --out animated.html
```

The timeline steps through the values of the `--time` field. A `Date` column was tested with both `--mark bar` and `--mark line`.

## Saving charts and dashboards

Save a chart spec with `--save NAME`. It is written to `charts/NAME.yaml` in the project and appears in Studio's *Saved charts* list.

```sh
kalq chart Sales --mark bar --x Product --y "Money Amount" --agg sum \
  --save by_product --out by_product.html
```

`kalq dashboard` renders saved charts onto one page. Without `--charts` it includes every saved chart; `--charts a,b` selects some:

```sh
kalq dashboard --charts by_product --title "Sales" --out dashboard.html
```

`--out` is required for `kalq dashboard`.

## Aggregation

When a chart has an aggregate (`--agg`), the engine (DuckDB) does the aggregation before the chart is built, so the HTML holds the summarised rows rather than the full table.

## Known limits

- Spec-only fields are accepted by the spec loader, but this guide has only checked that `facet_col` is accepted, not how every field renders. Check the output of the chart you need.
- There is no PNG, SVG, PDF, MP4 or GIF export yet. Charts are HTML only.
