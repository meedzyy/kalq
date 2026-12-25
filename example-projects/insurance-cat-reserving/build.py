#!/usr/bin/env python3
"""Build and validate the Kalq insurance-cat-reserving project (showcasing native actuarial ops)."""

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
NOTE = "Source: NOAA NCEI Billion-Dollar Disasters (1980–2024) & CAS Meyers–Shi Schedule P Loss Triangles."


def main() -> None:
    tables = [
        {"name": "noaa_disasters", "source": {"path": manifest_path("noaa_disasters.parquet")}, "format": "parquet"},
        {"name": "tri_ppauto", "source": {"path": manifest_path("tri_ppauto.parquet")}, "format": "parquet"},
        {"name": "tri_wkcomp", "source": {"path": manifest_path("tri_wkcomp.parquet")}, "format": "parquet"},
        {"name": "tri_comauto", "source": {"path": manifest_path("tri_comauto.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "cat_annual",
            "sql": (
                "SELECT year, count(*) AS events, round(sum(cost_bn_usd), 2) AS total_cost_bn, "
                "round(avg(cost_bn_usd), 2) AS mean_severity_bn, sum(deaths) AS deaths, "
                "CASE WHEN year >= 2015 THEN '2015–2024' WHEN year >= 2000 THEN '2000–2014' ELSE '1980–1999' END AS era "
                "FROM noaa_disasters GROUP BY year ORDER BY year"
            ),
        },
        {
            "name": "cat_by_peril",
            "sql": (
                "SELECT disaster_type, count(*) AS events, round(sum(cost_bn_usd), 1) AS total_cost_bn, "
                "round(median(cost_bn_usd), 2) AS median_cost_bn, round(max(cost_bn_usd), 1) AS max_event_bn, sum(deaths) AS deaths "
                "FROM noaa_disasters GROUP BY 1 ORDER BY total_cost_bn DESC"
            ),
        },
        {
            "name": "schedule_p_comparison",
            "sql": (
                "SELECT 'Private Auto' AS line, origin, round(dev_1 / 1e6, 2) AS paid_lag1_bn, round(actual_ult_lag10 / 1e6, 2) AS actual_ult_bn, round(actual_ult_lag10 / nullif(dev_1, 0), 2) AS dev_factor_1_to_10 FROM tri_ppauto "
                "UNION ALL SELECT 'Workers Comp' AS line, origin, round(dev_1 / 1e6, 2) AS paid_lag1_bn, round(actual_ult_lag10 / 1e6, 2) AS actual_ult_bn, round(actual_ult_lag10 / nullif(dev_1, 0), 2) AS dev_factor_1_to_10 FROM tri_wkcomp "
                "UNION ALL SELECT 'Commercial Auto' AS line, origin, round(dev_1 / 1e6, 2) AS paid_lag1_bn, round(actual_ult_lag10 / 1e6, 2) AS actual_ult_bn, round(actual_ult_lag10 / nullif(dev_1, 0), 2) AS dev_factor_1_to_10 FROM tri_comauto "
                "ORDER BY line, origin"
            ),
        },
    ]

    charts = {
        "cat_annual_frequency": make_chart(
            "bar",
            "U.S. Billion-Dollar Weather Disasters per year (1980–2024)",
            "SELECT year, events, era FROM cat_annual ORDER BY year",
            x="year",
            y="events",
            color="era",
            subtitle="Annual count of disasters above the inflation-adjusted loss threshold",
            source_note=NOTE,
        ),
        "cat_cost_by_peril": make_chart(
            "bar",
            "Cumulative CPI-adjusted catastrophe losses by peril (1980–2024, $B)",
            "SELECT disaster_type, total_cost_bn FROM cat_by_peril",
            x="disaster_type",
            y="total_cost_bn",
            subtitle="Tropical cyclones dominate tail severity; severe storms dominate frequency",
            source_note=NOTE,
        ),
        "cat_severity_boxplot": make_chart(
            "boxplot",
            "Event severity distribution by disaster peril (CPI-adjusted $B)",
            "SELECT disaster_type, cost_bn_usd FROM noaa_disasters WHERE cost_bn_usd <= 100",
            x="disaster_type",
            y="cost_bn_usd",
            subtitle="Heavy right-tail severity across perils (capped at $100B for visual scale)",
            source_note=NOTE,
        ),
        "cat_annual_cost_trend": make_chart(
            "area",
            "Annual CPI-adjusted U.S. catastrophe cost ($B, 1980–2024)",
            "SELECT year, total_cost_bn, era FROM cat_annual ORDER BY year",
            x="year",
            y="total_cost_bn",
            color="era",
            subtitle="Aggregate losses by year and reporting period",
            source_note=NOTE,
        ),
        "tail_development_by_line": make_chart(
            "line",
            "CAS Schedule P 1-to-10 year loss development factor by line of business",
            "SELECT origin, line, dev_factor_1_to_10 FROM schedule_p_comparison ORDER BY origin",
            x="origin",
            y="dev_factor_1_to_10",
            color="line",
            subtitle="Compare paid loss development across insurance lines",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "insurance-cat-reserving": {
            "name": "insurance-cat-reserving",
            "title": "Catastrophe Tail Risk & Multi-Line Schedule P Actuarial Reserving",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Catastrophe Tail & Loss Triangles",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_events",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "2024 Billion-Dollar Events",
                            "sql": "SELECT year, events AS v FROM cat_annual ORDER BY year",
                            "format": {"kind": "number", "decimals": 0},
                        },
                        {
                            "id": "kpi_cost",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "2024 CPI-Adjusted Cat Cost",
                            "sql": "SELECT year, total_cost_bn AS v FROM cat_annual ORDER BY year",
                            "format": {"kind": "currency", "currency": "USD", "decimals": 1, "suffix": " B"},
                        },
                        {
                            "id": "kpi_cum",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Cumulative 1980–2024 Cat Losses",
                            "sql": "SELECT round(sum(cost_bn_usd)/1000.0, 2) AS v FROM noaa_disasters",
                            "format": {"kind": "currency", "currency": "USD", "decimals": 2, "suffix": " T"},
                        },
                        {"id": "t_freq", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "cat_annual_frequency"},
                        {"id": "t_peril", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "cat_cost_by_peril"},
                        {"id": "t_cost", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "cat_annual_cost_trend"},
                        {"id": "t_tail", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "tail_development_by_line"},
                    ],
                },
                {
                    "id": "severity",
                    "title": "Peril Severity Distribution",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_box", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "cat_severity_boxplot"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="insurance-cat-reserving",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    dev_cols = ",".join(f"dev_{i}" for i in range(1, 11))
    # Run ALL 4 native Kalq actuarial reserving engines across all 3 real Schedule P lines!
    reserving = {}
    for line, tbl in [("ppauto", "tri_ppauto"), ("wkcomp", "tri_wkcomp"), ("comauto", "tri_comauto")]:
        cl = kalq_analyze(PROJECT, ["actuarial", "chainladder", tbl, "--columns", dev_cols])
        mk = kalq_analyze(PROJECT, ["actuarial", "mack", tbl, "--columns", dev_cols])
        bf = kalq_analyze(PROJECT, ["actuarial", "bf", tbl, "--columns", dev_cols, "--prior", "prior_ultimate"])
        cc = kalq_analyze(PROJECT, ["actuarial", "capecod", tbl, "--columns", dev_cols, "--premium", "earned_premium"])
        # Actual realized reserve from full 10-year lower triangle (for genuine retrospective backtest!)
        actual_ibnr = kalq_query(
            PROJECT,
            (
                f"SELECT round(sum(actual_ult_lag10 - coalesce(dev_10, dev_9, dev_8, dev_7, dev_6, dev_5, dev_4, dev_3, dev_2, dev_1)), 0) AS actual_ibnr "
                f"FROM {tbl}"
            ),
        )[0]["actual_ibnr"]
        reserving[line] = {
            "actual_realized_ibnr": float(actual_ibnr),
            "chainladder_ibnr": round(sum(cl.get("ibnr") or []), 1),
            "mack_ibnr": round(sum((mk.get("chain_ladder") or {}).get("ibnr") or []), 1),
            "mack_se": round(float(mk.get("total_standard_error", 0.0)), 1),
            "bf_ibnr": round(sum(bf.get("ibnr") or []), 1),
            "capecod_ibnr": round(sum((cc.get("reserves") or {}).get("ibnr") or []), 1),
            "capecod_loss_ratio": round(float(cc.get("loss_ratio", 0.0)), 4),
        }

    era_cat = kalq_query(
        PROJECT,
        "SELECT era, count(*) AS years, round(avg(events), 1) AS avg_events_yr, round(avg(total_cost_bn), 1) AS avg_cost_bn_yr FROM cat_annual GROUP BY 1 ORDER BY min(year)",
    )
    perils = kalq_query(PROJECT, "SELECT * FROM cat_by_peril LIMIT 5")
    fit_sev = kalq_analyze(PROJECT, ["fit-dist", "--table", "noaa_disasters", "--column", "cost_bn_usd", "--distribution", "lognormal"])
    trend_freq = kalq_analyze(PROJECT, ["trend", "--table", "cat_annual", "--x", "year", "--y", "events", "--kind", "exp"])
    # Calibrate annual frequency from the most recent local period.
    frequency = era_cat[-1]["avg_events_yr"]
    mc_cat = kalq_analyze(
        PROJECT,
        ["montecarlo", "--model", "freq * sev", "--dist", f"freq=poisson({frequency})", "--dist", "sev=lognormal(1.6,0.95)", "--n", "5000", "--seed", "20261129"],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "insurance-cat-reserving", PROJECT / "out" / "insurance-cat-reserving.html")

    findings = {
        "noaa_by_era": era_cat,
        "noaa_top_perils": perils,
        "severity_lognormal_fit": fit_sev,
        "event_frequency_exp_trend": trend_freq.get("metadata", {}),
        "cat_aggregate_montecarlo": mc_cat,
        "schedule_p_backtest": reserving,
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    e80 = era_cat[0]
    e15 = era_cat[-1]
    pp = reserving["ppauto"]
    wc = reserving["wkcomp"]
    ca = reserving["comauto"]

    def pct_err(est: float | None, act: float) -> str:
        if est is None or not act:
            return "n/a"
        return f"{100.0*(est-act)/act:+.1f}%"

    report = f"""# Local results

## Verified findings (from Kalq SQL & `kalq analyze actuarial`)

1. **Catastrophe frequency by period:** Average CPI-adjusted billion-dollar events rose from **{e80['avg_events_yr']}/yr (${e80['avg_cost_bn_yr']}B/yr) in {e80['era']}** to **{e15['avg_events_yr']}/yr (${e15['avg_cost_bn_yr']}B/yr) in {e15['era']}**. Top peril by cumulative cost: **{perils[0]['disaster_type']} (${perils[0]['total_cost_bn']:,.1f}B across {perils[0]['events']} events, max ${perils[0]['max_event_bn']}B)**.
2. **Multi-line Schedule P reserving backtest (industry upper triangle at calendar year 1997 vs realized lag-10 IBNR, $ thousands):**
   - **Private Passenger Auto:** Realized IBNR **{pp['actual_realized_ibnr']:,.0f}** | Chain Ladder **{pp['chainladder_ibnr']:,.0f}** ({pct_err(pp['chainladder_ibnr'], pp['actual_realized_ibnr'])}) | Cape Cod **{pp['capecod_ibnr']:,.0f}** ({pct_err(pp['capecod_ibnr'], pp['actual_realized_ibnr'])}) | BF **{pp['bf_ibnr']:,.0f}** ({pct_err(pp['bf_ibnr'], pp['actual_realized_ibnr'])}).
   - **Workers' Compensation (long-tail):** Realized IBNR **{wc['actual_realized_ibnr']:,.0f}** | Chain Ladder **{wc['chainladder_ibnr']:,.0f}** ({pct_err(wc['chainladder_ibnr'], wc['actual_realized_ibnr'])}) | Cape Cod **{wc['capecod_ibnr']:,.0f}** ({pct_err(wc['capecod_ibnr'], wc['actual_realized_ibnr'])}) | BF **{wc['bf_ibnr']:,.0f}** ({pct_err(wc['bf_ibnr'], wc['actual_realized_ibnr'])}).
   - **Commercial Auto:** Realized IBNR **{ca['actual_realized_ibnr']:,.0f}** | Chain Ladder **{ca['chainladder_ibnr']:,.0f}** ({pct_err(ca['chainladder_ibnr'], ca['actual_realized_ibnr'])}) | Cape Cod **{ca['capecod_ibnr']:,.0f}** ({pct_err(ca['capecod_ibnr'], ca['actual_realized_ibnr'])}) | BF **{ca['bf_ibnr']:,.0f}** ({pct_err(ca['bf_ibnr'], ca['actual_realized_ibnr'])}).
3. **Seeded catastrophe tail simulation (`kalq analyze montecarlo`, 5,000 draws):** Compound frequency-severity 95th-percentile annual loss sits at **${float((mc_cat.get('quantiles') or mc_cat).get('p95', 0)):,.1f}B** vs mean **${float(mc_cat.get('mean', 0)):,.1f}B**.

See [source notes](../../data/SOURCES.md) and [machine-readable results](../../golden/findings.json).
"""
    (PROJECT / "out" / "findings.md").write_text(report, encoding="utf-8")
    print(f"insurance-cat-reserving BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B")


if __name__ == "__main__":
    main()
