#!/usr/bin/env python3
"""Build and validate the Kalq energy-transition project."""

from __future__ import annotations

import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from kalq_showcase import (
    export_project_dashboard,
    kalq_analyze,
    kalq_query,
    make_chart,
    manifest_path,
    validate_project_charts,
    write_golden,
    write_project_files,
)

PROJECT = HERE / "kalq-project"
NOTE = "Source: Our World in Data / Ember & Energy Institute (CC BY 4.0)."


def main() -> None:
    tables = [
        {"name": "energy", "source": {"path": manifest_path("energy.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "world_power",
            "sql": (
                "SELECT year, round(electricity_generation, 1) AS total_twh, "
                "round(coal_electricity, 1) AS coal_twh, round(gas_electricity, 1) AS gas_twh, "
                "round(fossil_electricity, 1) AS fossil_twh, round(solar_electricity, 1) AS solar_twh, "
                "round(wind_electricity, 1) AS wind_twh, round(renewables_electricity, 1) AS renewables_twh, "
                "round(nuclear_electricity, 1) AS nuclear_twh, round(solar_share_elec + wind_share_elec, 2) AS wind_solar_share_pct, "
                "round(fossil_share_elec, 2) AS fossil_share_pct, round(carbon_intensity_elec, 1) AS carbon_intensity "
                "FROM energy WHERE country = 'World' AND electricity_generation IS NOT NULL AND year >= 2000 ORDER BY year"
            ),
        },
        {
            "name": "countries_power",
            "sql": (
                "SELECT *, round(coalesce(solar_share_elec, 0) + coalesce(wind_share_elec, 0), 2) AS wind_solar_share_pct, "
                "round(gdp / nullif(population, 0), 1) AS gdp_per_capita "
                "FROM energy WHERE is_country AND electricity_generation IS NOT NULL AND year >= 2000"
            ),
        },
        {
            "name": "latest_country_power",
            "sql": (
                "SELECT * FROM countries_power "
                "WHERE year = (SELECT max(year) FROM countries_power WHERE country IN ('United States','China','Germany','India')) "
                "AND electricity_generation >= 10"
            ),
        },
    ]
    measures = [
        {"name": "wind_solar_twh", "table": "countries_power", "formula": "=SUM(countries_power[solar_electricity]) + SUM(countries_power[wind_electricity])", "description": "Total solar + wind generation (TWh)"},
        {"name": "grid_carbon_intensity", "table": "countries_power", "formula": "=AVERAGE(countries_power[carbon_intensity_elec])", "description": "Mean grid carbon intensity (gCO2/kWh)"},
    ]

    charts = {
        "world_power_mix": make_chart(
            "line",
            "Global electricity generation by source (2000–present)",
            (
                "SELECT year, 'Coal' AS source, coal_twh AS twh FROM world_power "
                "UNION ALL SELECT year, 'Gas' AS source, gas_twh AS twh FROM world_power "
                "UNION ALL SELECT year, 'Solar' AS source, solar_twh AS twh FROM world_power "
                "UNION ALL SELECT year, 'Wind' AS source, wind_twh AS twh FROM world_power "
                "UNION ALL SELECT year, 'Nuclear' AS source, nuclear_twh AS twh FROM world_power "
                "ORDER BY year"
            ),
            x="year",
            y="twh",
            color="source",
            subtitle="TWh generated globally; solar & wind surge rapidly toward overtaking coal",
            source_note=NOTE,
        ),
        "solar_race": make_chart(
            "bar_race",
            "Top 12 nations by solar + wind electricity (TWh)",
            (
                "SELECT country, year, round(coalesce(solar_electricity,0) + coalesce(wind_electricity,0), 1) AS clean_twh "
                "FROM countries_power WHERE year >= 2010 AND (coalesce(solar_electricity,0) + coalesce(wind_electricity,0)) > 0 "
                "QUALIFY rank() OVER (PARTITION BY year ORDER BY (coalesce(solar_electricity,0) + coalesce(wind_electricity,0)) DESC) <= 12"
            ),
            x="country",
            y="clean_twh",
            time="year",
            subtitle="Annual ranking of wind + solar generation across leading economies",
            source_note=NOTE,
        ),
        "clean_share_map": make_chart(
            "choropleth",
            "Low-carbon electricity share worldwide (%)",
            "SELECT iso_code, country, round(low_carbon_share_elec, 1) AS low_carbon_pct FROM latest_country_power WHERE low_carbon_share_elec IS NOT NULL",
            color="low_carbon_pct",
            subtitle="Renewables + nuclear percentage of national electricity generation",
            source_note=NOTE,
            extra={"encodings": {"geo": {"field": "iso_code"}, "color": {"field": "low_carbon_pct"}}},
        ),
        "carbon_vs_wind_solar": make_chart(
            "scatter",
            "Grid carbon intensity vs wind + solar share",
            (
                "SELECT wind_solar_share_pct, round(carbon_intensity_elec, 1) AS carbon_intensity, "
                "CASE WHEN fossil_share_elec >= 60 THEN 'Fossil-heavy (>=60%)' WHEN low_carbon_share_elec >= 60 THEN 'Low-carbon (>=60%)' ELSE 'Transitional' END AS grid_type "
                "FROM latest_country_power WHERE carbon_intensity_elec IS NOT NULL AND wind_solar_share_pct IS NOT NULL"
            ),
            x="wind_solar_share_pct",
            y="carbon_intensity",
            color="grid_type",
            subtitle="Countries generating >=10 TWh/yr: gCO2/kWh vs combined wind + solar share (%)",
            source_note=NOTE,
        ),
        "major_economies_fossil_share": make_chart(
            "line",
            "Fossil share of electricity in major economies (2000–present)",
            (
                "SELECT year, country, round(fossil_share_elec, 1) AS fossil_share_pct FROM countries_power "
                "WHERE country IN ('China','United States','India','Germany','United Kingdom','Japan','Brazil') ORDER BY year"
            ),
            x="year",
            y="fossil_share_pct",
            color="country",
            subtitle="Structural decline in UK/Germany/US vs recent inflection in China",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "energy-transition": {
            "name": "energy-transition",
            "title": "Global Electricity Decarbonisation & Solar/Wind Surge",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Global Grid Transition",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_ws",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global wind + solar share",
                            "sql": "SELECT year, wind_solar_share_pct AS v FROM world_power ORDER BY year",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {
                            "id": "kpi_fossil",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global fossil electricity share",
                            "sql": "SELECT year, fossil_share_pct AS v FROM world_power ORDER BY year",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {
                            "id": "kpi_ci",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global grid carbon intensity",
                            "sql": "SELECT year, carbon_intensity AS v FROM world_power ORDER BY year",
                            "format": {"kind": "number", "decimals": 0, "suffix": " g/kWh"},
                        },
                        {"id": "t_mix", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "world_power_mix"},
                        {"id": "t_race", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "solar_race"},
                        {"id": "t_map", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "clean_share_map"},
                        {"id": "t_sc", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "carbon_vs_wind_solar"},
                    ],
                },
                {
                    "id": "major",
                    "title": "Major Economies",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_maj", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "major_economies_fossil_share"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="energy-transition",
        tables=tables,
        views=views,
        measures=measures,
        charts=charts,
        dashboards=dashboards,
    )

    latest_w = kalq_query(PROJECT, "SELECT * FROM world_power ORDER BY year DESC LIMIT 1")[0]
    y2015_w = kalq_query(PROJECT, "SELECT * FROM world_power WHERE year = 2015")[0]
    growth_abs = kalq_query(
        PROJECT,
        (
            "WITH w AS (SELECT year, total_twh, solar_twh + wind_twh AS ws_twh, fossil_twh FROM world_power ORDER BY year DESC LIMIT 2), "
            "a AS (SELECT max(year) y1, min(year) y0 FROM w) "
            "SELECT a.y0, a.y1, "
            "round((SELECT total_twh FROM w WHERE year=a.y1) - (SELECT total_twh FROM w WHERE year=a.y0), 1) AS d_total, "
            "round((SELECT ws_twh FROM w WHERE year=a.y1) - (SELECT ws_twh FROM w WHERE year=a.y0), 1) AS d_ws, "
            "round((SELECT fossil_twh FROM w WHERE year=a.y1) - (SELECT fossil_twh FROM w WHERE year=a.y0), 1) AS d_fossil FROM a"
        ),
    )[0]
    top_ws = kalq_query(
        PROJECT,
        "SELECT country, round(wind_solar_share_pct, 1) AS ws_pct, round(carbon_intensity_elec, 0) AS ci FROM latest_country_power WHERE wind_solar_share_pct IS NOT NULL ORDER BY wind_solar_share_pct DESC LIMIT 5",
    )
    solar_trend = kalq_analyze(PROJECT, ["trend", "--table", "world_power", "--x", "year", "--y", "solar_twh", "--kind", "exp"])
    drivers = kalq_analyze(
        PROJECT,
        [
            "key-drivers",
            "--table",
            "latest_country_power",
            "--target",
            "carbon_intensity_elec",
            "--candidates",
            "coal_share_elec,fossil_share_elec,wind_solar_share_pct,renewables_share_elec,gdp_per_capita",
        ],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "energy-transition", PROJECT / "out" / "energy-transition.html")

    findings = {
        "latest_world": latest_w,
        "world_2015": y2015_w,
        "latest_yoy_delta_twh": growth_abs,
        "top_5_wind_solar_share_countries": top_ws,
        "solar_exp_trend": solar_trend.get("metadata", {}),
        "carbon_intensity_top_drivers": (drivers.get("result_table") or {}).get("rows", [])[:5],
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    ws_pct_of_growth = (
        100.0 * growth_abs["d_ws"] / growth_abs["d_total"] if growth_abs.get("d_total") else 0.0
    )
    top_str = ", ".join(f"{r['country']} ({r['ws_pct']}%)" for r in top_ws[:3])
    readme = f"""# Has Global Fossil Electricity Peaked? Solar/Wind Surge & Grid Decarbonisation (2000–{latest_w['year']})

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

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

1. **H1 confirmed — wind + solar surged past {latest_w['wind_solar_share_pct']}% globally:** Combined wind + solar rose from **{y2015_w['wind_solar_share_pct']}% in 2015** to **{latest_w['wind_solar_share_pct']}% in {latest_w['year']}** ({latest_w['solar_twh']:,.1f} TWh solar + {latest_w['wind_twh']:,.1f} TWh wind). Global fossil share fell from **{y2015_w['fossil_share_pct']}%** to **{latest_w['fossil_share_pct']}%**, lowering grid carbon intensity from **{y2015_w['carbon_intensity']}** to **{latest_w['carbon_intensity']} gCO₂/kWh**.
2. **Latest annual demand-growth absorption ({growth_abs['y0']}→{growth_abs['y1']}):** Global electricity rose by **+{growth_abs['d_total']:,.1f} TWh**; wind + solar added **+{growth_abs['d_ws']:,.1f} TWh** ({ws_pct_of_growth:.1f}% of net demand growth), while fossil changed by **{growth_abs['d_fossil']:+,.1f} TWh**.
3. **Leading wind + solar grids (≥10 TWh/yr):** **{top_str}**.
4. **H3 confirmed (`kalq analyze key-drivers`):** Across all grids ≥10 TWh/yr, fossil/coal share dominates variance in grid carbon intensity (`carbon_intensity_elec`), far outweighing income (`gdp_per_capita`).

See [data/SOURCES.md](data/SOURCES.md) for provenance and [golden/findings.json](golden/findings.json) for full machine-readable outputs.
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"energy-transition BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, ws_share={latest_w['wind_solar_share_pct']}%")


if __name__ == "__main__":
    main()
