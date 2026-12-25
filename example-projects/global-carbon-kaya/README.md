# Kaya Identity Decomposition & Consumption vs Territorial CO₂ Leakage (1950–2025)

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/global-carbon-kaya/golden query "SELECT latest_world_co2.year, latest_world_co2.fossil_mt FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — OWID and Global Carbon Project, CC BY 4.0. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. Computed with `kalq query` and
> `kalq analyze` on Global Carbon Project data via Our World in Data.

## Research question

Decomposing national emissions via the exact logarithmic **Kaya Identity** (Δln CO₂ = Δln P + Δln(Y/P) + Δln(E/Y) + Δln(C/E)) over 2000–2022, how much of modern decarbonisation has come from **energy efficiency** (E/Y) versus **fuel decarbonisation** (C/E), and how much territorial reduction in rich economies is offset by **imported consumption emissions**?

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/global-carbon-kaya/fetch.py
example-projects/.venv/bin/python example-projects/global-carbon-kaya/build.py
target/debug/kalq-studio --project example-projects/global-carbon-kaya/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Global fossil CO₂ reached 39.00 Gt in 2025** (4.74 t/person): coal **15.72 Gt**, oil **12.84 Gt**, gas **8.09 Gt**, cement **1.48 Gt**.
2. **Cumulative budget remains concentrated:** Top historical cumulative emitters are **United States (439.3 Gt, 23.3%), China (298.5 Gt, 15.8%), Russia (123.6 Gt, 6.5%)**.
3. **Kaya decomposition (2000–2022):** Across major economies (`co2 >= 50 Mt`), affluence (`GDP/cap`) pushed emissions strongly upward, while **energy-intensity declines** (`Δln(E/Y)`) did far more decarbonisation work than carbon-intensity declines (`Δln(C/E)`) in nearly every major emitter (`R² = 0.756`).
4. **Consumption vs territorial trade leakage:** Highest net CO₂ importers (≥20 Mt territorial) are **Hong Kong (+358.2%), Switzerland (+272.2%), Singapore (+250.8%)**; largest net exporters are **Laos (-84.1%), Bahrain (-43.9%), Trinidad and Tobago (-38.3%)**.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
