#!/usr/bin/env python3
"""End-to-end Kalq scale benchmark (CSV/Parquet import, Excel SUMIFS, grouped chart, bundle).

Usage:
    python3 bench/e2e_scale.py --rows 1000000
    python3 bench/e2e_scale.py --rows 10000000 --max-eval-ms 1500
"""

from __future__ import annotations

import argparse
import json
import os
import resource
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def run_kalq(kalq_bin: str, project: Path, args: list[str]) -> tuple[float, dict]:
    t0 = time.perf_counter()
    proc = subprocess.run(
        [kalq_bin, "--project", str(project), "--json", *args],
        check=True,
        capture_output=True,
        text=True,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return elapsed_ms, json.loads(proc.stdout)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", type=int, default=1_000_000)
    ap.add_argument("--kalq", default="target/release/kalq")
    ap.add_argument("--max-eval-ms", type=float, default=5000.0)
    ap.add_argument("--max-chart-ms", type=float, default=5000.0)
    args = ap.parse_args()

    kalq_bin = args.kalq
    if not Path(kalq_bin).is_file():
        kalq_bin = "target/debug/kalq"
    if not Path(kalq_bin).is_file():
        print(f"kalq binary not found at {args.kalq} or target/debug/kalq", file=sys.stderr)
        return 2

    tmp = Path(tempfile.mkdtemp(prefix="kalq-e2e-bench-"))
    try:
        proj = tmp / "proj"
        proj.mkdir()
        subprocess.run([kalq_bin, "init", str(proj)], check=True, capture_output=True)

        # Generate a synthetic Parquet dataset directly using kalq query (zero Python deps required).
        parquet_path = tmp / f"sales_{args.rows}.parquet"
        t0 = time.perf_counter()
        run_kalq(
            kalq_bin,
            proj,
            [
                "export",
                "--sql",
                (
                    f"SELECT i AS id, "
                    f"CASE (i % 5) WHEN 0 THEN 'North' WHEN 1 THEN 'South' WHEN 2 THEN 'East' "
                    f"WHEN 3 THEN 'West' ELSE 'Central' END AS Region, "
                    f"CASE WHEN i % 3 = 0 THEN 'YES' ELSE 'NO' END AS Flag, "
                    f"((i % 1000) * 1.25)::DOUBLE AS Amount "
                    f"FROM generate_series(1, {args.rows}) s(i)"
                ),
                "--out",
                str(parquet_path),
            ],
        )
        gen_ms = (time.perf_counter() - t0) * 1000.0

        import_ms, imp = run_kalq(kalq_bin, proj, ["import", "--link", str(parquet_path), "--name", "Sales"])
        assert imp["ok"], imp

        eval_ms, ev = run_kalq(
            kalq_bin,
            proj,
            ["eval", '=SUMIFS(Sales[Amount], Sales[Flag], "YES")'],
        )
        assert ev["ok"], ev

        chart_html = tmp / "region.html"
        chart_ms, ch = run_kalq(
            kalq_bin,
            proj,
            [
                "chart",
                "Sales",
                "--mark",
                "bar",
                "--x",
                "Region",
                "--y",
                "Amount",
                "--agg",
                "sum",
                "--out",
                str(chart_html),
            ],
        )
        assert ch["ok"] and chart_html.is_file(), ch

        rss_mb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        if sys.platform == "darwin":
            rss_mb = rss_mb / (1024 * 1024)
        else:
            rss_mb = rss_mb / 1024.0

        report = {
            "rows": args.rows,
            "generate_parquet_ms": round(gen_ms, 1),
            "import_link_ms": round(import_ms, 1),
            "eval_sumifs_ms": round(eval_ms, 1),
            "chart_bar_ms": round(chart_ms, 1),
            "peak_child_rss_mb": round(rss_mb, 1),
        }
        print(json.dumps(report, indent=2))
        if eval_ms > args.max_eval_ms or chart_ms > args.max_chart_ms:
            print("REGRESSION: latency exceeded threshold", file=sys.stderr)
            return 1
        return 0
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
