#!/usr/bin/env python3
"""Tracks F/E/G: DuckDB UDF boundary cost + in-engine downsampling/stats cost.

Run: uv run --with duckdb --with pyarrow --with numpy python bench/f_duckdb_udf.py [rows]
 - built-in SQL expression       x*2.5+1           (engine-native baseline)
 - Python Arrow (vectorised) UDF  pc.add(pc.multiply(x,2.5),1)
 - Python native (row-at-a-time) UDF on 1/10 of rows, extrapolated
 - E: lttb(x,y,2000) (DuckDB 2.0+), M4-style GROUP BY pixel bucket, 2D binning 1000x1000
 - G: one-pass stats bundle: avg, stddev, skewness, kurtosis, quantile_cont, corr, regr_slope
"""
import sys, time
import duckdb, pyarrow as pa, pyarrow.compute as pc
try:
    from duckdb.sqltypes import DOUBLE  # duckdb >= 2.0
except ImportError:
    from duckdb.typing import DOUBLE

N = int(sys.argv[1]) if len(sys.argv) > 1 else 10_000_000
con = duckdb.connect()
print("duckdb", duckdb.__version__, "rows", f"{N:,}", "threads", con.execute("select current_setting('threads')").fetchone()[0])
con.execute(f"""create table t as select i::double as x, random() as y, (random()*3)::int as g
           from range({N}) r(i)""")

def timeit(label, sql, reps=3):
    best = 1e9
    for _ in range(reps):
        t0 = time.perf_counter(); con.execute(sql).fetchall(); best = min(best, time.perf_counter() - t0)
    print(f"{label:58s} {best*1e3:9.1f} ms   {N/best/1e6:8.1f} Mrows/s")
    return best

con.create_function("udf_arrow", lambda x: pc.add(pc.multiply(x, 2.5), 1.0), [DOUBLE], DOUBLE, type="arrow")
con.create_function("udf_native", lambda x: x * 2.5 + 1.0, [DOUBLE], DOUBLE, type="native")

timeit("built-in expression sum(x*2.5+1)", "select sum(x*2.5+1) from t")
timeit("Python Arrow UDF sum(udf_arrow(x))", "select sum(udf_arrow(x)) from t")
sub = N // 10
t0 = time.perf_counter(); con.execute(f"select sum(udf_native(x)) from (select x from t limit {sub})").fetchall()
el = (time.perf_counter() - t0) * 10
print(f"{'Python native UDF (1/10 rows, extrapolated x10)':58s} {el*1e3:9.1f} ms   {N/el/1e6:8.1f} Mrows/s")

print("-- E: downsampling in DuckDB")
try:
    timeit("lttb(x, y, 2000)  [DuckDB 2.0 built-in]", "select lttb(x, y, 2000) from t")
except Exception as e:
    print("lttb unavailable:", str(e)[:80])
timeit("M4 (min/max/first/last per 2000 px buckets)", f"""
  select b, min(y), max(y), arg_min(y,x), arg_max(y,x) from
  (select floor((x - 0) / ({N}/2000.0))::int b, x, y from t) group by b""")
timeit("2D bin 1000x1000 heatmap counts", f"""
  select floor(x/({N}/1000.0))::int bx, floor(y*1000)::int bin_y, count(*) from t group by all""")
print("-- G: stats aggregates")
timeit("avg,stddev,skew,kurt,median,p95,corr,regr_slope by g", """
  select g, avg(y), stddev_samp(y), skewness(y), kurtosis(y), quantile_cont(y,0.5),
         quantile_cont(y,0.95), corr(x,y), regr_slope(y,x) from t group by g""")
