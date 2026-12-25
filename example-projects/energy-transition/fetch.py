#!/usr/bin/env python3
"""Fetch Our World in Data (Ember + Energy Institute) global electricity & energy dataset."""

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

URL = "https://raw.githubusercontent.com/owid/energy-data/master/owid-energy-data.csv"

KEEP_COLS = [
    "country",
    "year",
    "iso_code",
    "population",
    "gdp",
    "electricity_generation",
    "electricity_demand",
    "coal_electricity",
    "gas_electricity",
    "oil_electricity",
    "fossil_electricity",
    "nuclear_electricity",
    "hydro_electricity",
    "solar_electricity",
    "wind_electricity",
    "renewables_electricity",
    "low_carbon_electricity",
    "coal_share_elec",
    "fossil_share_elec",
    "solar_share_elec",
    "wind_share_elec",
    "renewables_share_elec",
    "low_carbon_share_elec",
    "carbon_intensity_elec",
    "per_capita_electricity",
]


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    raw, meta = fetch_cached(URL, CACHE / "owid_energy.csv.gz", timeout=45)
    meta.update(
        {
            "name": "owid_energy",
            "provider": "Our World in Data (Ember Yearly Electricity Data & Energy Institute)",
            "licence": "CC BY 4.0",
        }
    )
    df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")), usecols=lambda c: c in KEEP_COLS)
    df = df[df["year"] >= 1990].copy()
    df["year"] = df["year"].astype(int)
    df["is_country"] = df["iso_code"].notna() & (df["iso_code"].astype(str).str.len() == 3) & (~df["iso_code"].astype(str).str.startswith("OWID_"))
    n = write_parquet(df, RAW / "energy.parquet")
    write_sources_md(HERE / "data" / "SOURCES.md", "Global Electricity Transition & Fossil Peak", [meta])
    print(f"energy-transition: rows={n}")


if __name__ == "__main__":
    main()
