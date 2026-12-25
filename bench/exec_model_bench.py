"""Track D execution-model benchmark: vectorised column formulas vs a cell-level
incremental dependency graph.

(a) VECTORISED: the Excel-ish formulas
        =SUMIFS(T[amount], T[cat], "YES")        -> SUM(CASE WHEN cat='YES' THEN amount END)
        =[@amount]*1.1  (computed column)        -> amount * 1.1
    compiled to SQL (DuckDB) / Polars expressions / NumPy over 10M in-memory rows
    (data pre-loaded so we time the formula, not the IO). Also at 25k rows so it can be
    compared like-for-like with the graph sheet below.

(b) CELL GRAPH: a naive pure-Python spreadsheet engine with ~100k cells:
        A_i  input amount              (N rows)
        K_i  input category            (N rows)
        B_i  = A_i * 1.1               (N formula cells)
        R_i  = R_{i-1} + B_i           (N formula cells; running total -> long chain)
        S    = SUMIFS(B, K, "YES")     (1 cell, depends on 2N cells)
        T    = S / R_N
    with N = 25,000 -> 100,002 cells. Formulas are stored as small ASTs and evaluated by a
    tree-walking interpreter (what a straightforward formula engine does).
    Measured: full recalc (Kahn topological order), and incremental recalc after editing
    one input (dirty-mark transitive dependents, topo-order the dirty set, re-evaluate).
    Variant: S maintained by a delta rule (O(1) per changed B) instead of full rescan.

Output: results/exec_model_results.json
"""
from __future__ import annotations

import json
import platform
import statistics
import time
from collections import defaultdict, deque
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
RES = HERE / "results"
DATA = HERE / "data"
N_ROWS_GRAPH = 25_000
REPEAT = 5


def timeit(fn, repeat=REPEAT):
    fn()  # warm
    ts = []
    for _ in range(repeat):
        t0 = time.perf_counter()
        fn()
        ts.append(time.perf_counter() - t0)
    return statistics.median(ts)


# ----------------------------------------------------------------------------- (a) vectorised
def bench_vectorised(n: int) -> dict:
    import duckdb
    import polars as pl

    fact = DATA / "fact_10M.parquet"
    if n == 10_000_000 and fact.exists():
        df = pl.read_parquet(fact, columns=["v3", "cat"]).rename({"v3": "amount"})
    else:
        rng = np.random.default_rng(1)
        df = pl.DataFrame({"amount": np.round(rng.random(n) * 100, 2),
                           "cat": rng.choice(["YES", "NO", "MAYBE"], n, p=[.3, .5, .2])})
    con = duckdb.connect()
    con.register("df_arrow", df.to_arrow())
    con.execute("CREATE TABLE t AS SELECT * FROM df_arrow")
    amount = df["amount"].to_numpy()
    is_yes = (df["cat"] == "YES").to_numpy()

    out = {"rows": n}
    out["duckdb_sumifs_s"] = timeit(lambda: con.execute(
        "SELECT SUM(CASE WHEN cat='YES' THEN amount END) FROM t").fetchone())
    out["duckdb_computed_col_s"] = timeit(lambda: con.execute(
        "SELECT amount * 1.1 AS amount_x FROM t").to_arrow_table())
    out["polars_sumifs_s"] = timeit(lambda: df.select(
        pl.col("amount").filter(pl.col("cat") == "YES").sum()))
    out["polars_computed_col_s"] = timeit(lambda: df.with_columns(
        (pl.col("amount") * 1.1).alias("amount_x")))
    out["numpy_sumifs_s"] = timeit(lambda: amount[is_yes].sum())
    out["numpy_computed_col_s"] = timeit(lambda: amount * 1.1)
    for k in list(out):
        if k.endswith("_s"):
            out[k[:-2] + "_rows_per_s"] = n / out[k]
    return out


# ----------------------------------------------------------------------------- (b) cell graph
# AST nodes: ("const", v) | ("ref", cell) | ("mul", a, b) | ("add", a, b) | ("div", a, b)
#            ("sumifs", [sum_cells], [crit_cells], crit)
def refs_of(ast) -> list[str]:
    tag = ast[0]
    if tag == "const":
        return []
    if tag == "ref":
        return [ast[1]]
    if tag == "sumifs":
        return list(ast[1]) + list(ast[2])
    return refs_of(ast[1]) + refs_of(ast[2])


class Sheet:
    def __init__(self):
        self.values: dict[str, object] = {}
        self.formulas: dict[str, tuple] = {}
        self.deps = defaultdict(list)       # cell -> cells it depends on
        self.rdeps = defaultdict(list)      # cell -> cells depending on it
        self.delta_sum = False              # use delta rule for SUMIFS nodes

    def set_input(self, cell, v):
        self.values[cell] = v

    def set_formula(self, cell, ast):
        self.formulas[cell] = ast
        for r in refs_of(ast):
            self.deps[cell].append(r)
            self.rdeps[r].append(cell)

    def ev(self, ast):
        tag = ast[0]
        if tag == "const":
            return ast[1]
        if tag == "ref":
            return self.values[ast[1]]
        if tag == "mul":
            return self.ev(ast[1]) * self.ev(ast[2])
        if tag == "add":
            return self.ev(ast[1]) + self.ev(ast[2])
        if tag == "div":
            d = self.ev(ast[2])
            return self.ev(ast[1]) / d if d else float("nan")
        if tag == "sumifs":
            vals, sums, crits, crit = self.values, ast[1], ast[2], ast[3]
            s = 0.0
            for sc, cc in zip(sums, crits):
                if vals[cc] == crit:
                    s += vals[sc]
            return s
        raise ValueError(tag)

    def topo(self, subset=None) -> list[str]:
        cells = self.formulas.keys() if subset is None else subset
        cellset = set(cells)
        indeg = {c: 0 for c in cellset}
        for c in cellset:  # O(edges inside the subset), not O(all precedents)
            for r in self.rdeps[c]:
                if r in cellset:
                    indeg[r] += 1
        q = deque(c for c, k in indeg.items() if k == 0)
        order = []
        while q:
            c = q.popleft()
            order.append(c)
            for r in self.rdeps[c]:
                if r in indeg:
                    indeg[r] -= 1
                    if indeg[r] == 0:
                        q.append(r)
        if len(order) != len(cellset):
            raise RuntimeError("#CIRC!")
        return order

    def full_recalc(self) -> int:
        order = self.topo()
        vals, ev, f = self.values, self.ev, self.formulas
        for c in order:
            vals[c] = ev(f[c])
        return len(order)

    def edit(self, cell, v) -> int:
        """Change one input; recompute only the dirty transitive dependents."""
        old = self.values[cell]
        self.values[cell] = v
        dirty, q = set(), deque([cell])
        while q:
            c = q.popleft()
            for r in self.rdeps[c]:
                if r not in dirty:
                    dirty.add(r)
                    q.append(r)
        order = self.topo(dirty)
        vals, ev, f = self.values, self.ev, self.formulas
        changed = {cell: (old, v)}
        for c in order:
            ast = f[c]
            if self.delta_sum and ast[0] == "sumifs":
                vals[c] = self._delta_sumifs(c, ast, changed)
                continue
            before = vals.get(c)
            vals[c] = ev(ast)
            changed[c] = (before, vals[c])
        return len(order)

    def _delta_sumifs(self, c, ast, changed):
        # O(#changed precedents) update instead of an O(N) rescan
        s = self.values[c]
        idx = self._sumifs_index(c, ast)
        crit = ast[3]
        vals = self.values
        for cell, (old, new) in changed.items():
            if cell in idx["sum"]:
                k = idx["sum"][cell]
                if vals[k] == crit:
                    s += new - old
            elif cell in idx["crit"]:
                sc = idx["crit"][cell]
                if old == crit and new != crit:
                    s -= vals[sc]
                elif old != crit and new == crit:
                    s += vals[sc]
        return s

    _idx_cache: dict = {}

    def _sumifs_index(self, c, ast):
        if c not in self._idx_cache:
            self._idx_cache[c] = {"sum": dict(zip(ast[1], ast[2])), "crit": dict(zip(ast[2], ast[1]))}
        return self._idx_cache[c]


def build_sheet(n: int) -> Sheet:
    rng = np.random.default_rng(7)
    amounts = np.round(rng.random(n) * 100, 2).tolist()
    cats = rng.choice(["YES", "NO", "MAYBE"], n, p=[.3, .5, .2]).tolist()
    sh = Sheet()
    for i in range(n):
        sh.set_input(f"A{i}", amounts[i])
        sh.set_input(f"K{i}", cats[i])
        sh.set_formula(f"B{i}", ("mul", ("ref", f"A{i}"), ("const", 1.1)))
        prev = ("ref", f"R{i-1}") if i else ("const", 0.0)
        sh.set_formula(f"R{i}", ("add", prev, ("ref", f"B{i}")))
    sh.set_formula("S", ("sumifs", [f"B{i}" for i in range(n)], [f"K{i}" for i in range(n)], "YES"))
    sh.set_formula("T", ("div", ("ref", "S"), ("ref", f"R{n-1}")))
    return sh


def bench_graph(n: int) -> dict:
    t0 = time.perf_counter()
    sh = build_sheet(n)
    build_s = time.perf_counter() - t0
    n_cells = len(sh.values) + len(sh.formulas) - len([c for c in sh.formulas if c in sh.values])
    t0 = time.perf_counter()
    n_eval = sh.full_recalc()
    first_full = time.perf_counter() - t0
    full = timeit(sh.full_recalc, repeat=3)

    # verify against numpy
    a = np.array([sh.values[f"A{i}"] for i in range(n)])
    k = np.array([sh.values[f"K{i}"] for i in range(n)])
    assert abs(sh.values["S"] - (a[k == "YES"] * 1.1).sum()) < 1e-6 * max(1, abs(sh.values["S"]))

    out = {"rows": n, "total_cells": n_cells, "formula_cells": len(sh.formulas),
           "build_s": build_s, "full_recalc_first_s": first_full, "full_recalc_s": full,
           "full_recalc_cells_per_s": n_eval / full, "edits": {}}

    def edit_case(name, cell, gen, delta=False):
        sh.delta_sum = delta
        vals = [gen(j) for j in range(REPEAT + 1)]
        ts, ndirty = [], 0
        for j, v in enumerate(vals):
            t0 = time.perf_counter()
            ndirty = sh.edit(cell, v)
            if j:
                ts.append(time.perf_counter() - t0)
        out["edits"][name] = {"cell": cell, "dirty_cells": ndirty,
                              "latency_ms": statistics.median(ts) * 1e3, "delta_sumifs": delta}

    last = n - 1
    flip = lambda j: "YES" if j % 2 else "NO"  # noqa: E731
    edit_case("edit_last_amount (short chain)", f"A{last}", lambda j: 50.0 + j)
    edit_case("edit_last_amount + delta SUMIFS", f"A{last}", lambda j: 60.0 + j, delta=True)
    edit_case("edit_category (only SUMIFS dirty)", f"K{n//2}", flip)
    edit_case("edit_category + delta SUMIFS", f"K{n//2}", flip, delta=True)
    edit_case("edit_mid_amount (half chain)", f"A{n//2}", lambda j: 10.0 + j)
    edit_case("edit_first_amount (whole chain)", "A0", lambda j: 20.0 + j)
    edit_case("edit_first_amount + delta SUMIFS", "A0", lambda j: 30.0 + j, delta=True)
    sh.delta_sum = False
    sh.full_recalc()
    a = np.array([sh.values[f"A{i}"] for i in range(n)])
    k = np.array([sh.values[f"K{i}"] for i in range(n)])
    assert abs(sh.values["S"] - (a[k == "YES"] * 1.1).sum()) < 1e-6 * max(1, abs(sh.values["S"]))
    return out


def bench_vectorised_recalc_small(n: int) -> dict:
    """Same 25k-row sheet expressed as columns, fully recomputed vectorised after an edit."""
    import duckdb
    import polars as pl

    rng = np.random.default_rng(7)
    amount = np.round(rng.random(n) * 100, 2)
    cat = rng.choice(["YES", "NO", "MAYBE"], n, p=[.3, .5, .2])
    df = pl.DataFrame({"amount": amount, "cat": cat})

    def polars_recalc():
        d = df.with_columns((pl.col("amount") * 1.1).alias("B"))
        d = d.with_columns(pl.col("B").cum_sum().alias("R"))
        s = d.select(pl.col("B").filter(pl.col("cat") == "YES").sum()).item()
        return s / d["R"][-1]

    con = duckdb.connect()
    con.register("src", df.to_arrow())
    con.execute("CREATE TABLE t AS SELECT row_number() OVER () AS i, * FROM src")

    def duckdb_recalc():
        con.execute("UPDATE t SET amount = amount + 1 WHERE i = 1")
        return con.execute(
            "WITH b AS (SELECT i, cat, amount*1.1 AS B FROM t), "
            "r AS (SELECT SUM(B) OVER (ORDER BY i) AS R, B, cat FROM b) "
            "SELECT SUM(CASE WHEN cat='YES' THEN B END) / MAX(R) FROM r").fetchone()

    def numpy_recalc():
        amount[0] += 1
        b = amount * 1.1
        r = np.cumsum(b)
        return b[cat == "YES"].sum() / r[-1]

    return {"rows": n,
            "polars_full_column_recalc_ms": timeit(polars_recalc) * 1e3,
            "duckdb_update_plus_recalc_ms": timeit(duckdb_recalc) * 1e3,
            "numpy_full_column_recalc_ms": timeit(numpy_recalc) * 1e3}


def main() -> None:
    RES.mkdir(exist_ok=True)
    res = {"meta": {"date": "2026-11-21", "python": platform.python_version(),
                    "machine": f"{platform.platform()} 8 cores 8GB"}}
    print("vectorised 10M ...", flush=True)
    res["vectorised_10M"] = bench_vectorised(10_000_000)
    print(json.dumps(res["vectorised_10M"], indent=1))
    print("vectorised 25k ...", flush=True)
    res["vectorised_25k"] = bench_vectorised(N_ROWS_GRAPH)
    res["vectorised_recalc_25k"] = bench_vectorised_recalc_small(N_ROWS_GRAPH)
    print(json.dumps(res["vectorised_recalc_25k"], indent=1))
    print("cell graph ...", flush=True)
    res["graph_100k_cells"] = bench_graph(N_ROWS_GRAPH)
    print(json.dumps(res["graph_100k_cells"], indent=1))
    g = res["graph_100k_cells"]
    v = res["vectorised_10M"]
    res["derived"] = {
        "graph_cells_per_s": g["full_recalc_cells_per_s"],
        "vectorised_computed_col_rows_per_s_polars": v["polars_computed_col_rows_per_s"],
        "speedup_vectorised_vs_graph_per_cell": v["polars_computed_col_rows_per_s"] / g["full_recalc_cells_per_s"],
        "extrapolated_graph_full_recalc_10M_rows_s": 4 * 10_000_000 / g["full_recalc_cells_per_s"],
    }
    print(json.dumps(res["derived"], indent=1))
    (RES / "exec_model_results.json").write_text(json.dumps(res, indent=1))


if __name__ == "__main__":
    main()
