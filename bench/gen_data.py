"""Synthetic H2O db-benchmark-like data generator (Track B).

Schema (per row):
  id1  str   low cardinality   ("id001".."id100")         -> 100 groups
  id2  str   low cardinality   ("id001".."id100")         -> 100 groups
  id3  str   high cardinality  ("id0000000001"..)         -> N/10 groups
  id4  int   low cardinality   1..100
  id5  int   low cardinality   1..100
  id6  int   high cardinality  1..N/10  (join key to dim table)
  v1   int   1..5
  v2   int   1..15
  v3   float 0..100 (2 kalq)
  d    date  2015-01-01 .. ~2025-12-31
  cat  str   category {"YES","NO","MAYBE"} (p = .3/.5/.2)

Also writes dim_<N>.parquet: (id6, region, weight) with N/10 rows, for joins.

Usage: python gen_data.py 10000000 50000000 [--csv 10000000]
Data goes to bench/data/ (gitignored). Parquet uses zstd.
"""
from __future__ import annotations

import argparse
import os
import time
from pathlib import Path

import numpy as np
import polars as pl
import pyarrow.parquet as pq

DATA = Path(__file__).resolve().parent / "data"
CHUNK = 5_000_000
SEED = 20261121


def label(n: int) -> str:
    return f"{n // 1_000_000}M" if n % 1_000_000 == 0 else str(n)


def make_chunk(rng: np.random.Generator, n: int, n_total: int) -> pl.DataFrame:
    k_high = max(n_total // 10, 1)
    ids_low1 = rng.integers(1, 101, n)
    ids_low2 = rng.integers(1, 101, n)
    ids_high = rng.integers(1, k_high + 1, n)
    df = pl.DataFrame(
        {
            "id1": ids_low1,
            "id2": ids_low2,
            "id3": ids_high,
            "id4": rng.integers(1, 101, n, dtype=np.int32),
            "id5": rng.integers(1, 101, n, dtype=np.int32),
            "id6": rng.integers(1, k_high + 1, n, dtype=np.int32),
            "v1": rng.integers(1, 6, n, dtype=np.int32),
            "v2": rng.integers(1, 16, n, dtype=np.int32),
            "v3": np.round(rng.random(n) * 100, 2),
            "d": rng.integers(0, 4017, n, dtype=np.int32),
            "cat": rng.choice(np.array([0, 1, 2], dtype=np.int8), n, p=[0.3, 0.5, 0.2]),
        }
    )
    return df.with_columns(
        ("id" + pl.col("id1").cast(pl.Utf8).str.zfill(3)).alias("id1"),
        ("id" + pl.col("id2").cast(pl.Utf8).str.zfill(3)).alias("id2"),
        ("id" + pl.col("id3").cast(pl.Utf8).str.zfill(10)).alias("id3"),
        (pl.lit(np.datetime64("2015-01-01")).cast(pl.Date) + pl.duration(days=pl.col("d"))).alias("d"),
        pl.col("cat").replace_strict({0: "YES", 1: "NO", 2: "MAYBE"}, return_dtype=pl.Utf8),
    )


def write_fact(n_total: int) -> Path:
    path = DATA / f"fact_{label(n_total)}.parquet"
    if path.exists():
        print(f"exists: {path}")
        return path
    rng = np.random.default_rng(SEED + n_total)
    writer = None
    t0 = time.perf_counter()
    done = 0
    while done < n_total:
        n = min(CHUNK, n_total - done)
        tbl = make_chunk(rng, n, n_total).to_arrow()
        if writer is None:
            writer = pq.ParquetWriter(path, tbl.schema, compression="zstd", compression_level=3)
        writer.write_table(tbl, row_group_size=1_000_000)
        done += n
        print(f"  {path.name}: {done:,}/{n_total:,}", flush=True)
    writer.close()
    print(f"wrote {path} {os.path.getsize(path)/1e9:.2f} GB in {time.perf_counter()-t0:.1f}s")
    return path


def write_dim(n_total: int) -> Path:
    k = max(n_total // 10, 1)
    path = DATA / f"dim_{label(n_total)}.parquet"
    if path.exists():
        return path
    rng = np.random.default_rng(SEED + 7 * n_total + 1)
    regions = np.array(["NA", "EU", "APAC", "LATAM", "MEA"])
    df = pl.DataFrame(
        {
            "id6": np.arange(1, k + 1, dtype=np.int32),
            "region": regions[rng.integers(0, 5, k)],
            "weight": np.round(rng.random(k) * 2, 3),
        }
    )
    df.write_parquet(path, compression="zstd")
    print(f"wrote {path} {os.path.getsize(path)/1e6:.1f} MB")
    return path


def write_csv(n_total: int) -> Path:
    src = DATA / f"fact_{label(n_total)}.parquet"
    path = DATA / f"fact_{label(n_total)}.csv"
    if path.exists():
        return path
    t0 = time.perf_counter()
    pl.scan_parquet(src).sink_csv(path)
    print(f"wrote {path} {os.path.getsize(path)/1e9:.2f} GB in {time.perf_counter()-t0:.1f}s")
    return path


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("sizes", nargs="+", type=int)
    ap.add_argument("--csv", type=int, default=None, help="also write CSV for this size")
    a = ap.parse_args()
    DATA.mkdir(parents=True, exist_ok=True)
    for n in a.sizes:
        write_fact(n)
        write_dim(n)
    if a.csv:
        write_csv(a.csv)


if __name__ == "__main__":
    main()
