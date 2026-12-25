# Economic analysis of the world

How concentrated is world output? Explore how growth, inflation, income,
labour participation and energy access differ across economies. Use the
dashboard to compare countries or inspect a single economy in depth.

## Get the data

**Bring your own data.** Run `fetch.py` to download the inputs. It needs
internet access. Check each provider's terms before downloading, using
or redistributing data or results.

The World Bank publishes World Development Indicators under CC BY.
The IMF World Economic Outlook and series distributed by FRED at the
Federal Reserve Bank of St. Louis have separate terms. FRED providers
include the Federal Reserve Board, BLS, EIA, OECD and ECB.
See [source notes](data/SOURCES.md) for details.

From the repository root, build Kalq with `cargo build` and use a Python
environment with `pyarrow` and the `curl` command available. Then run

```sh
python3 example-projects/world-economy/fetch.py
python3 example-projects/world-economy/build.py --validate
target/debug/kalq-studio --project example-projects/world-economy/kalq-project
```

The download stays inside the Kalq project, in `kalq-project/data/raw/`. The build generates
local results in `golden/findings.json`. This exploratory analysis has
no bundled observations or saved results.

## Explore the dashboard

The country selector defaults to the largest economies by nominal GDP
after the build. The ranking uses a common year with broad coverage to
avoid comparing reports from different years. Country Deep Dive has its
own selector. World totals use the World Bank’s WLD aggregate. Regional
aggregates are excluded from country sums to prevent double counting.

Browse the [indicator dictionary](indicators.json), [SQL views](kalq-project/project.yaml)
and [queries](queries/). For example, run the [world GDP query](queries/world_gdp.sql)
on your own download. Missing values remain null. Exchange rate quotation
directions vary by series. The IMF forecast flag uses a calendar cutoff,
and earlier estimates may still be provisional.

## Check the build

The validation step runs the SQL checks, renders charts and checks dashboard
pages. See [replay instructions](REPLAY.md) to repeat the checks and verify
a chart bundle. To test the chart definitions and decoder without a download, run

```sh
python3 -m unittest discover -s example-projects/world-economy -p 'test_*.py' -v
```
