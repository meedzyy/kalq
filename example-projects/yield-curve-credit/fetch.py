#!/usr/bin/env python3
"""Fetch FRED daily Treasury yield curve spreads, Moody's corporate credit spreads, VIX, Fed Funds, UNRATE, and NBER recessions."""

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

SERIES = [
    ("T10Y2Y", "t10y2y"),
    ("T10Y3M", "t10y3m"),
    ("BAA10Y", "baa_spread"),
    ("AAA10Y", "aaa_spread"),
    ("VIXCLS", "vix"),
    ("DFF", "fed_funds"),
    ("UNRATE", "unrate"),
    ("USREC", "usrec"),
]


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    monthly = None
    for sid, col in SERIES:
        url = f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={sid}"
        raw, meta = fetch_cached(url, CACHE / f"{sid}.csv.gz", delay=0.15)
        meta.update({"name": f"fred_{sid}", "provider": "FRED (Federal Reserve Bank of St. Louis)", "licence": "Public / FRED terms"})
        prov.append(meta)
        df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")))
        df.columns = ["date", col]
        df[col] = pd.to_numeric(df[col], errors="coerce")
        df = df.dropna(subset=[col]).copy()
        df["ym"] = df["date"].astype(str).str.slice(0, 7)
        agg = df.groupby("ym", as_index=False)[col].max() if sid == "USREC" else df.groupby("ym", as_index=False)[col].mean()
        monthly = agg if monthly is None else monthly.merge(agg, on="ym", how="outer")

    monthly["date"] = monthly["ym"] + "-01"
    monthly["year"] = monthly["ym"].str.slice(0, 4).astype(int)
    monthly = monthly[monthly["year"] >= 1986].sort_values("date").reset_index(drop=True)
    monthly["usrec"] = monthly["usrec"].fillna(0).astype(int)
    n = write_parquet(monthly, RAW / "yield_credit_monthly.parquet")
    write_sources_md(RAW / "SOURCES.md", "Yield Curve Inversions, Corporate Credit Spreads & Recession Signals", prov)
    print(f"yield-curve-credit: rows={n}")


if __name__ == "__main__":
    main()
