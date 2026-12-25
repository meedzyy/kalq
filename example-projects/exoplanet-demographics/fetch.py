#!/usr/bin/env python3
"""Fetch confirmed exoplanets from the NASA Exoplanet Archive TAP pscomppars table."""

from __future__ import annotations

import io
import sys
import urllib.parse
from pathlib import Path

import pandas as pd

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from kalq_showcase import fetch_cached, raw_dir, write_parquet, write_sources_md

RAW = raw_dir(HERE)  # kalq-project/data/raw: inside the project, readable by project SQL
CACHE = HERE / "data" / "cache"

ADQL = (
    "select pl_name,hostname,discoverymethod,disc_year,disc_facility,"
    "pl_orbper,pl_rade,pl_bmasse,pl_eqt,pl_insol,st_teff,st_rad,st_mass,st_met,sy_dist "
    "from pscomppars"
)
URL = "https://exoplanetarchive.ipac.caltech.edu/TAP/sync?query=" + urllib.parse.quote(ADQL) + "&format=csv"


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    raw, meta = fetch_cached(URL, CACHE / "pscomppars.csv.gz", timeout=45)
    meta.update(
        {
            "name": "nasa_pscomppars",
            "provider": "NASA Exoplanet Archive (Caltech / IPAC TAP)",
            "licence": "Public domain (NASA)",
        }
    )
    df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")))
    for col in ("disc_year", "pl_orbper", "pl_rade", "pl_bmasse", "pl_eqt", "pl_insol", "st_teff", "st_rad", "st_mass", "st_met", "sy_dist"):
        if col in df.columns:
            df[col] = pd.to_numeric(df[col], errors="coerce")
    df = df.dropna(subset=["pl_name"]).copy()
    n = write_parquet(df, RAW / "exoplanets.parquet")
    write_sources_md(HERE / "data" / "SOURCES.md", "NASA Exoplanet Demographics & The Fulton Radius Valley", [meta])
    print(f"exoplanet-demographics: rows={n}")


if __name__ == "__main__":
    main()
