#!/usr/bin/env python3
"""Fetch Our World in Data / Global Carbon Budget CO2 & Kaya identity dataset."""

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
URL = "https://raw.githubusercontent.com/owid/co2-data/master/owid-co2-data.csv"

KEEP_COLS = [
    "country",
    "year",
    "iso_code",
    "population",
    "gdp",
    "co2",
    "co2_per_capita",
    "co2_per_gdp",
    "co2_per_unit_energy",
    "consumption_co2",
    "consumption_co2_per_capita",
    "trade_co2",
    "trade_co2_share",
    "coal_co2",
    "oil_co2",
    "gas_co2",
    "cement_co2",
    "cumulative_co2",
    "share_global_co2",
    "share_global_cumulative_co2",
    "primary_energy_consumption",
    "energy_per_gdp",
    "land_use_change_co2",
]


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    raw, meta = fetch_cached(URL, CACHE / "owid_co2.csv.gz", timeout=45)
    meta.update(
        {
            "name": "owid_co2",
            "provider": "Our World in Data / Global Carbon Project",
            "licence": "CC BY 4.0",
        }
    )
    df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")), usecols=lambda c: c in KEEP_COLS)
    df = df[df["year"] >= 1950].copy()
    df["year"] = df["year"].astype(int)
    df["is_country"] = (
        df["iso_code"].notna()
        & (df["iso_code"].astype(str).str.len() == 3)
        & (~df["iso_code"].astype(str).str.startswith("OWID_"))
    )
    n = write_parquet(df, RAW / "co2.parquet")
    write_sources_md(HERE / "data" / "SOURCES.md", "Global Carbon Budget & Kaya Identity Decomposition", [meta])
    print(f"global-carbon-kaya: rows={n}")


if __name__ == "__main__":
    main()
