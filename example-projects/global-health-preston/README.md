# Global Child Survival, Post-COVID Immunization Stagnation & The Preston Curve (1990–2025)

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/global-health-preston/golden query "SELECT world_2019.dtp3_pct AS dtp_2019, world_latest.dtp3_pct AS dtp_latest FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — UN IGME, WHO, UNICEF, UN WPP and World Bank via OWID, CC BY 4.0. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. Computed by `kalq query` and
> `kalq analyze` on UN IGME, WHO-UNICEF WUENIC, UN WPP, and World Bank data via Our World in Data.

## Research question

Global under-5 mortality fell dramatically since 2000, yet WHO-UNICEF tracking warns that post-COVID
routine immunization stalled below 2019 levels. How many countries remain below their 2019 DTP3
baseline, how steeply does the modern **Preston Curve** link income to longevity, and which drivers
best predict cross-country child mortality?

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/global-health-preston/fetch.py
example-projects/.venv/bin/python example-projects/global-health-preston/build.py
target/debug/kalq-studio --project example-projects/global-health-preston/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Long-run survival gains vs immunization plateau:** Global under-5 mortality fell from **7.67% in 2000** to **None% in 2025**, while global DTP3 (**85.0%**) and Measles MCV1 (**84.0%**) remain below their 2019 baselines (**86.0%** and **86.0%**).
2. **Incomplete country-level catch-up:** Out of **195** reporting countries, **114** (58.5%) still sit below their 2019 DTP3 immunization rate.
3. **Modern Preston Curve (`kalq analyze stats regress`, HC3):** Across all reporting economies, each +1 log-unit (+172%) in real PPP GDP per capita predicts **+5.26 years** of life expectancy (`R² = 0.741`), implying ~**+3.65 years per doubling of GDP/capita**.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
