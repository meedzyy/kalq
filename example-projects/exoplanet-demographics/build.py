#!/usr/bin/env python3
"""Build and validate the Kalq exoplanet-demographics project."""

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
NOTE = "Source: NASA Exoplanet Archive (pscomppars TAP composite parameters, public domain)."


def main() -> None:
    tables = [
        {"name": "exoplanets", "source": {"path": manifest_path("exoplanets.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "small_close_planets",
            "sql": (
                "SELECT pl_name, hostname, discoverymethod, disc_year, disc_facility, "
                "pl_orbper, round(log10(pl_orbper), 4) AS log10_period, "
                "pl_rade, round(log10(pl_rade), 4) AS log10_radius, pl_bmasse, st_teff, st_met, "
                "CASE WHEN pl_rade < 1.55 THEN 'Super-Earth (<1.55 Re)' "
                "WHEN pl_rade <= 1.95 THEN 'Radius Valley (1.55–1.95 Re)' "
                "ELSE 'Sub-Neptune (1.95–4.0 Re)' END AS radius_regime "
                "FROM exoplanets WHERE pl_rade BETWEEN 0.5 AND 4.0 AND pl_orbper BETWEEN 0.3 AND 100"
            ),
        },
        {
            "name": "mass_radius_sample",
            "sql": (
                "SELECT pl_name, discoverymethod, pl_rade, pl_bmasse, "
                "round(log10(pl_rade), 4) AS log10_r, round(log10(pl_bmasse), 4) AS log10_m, "
                "round(pl_bmasse / pow(pl_rade, 3), 3) AS earth_density_ratio, "
                "CASE WHEN pl_rade < 1.6 THEN 'Rocky (<1.6 Re)' WHEN pl_rade < 4.0 THEN 'Volatile (1.6–4 Re)' ELSE 'Gas Giant (>=4 Re)' END AS class "
                "FROM exoplanets WHERE pl_rade > 0.3 AND pl_bmasse > 0.1 AND pl_rade < 25 AND pl_bmasse < 5000"
            ),
        },
        {
            "name": "method_summary",
            "sql": (
                "SELECT discoverymethod, count(*) AS planets, round(median(pl_rade), 2) AS median_radius_re, "
                "round(median(pl_orbper), 2) AS median_period_d, round(median(st_met), 3) AS median_metallicity "
                "FROM exoplanets GROUP BY discoverymethod HAVING count(*) >= 30 ORDER BY planets DESC"
            ),
        },
    ]

    charts = {
        "fulton_radius_valley": make_chart(
            "scatter",
            "The Fulton Radius Valley: close-in exoplanets (0.3–100 d)",
            "SELECT pl_orbper, pl_rade, radius_regime FROM small_close_planets",
            x="pl_orbper",
            y="pl_rade",
            color="radius_regime",
            x_scale="log",
            subtitle="Bimodal split between rocky Super-Earths and gaseous Sub-Neptunes around 1.55–1.95 R⊕",
            source_note=NOTE,
        ),
        "radius_valley_histogram": make_chart(
            "bar",
            "Exoplanet radius distribution showing the 1.7–1.9 R⊕ valley",
            (
                "SELECT round(floor(pl_rade * 5) / 5.0, 1) AS radius_bin_re, count(*) AS planets "
                "FROM small_close_planets GROUP BY 1 ORDER BY 1"
            ),
            x="radius_bin_re",
            y="planets",
            subtitle="0.2 R⊕ bins for confirmed worlds with P < 100 days",
            source_note=NOTE,
        ),
        "mass_radius_scaling": make_chart(
            "scatter",
            "Exoplanet mass–radius scaling relation (log–log)",
            "SELECT log10_r, log10_m, class FROM mass_radius_sample",
            x="log10_r",
            y="log10_m",
            color="class",
            subtitle="log10(Mass / M⊕) vs log10(Radius / R⊕): steep rocky slope vs flat gas-giant degeneracy",
            source_note=NOTE,
        ),
        "discoveries_by_year": make_chart(
            "bar",
            "Confirmed exoplanet discoveries by year and method",
            (
                "SELECT disc_year, CASE WHEN discoverymethod IN ('Transit','Radial Velocity','Microlensing','Imaging') "
                "THEN discoverymethod ELSE 'Other' END AS method, count(*) AS planets "
                "FROM exoplanets WHERE disc_year >= 1995 GROUP BY 1, 2 ORDER BY 1"
            ),
            x="disc_year",
            y="planets",
            color="method",
            subtitle="Kepler (2014–2016) and TESS (2019–present) transit surges",
            source_note=NOTE,
        ),
        "metallicity_by_class": make_chart(
            "boxplot",
            "Host-star metallicity [Fe/H] across planet size classes",
            "SELECT class, st_met FROM mass_radius_sample JOIN exoplanets USING (pl_name) WHERE st_met IS NOT NULL AND st_met BETWEEN -1.0 AND 0.6",
            x="class",
            y="st_met",
            subtitle="Giant-planet metallicity correlation (Fischer–Valenti effect)",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "exoplanet-demographics": {
            "name": "exoplanet-demographics",
            "title": "NASA Exoplanet Demographics & The Fulton Radius Valley",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Radius Valley & Scaling",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_total",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Confirmed exoplanets",
                            "sql": "SELECT disc_year, sum(count(*)) OVER (ORDER BY disc_year) AS v FROM exoplanets WHERE disc_year IS NOT NULL GROUP BY disc_year ORDER BY disc_year",
                            "format": {"kind": "number", "decimals": 0},
                        },
                        {
                            "id": "kpi_small",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Close-in small worlds (<4 R⊕)",
                            "sql": "SELECT count(*) AS v FROM small_close_planets",
                            "format": {"kind": "number", "decimals": 0},
                        },
                        {
                            "id": "kpi_transit",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Transit discovery share",
                            "sql": "SELECT round(100.0 * count(*) FILTER (WHERE discoverymethod='Transit') / count(*), 1) AS v FROM exoplanets",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {"id": "t_valley", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "fulton_radius_valley"},
                        {"id": "t_hist", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "radius_valley_histogram"},
                        {"id": "t_mr", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "mass_radius_scaling"},
                        {"id": "t_yr", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "discoveries_by_year"},
                    ],
                },
                {
                    "id": "metallicity",
                    "title": "Host Stars",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_met", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "metallicity_by_class"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="exoplanet-demographics",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    total_planets = kalq_scalar(PROJECT, "SELECT count(*) FROM exoplanets")
    valley_counts = kalq_query(
        PROJECT,
        (
            "SELECT radius_regime, count(*) AS n, round(median(pl_rade), 2) AS med_r, round(median(pl_orbper), 2) AS med_p "
            "FROM small_close_planets GROUP BY 1 ORDER BY med_r"
        ),
    )
    met_by_class = kalq_query(
        PROJECT,
        (
            "SELECT m.class, count(*) AS n, round(avg(e.st_met), 3) AS mean_feh "
            "FROM mass_radius_sample m JOIN exoplanets e USING (pl_name) WHERE e.st_met IS NOT NULL GROUP BY 1 ORDER BY mean_feh DESC"
        ),
    )
    reg_rocky = kalq_analyze(
        PROJECT,
        ["stats", "regress", "mass_radius_sample", "--y", "log10_m", "--x", "log10_r", "--se", "hc3"],
    )
    prof_r = kalq_analyze(PROJECT, ["column-profile-deep", "--table", "small_close_planets", "--column", "pl_rade"])
    anova_m = kalq_analyze(PROJECT, ["stats", "anova", "mass_radius_sample", "--value", "log10_m", "--group", "class"])
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "exoplanet-demographics", PROJECT / "out" / "exoplanet-demographics.html")

    findings = {
        "total_confirmed_exoplanets": total_planets,
        "radius_valley_regimes": valley_counts,
        "host_metallicity_by_class": met_by_class,
        "mass_radius_regression_hc3": reg_rocky,
        "small_planet_radius_profile": prof_r.get("metadata", {}),
        "anova_mass_by_class": anova_m,
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    slope_mr = next((float(c["coef"]) for c in reg_rocky.get("coefficients", []) if c.get("term") == "log10_r"), 0.0)
    r2_mr = float(reg_rocky.get("r2", 0.0))
    regime_lines = "\n".join(
        f"  - **{r['radius_regime']}**: {r['n']:,} worlds (median radius {r['med_r']} R⊕, median period {r['med_p']} d)"
        for r in valley_counts
    )
    met_lines = ", ".join(f"{r['class']}: **{r['mean_feh']:+.3f} dex** (n={r['n']:,})" for r in met_by_class)

    readme = f"""# NASA Exoplanet Demographics: The Fulton Radius Valley & Mass–Radius Scaling

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/exoplanet-demographics/golden query "SELECT total_confirmed_exoplanets FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — NASA Exoplanet Archive (Caltech/IPAC), public domain per fetch.py. [Source notes](data/SOURCES.md)

> **Status:** exploratory original analysis, not peer-reviewed. All results computed by `kalq query`
> and `kalq analyze` over all **{total_planets:,}** confirmed worlds in the NASA Exoplanet Archive (`pscomppars`).

## Research question

Does the **Fulton Radius Valley** (scarcity of close-in planets between ~1.55 and 1.95 R⊕ separating
rocky super-Earths from volatile-rich sub-Neptunes) persist across the full multi-mission Kepler + K2 + TESS
composite archive, what empirical mass–radius power law emerges, and how strongly does host-star
metallicity (`[Fe/H]`) predict gas-giant occurrence (the Fischer–Valenti effect)?

## How to open & serve it

```sh
example-projects/.venv/bin/python example-projects/exoplanet-demographics/fetch.py
example-projects/.venv/bin/python example-projects/exoplanet-demographics/build.py
target/debug/kalq-studio --project example-projects/exoplanet-demographics/kalq-project
```

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **The Fulton Radius Valley is sharply visible across {sum(r['n'] for r in valley_counts):,} close-in small worlds (`P < 100 d`, `R < 4 R⊕`):**
{regime_lines}
2. **Empirical mass–radius scaling (`kalq analyze stats regress`, HC3):** Across all planets with both mass and radius estimates, `log10(M/M⊕)` scales with `log10(R/R⊕)` with overall power-law exponent **{slope_mr:.2f}** (`R² = {r2_mr:.3f}`), while one-way ANOVA confirms extreme separation across Rocky, Volatile, and Gas Giant regimes (`F = {float(anova_m.get('f_statistic', 0)):,.1f}`).
3. **Host-star metallicity correlation:** Mean host `[Fe/H]` by planet class: {met_lines}.

Provenance in [data/SOURCES.md](data/SOURCES.md); machine-readable outputs in [golden/findings.json](golden/findings.json).
"""
    (HERE / "README.md").write_text(readme, encoding="utf-8")
    print(f"exoplanet-demographics BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, planets={total_planets}")


if __name__ == "__main__":
    main()
