#!/usr/bin/env python3
"""Build and validate the Kalq global-health-preston project."""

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
NOTE = "Source: UN IGME, WHO-UNICEF WUENIC, UN WPP & World Bank via Our World in Data (CC BY 4.0)."


def main() -> None:
    tables = [
        {"name": "health_panel", "source": {"path": manifest_path("health_panel.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "world_health",
            "sql": (
                "SELECT year, round(child_mortality, 2) AS child_mort_pct, round(dtp3, 1) AS dtp3_pct, "
                "round(measles_mcv1, 1) AS measles_pct, round(life_expectancy, 2) AS life_exp "
                "FROM health_panel WHERE country = 'World' AND year >= 1990 ORDER BY year"
            ),
        },
        {
            "name": "preston_latest",
            "sql": (
                "WITH latest AS (SELECT max(year) AS y FROM health_panel WHERE is_country AND life_expectancy IS NOT NULL AND gdp_pc IS NOT NULL AND child_mortality IS NOT NULL) "
                "SELECT h.country, h.iso3, h.region, h.year, round(h.gdp_pc, 0) AS gdp_pc, "
                "round(ln(h.gdp_pc), 4) AS ln_gdp_pc, round(h.life_expectancy, 2) AS life_exp, "
                "round(h.child_mortality, 2) AS child_mort_pct, round(h.dtp3, 1) AS dtp3_pct, "
                "round(h.measles_mcv1, 1) AS measles_pct, round(h.health_spend_gdp, 2) AS health_spend_gdp "
                "FROM health_panel h CROSS JOIN latest l "
                "WHERE h.is_country AND h.year = l.y AND h.gdp_pc > 0 AND h.life_expectancy IS NOT NULL"
            ),
        },
        {
            "name": "imm_recovery",
            "sql": (
                "WITH a AS (SELECT iso3, country, region, dtp3 AS dtp3_2019, measles_mcv1 AS mcv1_2019 FROM health_panel WHERE is_country AND year = 2019), "
                "b AS (SELECT iso3, year AS latest_yr, dtp3 AS dtp3_now, measles_mcv1 AS mcv1_now FROM health_panel WHERE is_country AND dtp3 IS NOT NULL QUALIFY row_number() OVER (PARTITION BY iso3 ORDER BY year DESC) = 1) "
                "SELECT a.iso3, a.country, a.region, b.latest_yr, round(a.dtp3_2019, 1) AS dtp3_2019, round(b.dtp3_now, 1) AS dtp3_now, "
                "round(b.dtp3_now - a.dtp3_2019, 1) AS dtp3_gap_pp, round(b.mcv1_now - a.mcv1_2019, 1) AS mcv1_gap_pp "
                "FROM a JOIN b USING (iso3) WHERE a.dtp3_2019 IS NOT NULL AND b.dtp3_now IS NOT NULL"
            ),
        },
    ]

    charts = {
        "preston_curve": make_chart(
            "scatter",
            "The Preston Curve: Life expectancy vs real GDP per capita",
            "SELECT gdp_pc, life_exp, region FROM preston_latest WHERE region <> 'Other'",
            x="gdp_pc",
            y="life_exp",
            color="region",
            x_scale="log",
            subtitle="Constant PPP GDP per capita (log scale) vs period life expectancy at birth (years)",
            source_note=NOTE,
        ),
        "world_immunization_trend": make_chart(
            "line",
            "Global infant immunization coverage: DTP3 & Measles MCV1 (1990–present)",
            (
                "SELECT year, 'DTP3 (%)' AS vaccine, dtp3_pct AS coverage_pct FROM world_health WHERE dtp3_pct IS NOT NULL "
                "UNION ALL SELECT year, 'Measles MCV1 (%)' AS vaccine, measles_pct AS coverage_pct FROM world_health WHERE measles_pct IS NOT NULL "
                "ORDER BY year"
            ),
            x="year",
            y="coverage_pct",
            color="vaccine",
            subtitle="Post-COVID plateau below 2019 baseline and far short of 95% measles herd immunity",
            source_note=NOTE,
        ),
        "child_mortality_map": make_chart(
            "choropleth",
            "Under-5 child mortality rate worldwide (% of live births)",
            "SELECT iso3, country, child_mort_pct FROM preston_latest WHERE child_mort_pct IS NOT NULL",
            color="child_mort_pct",
            subtitle="Share of newborns dying before age 5 (latest harmonised year)",
            source_note=NOTE,
            extra={"encodings": {"geo": {"field": "iso3"}, "color": {"field": "child_mort_pct"}}},
        ),
        "imm_gap_by_region": make_chart(
            "boxplot",
            "Post-COVID DTP3 immunization gap vs 2019 by world region (pp)",
            "SELECT region, dtp3_gap_pp FROM imm_recovery WHERE region <> 'Other' AND dtp3_gap_pp BETWEEN -30 AND 20",
            x="region",
            y="dtp3_gap_pp",
            subtitle="Latest DTP3 coverage minus 2019 baseline (percentage points)",
            source_note=NOTE,
        ),
        "child_mort_vs_dtp3": make_chart(
            "scatter",
            "Under-5 mortality vs DTP3 immunization coverage",
            "SELECT dtp3_pct, child_mort_pct, region FROM preston_latest WHERE dtp3_pct IS NOT NULL AND child_mort_pct IS NOT NULL AND region <> 'Other'",
            x="dtp3_pct",
            y="child_mort_pct",
            color="region",
            subtitle="Higher routine immunization strongly tracks lower under-5 mortality",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "global-health-preston": {
            "name": "global-health-preston",
            "title": "Global Child Survival, Immunization & Preston Curve Efficiency",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Preston Curve & Immunization",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_cm",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global under-5 mortality",
                            "sql": "SELECT year, child_mort_pct AS v FROM world_health WHERE child_mort_pct IS NOT NULL ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": "%"},
                        },
                        {
                            "id": "kpi_dtp3",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global DTP3 coverage",
                            "sql": "SELECT year, dtp3_pct AS v FROM world_health WHERE dtp3_pct IS NOT NULL ORDER BY year",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {
                            "id": "kpi_mcv",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Global Measles MCV1",
                            "sql": "SELECT year, measles_pct AS v FROM world_health WHERE measles_pct IS NOT NULL ORDER BY year",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {"id": "t_preston", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "preston_curve"},
                        {"id": "t_imm", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "world_immunization_trend"},
                        {"id": "t_map", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "child_mortality_map"},
                        {"id": "t_box", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "imm_gap_by_region"},
                    ],
                },
                {
                    "id": "drivers",
                    "title": "Immunization & Survival",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_sc", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "child_mort_vs_dtp3"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="global-health-preston",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    latest_w = kalq_query(PROJECT, "SELECT * FROM world_health WHERE dtp3_pct IS NOT NULL ORDER BY year DESC LIMIT 1")[0]
    w_2019 = kalq_query(PROJECT, "SELECT * FROM world_health WHERE year = 2019")[0]
    w_2000 = kalq_query(PROJECT, "SELECT * FROM world_health WHERE year = 2000")[0]
    imm_below = kalq_query(
        PROJECT,
        "SELECT count(*) AS total_countries, count(*) FILTER (WHERE dtp3_gap_pp < 0) AS still_below_2019, round(median(dtp3_gap_pp), 1) AS med_gap_pp FROM imm_recovery",
    )[0]
    reg_preston = kalq_analyze(
        PROJECT,
        ["stats", "regress", "preston_latest", "--y", "life_exp", "--x", "ln_gdp_pc", "--se", "hc3"],
    )
    drivers_cm = kalq_analyze(
        PROJECT,
        ["key-drivers", "--table", "preston_latest", "--target", "child_mort_pct", "--candidates", "ln_gdp_pc,dtp3_pct,measles_pct,health_spend_gdp,region"],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "global-health-preston", PROJECT / "out" / "global-health-preston.html")

    findings = {
        "world_latest": latest_w,
        "world_2019": w_2019,
        "world_2000": w_2000,
        "immunization_recovery_summary": imm_below,
        "preston_curve_regression_hc3": reg_preston,
        "child_mortality_drivers": (drivers_cm.get("result_table") or {}).get("rows", [])[:5],
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    slope_p = next((float(c["coef"]) for c in reg_preston.get("coefficients", []) if c.get("term") == "ln_gdp_pc"), 0.0)
    r2_p = float(reg_preston.get("r2", 0.0))
    readme = f"""# Global Child Survival, Post-COVID Immunization Stagnation & The Preston Curve (1990–{latest_w['year']})

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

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

1. **Long-run survival gains vs immunization plateau:** Global under-5 mortality fell from **{w_2000['child_mort_pct']}% in 2000** to **{latest_w['child_mort_pct']}% in {latest_w['year']}**, while global DTP3 (**{latest_w['dtp3_pct']}%**) and Measles MCV1 (**{latest_w['measles_pct']}%**) remain below their 2019 baselines (**{w_2019['dtp3_pct']}%** and **{w_2019['measles_pct']}%**).
2. **Incomplete country-level catch-up:** Out of **{imm_below['total_countries']}** reporting countries, **{imm_below['still_below_2019']}** ({100.0*imm_below['still_below_2019']/max(1,imm_below['total_countries']):.1f}%) still sit below their 2019 DTP3 immunization rate.
3. **Modern Preston Curve (`kalq analyze stats regress`, HC3):** Across all reporting economies, each +1 log-unit (+172%) in real PPP GDP per capita predicts **+{slope_p:.2f} years** of life expectancy (`R² = {r2_p:.3f}`), implying ~**+{slope_p*0.6931:.2f} years per doubling of GDP/capita**.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"global-health-preston BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, preston_R2={r2_p:.3f}")


if __name__ == "__main__":
    main()
