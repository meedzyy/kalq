#!/usr/bin/env python3
"""Fetch OWID / FAOSTAT cereal yields, cereal production, agricultural land, forest area, and population."""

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
    ("cereal_yield", "https://ourworldindata.org/grapher/cereal-yield.csv?v=1&csvType=full&useColumnShortNames=true", "FAOSTAT via OWID", "CC BY 4.0"),
    ("cereal_prod", "https://ourworldindata.org/grapher/cereal-production.csv?v=1&csvType=full&useColumnShortNames=true", "FAOSTAT via OWID", "CC BY 4.0"),
    ("ag_land_ha", "https://ourworldindata.org/grapher/agricultural-land.csv?v=1&csvType=full&useColumnShortNames=true", "FAOSTAT via OWID", "CC BY 4.0"),
    ("forest_ha", "https://ourworldindata.org/grapher/forest-area-km.csv?v=1&csvType=full&useColumnShortNames=true", "FAOSTAT via OWID", "CC BY 4.0"),
    ("population", "https://ourworldindata.org/grapher/population.csv?v=1&csvType=full&useColumnShortNames=true", "HYDE / UN WPP via OWID", "CC BY 4.0"),
    ("gdp_pc", "https://ourworldindata.org/grapher/gdp-per-capita-worldbank.csv?v=1&csvType=full&useColumnShortNames=true", "World Bank via OWID", "CC BY 4.0"),
]


def load_owid(raw: bytes, val_name: str, keep_region: bool = False) -> pd.DataFrame:
    df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")))
    val_col = [c for c in df.columns if c not in ("entity", "code", "year", "owid_region")][0]
    cols = ["entity", "code", "year", val_col] + (["owid_region"] if keep_region and "owid_region" in df.columns else [])
    df = df[cols].rename(columns={val_col: val_name, "entity": "country", "code": "iso3"})
    df["year"] = pd.to_numeric(df["year"], errors="coerce")
    df[val_name] = pd.to_numeric(df[val_name], errors="coerce")
    df = df.dropna(subset=["year"]).copy()
    df["year"] = df["year"].astype(int)
    return df[df["year"] >= 1961]


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    frames = {}
    for name, url, provider, licence in SOURCES:
        raw, meta = fetch_cached(url, CACHE / f"{name}.csv.gz", timeout=35)
        meta.update({"name": name, "provider": provider, "licence": licence})
        prov.append(meta)
        frames[name] = load_owid(raw, name, keep_region=(name == "gdp_pc"))

    panel = frames["cereal_yield"]
    for name in ("cereal_prod", "ag_land_ha", "forest_ha", "population", "gdp_pc"):
        panel = panel.merge(frames[name], on=["country", "iso3", "year"], how="outer")

    if "owid_region" in panel.columns:
        reg_map = panel.dropna(subset=["owid_region"]).drop_duplicates("country").set_index("country")["owid_region"]
        panel["region"] = panel["country"].map(reg_map).fillna("Other")
        panel = panel.drop(columns=["owid_region"])
    else:
        panel["region"] = "Other"

    panel["is_country"] = (
        panel["iso3"].notna()
        & (panel["iso3"].astype(str).str.len() == 3)
        & (~panel["iso3"].astype(str).str.startswith("OWID_"))
    )
    n = write_parquet(panel, RAW / "agri_panel.parquet")
    write_sources_md(HERE / "data" / "SOURCES.md", "The Borlaug Hypothesis: Cereal Yields & Global Land Sparing", prov)
    print(f"borlaug-land-sparing: rows={n}")


if __name__ == "__main__":
    main()
