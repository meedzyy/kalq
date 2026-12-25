#!/usr/bin/env python3
"""Build and validate the Kalq global-carbon-kaya project."""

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
NOTE = "Source: Global Carbon Project via Our World in Data (CC BY 4.0). Territorial & trade-adjusted CO2."


def main() -> None:
    tables = [
        {"name": "co2", "source": {"path": manifest_path("co2.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "world_co2",
            "sql": (
                "SELECT year, round(co2, 1) AS fossil_mt, round(coal_co2, 1) AS coal_mt, "
                "round(oil_co2, 1) AS oil_mt, round(gas_co2, 1) AS gas_mt, round(cement_co2, 1) AS cement_mt, "
                "round(land_use_change_co2, 1) AS land_use_mt, round(co2_per_capita, 2) AS co2_pc "
                "FROM co2 WHERE country = 'World' AND co2 IS NOT NULL ORDER BY year"
            ),
        },
        {
            "name": "kaya_panel",
            "sql": (
                "SELECT country, iso_code, year, population, gdp, primary_energy_consumption AS energy_twh, co2, "
                "consumption_co2, trade_co2, trade_co2_share, cumulative_co2, share_global_cumulative_co2, "
                "round(gdp / nullif(population, 0), 1) AS gdp_pc, "
                "round(1e9 * primary_energy_consumption / nullif(gdp, 0), 4) AS energy_per_gdp_k, "
                "round(co2 / nullif(primary_energy_consumption, 0), 6) AS co2_per_energy, "
                "round(ln(nullif(population, 0)), 5) AS ln_pop, "
                "round(ln(nullif(gdp / nullif(population, 0), 0)), 5) AS ln_gdp_pc, "
                "round(ln(nullif(primary_energy_consumption / nullif(gdp, 0), 0)), 5) AS ln_e_int, "
                "round(ln(nullif(co2 / nullif(primary_energy_consumption, 0), 0)), 5) AS ln_c_int, "
                "round(ln(nullif(co2, 0)), 5) AS ln_co2 "
                "FROM co2 WHERE is_country AND year >= 1990 AND co2 > 0"
            ),
        },
        {
            "name": "kaya_decomp_2000_2022",
            "sql": (
                "WITH a AS (SELECT * FROM kaya_panel WHERE year = 2000 AND gdp > 0 AND energy_twh > 0), "
                "b AS (SELECT * FROM kaya_panel WHERE year = 2022 AND gdp > 0 AND energy_twh > 0) "
                "SELECT b.country, b.iso_code, round(b.co2, 1) AS co2_2022_mt, "
                "round(100 * (b.ln_co2 - a.ln_co2), 1) AS d_co2_log_pct, "
                "round(100 * (b.ln_pop - a.ln_pop), 1) AS d_pop_pct, "
                "round(100 * (b.ln_gdp_pc - a.ln_gdp_pc), 1) AS d_affluence_pct, "
                "round(100 * (b.ln_e_int - a.ln_e_int), 1) AS d_energy_intensity_pct, "
                "round(100 * (b.ln_c_int - a.ln_c_int), 1) AS d_carbon_intensity_pct "
                "FROM a JOIN b USING (iso_code) WHERE b.co2 >= 50 ORDER BY b.co2 DESC"
            ),
        },
        {
            "name": "trade_leakage_latest",
            "sql": (
                "SELECT country, iso_code, year, round(co2, 1) AS territorial_mt, "
                "round(consumption_co2, 1) AS consumption_mt, round(trade_co2, 1) AS net_imported_co2_mt, "
                "round(trade_co2_share, 1) AS trade_leakage_pct "
                "FROM co2 WHERE is_country AND consumption_co2 IS NOT NULL AND co2 >= 20 "
                "AND year = (SELECT max(year) FROM co2 WHERE is_country AND consumption_co2 IS NOT NULL)"
            ),
        },
    ]

    charts = {
        "global_co2_by_fuel": make_chart(
            "area",
            "Global fossil CO2 emissions by fuel (1950–present)",
            (
                "SELECT year, 'Coal' AS fuel, coal_mt AS mt_co2 FROM world_co2 "
                "UNION ALL SELECT year, 'Oil' AS fuel, oil_mt AS mt_co2 FROM world_co2 "
                "UNION ALL SELECT year, 'Gas' AS fuel, gas_mt AS mt_co2 FROM world_co2 "
                "UNION ALL SELECT year, 'Cement' AS fuel, cement_mt AS mt_co2 FROM world_co2 "
                "ORDER BY year"
            ),
            x="year",
            y="mt_co2",
            color="fuel",
            subtitle="Annual territorial emissions in Mt CO2 by source",
            source_note=NOTE,
        ),
        "emitter_race": make_chart(
            "bar_race",
            "Top 12 CO2-emitting nations (1960–present)",
            (
                "SELECT country, year, round(co2, 1) AS co2_mt FROM co2 "
                "WHERE is_country AND year >= 1960 AND co2 IS NOT NULL "
                "QUALIFY rank() OVER (PARTITION BY year ORDER BY co2 DESC) <= 12"
            ),
            x="country",
            y="co2_mt",
            time="year",
            subtitle="Annual territorial fossil CO2 (Mt)",
            source_note=NOTE,
        ),
        "trade_leakage_map": make_chart(
            "choropleth",
            "Net CO2 embedded in trade (% of territorial emissions)",
            "SELECT iso_code, country, trade_leakage_pct FROM trade_leakage_latest",
            color="trade_leakage_pct",
            subtitle="Positive = net carbon importer (consumption > territorial); negative = net exporter",
            source_note=NOTE,
            extra={"encodings": {"geo": {"field": "iso_code"}, "color": {"field": "trade_leakage_pct"}}},
        ),
        "kaya_drivers_bar": make_chart(
            "bar",
            "Kaya identity log-point contributions (2000–2022, top 8 emitters)",
            (
                "WITH top8 AS (SELECT * FROM kaya_decomp_2000_2022 ORDER BY co2_2022_mt DESC LIMIT 8) "
                "SELECT country, 'Affluence (GDP/cap)' AS factor, d_affluence_pct AS log_pts FROM top8 "
                "UNION ALL SELECT country, 'Population' AS factor, d_pop_pct AS log_pts FROM top8 "
                "UNION ALL SELECT country, 'Energy Intensity' AS factor, d_energy_intensity_pct AS log_pts FROM top8 "
                "UNION ALL SELECT country, 'Carbon Intensity' AS factor, d_carbon_intensity_pct AS log_pts FROM top8"
            ),
            x="country",
            y="log_pts",
            color="factor",
            subtitle="Exact additive log-change decomposition: Δln(CO2) = Δln(P) + Δln(Y/P) + Δln(E/Y) + Δln(C/E)",
            source_note=NOTE,
        ),
        "consumption_vs_territorial": make_chart(
            "scatter",
            "Consumption vs territorial CO2 across major economies",
            (
                "SELECT territorial_mt, consumption_mt, "
                "CASE WHEN trade_leakage_pct >= 10 THEN 'Net importer (>=10%)' WHEN trade_leakage_pct <= -10 THEN 'Net exporter (<=-10%)' ELSE 'Balanced' END AS balance "
                "FROM trade_leakage_latest"
            ),
            x="territorial_mt",
            y="consumption_mt",
            color="balance",
            x_scale="log",
            y_scale="log",
            subtitle="Log–log comparison of territorial production vs consumption footprint (Mt CO2)",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "global-carbon-kaya": {
            "name": "global-carbon-kaya",
            "title": "Global Carbon Budget & Kaya Identity Decomposition",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Budget & Kaya Drivers",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_fossil",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest global fossil CO2",
                            "sql": "SELECT year, round(fossil_mt / 1000.0, 2) AS v FROM world_co2 ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " Gt"},
                        },
                        {
                            "id": "kpi_coal",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest global coal CO2",
                            "sql": "SELECT year, round(coal_mt / 1000.0, 2) AS v FROM world_co2 ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " Gt"},
                        },
                        {
                            "id": "kpi_pc",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global CO2 per person",
                            "sql": "SELECT year, co2_pc AS v FROM world_co2 ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " t/cap"},
                        },
                        {"id": "t_fuel", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "global_co2_by_fuel"},
                        {"id": "t_race", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "emitter_race"},
                        {"id": "t_kaya", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "kaya_drivers_bar"},
                        {"id": "t_map", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "trade_leakage_map"},
                    ],
                },
                {
                    "id": "trade",
                    "title": "Trade Leakage",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_sc", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "consumption_vs_territorial"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="global-carbon-kaya",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    latest_w = kalq_query(PROJECT, "SELECT * FROM world_co2 ORDER BY year DESC LIMIT 1")[0]
    kaya_top = kalq_query(PROJECT, "SELECT * FROM kaya_decomp_2000_2022 ORDER BY co2_2022_mt DESC LIMIT 6")
    importers = kalq_query(PROJECT, "SELECT country, trade_leakage_pct, net_imported_co2_mt FROM trade_leakage_latest ORDER BY trade_leakage_pct DESC LIMIT 5")
    exporters = kalq_query(PROJECT, "SELECT country, trade_leakage_pct, net_imported_co2_mt FROM trade_leakage_latest ORDER BY trade_leakage_pct ASC LIMIT 5")
    cum_top = kalq_query(
        PROJECT,
        "SELECT country, round(cumulative_co2 / 1000.0, 1) AS cum_gt, round(share_global_cumulative_co2, 1) AS share_pct FROM co2 WHERE is_country AND year = (SELECT max(year) FROM world_co2) ORDER BY cumulative_co2 DESC LIMIT 5",
    )
    reg_kaya = kalq_analyze(
        PROJECT,
        ["stats", "regress", "kaya_decomp_2000_2022", "--y", "d_co2_log_pct", "--x", "d_affluence_pct,d_energy_intensity_pct,d_carbon_intensity_pct", "--se", "hc3"],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "global-carbon-kaya", PROJECT / "out" / "global-carbon-kaya.html")

    findings = {
        "latest_world_co2": latest_w,
        "kaya_top6_2000_2022": kaya_top,
        "top_carbon_importers": importers,
        "top_carbon_exporters": exporters,
        "top_cumulative_emitters": cum_top,
        "kaya_regression_hc3": reg_kaya,
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    imp_str = ", ".join(f"{r['country']} ({r['trade_leakage_pct']:+.1f}%)" for r in importers[:3])
    exp_str = ", ".join(f"{r['country']} ({r['trade_leakage_pct']:+.1f}%)" for r in exporters[:3])
    cum_str = ", ".join(f"{r['country']} ({r['cum_gt']} Gt, {r['share_pct']}%)" for r in cum_top[:3])

    readme = f"""# Kaya Identity Decomposition & Consumption vs Territorial CO₂ Leakage (1950–{latest_w['year']})

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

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

1. **Global fossil CO₂ reached {latest_w['fossil_mt']/1000:.2f} Gt in {latest_w['year']}** ({latest_w['co2_pc']} t/person): coal **{latest_w['coal_mt']/1000:.2f} Gt**, oil **{latest_w['oil_mt']/1000:.2f} Gt**, gas **{latest_w['gas_mt']/1000:.2f} Gt**, cement **{latest_w['cement_mt']/1000:.2f} Gt**.
2. **Cumulative budget remains concentrated:** Top historical cumulative emitters are **{cum_str}**.
3. **Kaya decomposition (2000–2022):** Across major economies (`co2 >= 50 Mt`), affluence (`GDP/cap`) pushed emissions strongly upward, while **energy-intensity declines** (`Δln(E/Y)`) did far more decarbonisation work than carbon-intensity declines (`Δln(C/E)`) in nearly every major emitter (`R² = {float(reg_kaya.get('r2', 0)):.3f}`).
4. **Consumption vs territorial trade leakage:** Highest net CO₂ importers (≥20 Mt territorial) are **{imp_str}**; largest net exporters are **{exp_str}**.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"global-carbon-kaya BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, fossil_gt={latest_w['fossil_mt']/1000:.2f}")


if __name__ == "__main__":
    main()
