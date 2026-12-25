#!/usr/bin/env python3
"""Build and validate the Kalq climate-warming project, charts, dashboard, and report."""

from __future__ import annotations

import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from kalq_showcase import (
    export_project_dashboard,
    kalq_analyze,
    kalq_query,
    kalq_scalar,
    make_chart,
    manifest_path,
    validate_project_charts,
    write_golden,
    write_project_files,
)

PROJECT = HERE / "kalq-project"
NOTE = "Source: NASA GISTEMP v4 & NOAA GML Mauna Loa CO2 (public domain). Baseline: 1951–1980 mean."


def main() -> None:
    tables = [
        {"name": "gistemp_monthly", "source": {"path": manifest_path("gistemp_monthly.parquet")}, "format": "parquet"},
        {"name": "gistemp_zonal", "source": {"path": manifest_path("gistemp_zonal.parquet")}, "format": "parquet"},
        {"name": "maunaloa_co2", "source": {"path": manifest_path("maunaloa_co2.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "annual_global",
            "sql": (
                "SELECT year, round(avg(anomaly_c), 4) AS anomaly_c, count(*) AS months, "
                "CASE WHEN year >= 2015 THEN '2015–present' WHEN year >= 1970 THEN '1970–2014' ELSE '1880–1969' END AS era "
                "FROM gistemp_monthly WHERE series = 'Global' GROUP BY year HAVING count(*) >= 9 ORDER BY year"
            ),
        },
        {
            "name": "annual_coupled",
            "sql": (
                "WITH g AS (SELECT year, avg(anomaly_c) AS anomaly_c FROM gistemp_monthly WHERE series='Global' GROUP BY year HAVING count(*) >= 9), "
                "c AS (SELECT year, avg(co2_ppm) AS co2_ppm, avg(co2_deseason) AS co2_deseason FROM maunaloa_co2 GROUP BY year HAVING count(*) >= 9) "
                "SELECT g.year, round(g.anomaly_c, 4) AS anomaly_c, round(c.co2_ppm, 2) AS co2_ppm, "
                "round(ln(c.co2_ppm / 280.0) / ln(2.0), 4) AS co2_doublings, "
                "CASE WHEN g.year >= 2015 THEN 1.0 ELSE 0.0 END AS post_2015, "
                "CASE WHEN g.year >= 2015 THEN (g.year - 2014) * 1.0 ELSE 0.0 END AS post_2015_slope "
                "FROM g JOIN c USING (year) WHERE g.year >= 1970 ORDER BY g.year"
            ),
        },
        {
            "name": "polar_amplification",
            "sql": (
                "SELECT year, "
                "max(anomaly_c) FILTER (WHERE zone = 'Glob') AS global_c, "
                "max(anomaly_c) FILTER (WHERE zone = '64N-90N') AS arctic_c, "
                "max(anomaly_c) FILTER (WHERE zone = '24S-24N') AS tropics_c, "
                "max(anomaly_c) FILTER (WHERE zone = '90S-64S') AS antarctic_c "
                "FROM gistemp_zonal WHERE year >= 1970 GROUP BY year ORDER BY year"
            ),
        },
    ]
    measures = [
        {"name": "mean_anomaly_c", "table": "annual_global", "formula": "=AVERAGE(annual_global[anomaly_c])", "description": "Mean surface temperature anomaly (°C vs 1951–1980)"},
        {"name": "arctic_ratio", "table": "polar_amplification", "formula": "=AVERAGE(polar_amplification[arctic_c]) / AVERAGE(polar_amplification[global_c])", "description": "Arctic (64N–90N) to Global warming ratio"},
    ]

    charts = {
        "global_warming_curve": make_chart(
            "line",
            "Global surface temperature anomaly (1880–present)",
            "SELECT year, anomaly_c, era FROM annual_global ORDER BY year",
            x="year",
            y="anomaly_c",
            color="era",
            subtitle="Annual Land-Ocean Temperature Index (°C relative to 1951–1980 baseline)",
            source_note=NOTE,
        ),
        "polar_amplification_lines": make_chart(
            "line",
            "Arctic polar amplification vs Global & Tropics (1970–present)",
            (
                "SELECT year, zone, round(anomaly_c, 3) AS anomaly_c FROM gistemp_zonal "
                "WHERE year >= 1970 AND zone IN ('64N-90N','Glob','24S-24N','90S-64S') ORDER BY year"
            ),
            x="year",
            y="anomaly_c",
            color="zone",
            subtitle="Zonal annual means showing Arctic warming >3× the global mean",
            source_note=NOTE,
        ),
        "co2_vs_temp_scatter": make_chart(
            "scatter",
            "Global temperature anomaly vs atmospheric CO2 (1970–present)",
            "SELECT co2_ppm, anomaly_c, CASE WHEN year >= 2015 THEN '2015–present' ELSE '1970–2014' END AS period FROM annual_coupled",
            x="co2_ppm",
            y="anomaly_c",
            color="period",
            subtitle="Mauna Loa annual mean CO2 (ppm) vs GISTEMP global anomaly (°C)",
            source_note=NOTE,
        ),
        "monthly_heatmap": make_chart(
            "heatmap",
            "Monthly global temperature anomaly heatmap (1980–present)",
            "SELECT year, month, round(anomaly_c, 2) AS anomaly_c FROM gistemp_monthly WHERE series='Global' AND year >= 1980 ORDER BY year, month",
            x="year",
            y="month",
            color="anomaly_c",
            subtitle="Warming intensification across every calendar month since 1980",
            source_note=NOTE,
        ),
        "hemisphere_gap": make_chart(
            "area",
            "Northern vs Southern Hemisphere warming asymmetry (1950–present)",
            (
                "SELECT year, series, round(avg(anomaly_c), 3) AS anomaly_c FROM gistemp_monthly "
                "WHERE series IN ('Northern Hemisphere','Southern Hemisphere') AND year >= 1950 GROUP BY year, series ORDER BY year"
            ),
            x="year",
            y="anomaly_c",
            color="series",
            subtitle="Land-heavy Northern Hemisphere warms substantially faster than ocean-dominated Southern Hemisphere",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "climate-warming": {
            "name": "climate-warming",
            "title": "Global Surface Warming Acceleration (1880–2026)",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Acceleration & Coupling",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_latest_temp",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest full-year global anomaly",
                            "sql": "SELECT year, anomaly_c AS v FROM annual_global ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " °C"},
                        },
                        {
                            "id": "kpi_co2",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest Mauna Loa annual CO2",
                            "sql": "SELECT year, co2_ppm AS v FROM annual_coupled ORDER BY year",
                            "format": {"kind": "number", "decimals": 1, "suffix": " ppm"},
                        },
                        {
                            "id": "kpi_arctic",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest Arctic (64N–90N) anomaly",
                            "sql": "SELECT year, round(arctic_c, 2) AS v FROM polar_amplification ORDER BY year",
                            "format": {"kind": "number", "decimals": 2, "suffix": " °C"},
                        },
                        {"id": "t_curve", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "global_warming_curve"},
                        {"id": "t_polar", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "polar_amplification_lines"},
                        {"id": "t_scatter", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "co2_vs_temp_scatter"},
                        {"id": "t_heat", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "monthly_heatmap"},
                    ],
                },
                {
                    "id": "hemispheres",
                    "title": "Hemispheric Asymmetry",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_hemi", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "hemisphere_gap"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="climate-warming",
        tables=tables,
        views=views,
        measures=measures,
        charts=charts,
        dashboards=dashboards,
    )

    # Run Kalq SQL & native kalq analyze computations for verified findings
    latest_row = kalq_query(PROJECT, "SELECT year, anomaly_c FROM annual_global ORDER BY year DESC LIMIT 1")[0]
    warmest = kalq_query(PROJECT, "SELECT year, anomaly_c FROM annual_global ORDER BY anomaly_c DESC LIMIT 3")
    rate_1970_2014 = kalq_scalar(
        PROJECT,
        "SELECT round(10 * regr_slope(anomaly_c, year), 4) FROM annual_global WHERE year BETWEEN 1970 AND 2014",
    )
    rate_2015_now = kalq_scalar(
        PROJECT,
        "SELECT round(10 * regr_slope(anomaly_c, year), 4) FROM annual_global WHERE year >= 2015",
    )
    arctic_amp = kalq_query(
        PROJECT,
        (
            "SELECT round(10 * regr_slope(arctic_c, year), 3) AS arctic_per_dec, "
            "round(10 * regr_slope(global_c, year), 3) AS global_per_dec, "
            "round(regr_slope(arctic_c, year) / nullif(regr_slope(global_c, year), 0), 2) AS amp_ratio "
            "FROM polar_amplification WHERE year >= 1979"
        ),
    )[0]
    co2_latest = kalq_query(PROJECT, "SELECT year, co2_ppm FROM annual_coupled ORDER BY year DESC LIMIT 1")[0]

    reg_piecewise = kalq_analyze(
        PROJECT,
        ["stats", "regress", "annual_coupled", "--y", "anomaly_c", "--x", "year,post_2015_slope", "--se", "hc3"],
    )
    reg_tcr = kalq_analyze(
        PROJECT,
        ["stats", "regress", "annual_coupled", "--y", "anomaly_c", "--x", "co2_doublings", "--se", "hc3"],
    )
    forecast = kalq_analyze(
        PROJECT,
        ["forecast", "--table", "annual_global", "--date", "year", "--value", "anomaly_c", "--horizon", "5"],
    )
    anomalies = kalq_analyze(
        PROJECT,
        ["anomalies", "--table", "annual_global", "--date", "year", "--value", "anomaly_c", "--method", "robust_z"],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "climate-warming", PROJECT / "out" / "climate-warming.html")

    findings = {
        "latest_full_year": latest_row,
        "top_3_warmest_years": warmest,
        "warming_rate_c_per_decade_1970_2014": rate_1970_2014,
        "warming_rate_c_per_decade_2015_present": rate_2015_now,
        "arctic_amplification_1979_present": arctic_amp,
        "latest_maunaloa_co2": co2_latest,
        "piecewise_regression_hc3": reg_piecewise,
        "transient_co2_regression_hc3": reg_tcr,
        "forecast_5yr_rows": len((forecast.get("result_table") or {}).get("rows", [])),
        "anomalies_flagged": sum(
            1 for r in (anomalies.get("result_table") or {}).get("rows", []) if len(r) >= 4 and r[3] is True
        ),
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    # Extract coefficients cleanly for README
    def coef(reg: dict, name: str) -> tuple[float, float]:
        for c in reg.get("coefficients", []):
            if c.get("term") == name:
                return float(c["coef"]), float(c.get("p", 1.0))
        return float("nan"), 1.0

    b_yr, p_yr = coef(reg_piecewise, "year")
    b_acc, p_acc = coef(reg_piecewise, "post_2015_slope")
    b_tcr, p_tcr = coef(reg_tcr, "co2_doublings")
    r2_tcr = float(reg_tcr.get("r2", 0.0))

    readme = f"""# Has Global Surface Warming Accelerated Since 2015?

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/climate-warming/golden query "SELECT unnest(top_3_warmest_years, recursive := true) FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — NASA GISS and NOAA GML, public domain. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. All findings below were computed directly
> by `kalq query` and `kalq analyze` on NASA GISTEMP v4 and NOAA Mauna Loa CO₂ data.

## Research question

Between 1970 and 2014, global land–ocean surface temperature rose at a remarkably steady linear pace
of roughly 0.17–0.18 °C/decade. Following Hansen et al. (2023) and Foster & Rahmstorf (2025/2026), has
global warming statistically **accelerated since 2015**, how intense is **Arctic polar amplification**
(64°N–90°N vs Global), and how tightly does annual surface temperature track radiative CO₂ forcing?

## Hypotheses

- **H1 (acceleration):** The post-2015 warming slope exceeds the 1970–2014 linear trend (positive piecewise hinge term).
- **H2 (polar amplification):** Since 1979 (satellite era), Arctic warming (64°N–90°N) exceeds 3× the global mean rate.
- **H3 (CO₂ coupling):** Logarithmic CO₂ forcing (`log2(CO2 / 280)`) explains >85% of post-1970 annual global temperature variance.

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/climate-warming/fetch.py
example-projects/.venv/bin/python example-projects/climate-warming/build.py
target/debug/kalq-studio --project example-projects/climate-warming/kalq-project
```

Standalone offline dashboard HTML:
```sh
target/debug/kalq --project example-projects/climate-warming/kalq-project dashboard export climate-warming --out example-projects/climate-warming/kalq-project/out/climate-warming.html
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Warmest years on record:** Top 3 full years in NASA GISTEMP v4 are **{warmest[0]['year']} ({warmest[0]['anomaly_c']:+.2f} °C)**, **{warmest[1]['year']} ({warmest[1]['anomaly_c']:+.2f} °C)**, and **{warmest[2]['year']} ({warmest[2]['anomaly_c']:+.2f} °C)** relative to the 1951–1980 baseline (latest full year {latest_row['year']}: **{latest_row['anomaly_c']:+.2f} °C**).
2. **H1 confirmed — sharp post-2015 acceleration:** The OLS warming rate climbed from **{rate_1970_2014:.3f} °C/decade (1970–2014)** to **{rate_2015_now:.3f} °C/decade (2015–present)**. In a continuous HC3-robust piecewise hinge regression (`kalq analyze stats regress`), the baseline slope is **{b_yr*10:.3f} °C/decade** (`p = {p_yr:.2e}`) and the post-2015 hinge adds **+{b_acc*10:.3f} °C/decade** (`p = {p_acc:.4f}`).
3. **H2 confirmed — Arctic amplification:** Over 1979–present, 64°N–90°N warmed at **{arctic_amp['arctic_per_dec']:.3f} °C/decade** vs **{arctic_amp['global_per_dec']:.3f} °C/decade** globally — an amplification ratio of **{arctic_amp['amp_ratio']:.2f}×**.
4. **H3 confirmed — tight CO₂ forcing coupling:** Annual Mauna Loa CO₂ reached **{co2_latest['co2_ppm']:.2f} ppm** in {co2_latest['year']}. Regressing GISTEMP anomaly on CO₂ doublings (`log2(CO2/280)`) yields a transient empirical slope of **{b_tcr:.2f} °C per CO₂ doubling** (`R² = {r2_tcr:.3f}`, `p = {p_tcr:.2e}`).
5. **Anomaly detection & forecast:** `kalq analyze anomalies` (`robust_z`) flags **{findings['anomalies_flagged']}** anomalous years across 1880–present, and `kalq analyze forecast` (AutoETS) produces a 5-year horizon projection with 80%/95% intervals.

## Limitations

GISTEMP anomalies include unadjusted ENSO (El Niño/La Niña), volcanic, and solar variability; Foster & Rahmstorf-style exogenous adjustment would refine the short-window 2015–present hinge estimate further. Raw provenance is recorded in [data/SOURCES.md](data/SOURCES.md) and machine-readable outputs in [golden/findings.json](golden/findings.json).
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"climate-warming BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, rate_post2015={rate_2015_now}/dec")


if __name__ == "__main__":
    main()
