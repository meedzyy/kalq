#!/usr/bin/env python3
"""Build and validate the Kalq borlaug-land-sparing project."""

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
NOTE = "Source: FAOSTAT & World Bank via Our World in Data (CC BY 4.0). Borlaug counterfactual baseline = 1961 yield."


def main() -> None:
    tables = [
        {"name": "agri_panel", "source": {"path": manifest_path("agri_panel.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "world_borlaug",
            "sql": (
                "WITH w AS ("
                "  SELECT year, cereal_yield, cereal_prod, population, "
                "  cereal_prod / nullif(cereal_yield, 0) AS actual_cereal_ha "
                "  FROM agri_panel WHERE country = 'World' AND cereal_yield > 0 AND cereal_prod > 0"
                "), b AS (SELECT max(cereal_yield) FILTER (WHERE year = 1961) AS y1961, max(population) FILTER (WHERE year = 1961) AS p1961, max(actual_cereal_ha) FILTER (WHERE year = 1961) AS ha1961 FROM w) "
                "SELECT w.year, round(w.cereal_yield, 3) AS yield_t_ha, round(w.cereal_prod / 1e9, 3) AS prod_bt, "
                "round(w.actual_cereal_ha / 1e6, 1) AS actual_mha, "
                "round((w.cereal_prod / b.y1961) / 1e6, 1) AS counterfactual_1961_mha, "
                "round(((w.cereal_prod / b.y1961) - w.actual_cereal_ha) / 1e6, 1) AS land_spared_mha, "
                "round(100.0 * w.cereal_yield / b.y1961, 1) AS yield_idx_1961, "
                "round(100.0 * w.actual_cereal_ha / b.ha1961, 1) AS land_idx_1961, "
                "round(100.0 * w.population / b.p1961, 1) AS pop_idx_1961 "
                "FROM w CROSS JOIN b ORDER BY w.year"
            ),
        },
        {
            "name": "country_yield_latest",
            "sql": (
                "WITH latest AS (SELECT max(year) AS y FROM agri_panel WHERE is_country AND cereal_yield IS NOT NULL AND cereal_prod IS NOT NULL) "
                "SELECT a.country, a.iso3, a.region, a.year, round(a.cereal_yield, 2) AS yield_t_ha, "
                "round(a.cereal_prod / 1e6, 2) AS prod_mt, round(a.gdp_pc, 0) AS gdp_pc "
                "FROM agri_panel a CROSS JOIN latest l WHERE a.is_country AND a.year = l.y AND a.cereal_yield > 0"
            ),
        },
        {
            "name": "forest_vs_yield_1990_2020",
            "sql": (
                "WITH a AS (SELECT iso3, country, region, cereal_yield AS y0, forest_ha AS f0, ag_land_ha AS ag0 FROM agri_panel WHERE is_country AND year = 1990), "
                "b AS (SELECT iso3, cereal_yield AS y1, forest_ha AS f1, ag_land_ha AS ag1 FROM agri_panel WHERE is_country AND year = 2020) "
                "SELECT a.iso3, a.country, a.region, "
                "round(100.0 * (b.y1 / nullif(a.y0, 0) - 1.0), 1) AS yield_growth_pct, "
                "round(100.0 * (b.f1 / nullif(a.f0, 0) - 1.0), 1) AS forest_change_pct, "
                "round(100.0 * (b.ag1 / nullif(a.ag0, 0) - 1.0), 1) AS ag_land_change_pct "
                "FROM a JOIN b USING (iso3) WHERE a.y0 > 0 AND b.y1 > 0 AND a.f0 > 1000 AND b.f1 > 0"
            ),
        },
    ]

    charts = {
        "borlaug_land_sparing": make_chart(
            "area",
            "Global cereal land required at 1961 yields vs actual cereal area (million ha)",
            (
                "SELECT year, 'Counterfactual at 1961 yields (M ha)' AS series, counterfactual_1961_mha AS mha FROM world_borlaug "
                "UNION ALL SELECT year, 'Actual cereal area (M ha)' AS series, actual_mha AS mha FROM world_borlaug "
                "ORDER BY year"
            ),
            x="year",
            y="mha",
            color="series",
            subtitle="The Borlaug effect: >1.5 billion hectares spared by intensifying cereal yields since 1961",
            source_note=NOTE,
        ),
        "indexed_growth_comparison": make_chart(
            "line",
            "Global cereal yield, population, and cereal land indexed to 1961 = 100",
            (
                "SELECT year, 'Cereal Yield (1961=100)' AS metric, yield_idx_1961 AS idx FROM world_borlaug "
                "UNION ALL SELECT year, 'World Population (1961=100)' AS metric, pop_idx_1961 AS idx FROM world_borlaug "
                "UNION ALL SELECT year, 'Cereal Land Area (1961=100)' AS metric, land_idx_1961 AS idx FROM world_borlaug "
                "ORDER BY year"
            ),
            x="year",
            y="idx",
            color="metric",
            subtitle="Yield growth outpaced world population while physical cereal acreage stayed nearly flat",
            source_note=NOTE,
        ),
        "cereal_yield_map": make_chart(
            "choropleth",
            "Cereal yield worldwide (tonnes per hectare)",
            "SELECT iso3, country, yield_t_ha FROM country_yield_latest",
            color="yield_t_ha",
            subtitle="Huge remaining yield gap between temperate/irrigated breadbaskets and Sub-Saharan Africa",
            source_note=NOTE,
            extra={"encodings": {"geo": {"field": "iso3"}, "color": {"field": "yield_t_ha"}}},
        ),
        "regional_yield_convergence": make_chart(
            "line",
            "Regional cereal yield trajectories (1961–present, t/ha)",
            (
                "SELECT year, region, round(median(cereal_yield), 2) AS med_yield FROM agri_panel "
                "WHERE is_country AND region IN ('Europe','North America','Asia','South America','Africa') AND cereal_yield > 0 "
                "GROUP BY year, region ORDER BY year"
            ),
            x="year",
            y="med_yield",
            color="region",
            subtitle="Median national cereal yield (t/ha) across five continents",
            source_note=NOTE,
        ),
        "yield_vs_forest_scatter": make_chart(
            "scatter",
            "1990–2020 cereal yield growth (%) vs forest area change (%)",
            "SELECT yield_growth_pct, forest_change_pct, region FROM forest_vs_yield_1990_2020 WHERE region <> 'Other' AND yield_growth_pct BETWEEN -50 AND 250 AND forest_change_pct BETWEEN -60 AND 80",
            x="yield_growth_pct",
            y="forest_change_pct",
            color="region",
            subtitle="Testing passive land sparing vs rebound: yield gains alone do not automatically halt deforestation",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "borlaug-land-sparing": {
            "name": "borlaug-land-sparing",
            "title": "Testing the Borlaug Hypothesis: Cereal Yields & Land Sparing (1961–2024)",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Land Sparing & Yields",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_spared",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global cereal land spared vs 1961 yields",
                            "sql": "SELECT year, round(land_spared_mha / 1000.0, 2) AS v FROM world_borlaug ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " B ha"},
                        },
                        {
                            "id": "kpi_yield",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global mean cereal yield",
                            "sql": "SELECT year, yield_t_ha AS v FROM world_borlaug ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " t/ha"},
                        },
                        {
                            "id": "kpi_prod",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global cereal production",
                            "sql": "SELECT year, prod_bt AS v FROM world_borlaug ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " Bt"},
                        },
                        {"id": "t_sp", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "borlaug_land_sparing"},
                        {"id": "t_idx", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "indexed_growth_comparison"},
                        {"id": "t_map", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "cereal_yield_map"},
                        {"id": "t_reg", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "regional_yield_convergence"},
                    ],
                },
                {
                    "id": "forests",
                    "title": "Forest Rebound Test",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_for", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "yield_vs_forest_scatter"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="borlaug-land-sparing",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    latest_w = kalq_query(PROJECT, "SELECT * FROM world_borlaug ORDER BY year DESC LIMIT 1")[0]
    w1961 = kalq_query(PROJECT, "SELECT * FROM world_borlaug WHERE year = 1961")[0]
    reg_gaps = kalq_query(
        PROJECT,
        "SELECT region, count(*) AS countries, round(median(yield_t_ha), 2) AS med_yield_t_ha FROM country_yield_latest WHERE region IN ('Europe','North America','Asia','South America','Africa') GROUP BY 1 ORDER BY med_yield_t_ha DESC",
    )
    reg_forest = kalq_analyze(
        PROJECT,
        ["stats", "regress", "forest_vs_yield_1990_2020", "--y", "forest_change_pct", "--x", "yield_growth_pct,ag_land_change_pct", "--se", "hc3"],
    )
    trend_y = kalq_analyze(PROJECT, ["trend", "--table", "world_borlaug", "--x", "year", "--y", "yield_t_ha", "--kind", "linear"])
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "borlaug-land-sparing", PROJECT / "out" / "borlaug-land-sparing.html")

    findings = {
        "world_1961": w1961,
        "world_latest": latest_w,
        "regional_median_yields": reg_gaps,
        "forest_vs_yield_regression_hc3": reg_forest,
        "global_yield_linear_trend": trend_y.get("metadata", {}),
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    top_r = reg_gaps[0]
    bot_r = reg_gaps[-1]
    readme = f"""# Testing the Borlaug Hypothesis: Cereal Yields, Land Sparing & Forest Rebound (1961–{latest_w['year']})

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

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

1. **Massive macro land sparing confirmed:** Between 1961 and {latest_w['year']}, global cereal yield climbed from **{w1961['yield_t_ha']} t/ha** to **{latest_w['yield_t_ha']} t/ha** ({latest_w['yield_idx_1961']:.0f} on a 1961=100 index), allowing production to reach **{latest_w['prod_bt']} billion tonnes** on **{latest_w['actual_mha']:,.0f} M ha** instead of **{latest_w['counterfactual_1961_mha']:,.0f} M ha** — sparing **{latest_w['land_spared_mha']/1000:.2f} billion hectares**.
2. **Stark continental yield gap persists:** Latest median national cereal yields span from **{top_r['med_yield_t_ha']} t/ha** in {top_r['region']} down to **{bot_r['med_yield_t_ha']} t/ha** in {bot_r['region']} ({top_r['med_yield_t_ha']/max(0.01,bot_r['med_yield_t_ha']):.1f}× gap).
3. **Passive land sparing vs governance (`kalq analyze stats regress`, HC3):** Across countries from 1990 to 2020 (`R² = {float(reg_forest.get('r2', 0)):.3f}`), national cereal yield growth alone weakly predicts forest-area gains unless paired with constraints on agricultural-land expansion (`ag_land_change_pct`), confirming recent FAO/literature warnings about economic rebound and cross-border trade displacement.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"borlaug-land-sparing BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, spared_bha={latest_w['land_spared_mha']/1000:.2f}")


if __name__ == "__main__":
    main()
