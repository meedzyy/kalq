# NASA Exoplanet Demographics: The Fulton Radius Valley & Mass–Radius Scaling

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/exoplanet-demographics/golden query "SELECT total_confirmed_exoplanets FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — NASA Exoplanet Archive (Caltech/IPAC), public domain per fetch.py. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. All results computed by `kalq query`
> and `kalq analyze` over all **6,473** confirmed worlds in the NASA Exoplanet Archive (`pscomppars`).

## Research question

Does the **Fulton Radius Valley** (scarcity of close-in planets between ~1.55 and 1.95 R⊕ separating
rocky super-Earths from volatile-rich sub-Neptunes) persist across the full multi-mission Kepler + K2 + TESS
composite archive, what empirical mass–radius power law emerges, and how strongly does host-star
metallicity (`[Fe/H]`) predict gas-giant occurrence (the Fischer–Valenti effect)?

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/exoplanet-demographics/fetch.py
example-projects/.venv/bin/python example-projects/exoplanet-demographics/build.py
target/debug/kalq-studio --project example-projects/exoplanet-demographics/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **The Fulton Radius Valley is sharply visible across 3,718 close-in small worlds (`P < 100 d`, `R < 4 R⊕`):**
  - **Super-Earth (<1.55 Re)**: 1,082 worlds (median radius 1.23 R⊕, median period 4.8 d)
  - **Radius Valley (1.55–1.95 Re)**: 598 worlds (median radius 1.73 R⊕, median period 7.79 d)
  - **Sub-Neptune (1.95–4.0 Re)**: 2,038 worlds (median radius 2.59 R⊕, median period 13.03 d)
2. **Empirical mass–radius scaling (`kalq analyze stats regress`, HC3):** Across all planets with both mass and radius estimates, `log10(M/M⊕)` scales with `log10(R/R⊕)` with overall power-law exponent **2.30** (`R² = 0.855`), while one-way ANOVA confirms extreme separation across Rocky, Volatile, and Gas Giant regimes (`F = 0.0`).
3. **Host-star metallicity correlation:** Mean host `[Fe/H]` by planet class: Gas Giant (>=4 Re): **+0.075 dex** (n=1,994), Volatile (1.6–4 Re): **-0.006 dex** (n=2,497), Rocky (<1.6 Re): **-0.032 dex** (n=1,129).

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
