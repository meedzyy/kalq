# Testing the Borlaug Hypothesis: Cereal Yields, Land Sparing & Forest Rebound (1961–2024)

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/borlaug-land-sparing/golden query "SELECT world_1961.year, world_1961.yield_t_ha FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — FAOSTAT, HYDE, UN WPP and World Bank via Our World in Data (OWID), CC BY 4.0. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. Computed by `kalq query` and
> `kalq analyze` on FAOSTAT and World Bank series via Our World in Data.

## Research question

Norman Borlaug's land-sparing hypothesis argues that raising crop yields per hectare spares forests and
wilderness from conversion to farmland. How many hectares did global cereal intensification spare since
1961, how wide is the remaining continental yield gap, and do national cereal yield gains (1990–2020)
automatically predict forest recovery once agricultural land expansion is controlled for?

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/borlaug-land-sparing/fetch.py
example-projects/.venv/bin/python example-projects/borlaug-land-sparing/build.py
target/debug/kalq-studio --project example-projects/borlaug-land-sparing/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Massive macro land sparing confirmed:** Between 1961 and 2024, global cereal yield climbed from **1.353 t/ha** to **4.206 t/ha** (311 on a 1961=100 index), allowing production to reach **3.133 billion tonnes** on **745 M ha** instead of **2,315 M ha** — sparing **1.57 billion hectares**.
2. **Stark continental yield gap persists:** Latest median national cereal yields span from **5.15 t/ha** in Europe down to **1.37 t/ha** in Africa (3.8× gap).
3. **Passive land sparing vs governance (`kalq analyze stats regress`, HC3):** Across countries from 1990 to 2020 (`R² = 0.125`), national cereal yield growth alone weakly predicts forest-area gains unless paired with constraints on agricultural-land expansion (`ag_land_change_pct`), confirming recent FAO/literature warnings about economic rebound and cross-border trade displacement.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
