#!/usr/bin/env python3
"""Fetch NOAA NCEI Billion-Dollar Weather Disasters (1980-2024) and CAS Meyers-Shi Schedule P Loss Triangles."""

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

CAS_LINES = [
    ("ppauto", "Private Passenger Auto", "https://www.casact.org/sites/default/files/2021-04/ppauto_pos.csv"),
    ("wkcomp", "Workers Compensation", "https://www.casact.org/sites/default/files/2021-04/wkcomp_pos.csv"),
    ("comauto", "Commercial Auto", "https://www.casact.org/sites/default/files/2021-04/comauto_pos.csv"),
]
NOAA_URL = "https://www.ncei.noaa.gov/access/billions/events-US-1980-2024.csv"


def build_triangle(df: pd.DataFrame, line_code: str) -> pd.DataFrame:
    """Build industry-aggregate upper loss development triangle (AY 1988-1997, Dev Lags 1-10)."""
    # Find the exact cumulative paid & earned premium columns dynamically (CAS suffixes vary by line)
    cum_paid_col = [c for c in df.columns if c.startswith("CumPaidLoss")][0]
    ep_col = [c for c in df.columns if c.startswith("EarnedPremDIR")][0]
    sub = df[df["AccidentYear"].between(1988, 1997) & df["DevelopmentLag"].between(1, 10)].copy()
    # Keep upper triangle (calendar year <= 1997) for genuine IBNR reserving!
    upper = sub[sub["DevelopmentYear"] <= 1997]
    agg = upper.groupby(["AccidentYear", "DevelopmentLag"], as_index=False)[cum_paid_col].sum()
    piv = agg.pivot(index="AccidentYear", columns="DevelopmentLag", values=cum_paid_col).reset_index()
    piv.columns = ["origin"] + [f"dev_{int(c)}" for c in piv.columns[1:]]
    # Add industry earned premium & a-priori expected ultimate (70% ELR) per accident year
    ep = sub[sub["DevelopmentLag"] == 1].groupby("AccidentYear", as_index=False)[ep_col].sum()
    ep = ep.rename(columns={"AccidentYear": "origin", ep_col: "earned_premium"})
    out = piv.merge(ep, on="origin", how="left")
    out["prior_ultimate"] = out["earned_premium"] * 0.70
    # Compute actual realized 10-year ultimate from full lower triangle for backtesting accuracy!
    actual = sub[sub["DevelopmentLag"] == 10].groupby("AccidentYear", as_index=False)[cum_paid_col].sum()
    actual = actual.rename(columns={"AccidentYear": "origin", cum_paid_col: "actual_ult_lag10"})
    out = out.merge(actual, on="origin", how="left")
    out["line"] = line_code
    return out


def main() -> None:
    RAW.mkdir(parents=True, exist_ok=True)  # a fresh clone has no kalq-project/data/raw
    prov = []
    # 1. NOAA Billion-Dollar Weather & Climate Disasters (1980-2024)
    raw_noaa, meta_noaa = fetch_cached(NOAA_URL, CACHE / "noaa_billions.csv.gz", timeout=30)
    meta_noaa.update({"name": "noaa_billions", "provider": "NOAA NCEI", "licence": "Public domain (US Gov)"})
    prov.append(meta_noaa)
    lines = raw_noaa.decode("utf-8", errors="replace").splitlines()
    hdr_idx = next(i for i, ln in enumerate(lines) if ln.startswith("Name,Disaster,"))
    noaa_df = pd.read_csv(io.StringIO("\n".join(lines[hdr_idx:])))
    noaa_df = noaa_df.rename(
        columns={
            "Name": "event_name",
            "Disaster": "disaster_type",
            "Begin Date": "begin_date",
            "End Date": "end_date",
            "CPI-Adjusted Cost": "cost_bn_usd",
            "Unadjusted Cost": "unadj_cost_bn_usd",
            "Deaths": "deaths",
        }
    )
    noaa_df["year"] = noaa_df["begin_date"].astype(str).str.slice(0, 4).astype(int)
    # NOAA NCEI reports CPI-Adjusted Cost in millions of USD; convert to billions of USD.
    noaa_df["cost_bn_usd"] = pd.to_numeric(noaa_df["cost_bn_usd"], errors="coerce") / 1000.0
    noaa_df["deaths"] = pd.to_numeric(noaa_df["deaths"], errors="coerce").fillna(0).astype(int)
    noaa_df = noaa_df.dropna(subset=["cost_bn_usd"])[["event_name", "disaster_type", "year", "begin_date", "cost_bn_usd", "deaths"]]
    n_noaa = write_parquet(noaa_df, RAW / "noaa_disasters.parquet")

    # 2. CAS Schedule P Loss Reserving Triangles (3 lines)
    tri_counts = {}
    for code, label, url in CAS_LINES:
        raw_cas, meta_cas = fetch_cached(url, CACHE / f"cas_{code}.csv.gz", timeout=30)
        meta_cas.update({"name": f"cas_{code}", "provider": f"CAS Loss Reserve Database (Meyers & Shi — {label})", "licence": "CAS Open Research Data"})
        prov.append(meta_cas)
        df = pd.read_csv(io.StringIO(raw_cas.decode("utf-8", errors="replace")))
        tri = build_triangle(df, code)
        tri_counts[code] = write_parquet(tri, RAW / f"tri_{code}.parquet")

    write_sources_md(RAW / "SOURCES.md", "Natural Catastrophe Tail Risk & Schedule P Actuarial Reserving", prov)
    print(f"insurance-cat-reserving: noaa={n_noaa}, triangles={tri_counts}")


if __name__ == "__main__":
    main()
