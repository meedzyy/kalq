# Has Global Surface Warming Accelerated Since 2015?

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/climate-warming/golden query "SELECT unnest(top_3_warmest_years, recursive := true) FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — NASA GISS and NOAA GML, public domain. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. All findings below were computed directly
> by `kalq query` and `kalq analyze` on NASA GISTEMP v4 and NOAA Mauna Loa CO₂ data.

## Research question

Between 1970 and 2014, global land–ocean surface temperature rose at a remarkably steady linear pace
of roughly 0.17–0.18 °C/decade. Following Hansen et al. (2023) and Foster & Rahmstorf (2025/2026), has
global warming statistically **accelerated since 2015**, how intense is **Arctic polar amplification**
(64°N–90°N vs Global), and how tightly does annual surface temperature track radiative CO₂ forcing?

## Hypotheses

- **H1 (acceleration):** The post-2015 warming slope exceeds the 1970–2014 linear trend (positive piecewise hinge term).
- **H2 (polar amplification):** Since 1979 (satellite era), Arctic warming (64°N–90°N) exceeds 3× the global mean rate.
- **H3 (CO₂ coupling):** Logarithmic CO₂ forcing (`log2(CO2 / 280)`) explains >85% of post-1970 annual global temperature variance.

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/climate-warming/fetch.py
example-projects/.venv/bin/python example-projects/climate-warming/build.py
target/debug/kalq-studio --project example-projects/climate-warming/kalq-project
```

Standalone offline dashboard HTML:
```sh
target/debug/kalq --project example-projects/climate-warming/kalq-project dashboard export climate-warming --out example-projects/climate-warming/kalq-project/out/climate-warming.html
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Warmest years on record:** Top 3 full years in NASA GISTEMP v4 are **2024 (+1.28 °C)**, **2026 (+1.27 °C)**, and **2025 (+1.19 °C)** relative to the 1951–1980 baseline (latest full year 2026: **+1.27 °C**).
2. **H1 confirmed — sharp post-2015 acceleration:** The OLS warming rate climbed from **0.173 °C/decade (1970–2014)** to **0.331 °C/decade (2015–present)**. In a continuous HC3-robust piecewise hinge regression (`kalq analyze stats regress`), the baseline slope is **0.177 °C/decade** (`p = 7.79e-75`) and the post-2015 hinge adds **+0.227 °C/decade** (`p = 0.0000`).
3. **H2 confirmed — Arctic amplification:** Over 1979–present, 64°N–90°N warmed at **0.671 °C/decade** vs **0.206 °C/decade** globally — an amplification ratio of **3.26×**.
4. **H3 confirmed — tight CO₂ forcing coupling:** Annual Mauna Loa CO₂ reached **429.25 ppm** in 2026. Regressing GISTEMP anomaly on CO₂ doublings (`log2(CO2/280)`) yields a transient empirical slope of **2.91 °C per CO₂ doubling** (`R² = 0.927`, `p = 2.14e-116`).
5. **Anomaly detection & forecast:** `kalq analyze anomalies` (`robust_z`) flags **0** anomalous years across 1880–present, and `kalq analyze forecast` (AutoETS) produces a 5-year horizon projection with 80%/95% intervals.

## Limitations

GISTEMP anomalies include unadjusted ENSO (El Niño/La Niña), volcanic, and solar variability; Foster & Rahmstorf-style exogenous adjustment would refine the short-window 2015–present hinge estimate further. Raw provenance is recorded in [data/SOURCES.md](data/SOURCES.md) and machine-readable outputs in [golden/findings.json](golden/findings.json).
