"""Track B engine benchmark: DuckDB vs Polars vs DataFusion vs pandas.

Every (engine, task, size) cell runs in a *fresh subprocess* so that
  * peak RSS (ru_maxrss) is attributable to that cell only,
  * an OOM / crash / timeout is recorded as a result instead of killing the suite,
  * the first ("cold") run includes engine warm-up (thread pools, metadata, JIT-less
    planning caches); the following 3 runs are "warm" and we report their median.
The orchestrator also samples child RSS with psutil and kills the child if it exceeds
RSS_GUARD_GB (the machine has 8 GB; ~5 GB is realistically free), recording "OOM-guard".

Note: macOS page cache cannot be dropped without sudo (`purge`), so "cold" means
cold process, not cold disk. Parquet files are small enough (<=1.6 GB) to be cached.

Usage:
  python engine_bench.py               # full matrix -> results/engine_results.json + .csv
  python engine_bench.py --only 10M    # subset
  python engine_bench.py worker <engine> <task> <size>   # internal
"""
from __future__ import annotations

import argparse
import csv
import json
import os
import platform
import resource
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
RES = HERE / "results"
TMP = DATA / "spill"
RSS_GUARD_GB = 5.5
TIMEOUT_S = int(os.environ.get("BENCH_TIMEOUT_S", 420))
WARM_RUNS = int(os.environ.get("BENCH_WARM_RUNS", 3))  # reduced for very slow cells (documented)
MEM_LIMIT = "2GB"
MEM_LIMIT_BYTES = 2 * 1024**3

# ----------------------------------------------------------------------------- SQL
SQL = {
    "pq_filter": "SELECT id1, id3, v1, v3, d FROM t WHERE cat = 'YES' AND v3 > 80 AND id4 <= 50",
    "gb_low": "SELECT id1, SUM(v1) AS s, AVG(v3) AS m, COUNT(*) AS n FROM t GROUP BY id1",
    "gb_high": "SELECT id3, SUM(v1) AS s, AVG(v3) AS m FROM t GROUP BY id3",
    "join": (
        "SELECT dim.region, SUM(t.v3 * dim.weight) AS s, COUNT(*) AS n "
        "FROM t JOIN dim ON t.id6 = dim.id6 GROUP BY dim.region"
    ),
    "window": (
        "SELECT SUM(rs) AS total FROM (SELECT SUM(v3) OVER (PARTITION BY id1 ORDER BY d "
        "ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS rs FROM t) q"
    ),
    "sumifs": (
        "SELECT id2, SUM(CASE WHEN cat = 'YES' AND v1 >= 3 THEN v3 END) AS a, "
        "SUM(CASE WHEN cat = 'NO' AND id4 < 50 THEN v3 END) AS b, "
        "COUNT(CASE WHEN cat = 'MAYBE' THEN 1 END) AS c FROM t GROUP BY id2"
    ),
    "topn": "SELECT * FROM t ORDER BY v3 DESC, id3 LIMIT 100",
}
SQL["ooc_gb"] = SQL["gb_high"]


def paths(size: str) -> tuple[str, str, str]:
    return (str(DATA / f"fact_{size}.parquet"), str(DATA / f"dim_{size}.parquet"),
            str(DATA / f"fact_{size}.csv"))


# ----------------------------------------------------------------------------- engines
def make_duckdb(task: str, size: str):
    import duckdb

    fact, dim, csvp = paths(size)
    con = duckdb.connect()
    if task == "ooc_gb":
        TMP.mkdir(parents=True, exist_ok=True)
        con.execute(f"SET memory_limit='{MEM_LIMIT}'")
        con.execute(f"SET temp_directory='{TMP}'")
        con.execute("SET preserve_insertion_order=false")
    con.execute(f"CREATE VIEW t AS SELECT * FROM read_parquet('{fact}')")
    con.execute(f"CREATE VIEW dim AS SELECT * FROM read_parquet('{dim}')")

    if task == "csv_load":
        def run():
            con.execute(f"CREATE OR REPLACE TABLE c AS SELECT * FROM read_csv('{csvp}')")
            return con.execute("SELECT COUNT(*) FROM c").fetchone()[0]
        return run

    q = SQL[task]

    def run():
        return con.sql(q).to_arrow_table().num_rows
    return run


def make_datafusion(task: str, size: str):
    import datafusion as dfn

    fact, dim, csvp = paths(size)
    if task == "ooc_gb":
        TMP.mkdir(parents=True, exist_ok=True)
        rt = (dfn.RuntimeEnvBuilder().with_disk_manager_specified(str(TMP))
              .with_fair_spill_pool(MEM_LIMIT_BYTES))
        ctx = dfn.SessionContext(dfn.SessionConfig(), rt)
    else:
        ctx = dfn.SessionContext()
    ctx.register_parquet("t", fact)
    ctx.register_parquet("dim", dim)

    if task == "csv_load":
        def run():
            df = ctx.read_csv(csvp).cache()  # materialise into an in-memory table
            return df.count()
        return run

    q = SQL[task]

    def run():
        return ctx.sql(q).to_arrow_table().num_rows
    return run


def make_polars(task: str, size: str, engine: str):
    import polars as pl

    fact, dim, csvp = paths(size)
    c = pl.col

    def lf():
        return pl.scan_parquet(fact)

    if task == "csv_load":
        if engine == "streaming":
            return lambda: pl.scan_csv(csvp).collect(engine="streaming").height
        return lambda: pl.read_csv(csvp).height

    plans = {
        "pq_filter": lambda: lf().filter((c("cat") == "YES") & (c("v3") > 80) & (c("id4") <= 50))
        .select("id1", "id3", "v1", "v3", "d"),
        "gb_low": lambda: lf().group_by("id1").agg(c("v1").sum().alias("s"), c("v3").mean().alias("m"),
                                                    pl.len().alias("n")),
        "gb_high": lambda: lf().group_by("id3").agg(c("v1").sum().alias("s"), c("v3").mean().alias("m")),
        "join": lambda: lf().join(pl.scan_parquet(dim), on="id6").group_by("region")
        .agg((c("v3") * c("weight")).sum().alias("s"), pl.len().alias("n")),
        "window": lambda: lf().select(c("v3").cum_sum().over("id1", order_by="d").alias("rs"))
        .select(c("rs").sum()),
        "sumifs": lambda: lf().group_by("id2").agg(
            c("v3").filter((c("cat") == "YES") & (c("v1") >= 3)).sum().alias("a"),
            c("v3").filter((c("cat") == "NO") & (c("id4") < 50)).sum().alias("b"),
            (c("cat") == "MAYBE").sum().alias("c")),
        "topn": lambda: lf().sort(["v3", "id3"], descending=[True, False]).head(100),
    }
    plans["ooc_gb"] = plans["gb_high"]
    eng = "streaming" if (engine == "streaming" or task == "ooc_gb") else "in-memory"
    plan = plans[task]
    return lambda: plan().collect(engine=eng).height


def make_pandas(task: str, size: str):
    import pandas as pd

    fact, dim, csvp = paths(size)

    def rp(cols):
        return pd.read_parquet(fact, columns=cols)

    def run():
        if task == "csv_load":
            return len(pd.read_csv(csvp))
        if task == "pq_filter":
            df = rp(["id1", "id3", "v1", "v3", "d", "cat", "id4"])
            out = df[(df.cat == "YES") & (df.v3 > 80) & (df.id4 <= 50)][["id1", "id3", "v1", "v3", "d"]]
            return len(out)
        if task == "gb_low":
            df = rp(["id1", "v1", "v3"])
            return len(df.groupby("id1").agg(s=("v1", "sum"), m=("v3", "mean"), n=("v1", "size")))
        if task in ("gb_high", "ooc_gb"):
            df = rp(["id3", "v1", "v3"])
            return len(df.groupby("id3").agg(s=("v1", "sum"), m=("v3", "mean")))
        if task == "join":
            df = rp(["id6", "v3"])
            dm = pd.read_parquet(dim)
            j = df.merge(dm, on="id6")
            j["x"] = j.v3 * j.weight
            return len(j.groupby("region").agg(s=("x", "sum"), n=("x", "size")))
        if task == "window":
            df = rp(["id1", "d", "v3"]).sort_values(["id1", "d"], kind="stable")
            return float(df.groupby("id1")["v3"].cumsum().sum()) and 1
        if task == "sumifs":
            df = rp(["id2", "cat", "v1", "v3", "id4"])
            a = df.v3.where((df.cat == "YES") & (df.v1 >= 3))
            b = df.v3.where((df.cat == "NO") & (df.id4 < 50))
            cc = (df.cat == "MAYBE")
            g = pd.DataFrame({"id2": df.id2, "a": a, "b": b, "c": cc}).groupby("id2").sum()
            return len(g)
        if task == "topn":
            df = pd.read_parquet(fact)
            return len(df.sort_values(["v3", "id3"], ascending=[False, True]).head(100))
        raise ValueError(task)
    return run


def make(engine: str, task: str, size: str):
    if engine == "duckdb":
        return make_duckdb(task, size)
    if engine == "datafusion":
        return make_datafusion(task, size)
    if engine == "polars":
        return make_polars(task, size, "in-memory")
    if engine == "polars_stream":
        return make_polars(task, size, "streaming")
    if engine == "pandas":
        return make_pandas(task, size)
    raise ValueError(engine)


def worker(engine: str, task: str, size: str) -> None:
    rss0 = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    t_setup = time.perf_counter()
    run = make(engine, task, size)
    setup = time.perf_counter() - t_setup
    t0 = time.perf_counter()
    rows = run()
    cold = time.perf_counter() - t0
    warm = []
    for _ in range(WARM_RUNS):
        t0 = time.perf_counter()
        run()
        warm.append(time.perf_counter() - t0)
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss  # bytes on macOS
    div = 1 if sys.platform == "darwin" else 1024
    print("RESULT " + json.dumps({
        "setup_s": setup, "cold_s": cold, "warm_s": warm, "median_s": statistics.median(warm),
        "rows": rows, "peak_rss_mb": peak / div / 1e6 * (1 if div == 1 else 1024),
        "baseline_rss_mb": rss0 / div / 1e6 * (1 if div == 1 else 1024),
    }))


# ----------------------------------------------------------------------------- orchestrator
ALL_TASKS = ["csv_load", "pq_filter", "gb_low", "gb_high", "join", "window", "sumifs", "topn"]
MATRIX = {
    "10M": (["duckdb", "polars", "polars_stream", "datafusion", "pandas"], ALL_TASKS),
    "50M": (["duckdb", "polars", "polars_stream", "datafusion"],
            ["pq_filter", "gb_low", "gb_high", "join", "window", "sumifs", "topn", "ooc_gb"]),
    "100M": (["duckdb", "polars", "polars_stream", "datafusion"],
             ["gb_low", "gb_high", "sumifs", "ooc_gb"]),
}


def run_cell(engine: str, task: str, size: str) -> dict:
    import psutil

    rec = {"engine": engine, "task": task, "size": size}
    if task == "ooc_gb":
        rec["note"] = {"duckdb": f"memory_limit={MEM_LIMIT}, spill to disk",
                       "datafusion": f"FairSpillPool {MEM_LIMIT}, spill to disk",
                       "polars": "streaming engine (no hard memory cap available)",
                       "polars_stream": "streaming engine (no hard memory cap available)"}.get(engine, "")
    p = subprocess.Popen([sys.executable, __file__, "worker", engine, task, size],
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    proc = psutil.Process(p.pid)
    peak_sampled = 0.0
    t0 = time.perf_counter()
    status = None
    while p.poll() is None:
        try:
            rss = proc.memory_info().rss
            peak_sampled = max(peak_sampled, rss)
            if rss > RSS_GUARD_GB * 1e9:
                p.kill()
                status = f"OOM-guard (RSS>{RSS_GUARD_GB}GB)"
                break
        except psutil.Error:
            pass
        if time.perf_counter() - t0 > TIMEOUT_S:
            p.kill()
            status = f"timeout>{TIMEOUT_S}s"
            break
        time.sleep(0.05)
    out, err = p.communicate()
    rec["wall_s"] = time.perf_counter() - t0
    rec["peak_rss_sampled_mb"] = peak_sampled / 1e6
    line = next((ln for ln in out.splitlines() if ln.startswith("RESULT ")), None)
    if status is None and line is not None:
        rec.update(json.loads(line[7:]))
        rec["status"] = "ok"
    else:
        rec["status"] = status or f"error rc={p.returncode}"
        rec["error"] = (err or "")[-600:]
    return rec


def main() -> None:
    if len(sys.argv) > 1 and sys.argv[1] == "worker":
        worker(*sys.argv[2:5])
        return
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", nargs="*", default=list(MATRIX))
    ap.add_argument("--engines", nargs="*", default=None)
    ap.add_argument("--tasks", nargs="*", default=None)
    a = ap.parse_args()
    RES.mkdir(exist_ok=True)
    out_json = RES / "engine_results.json"
    results = json.loads(out_json.read_text())["results"] if out_json.exists() else []
    key = lambda r: (r["engine"], r["task"], r["size"])  # noqa: E731
    for size in a.only:
        engines, tasks = MATRIX[size]
        for task in tasks:
            if a.tasks and task not in a.tasks:
                continue
            for eng in engines:
                if a.engines and eng not in a.engines:
                    continue
                rec = run_cell(eng, task, size)
                rec["warm_runs"] = WARM_RUNS
                results = [r for r in results if key(r) != key(rec)] + [rec]
                msg = (f"{size:>4} {task:<9} {eng:<13} {rec['status']:<10} "
                       f"median={rec.get('median_s', float('nan')):.3f}s cold={rec.get('cold_s', float('nan')):.3f}s "
                       f"rss={rec.get('peak_rss_mb', rec['peak_rss_sampled_mb']):.0f}MB")
                print(msg, flush=True)
                save(results)


def save(results: list[dict]) -> None:
    import duckdb, polars, datafusion, pandas, pyarrow  # noqa: E401
    meta = {"date": "2026-11-21", "machine": f"{platform.platform()} {os.cpu_count()} cores 8GB RAM",
            "python": platform.python_version(),
            "versions": {"duckdb": duckdb.__version__, "polars": polars.__version__,
                         "datafusion": datafusion.__version__, "pandas": pandas.__version__,
                         "pyarrow": pyarrow.__version__},
            "warm_runs": WARM_RUNS, "rss_guard_gb": RSS_GUARD_GB, "mem_limit_ooc": MEM_LIMIT}
    (RES / "engine_results.json").write_text(json.dumps({"meta": meta, "results": results}, indent=1))
    cols = ["size", "task", "engine", "status", "median_s", "cold_s", "peak_rss_mb",
            "peak_rss_sampled_mb", "rows", "note"]
    with open(RES / "engine_results.csv", "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=cols, extrasaction="ignore")
        w.writeheader()
        for r in sorted(results, key=lambda r: (r["size"], r["task"], r["engine"])):
            w.writerow({k: (round(v, 4) if isinstance(v, float) else v) for k, v in r.items()})


if __name__ == "__main__":
    main()
