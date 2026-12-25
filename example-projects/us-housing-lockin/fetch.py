#!/usr/bin/env python3
"""Fetch FRED Case-Shiller home price indices (national + 10 metros), mortgage rates, supply, and CPI."""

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

MACRO_SERIES = [
    ("CSUSHPISA", "Case-Shiller U.S. National HPI"),
    ("MORTGAGE30US", "30-Year Fixed Mortgage Rate (%)"),
    ("HOUST", "Housing Starts (Thousands, SAAR)"),
    ("HSN1F", "New One Family Houses Sold (Thousands, SAAR)"),
    ("MSACSR", "Monthly Supply of New Houses (Months)"),
    ("CPIAUCSL", "U.S. CPI All Urban Consumers"),
]

METRO_SERIES = [
    ("NYXRSA", "New York", "Coastal"),
    ("LXXRSA", "Los Angeles", "Coastal"),
    ("SFXRSA", "San Francisco", "Coastal"),
    ("BOXRSA", "Boston", "Coastal"),
    ("SEXRSA", "Seattle", "Coastal"),
    ("MIXRSA", "Miami", "Sunbelt"),
    ("DAXRSA", "Dallas", "Sunbelt"),
    ("ATXRSA", "Atlanta", "Sunbelt"),
    ("PHXRSA", "Phoenix", "Sunbelt"),
    ("CHXRSA", "Chicago", "Midwest"),
]


def fetch_fred(series_id: str) -> tuple[pd.DataFrame, dict]:
    url = f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={series_id}"
    raw, meta = fetch_cached(url, CACHE / f"{series_id}.csv.gz", delay=0.15)
    meta.update({"name": f"fred_{series_id}", "provider": "FRED (Federal Reserve Bank of St. Louis)", "licence": "Public / FRED terms"})
    df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")))
    df.columns = ["date", "value"]
    df["value"] = pd.to_numeric(df["value"], errors="coerce")
    df = df.dropna(subset=["value"]).copy()
    df["ym"] = df["date"].astype(str).str.slice(0, 7)
    df["year"] = df["ym"].str.slice(0, 4).astype(int)
    return df, meta


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    macro_monthly = {}
    for sid, _label in MACRO_SERIES:
        df, meta = fetch_fred(sid)
        prov.append(meta)
        m = df.groupby("ym", as_index=False)["value"].mean()
        macro_monthly[sid] = m.rename(columns={"value": sid.lower()})

    panel = macro_monthly["CSUSHPISA"]
    for sid, _ in MACRO_SERIES[1:]:
        panel = panel.merge(macro_monthly[sid], on="ym", how="outer")
    panel["year"] = panel["ym"].str.slice(0, 4).astype(int)
    panel["date"] = panel["ym"] + "-01"
    panel = panel[panel["year"] >= 1987].sort_values("date").reset_index(drop=True)

    metro_frames = []
    for sid, city, region in METRO_SERIES:
        df, meta = fetch_fred(sid)
        prov.append(meta)
        m = df.groupby(["ym", "year"], as_index=False)["value"].mean()
        m["metro"] = city
        m["region"] = region
        m["series_id"] = sid
        m["date"] = m["ym"] + "-01"
        m = m.rename(columns={"value": "hpi"})
        metro_frames.append(m[["date", "ym", "year", "metro", "region", "series_id", "hpi"]])

    metros = pd.concat(metro_frames, ignore_index=True)
    n1 = write_parquet(panel, RAW / "housing_macro.parquet")
    n2 = write_parquet(metros, RAW / "housing_metros.parquet")
    write_sources_md(RAW / "SOURCES.md", "U.S. Mortgage Rate Lock-In & Metro Housing Divergence", prov)
    print(f"us-housing-lockin: macro={n1}, metros={n2}")


if __name__ == "__main__":
    main()
