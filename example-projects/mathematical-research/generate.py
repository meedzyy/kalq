"""Generate every prime below N (default 10^9) with a segmented odd-only sieve,
and write the consecutive-prime-gap table to kalq-project/data/raw/prime_gaps.parquet.

Columns
  n    uint32  index of the prime (p_1 = 2)
  p    uint32  the prime p_n
  gap  uint16  p_{n+1} - p_n   (the gap *after* p_n; the last prime below N gets the gap to the first prime >= N)

50,847,534 rows for N = 10^9. Deterministic (no randomness). Re-runnable: skips work if the
file exists with the expected row count unless --force.

Memory: ~0.6 GB peak. Single-threaded numpy; ~1-2 min on a laptop.
Usage:  python generate.py [--limit 1000000000] [--force]
"""
from __future__ import annotations

import argparse
import time
from pathlib import Path
import sys

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
OUT = RAW / "prime_gaps.parquet"


def small_primes(n: int) -> np.ndarray:
    s = np.ones(n + 1, dtype=bool)
    s[:2] = False
    for i in range(2, int(n**0.5) + 1):
        if s[i]:
            s[i * i :: i] = False
    return np.nonzero(s)[0]


def odd_primes_in(lo: int, hi: int, base: np.ndarray) -> np.ndarray:
    """Odd primes in [lo, hi), lo odd. Index i <-> number lo + 2i."""
    m = (hi - lo + 1) // 2
    seg = np.ones(m, dtype=bool)
    for p in base:
        if p * p >= hi:
            break
        start = max(p * p, ((lo + p - 1) // p) * p)
        if start % 2 == 0:
            start += p
        seg[(start - lo) // 2 :: p] = False
    return lo + 2 * np.nonzero(seg)[0].astype(np.int64)


def generate(limit: int, seg_size: int = 1 << 25) -> np.ndarray:
    base = small_primes(int(limit**0.5) + 100)[1:]  # odd base primes
    parts = [np.array([2], dtype=np.int64)]
    lo = 3
    while lo < limit:
        hi = min(lo + seg_size, limit)
        pr = odd_primes_in(lo, hi, base)
        # remove base primes' own multiples marking issue: primes < sqrt are marked only from p*p, so they survive
        parts.append(pr)
        lo = hi if hi % 2 == 1 else hi + 1
        if hi == limit:
            break
    primes = np.concatenate(parts)
    primes = primes[primes < limit]
    # next prime >= limit for the final gap
    q = limit
    while True:
        if q > 2 and all(q % b for b in base if b * b <= q) and q % 2:
            break
        q += 1
    return primes, q


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--limit", type=int, default=10**9)
    ap.add_argument("--force", action="store_true")
    a = ap.parse_args()
    RAW.mkdir(parents=True, exist_ok=True)
    if OUT.exists() and not a.force and pq.ParquetFile(OUT).metadata.num_rows > 0:
        md = pq.ParquetFile(OUT).metadata
        if md.metadata and md.metadata.get(b"limit") == str(a.limit).encode():
            print(f"{OUT} exists ({md.num_rows:,} rows); use --force to regenerate")
            return
    t = time.time()
    primes, nxt = generate(a.limit)
    gaps = np.diff(np.append(primes, nxt))
    print(f"sieved {len(primes):,} primes < {a.limit:,} in {time.time()-t:.1f}s; max gap {gaps.max()}")
    table = pa.table({
        "n": pa.array(np.arange(1, len(primes) + 1, dtype=np.uint32)),
        "p": pa.array(primes.astype(np.uint32)),
        "gap": pa.array(gaps.astype(np.uint16)),
    }).replace_schema_metadata({"limit": str(a.limit), "generator": "segmented odd-only sieve"})
    pq.write_table(table, OUT, compression="zstd", row_group_size=4_000_000, use_dictionary=["gap"],
                   column_encoding={"n": "DELTA_BINARY_PACKED", "p": "DELTA_BINARY_PACKED"})
    print(f"wrote {OUT} ({OUT.stat().st_size/1e6:.1f} MB) in {time.time()-t:.1f}s")


if __name__ == "__main__":
    main()
