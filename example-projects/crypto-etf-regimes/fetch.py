#!/usr/bin/env python3
"""Fetch FRED daily Bitcoin, Ethereum, S&P 500, NASDAQ, VIX, Dollar Index, and 10Y Treasury yields."""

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
    ("CBBTCUSD", "btc_usd"),
    ("CBETHUSD", "eth_usd"),
    ("SP500", "sp500"),
    ("NASDAQCOM", "nasdaq"),
    ("VIXCLS", "vix"),
    ("DTWEXBGS", "dxy_broad"),
    ("DGS10", "us10y"),
]


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    panel = None
    for sid, col in SERIES:
        url = f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={sid}"
        raw, meta = fetch_cached(url, CACHE / f"{sid}.csv.gz", delay=0.15)
        meta.update({"name": f"fred_{sid}", "provider": "FRED (Federal Reserve Bank of St. Louis)", "licence": "Public / FRED terms"})
        prov.append(meta)
        df = pd.read_csv(io.StringIO(raw.decode("utf-8", errors="replace")))
        df.columns = ["date", col]
        df[col] = pd.to_numeric(df[col], errors="coerce")
        df = df.dropna(subset=[col])
        panel = df if panel is None else panel.merge(df, on="date", how="outer")

    panel = panel.sort_values("date").reset_index(drop=True)
    panel["year"] = panel["date"].astype(str).str.slice(0, 4).astype(int)
    panel = panel[panel["year"] >= 2016].copy()
    n = write_parquet(panel, RAW / "crypto_macro_daily.parquet")
    write_sources_md(RAW / "SOURCES.md", "Crypto Institutional ETF Epoch & Cross-Asset Regimes", prov)
    print(f"crypto-etf-regimes: rows={n}")


if __name__ == "__main__":
    main()
