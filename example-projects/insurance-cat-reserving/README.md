# US catastrophe risk and Schedule P loss reserving

How do disaster frequency and severity vary by peril? Compare the reserve
estimates from Chain Ladder, Mack, Bornhuetter–Ferguson and Cape Cod with
held-out payments for private passenger auto, workers’ compensation and
commercial auto insurance.

## Get the data

**Bring your own data.** Run `fetch.py` to download the inputs. It needs
internet access. Check each provider's terms before downloading, using
or redistributing data or results.

NOAA’s National Centers for Environmental Information provide the US
Billion-Dollar Weather and Climate Disasters series. The Schedule P loss
triangles come from the Casualty Actuarial Society Loss Reserve Database
compiled by Meyers and Shi.
See [source notes](data/SOURCES.md) for details.

From the repository root, build Kalq with `cargo build` and use a Python
environment with `pandas` and `pyarrow`. Then run

```sh
python3 example-projects/insurance-cat-reserving/fetch.py
python3 example-projects/insurance-cat-reserving/build.py
target/debug/kalq-studio --project example-projects/insurance-cat-reserving/kalq-project
```

The download stays inside the Kalq project, in `kalq-project/data/raw/`. The build generates
local results in `golden/findings.json`. This exploratory analysis has
no bundled observations or saved results.
