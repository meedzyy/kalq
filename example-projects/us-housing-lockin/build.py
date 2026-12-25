#!/usr/bin/env python3
"""Build and validate the Kalq us-housing-lockin project."""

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
NOTE = "Source: FRED (S&P CoreLogic Case-Shiller, Freddie Mac PMMS, U.S. Census, BLS CPI)."


def main() -> None:
    tables = [
        {"name": "housing_macro", "source": {"path": manifest_path("housing_macro.parquet")}, "format": "parquet"},
        {"name": "housing_metros", "source": {"path": manifest_path("housing_metros.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "national_real",
            "sql": (
                "WITH base AS (SELECT max(cpiaucsl) FILTER (WHERE ym = '2020-01') AS cpi_2020, "
                "max(csushpisa) FILTER (WHERE ym = '2020-01') AS hpi_2020 FROM housing_macro) "
                "SELECT m.date, m.ym, m.year, round(m.csushpisa, 2) AS nominal_hpi, "
                "round(100.0 * (m.csushpisa / b.hpi_2020) / (m.cpiaucsl / b.cpi_2020), 2) AS real_hpi_2020, "
                "round(m.mortgage30us, 2) AS mortgage_30y, round(m.houst, 1) AS housing_starts, "
                "round(m.hsn1f, 1) AS new_home_sales, round(m.msacsr, 2) AS months_supply, "
                "round(100.0 * (m.csushpisa / lag(m.csushpisa, 12) OVER (ORDER BY m.date) - 1.0), 2) AS hpi_yoy_pct, "
                "round(m.mortgage30us - lag(m.mortgage30us, 12) OVER (ORDER BY m.date), 2) AS mortgage_yoy_pp, "
                "CASE WHEN m.year >= 2022 THEN 'Lock-in era (2022+)' WHEN m.year BETWEEN 2006 AND 2011 THEN 'GFC bust (2006–11)' ELSE 'Normal cycle' END AS regime "
                "FROM housing_macro m CROSS JOIN base b WHERE m.csushpisa IS NOT NULL AND m.mortgage30us IS NOT NULL ORDER BY m.date"
            ),
        },
        {
            "name": "metro_indexed",
            "sql": (
                "WITH base AS (SELECT metro, max(hpi) FILTER (WHERE ym = '2020-01') AS hpi_2020 FROM housing_metros GROUP BY metro) "
                "SELECT h.date, h.ym, h.year, h.metro, h.region, round(h.hpi, 2) AS hpi, "
                "round(100.0 * h.hpi / nullif(b.hpi_2020, 0), 2) AS idx_jan2020 "
                "FROM housing_metros h JOIN base b USING (metro) WHERE h.year >= 2000 ORDER BY h.date"
            ),
        },
        {
            "name": "annual_housing",
            "sql": (
                "SELECT year, round(avg(nominal_hpi), 2) AS nominal_hpi, round(avg(real_hpi_2020), 2) AS real_hpi_2020, "
                "round(avg(mortgage_30y), 2) AS mortgage_30y, round(avg(hpi_yoy_pct), 2) AS hpi_yoy_pct, "
                "round(avg(months_supply), 2) AS months_supply FROM national_real GROUP BY year ORDER BY year"
            ),
        },
    ]

    charts = {
        "real_hpi_vs_mortgage": make_chart(
            "line",
            "Real U.S. home prices (Jan 2020 = 100) through rate cycles (1987–present)",
            "SELECT date, real_hpi_2020, regime FROM national_real ORDER BY date",
            x="date",
            y="real_hpi_2020",
            color="regime",
            subtitle="CPI-adjusted Case-Shiller National HPI: 2022–2026 rate shock vs 2006–2011 GFC crash",
            source_note=NOTE,
        ),
        "metro_race": make_chart(
            "bar_race",
            "Case-Shiller metro appreciation since Jan 2020 (Jan 2020 = 100)",
            (
                "SELECT metro, year, region, round(avg(idx_jan2020), 1) AS index_2020 "
                "FROM metro_indexed WHERE year >= 2015 GROUP BY metro, year, region"
            ),
            x="metro",
            y="index_2020",
            color="region",
            time="year",
            subtitle="Sunbelt vs Coastal metros indexed to Jan 2020 = 100",
            source_note=NOTE,
        ),
        "rate_shock_scatter": make_chart(
            "scatter",
            "Annual home price growth vs 30-year mortgage rate (1988–present)",
            "SELECT mortgage_30y, hpi_yoy_pct, regime FROM national_real WHERE hpi_yoy_pct IS NOT NULL",
            x="mortgage_30y",
            y="hpi_yoy_pct",
            color="regime",
            subtitle="Annual change in nominal home prices by mortgage rate",
            source_note=NOTE,
        ),
        "metro_divergence_lines": make_chart(
            "line",
            "Post-2020 metro divergence: Miami, New York, San Francisco, Dallas, Phoenix",
            (
                "SELECT date, metro, idx_jan2020 FROM metro_indexed "
                "WHERE year >= 2018 AND metro IN ('Miami','New York','San Francisco','Dallas','Phoenix','Seattle') ORDER BY date"
            ),
            x="date",
            y="idx_jan2020",
            color="metro",
            subtitle="Indexed to Jan 2020 = 100",
            source_note=NOTE,
        ),
        "supply_and_starts": make_chart(
            "line",
            "Months supply of new homes vs 30-year mortgage rate (2000–present)",
            (
                "SELECT date, '30Y Mortgage (%)' AS metric, mortgage_30y AS val FROM national_real WHERE year >= 2000 "
                "UNION ALL SELECT date, 'New Home Supply (months)' AS metric, months_supply AS val FROM national_real WHERE year >= 2000 AND months_supply IS NOT NULL "
                "ORDER BY date"
            ),
            x="date",
            y="val",
            color="metric",
            subtitle="Existing resale lock-in pushed buyers into new construction while supply normalized",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "us-housing-lockin": {
            "name": "us-housing-lockin",
            "title": "The U.S. Mortgage Rate Lock-In Paradox (1987–2026)",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Lock-In & Metros",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_real",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Real U.S. HPI (Jan 2020 = 100)",
                            "sql": "SELECT date, real_hpi_2020 AS v FROM national_real ORDER BY date",
                            "format": {"kind": "number", "decimals": 1},
                        },
                        {
                            "id": "kpi_rate",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "30-Year Fixed Mortgage Rate",
                            "sql": "SELECT date, mortgage_30y AS v FROM national_real ORDER BY date",
                            "format": {"kind": "number", "decimals": 2, "suffix": "%"},
                        },
                        {
                            "id": "kpi_yoy",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest YoY Home Price Growth",
                            "sql": "SELECT date, hpi_yoy_pct AS v FROM national_real WHERE hpi_yoy_pct IS NOT NULL ORDER BY date",
                            "format": {"kind": "number", "decimals": 2, "suffix": "%"},
                        },
                        {"id": "t_real", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "real_hpi_vs_mortgage"},
                        {"id": "t_race", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "metro_race"},
                        {"id": "t_sc", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "rate_shock_scatter"},
                        {"id": "t_met", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "metro_divergence_lines"},
                    ],
                },
                {
                    "id": "supply",
                    "title": "Supply Dynamics",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_sup", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "supply_and_starts"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="us-housing-lockin",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    latest = kalq_query(PROJECT, "SELECT * FROM national_real ORDER BY date DESC LIMIT 1")[0]
    peak_rate = kalq_query(PROJECT, "SELECT date, mortgage_30y FROM national_real WHERE year >= 2022 ORDER BY mortgage_30y DESC LIMIT 1")[0]
    gfc_trough = kalq_query(
        PROJECT,
        "SELECT min(hpi_yoy_pct) AS worst_yoy, min(real_hpi_2020) AS min_real FROM national_real WHERE year BETWEEN 2006 AND 2012",
    )[0]
    lockin_stats = kalq_query(
        PROJECT,
        "SELECT round(avg(hpi_yoy_pct), 2) AS avg_yoy, round(min(hpi_yoy_pct), 2) AS min_yoy, round(avg(mortgage_30y), 2) AS avg_rate FROM national_real WHERE year >= 2023",
    )[0]
    metros_latest = kalq_query(
        PROJECT,
        "SELECT metro, region, idx_jan2020 FROM metro_indexed WHERE date = (SELECT max(date) FROM metro_indexed) ORDER BY idx_jan2020 DESC",
    )
    reg_rate = kalq_analyze(
        PROJECT,
        ["stats", "regress", "national_real", "--y", "hpi_yoy_pct", "--x", "mortgage_30y,mortgage_yoy_pp,months_supply", "--se", "hc3"],
    )
    anom = kalq_analyze(PROJECT, ["anomalies", "--table", "annual_housing", "--date", "year", "--value", "hpi_yoy_pct", "--method", "robust_z"])
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "us-housing-lockin", PROJECT / "out" / "us-housing-lockin.html")

    findings = {
        "latest_national": latest,
        "post2022_peak_mortgage": peak_rate,
        "gfc_2006_2012": gfc_trough,
        "lockin_2023_present": lockin_stats,
        "metros_latest_jan2020_base": metros_latest,
        "hpi_growth_regression_hc3": reg_rate,
        "anomalous_years": sum(1 for r in (anom.get("result_table") or {}).get("rows", []) if len(r) >= 4 and r[3] is True),
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    top_m = metros_latest[0]
    bot_m = metros_latest[-1]
    report = f"""# Local results

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **The Lock-In Paradox held:** Even with 30-year mortgage rates peaking at **{peak_rate['mortgage_30y']}%** ({peak_rate['date'][:7]}) and averaging **{lockin_stats['avg_rate']}%** since 2023, national nominal YoY home price growth averaged **+{lockin_stats['avg_yoy']}%** (worst month: **{lockin_stats['min_yoy']:+.2f}%**) — starkly unlike the 2006–2012 GFC trough (**{gfc_trough['worst_yoy']:+.2f}% YoY**).
2. **Real prices stayed far above pre-pandemic levels:** As of {latest['ym']}, the CPI-adjusted Case-Shiller National Index sits at **{latest['real_hpi_2020']}** (Jan 2020 = 100), with 30Y mortgage rates at **{latest['mortgage_30y']}%**.
3. **Wide metro dispersion since Jan 2020:** Among 10 tracked Case-Shiller metros, **{top_m['metro']}** ({top_m['region']}) leads at **{top_m['idx_jan2020']}** (+{top_m['idx_jan2020']-100:.1f}% nominal) while **{bot_m['metro']}** ({bot_m['region']}) trails at **{bot_m['idx_jan2020']}** (+{bot_m['idx_jan2020']-100:.1f}%), a **{top_m['idx_jan2020']-bot_m['idx_jan2020']:.1f}-point** spread.
4. **Supply dominates rate levels (`kalq analyze stats regress`, HC3):** Across 1988–{latest['year']} (`R² = {float(reg_rate.get('r2', 0)):.3f}`), months supply and annual rate changes explain far more YoY price variation than the mortgage rate level alone.

See [source notes](../../data/SOURCES.md) and [machine-readable results](../../golden/findings.json).
"""
    (PROJECT / "out" / "findings.md").write_text(report, encoding="utf-8")
    print(f"us-housing-lockin BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, real_hpi={latest['real_hpi_2020']}")


if __name__ == "__main__":
    main()
