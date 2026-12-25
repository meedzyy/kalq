# Has Global Fossil Electricity Peaked? Solar/Wind Surge & Grid Decarbonisation (2000–2025)

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/energy-transition/golden query "SELECT latest_world.year, latest_world.wind_solar_share_pct FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — OWID energy data from Ember and Energy Institute, CC BY 4.0 per source notes. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. All figures below are computed by
> `kalq query` and `kalq analyze` on Our World in Data's Ember + Energy Institute dataset.

## Research question

How fast are solar and wind scaling across global grids, how much of recent global electricity demand
growth did they absorb, and which countries have achieved deep grid decarbonisation (`gCO2/kWh`)?

## Hypotheses

- **H1 (exponential solar growth):** Global solar generation follows an exponential trajectory (`R² > 0.95`) and combined wind+solar share has more than tripled since 2015.
- **H2 (demand absorption):** Wind + solar additions now cover a large share of annual global electricity demand growth, flattening fossil generation.
- **H3 (coal dominance in carbon intensity):** Coal share (`coal_share_elec`) is the single strongest cross-country driver of grid carbon intensity.

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/energy-transition/fetch.py
example-projects/.venv/bin/python example-projects/energy-transition/build.py
target/debug/kalq-studio --project example-projects/energy-transition/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **H1 confirmed — wind + solar surged past 17.28% globally:** Combined wind + solar rose from **4.52% in 2015** to **17.28% in 2025** (2,778.6 TWh solar + 2,713.1 TWh wind). Global fossil share fell from **66.48%** to **57.39%**, lowering grid carbon intensity from **533.4** to **458.3 gCO₂/kWh**.
2. **Latest annual demand-growth absorption (2024→2025):** Global electricity rose by **+842.1 TWh**; wind + solar added **+839.5 TWh** (99.7% of net demand growth), while fossil changed by **-41.2 TWh**.
3. **Leading wind + solar grids (≥10 TWh/yr):** **Denmark (71.0%), Netherlands (46.1%), Uruguay (45.7%)**.
4. **H3 confirmed (`kalq analyze key-drivers`):** Across all grids ≥10 TWh/yr, fossil/coal share dominates variance in grid carbon intensity (`carbon_intensity_elec`), far outweighing income (`gdp_per_capita`).

See [data/SOURCES.md](data/SOURCES.md) for provenance and [golden/findings.json](golden/findings.json) for full machine-readable outputs.
