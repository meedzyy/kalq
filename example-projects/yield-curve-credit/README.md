# Yield curve inversions, credit spreads and recession signals

How often does a recession follow a Treasury yield curve inversion?
Compare inversion duration with corporate credit spreads and implied
volatility, then examine the joint signal in a regression.

## Get the data

**Bring your own data.** Run `fetch.py` to download the inputs. It needs
internet access. Check each provider's terms before downloading, using
or redistributing data or results.

FRED at the Federal Reserve Bank of St. Louis distributes Treasury spreads,
Moody’s corporate bond series, Cboe volatility, federal funds rates, Bureau
of Labor Statistics unemployment data and NBER recession indicators.
See [source notes](data/SOURCES.md) for details.

From the repository root, build Kalq with `cargo build` and use a Python
environment with `pandas` and `pyarrow`. Then run

```sh
python3 example-projects/yield-curve-credit/fetch.py
python3 example-projects/yield-curve-credit/build.py
target/debug/kalq-studio --project example-projects/yield-curve-credit/kalq-project
```

The download stays inside the Kalq project, in `kalq-project/data/raw/`. The build generates
local results in `golden/findings.json`. This exploratory analysis has
no bundled observations or saved results.
