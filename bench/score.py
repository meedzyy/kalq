"""Track B multi-criteria decision analysis (MCDA) for the data engine.

Inputs : results/engine_results.json (measured by engine_bench.py)
         QUALITATIVE table below (from web research, see docs/research/B-engine.md, 2026-11-21)
Outputs: results/score_engine.json, results/pareto_engine.png (+ printed tables)

Method
  1. Criterion raw values per candidate (higher = better after sign flip).
       speed      : geometric mean over all benchmark cells (10M/50M/100M, excl. pandas-only)
                    of t_best / t_engine  (relative speed, 1.0 = fastest on every task).
                    Failed cell (OOM/timeout/error) = 2x slowest successful time for that cell.
       memory_ooc : 0.5 * measured (geo-mean of min_rss/rss over cells; ooc_gb pass rate x it)
                    + 0.5 * qualitative spill coverage (0-5 -> 0-1).
       features   : qualitative SQL/function breadth (0-5).
       io         : 0.7 * qualitative connectors (0-5 -> 0-1) + 0.3 * measured CSV load speed.
       rust_embed : qualitative (0-5).
       maturity   : qualitative (0-5).
       binary     : estimated MB added to a stripped release binary (lower better).
       wasm       : qualitative (0-5).
  2. Min-max normalise each criterion across candidates to [0,1].
  3. Weighted sum with base weights.
  4. Pareto frontier: x = normalised speed, y = weighted capability (all non-speed criteria).
  5. Sensitivity: each weight x0.7 / x1.3 (renormalised) -> winner; Monte-Carlo Dirichlet draws
     centred on base weights (concentration 30 and a diffuse alpha=1 stress test) -> win %.

Hybrid (DuckDB + Polars): speed/memory = per-cell best of the two; features/io = max;
complexity penalties: rust_embed = min - 1.0, maturity = min, binary = sum, wasm = DuckDB - 1.0
(the Polars half has no first-class WASM build).
"""
from __future__ import annotations

import json
import math
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
RES = HERE / "results"

WEIGHTS = {"speed": 0.30, "memory_ooc": 0.15, "features": 0.15, "io": 0.12,
           "rust_embed": 0.10, "maturity": 0.08, "binary": 0.05, "wasm": 0.05}
LOWER_IS_BETTER = {"binary"}
CANDS = ["DuckDB", "Polars", "DataFusion", "DuckDB+Polars"]
ENGINE_COLS = {"DuckDB": ["duckdb"], "Polars": ["polars", "polars_stream"],
               "DataFusion": ["datafusion"], "DuckDB+Polars": ["duckdb", "polars", "polars_stream"]}

# Qualitative 0-5 scores; justification and URLs in docs/research/B-engine.md.
QUAL = {
    #                spill  features io  rust_embed maturity binary_MB wasm
    "DuckDB":       (4.5,   5.0,     5.0, 3.5,      4.5,     45,       5.0),
    "Polars":       (3.0,   3.5,     3.0, 3.0,      4.0,     30,       2.0),
    "DataFusion":   (3.5,   4.0,     3.5, 5.0,      4.0,     40,       2.5),
}
_d, _p = QUAL["DuckDB"], QUAL["Polars"]
QUAL["DuckDB+Polars"] = (max(_d[0], _p[0]), max(_d[1], _p[1]), max(_d[2], _p[2]),
                         min(_d[3], _p[3]) - 1.0, min(_d[4], _p[4]), _d[5] + _p[5], _d[6] - 1.0)


def load_cells():
    data = json.loads((RES / "engine_results.json").read_text())
    cells = {}
    for r in data["results"]:
        cells.setdefault((r["size"], r["task"]), {})[r["engine"]] = r
    return data["meta"], cells


def cand_time(cell: dict, cand: str, worst: float) -> float:
    ts = [cell[e]["median_s"] for e in ENGINE_COLS[cand] if e in cell and cell[e]["status"] == "ok"]
    return min(ts) if ts else 2 * worst


def cand_rss(cell: dict, cand: str, worst: float) -> float:
    rs = [cell[e]["peak_rss_mb"] for e in ENGINE_COLS[cand] if e in cell and cell[e]["status"] == "ok"]
    return min(rs) if rs else 2 * worst


def geo(xs):
    return math.exp(sum(math.log(x) for x in xs) / len(xs))


def raw_criteria(cells):
    keys = [k for k in cells if any(e in cells[k] for e in ("duckdb", "datafusion"))]
    speed, mem, csv_speed, ooc_pass = {}, {}, {}, {}
    rel_t = {c: [] for c in CANDS}
    rel_m = {c: [] for c in CANDS}
    for k in keys:
        cell = cells[k]
        ok = [v for e, v in cell.items() if v["status"] == "ok" and e != "pandas"]
        worst_t = max(v["median_s"] for v in ok)
        worst_m = max(v["peak_rss_mb"] for v in ok)
        ts = {c: cand_time(cell, c, worst_t) for c in CANDS}
        ms = {c: cand_rss(cell, c, worst_m) for c in CANDS}
        bt, bm = min(ts.values()), min(ms.values())
        for c in CANDS:
            rel_t[c].append(bt / ts[c])
            rel_m[c].append(bm / ms[c])
    for c in CANDS:
        speed[c] = geo(rel_t[c])
        ooc_cells = [cells[k] for k in keys if k[1] == "ooc_gb"]
        passed = sum(any(cell.get(e, {}).get("status") == "ok" for e in ENGINE_COLS[c]) for cell in ooc_cells)
        ooc_pass[c] = passed / max(1, len(ooc_cells))
        mem[c] = 0.5 * geo(rel_m[c]) * ooc_pass[c] + 0.5 * QUAL[c][0] / 5
        cl = cells.get(("10M", "csv_load"), {})
        tcsv = {cc: cand_time(cl, cc, 10.0) for cc in CANDS}
        csv_speed[c] = min(tcsv.values()) / tcsv[c]
    raw = {}
    for c in CANDS:
        q = QUAL[c]
        raw[c] = {"speed": speed[c], "memory_ooc": mem[c], "features": q[1],
                  "io": 0.7 * q[2] / 5 + 0.3 * csv_speed[c], "rust_embed": q[3],
                  "maturity": q[4], "binary": q[5], "wasm": q[6]}
    return raw, {"rel_speed": speed, "ooc_pass": ooc_pass, "csv_rel_speed": csv_speed,
                 "n_cells": len(keys)}


def normalise(raw):
    norm = {c: {} for c in CANDS}
    for crit in WEIGHTS:
        vals = [raw[c][crit] for c in CANDS]
        lo, hi = min(vals), max(vals)
        for c in CANDS:
            x = 0.5 if hi == lo else (raw[c][crit] - lo) / (hi - lo)
            norm[c][crit] = 1 - x if crit in LOWER_IS_BETTER else x
    return norm


def scores(norm, w):
    tot = sum(w.values())
    return {c: sum(norm[c][k] * w[k] / tot for k in w) for c in CANDS}


def pareto(points):
    front = []
    for c, (x, y) in points.items():
        dominated = any((x2 >= x and y2 >= y) and (x2 > x or y2 > y) for c2, (x2, y2) in points.items() if c2 != c)
        if not dominated:
            front.append(c)
    return front


def main():
    meta, cells = load_cells()
    raw, extra = raw_criteria(cells)
    norm = normalise(raw)
    base = scores(norm, WEIGHTS)
    ranking = sorted(base, key=base.get, reverse=True)

    cap_w = {k: v for k, v in WEIGHTS.items() if k != "speed"}
    pts = {c: (norm[c]["speed"], scores(norm, cap_w)[c]) for c in CANDS}
    front = pareto(pts)

    # one-at-a-time +-30% sensitivity
    oat = []
    for k in WEIGHTS:
        for f in (0.7, 1.3):
            w = dict(WEIGHTS)
            w[k] *= f
            s = scores(norm, w)
            oat.append({"criterion": k, "factor": f, "winner": max(s, key=s.get),
                        "scores": {c: round(v, 4) for c, v in s.items()}})

    # Monte Carlo Dirichlet
    rng = np.random.default_rng(42)
    keys = list(WEIGHTS)
    base_vec = np.array([WEIGHTS[k] for k in keys])
    mc = {}
    for label, alpha in (("dirichlet_conc30", base_vec * 30), ("dirichlet_conc10", base_vec * 10),
                         ("uniform_alpha1", np.ones(len(keys)))):
        draws = rng.dirichlet(alpha, 20000)
        M = np.array([[norm[c][k] for k in keys] for c in CANDS])  # cands x crit
        S = draws @ M.T
        wins = np.bincount(S.argmax(axis=1), minlength=len(CANDS)) / len(draws)
        mc[label] = {c: float(wins[i]) for i, c in enumerate(CANDS)}
    # also without the hybrid
    M3 = np.array([[norm[c][k] for k in keys] for c in CANDS[:3]])
    S3 = rng.dirichlet(base_vec * 30, 20000) @ M3.T
    w3 = np.bincount(S3.argmax(axis=1), minlength=3) / len(S3)
    mc["dirichlet_conc30_single_engines_only"] = {c: float(w3[i]) for i, c in enumerate(CANDS[:3])}

    # robustness: ratio-to-best normalisation (x/max; min/x for lower-is-better) instead of min-max,
    # which exaggerates small gaps when there are only 4 candidates
    norm_ratio = {c: {} for c in CANDS}
    for k in WEIGHTS:
        vals = [raw[c][k] for c in CANDS]
        for c in CANDS:
            norm_ratio[c][k] = (min(vals) / raw[c][k]) if k in LOWER_IS_BETTER else raw[c][k] / max(vals)
    ratio_scores = scores(norm_ratio, WEIGHTS)
    Mr = np.array([[norm_ratio[c][k] for k in keys] for c in CANDS])
    Sr = rng.dirichlet(base_vec * 30, 20000) @ Mr.T
    wr = np.bincount(Sr.argmax(axis=1), minlength=len(CANDS)) / len(Sr)
    mc["ratio_norm_dirichlet_conc30"] = {c: float(wr[i]) for i, c in enumerate(CANDS)}

    out = {"weights": WEIGHTS, "ratio_norm_scores": ratio_scores, "qualitative": QUAL, "raw": raw, "normalised": norm,
           "extra": extra, "score": base, "ranking": ranking, "pareto_points": pts,
           "pareto_front": front, "oat_sensitivity": oat, "monte_carlo_win_pct": mc,
           "oat_winner_always": sorted({o["winner"] for o in oat})}
    (RES / "score_engine.json").write_text(json.dumps(out, indent=1))

    print("criterion".ljust(12), *[c.rjust(14) for c in CANDS])
    for k in WEIGHTS:
        print(f"{k:<12}", *[f"{raw[c][k]:>8.3f} ({norm[c][k]:.2f})" for c in CANDS])
    print("SCORE".ljust(12), *[f"{base[c]:>14.3f}" for c in CANDS])
    print("ratio-norm scores:", {c: round(v, 3) for c, v in ratio_scores.items()})
    print("ranking:", ranking, "pareto:", front)
    print("OAT winners:", out["oat_winner_always"])
    for o in oat:
        print(f"  {o['criterion']:<11} x{o['factor']}: {o['winner']}")
    for k, v in mc.items():
        print(k, {c: f"{p*100:.1f}%" for c, p in v.items()})

    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    fig, ax = plt.subplots(figsize=(7, 5), dpi=130)
    for c, (x, y) in pts.items():
        on = c in front
        ax.scatter(x, y, s=140, color="#1f6feb" if on else "#8b949e", zorder=3,
                   edgecolor="black", linewidth=0.6)
        ax.annotate(f"{c}\n(score {base[c]:.2f})", (x, y), textcoords="offset points", xytext=(8, 6), fontsize=9)
    fr = sorted((pts[c] for c in front), key=lambda p: p[0])
    ax.plot([p[0] for p in fr], [p[1] for p in fr], "--", color="#1f6feb", zorder=2, label="Pareto frontier")
    ax.set_xlabel("Speed (normalised, measured; 1 = fastest)")
    ax.set_ylabel("Capability (weighted non-speed criteria, normalised)")
    ax.set_title("Track B: engine speed vs capability (2026-11-21, an Apple silicon Mac, 8 cores, 8 GB)")
    ax.set_xlim(-0.08, 1.25)
    ax.set_ylim(-0.08, 1.1)
    ax.grid(alpha=0.3)
    ax.legend(loc="lower left")
    fig.tight_layout()
    fig.savefig(RES / "pareto_engine.png")
    print("saved", RES / "pareto_engine.png")


if __name__ == "__main__":
    main()
