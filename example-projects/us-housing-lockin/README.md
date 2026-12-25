# Mortgage rate lock-in and US home prices

How do inflation-adjusted home prices respond to rising mortgage rates?
Compare the national index with metro trends and examine housing starts,
sales and supply alongside changes in borrowing costs.

## Get the data

**Bring your own data.** Run `fetch.py` to download the inputs. It needs
internet access. Check each provider's terms before downloading, using
or redistributing data or results.

FRED at the Federal Reserve Bank of St. Louis distributes the S&P
CoreLogic Case-Shiller indices, Freddie Mac mortgage survey, US Census
Bureau housing series and Bureau of Labor Statistics consumer price index.
See [source notes](data/SOURCES.md) for details.

From the repository root, build Kalq with `cargo build` and use a Python
environment with `pandas` and `pyarrow`. Then run

```sh
python3 example-projects/us-housing-lockin/fetch.py
python3 example-projects/us-housing-lockin/build.py
target/debug/kalq-studio --project example-projects/us-housing-lockin/kalq-project
```

The download stays inside the Kalq project, in `kalq-project/data/raw/`. The build generates
local results in `golden/findings.json`. This exploratory analysis has
no bundled observations or saved results.
