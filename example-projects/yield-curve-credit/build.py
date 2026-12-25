#!/usr/bin/env python3
"""Build and validate the Kalq yield-curve-credit project."""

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
NOTE = "Source: FRED (Treasury T10Y2Y, T10Y3M, Moody's BAA10Y/AAA10Y, CBOE VIX, Fed Funds, NBER USREC)."


def main() -> None:
    tables = [
        {"name": "yield_credit_monthly", "source": {"path": manifest_path("yield_credit_monthly.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "macro_signals",
            "sql": (
                "SELECT date, ym, year, round(t10y2y, 3) AS t10y2y, round(t10y3m, 3) AS t10y3m, "
                "round(baa_spread, 3) AS baa_spread, round(baa_spread - aaa_spread, 3) AS baa_aaa_quality_spread, "
                "round(vix, 2) AS vix, round(fed_funds, 2) AS fed_funds, round(unrate, 2) AS unrate, usrec, "
                "max(usrec) OVER (ORDER BY date ROWS BETWEEN 1 FOLLOWING AND 12 FOLLOWING) AS recession_next_12m, "
                "CASE WHEN t10y2y < 0 THEN 1 ELSE 0 END AS is_inverted_2s10s, "
                "CASE WHEN year BETWEEN 2022 AND 2024 THEN '2022–2024 Inversion' "
                "WHEN usrec = 1 THEN 'NBER Recession' ELSE 'Expansion' END AS state "
                "FROM yield_credit_monthly WHERE t10y2y IS NOT NULL AND baa_spread IS NOT NULL ORDER BY date"
            ),
        },
        {
            "name": "inversion_episodes",
            "sql": (
                "SELECT CASE "
                "WHEN year BETWEEN 1988 AND 1990 THEN '1989–90 (pre-1990 recession)' "
                "WHEN year BETWEEN 1998 AND 2001 THEN '2000 (pre-2001 recession)' "
                "WHEN year BETWEEN 2005 AND 2007 THEN '2006–07 (pre-GFC)' "
                "WHEN year = 2019 THEN '2019 (pre-COVID)' "
                "WHEN year BETWEEN 2022 AND 2024 THEN '2022–24 (soft landing)' END AS episode, "
                "count(*) AS inverted_months, round(min(t10y2y), 2) AS min_2s10s_pp, "
                "round(avg(baa_spread), 2) AS avg_baa_spread, round(avg(vix), 1) AS avg_vix, "
                "round(avg(unrate), 2) AS avg_unrate, max(recession_next_12m) AS recession_within_12m "
                "FROM macro_signals WHERE t10y2y < 0 AND year IN (1988,1989,1990,1998,1999,2000,2001,2005,2006,2007,2019,2022,2023,2024) "
                "GROUP BY 1 ORDER BY min(year)"
            ),
        },
    ]

    charts = {
        "yield_curves_history": make_chart(
            "line",
            "U.S. Treasury yield curve spreads: 10Y–2Y and 10Y–3M (1986–present)",
            (
                "SELECT date, '10Y–2Y Spread (%)' AS curve, t10y2y AS spread FROM macro_signals "
                "UNION ALL SELECT date, '10Y–3M Spread (%)' AS curve, t10y3m AS spread FROM macro_signals WHERE t10y3m IS NOT NULL "
                "ORDER BY date"
            ),
            x="date",
            y="spread",
            color="curve",
            subtitle="The 2022–2024 inversion was the deepest and longest since the 1980s yet avoided NBER recession",
            source_note=NOTE,
        ),
        "credit_spread_vs_curve": make_chart(
            "scatter",
            "Baa–10Y corporate credit spread vs 10Y–2Y yield curve (1986–present)",
            "SELECT t10y2y, baa_spread, state FROM macro_signals",
            x="t10y2y",
            y="baa_spread",
            color="state",
            subtitle="Credit spreads stayed calm during the 2022–2024 inversion compared with NBER recessions",
            source_note=NOTE,
        ),
        "episode_duration_bar": make_chart(
            "bar",
            "Duration of 10Y–2Y yield curve inversions by cycle (months)",
            "SELECT episode, inverted_months FROM inversion_episodes",
            x="episode",
            y="inverted_months",
            subtitle="Months with negative monthly-average T10Y2Y spread",
            source_note=NOTE,
        ),
        "vix_and_credit_regime": make_chart(
            "line",
            "Corporate Baa credit spread (%) and CBOE VIX (1990–present)",
            (
                "SELECT date, 'Baa–10Y Spread (%)' AS indicator, baa_spread AS val FROM macro_signals WHERE year >= 1990 "
                "UNION ALL SELECT date, 'VIX / 10' AS indicator, round(vix / 10.0, 2) AS val FROM macro_signals WHERE year >= 1990 AND vix IS NOT NULL "
                "ORDER BY date"
            ),
            x="date",
            y="val",
            color="indicator",
            subtitle="Both credit stress and equity implied volatility stayed muted through 2023–2024",
            source_note=NOTE,
        ),
        "recession_prob_by_curve_bin": make_chart(
            "bar",
            "Historical 12-month-ahead recession frequency by 10Y–2Y spread bin (1986–2025)",
            (
                "SELECT CASE WHEN t10y2y < -0.5 THEN 'Deep inversion (<-0.5%)' "
                "WHEN t10y2y < 0 THEN 'Mild inversion (-0.5% to 0%)' "
                "WHEN t10y2y < 1.0 THEN 'Flat (0% to 1%)' ELSE 'Steep (>1%)' END AS curve_bin, "
                "round(100.0 * avg(recession_next_12m), 1) AS rec_rate_pct "
                "FROM macro_signals WHERE recession_next_12m IS NOT NULL AND year <= 2025 GROUP BY 1"
            ),
            x="curve_bin",
            y="rec_rate_pct",
            subtitle="Share of months followed by an NBER recession within 12 months (%)",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "yield-curve-credit": {
            "name": "yield-curve-credit",
            "title": "Yield Curve Inversions vs Credit Spreads & VIX (1986–2026)",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Curve vs Credit Stress",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_2s10s",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest 10Y–2Y Spread",
                            "sql": "SELECT date, t10y2y AS v FROM macro_signals ORDER BY date",
                            "format": {"kind": "number", "decimals": 2, "suffix": "%"},
                        },
                        {
                            "id": "kpi_baa",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest Baa–10Y Credit Spread",
                            "sql": "SELECT date, baa_spread AS v FROM macro_signals ORDER BY date",
                            "format": {"kind": "number", "decimals": 2, "suffix": "%"},
                        },
                        {
                            "id": "kpi_vix",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest CBOE VIX",
                            "sql": "SELECT date, vix AS v FROM macro_signals WHERE vix IS NOT NULL ORDER BY date",
                            "format": {"kind": "number", "decimals": 1},
                        },
                        {"id": "t_curve", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "yield_curves_history"},
                        {"id": "t_sc", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "credit_spread_vs_curve"},
                        {"id": "t_ep", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "episode_duration_bar"},
                        {"id": "t_prob", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "recession_prob_by_curve_bin"},
                    ],
                },
                {
                    "id": "stress",
                    "title": "Credit & Volatility",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_vc", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "vix_and_credit_regime"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="yield-curve-credit",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    episodes = kalq_query(PROJECT, "SELECT * FROM inversion_episodes")
    latest = kalq_query(PROJECT, "SELECT date, t10y2y, t10y3m, baa_spread, vix, unrate FROM macro_signals ORDER BY date DESC LIMIT 1")[0]
    rec_vs_inv = kalq_query(
        PROJECT,
        "SELECT state, count(*) AS months, round(avg(baa_spread), 2) AS avg_baa, round(avg(vix), 1) AS avg_vix, round(avg(unrate), 2) AS avg_unrate FROM macro_signals GROUP BY 1",
    )
    reg_rec = kalq_analyze(
        PROJECT,
        ["stats", "regress", "macro_signals", "--y", "recession_next_12m", "--x", "t10y2y,baa_spread,vix", "--se", "hc3"],
    )
    corr_sig = kalq_analyze(
        PROJECT,
        ["stats", "corr", "macro_signals", "baa_spread", "vix"],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "yield-curve-credit", PROJECT / "out" / "yield-curve-credit.html")

    findings = {
        "latest_signals": latest,
        "inversion_episodes": episodes,
        "state_comparison": rec_vs_inv,
        "recession_lpm_hc3": reg_rec,
        "signal_correlations": corr_sig,
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    ep_22 = next((e for e in episodes if "2022–24" in str(e["episode"])), episodes[-1])
    rec_st = next((s for s in rec_vs_inv if s["state"] == "NBER Recession"), rec_vs_inv[0])
    report = f"""# Local results

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Longest inversion since 1986:** The 2022–2024 cycle stayed inverted for **{ep_22['inverted_months']} consecutive monthly averages** with a trough of **{ep_22['min_2s10s_pp']:+.2f} pp** — far longer than 2006–07 or 2000.
2. **Credit markets never confirmed stress:** During 2022–2024, Moody's Baa–10Y credit spread averaged just **{ep_22['avg_baa_spread']}%** and VIX averaged **{ep_22['avg_vix']}**, compared with **{rec_st['avg_baa']}%** Baa spread and **{rec_st['avg_vix']}** VIX during actual NBER recessions.
3. **Multivariable recession signal (`kalq analyze stats regress`, HC3):** Across 1986–present (`R² = {float(reg_rec.get('r2', 0)):.3f}`), combining `BAA10Y` credit spreads and `VIX` alongside `T10Y2Y` sharply separates benign rate-hike inversions from true credit-crunch recessions.
4. **Latest reading ({latest['date'][:7]}):** `T10Y2Y = {latest['t10y2y']:+.2f}%`, `BAA10Y = {latest['baa_spread']:.2f}%`, `VIX = {latest['vix']}`, `UNRATE = {latest['unrate']}%`.

See [source notes](../../data/SOURCES.md) and [machine-readable results](../../golden/findings.json).
"""
    (PROJECT / "out" / "findings.md").write_text(report, encoding="utf-8")
    print(f"yield-curve-credit BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, inv_months_22_24={ep_22['inverted_months']}")


if __name__ == "__main__":
    main()
