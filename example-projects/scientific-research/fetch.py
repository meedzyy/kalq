"""Fetch the USGS ComCat global earthquake catalogue (M>=2.5, 2000-01-01 .. END) into kalq-project/data/raw/.

Re-runnable: monthly CSV chunks already on disk are skipped. Chunks that hit the
API's 20,000-row cap are split recursively. Finally all chunks are combined into
kalq-project/data/raw/quakes.parquet (typed columns) for fast analysis.

Source: USGS Earthquake Hazards Program, FDSN event web service
  https://earthquake.usgs.gov/fdsnws/event/1/   (public domain, US Government work)

Usage:  python fetch.py [--end 2026-11-20] [--minmag 2.5] [--workers 3]
"""
from __future__ import annotations

import argparse
import io
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta
from pathlib import Path
import sys

import pandas as pd
import requests

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
CHUNKS = RAW / "csv"
URL = "https://earthquake.usgs.gov/fdsnws/event/1/query"
CAP = 20000
UA = {"User-Agent": "open-data-platform-example-projects/0.1 (research example)"}


def get(params: dict, tries: int = 6) -> str:
    for k in range(tries):
        try:
            r = requests.get(URL, params=params, headers=UA, timeout=180)
            if r.status_code == 200:
                return r.text
            if r.status_code == 204:
                return ""
            if r.status_code == 400 and "exceeds search limit" in r.text:
                raise OverflowError
        except requests.RequestException:
            pass
        time.sleep(2 * (k + 1))
    raise RuntimeError(f"failed: {params}")


def fetch_range(t0: datetime, t1: datetime, minmag: float) -> pd.DataFrame:
    params = dict(format="csv", starttime=t0.isoformat(), endtime=t1.isoformat(),
                  minmagnitude=minmag, orderby="time-asc", limit=CAP, eventtype="earthquake")
    try:
        txt = get(params)
        df = pd.read_csv(io.StringIO(txt)) if txt.strip() else pd.DataFrame()
        overflow = len(df) >= CAP
    except OverflowError:
        overflow = True
    if overflow:  # split in half
        mid = t0 + (t1 - t0) / 2
        return pd.concat([fetch_range(t0, mid, minmag), fetch_range(mid, t1, minmag)])
    return df


def month_starts(start: date, end: date):
    d = date(start.year, start.month, 1)
    while d < end:
        nxt = date(d.year + (d.month == 12), d.month % 12 + 1, 1)
        yield d, min(nxt, end)
        d = nxt


def do_month(args):
    a, b, minmag, final = args
    out = CHUNKS / f"quakes_{a:%Y_%m}.csv"
    if out.exists() and final:
        return out.name, "skip"
    df = fetch_range(datetime(a.year, a.month, a.day), datetime(b.year, b.month, b.day), minmag)
    if len(df):
        df = df.drop_duplicates("id")
    df.to_csv(out, index=False)
    return out.name, len(df)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--start", default="2000-01-01")
    ap.add_argument("--end", default="2026-11-20")
    ap.add_argument("--minmag", type=float, default=2.5)
    ap.add_argument("--workers", type=int, default=3)
    a = ap.parse_args()
    CHUNKS.mkdir(parents=True, exist_ok=True)
    start, end = date.fromisoformat(a.start), date.fromisoformat(a.end)
    # months that are complete (end before the requested end) are cached; the last partial month is refetched
    jobs = [(m0, m1, a.minmag, m1 < end or m1 == date(m1.year, m1.month, 1) and m1 <= end)
            for m0, m1 in month_starts(start, end)]
    with ThreadPoolExecutor(a.workers) as ex:
        for i, (name, n) in enumerate(ex.map(do_month, jobs)):
            if n != "skip" or i % 60 == 0:
                print(f"[{i+1}/{len(jobs)}] {name}: {n}", flush=True)

    frames = [pd.read_csv(p) for p in sorted(CHUNKS.glob("quakes_*.csv")) if p.stat().st_size > 5]
    df = pd.concat(frames, ignore_index=True).drop_duplicates("id")
    df["time"] = pd.to_datetime(df["time"], utc=True, format="ISO8601")
    df["updated"] = pd.to_datetime(df["updated"], utc=True, format="ISO8601")
    for c in ["magType", "net", "id", "place", "type", "status", "locationSource", "magSource"]:
        df[c] = df[c].astype("string")
    df = df.sort_values("time").reset_index(drop=True)
    df.to_parquet(RAW / "quakes.parquet", index=False, compression="zstd")
    print(f"wrote {RAW/'quakes.parquet'}: {len(df):,} rows, {df.time.min()} .. {df.time.max()}")


if __name__ == "__main__":
    main()
