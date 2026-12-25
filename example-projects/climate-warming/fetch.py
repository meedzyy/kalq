#!/usr/bin/env python3
"""Fetch NASA GISTEMP v4 temperature anomalies and NOAA Mauna Loa CO2."""

from __future__ import annotations

import io
import sys
from pathlib import Path

import pandas as pd

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from kalq_showcase import fetch_cached, raw_dir, write_parquet, write_sources_md

RAW = raw_dir(HERE)  # kalq-project/data/raw: inside the project, readable by project SQL
CACHE = HERE / "data" / "cache"

SOURCES = [
    ("gistemp_global", "https://data.giss.nasa.gov/gistemp/tabledata_v4/GLB.Ts+dSST.csv", "NASA GISS", "Public domain (US Gov)"),
    ("gistemp_nh", "https://data.giss.nasa.gov/gistemp/tabledata_v4/NH.Ts+dSST.csv", "NASA GISS", "Public domain (US Gov)"),
    ("gistemp_sh", "https://data.giss.nasa.gov/gistemp/tabledata_v4/SH.Ts+dSST.csv", "NASA GISS", "Public domain (US Gov)"),
    ("gistemp_zonal", "https://data.giss.nasa.gov/gistemp/tabledata_v4/ZonAnn.Ts+dSST.csv", "NASA GISS", "Public domain (US Gov)"),
    ("maunaloa_co2", "https://gml.noaa.gov/webdata/ccgg/trends/co2/co2_mm_mlo.csv", "NOAA GML", "Public domain (US Gov)"),
]

MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]


def parse_gistemp_monthly(raw: bytes, series_name: str) -> pd.DataFrame:
    text = raw.decode("utf-8", errors="replace")
    df = pd.read_csv(io.StringIO(text), skiprows=1, na_values=["***", "****"])
    df = df.rename(columns={"Year": "year"})
    df["year"] = pd.to_numeric(df["year"], errors="coerce")
    df = df.dropna(subset=["year"])
    df["year"] = df["year"].astype(int)
    rows = []
    for _, r in df.iterrows():
        y = int(r["year"])
        for m_idx, m_name in enumerate(MONTHS, start=1):
            val = pd.to_numeric(r.get(m_name), errors="coerce")
            if pd.notna(val):
                rows.append(
                    {
                        "series": series_name,
                        "year": y,
                        "month": m_idx,
                        "date": f"{y:04d}-{m_idx:02d}-01",
                        "anomaly_c": float(val),
                    }
                )
    return pd.DataFrame(rows)


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    monthly_parts = []
    zonal_df = None
    co2_df = None

    for name, url, provider, licence in SOURCES:
        raw, meta = fetch_cached(url, CACHE / f"{name}.csv.gz")
        meta.update({"name": name, "provider": provider, "licence": licence})
        prov.append(meta)

        if name.startswith("gistemp_") and name != "gistemp_zonal":
            label = {"gistemp_global": "Global", "gistemp_nh": "Northern Hemisphere", "gistemp_sh": "Southern Hemisphere"}[name]
            monthly_parts.append(parse_gistemp_monthly(raw, label))
        elif name == "gistemp_zonal":
            z = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")), na_values=["***", "****"])
            z = z.rename(columns={"Year": "year"})
            z["year"] = pd.to_numeric(z["year"], errors="coerce").astype("Int64")
            z = z.dropna(subset=["year"]).copy()
            z["year"] = z["year"].astype(int)
            zonal_df = z.melt(id_vars=["year"], var_name="zone", value_name="anomaly_c")
            zonal_df["anomaly_c"] = pd.to_numeric(zonal_df["anomaly_c"], errors="coerce")
            zonal_df = zonal_df.dropna(subset=["anomaly_c"])
        elif name == "maunaloa_co2":
            lines = [ln for ln in raw.decode("utf-8", errors="replace").splitlines() if not ln.startswith("#")]
            c = pd.read_csv(io.StringIO("\n".join(lines)))
            c = c.rename(columns={"average": "co2_ppm", "deseasonalized": "co2_deseason"})
            c["year"] = c["year"].astype(int)
            c["month"] = c["month"].astype(int)
            c["date"] = [f"{y:04d}-{m:02d}-01" for y, m in zip(c["year"], c["month"])]
            for col in ("co2_ppm", "co2_deseason"):
                c[col] = pd.to_numeric(c[col], errors="coerce")
                c.loc[c[col] < 0, col] = float("nan")
            co2_df = c[["year", "month", "date", "co2_ppm", "co2_deseason"]].dropna(subset=["co2_ppm"])

    monthly = pd.concat(monthly_parts, ignore_index=True)
    n_m = write_parquet(monthly, RAW / "gistemp_monthly.parquet")
    n_z = write_parquet(zonal_df, RAW / "gistemp_zonal.parquet")
    n_c = write_parquet(co2_df, RAW / "maunaloa_co2.parquet")
    write_sources_md(HERE / "data" / "SOURCES.md", "Global Surface Warming Acceleration (1880–2026)", prov)
    print(f"climate-warming: monthly={n_m}, zonal={n_z}, co2={n_c}")


if __name__ == "__main__":
    main()
