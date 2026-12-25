#!/usr/bin/env python3
"""Shared MCDA helper (used by e_/f_/g_ score scripts) + Track E scoring.

Method (docs/research/README.md): weighted criteria -> evidence -> min-max
normalisation per criterion (0..1, direction-aware) -> weighted sum ->
Pareto frontier on (speed, quality) axes -> +/-30% one-at-a-time weight
sensitivity (re-normalised weights); report how often the winner changes.
Stdlib only:  python3 bench/e_score.py
"""
import math

def normalise(vals, higher_is_better=True):
    lo, hi = min(vals), max(vals)
    if hi == lo:
        return [1.0 for _ in vals]
    return [((v - lo) / (hi - lo)) if higher_is_better else ((hi - v) / (hi - lo)) for v in vals]

def scores(options, criteria, weights):
    names = list(options)
    norm = {}
    for c, (direction, _) in criteria.items():
        col = normalise([options[n][c] for n in names], direction == "max")
        norm[c] = dict(zip(names, col))
    tot = sum(weights.values())
    return {n: sum(weights[c] / tot * norm[c][n] for c in criteria) for n in names}, norm

def pareto(options, axes, norm):
    """axes = (groupA, groupB): lists of criteria; each option gets mean normalised
    score per group; return names not dominated on both."""
    pts = {n: tuple(sum(norm[c][n] for c in g) / len(g) for g in axes) for n in options}
    front = [n for n in pts if not any(
        all(pts[m][i] >= pts[n][i] for i in range(2)) and any(pts[m][i] > pts[n][i] for i in range(2))
        for m in pts if m != n)]
    return front, pts

def sensitivity(options, criteria, weights, delta=0.30):
    base, _ = scores(options, criteria, weights)
    winner = max(base, key=base.get)
    flips, runs, rank_hist = [], 0, {}
    for c in criteria:
        for f in (1 - delta, 1 + delta):
            w = dict(weights); w[c] = weights[c] * f
            s, _ = scores(options, criteria, w)
            top = max(s, key=s.get); runs += 1
            rank_hist[top] = rank_hist.get(top, 0) + 1
            if top != winner:
                flips.append((c, f, top))
    return winner, flips, runs, rank_hist

def report(title, options, criteria, weights, axes):
    s, norm = scores(options, criteria, weights)
    print(f"\n=== {title} ===")
    print("weights:", ", ".join(f"{c}={w}" for c, w in weights.items()))
    for n in sorted(s, key=s.get, reverse=True):
        print(f"  {n:34s} {s[n]*100:6.1f}")
    front, pts = pareto(options, axes, norm)
    print(f"Pareto frontier ({'+'.join(axes[0])} vs {'+'.join(axes[1])}):")
    for n in sorted(front, key=lambda n: -pts[n][0]):
        print(f"  {n:34s} speed={pts[n][0]:.2f} quality={pts[n][1]:.2f}")
    winner, flips, runs, hist = sensitivity(options, criteria, weights)
    print(f"±30% sensitivity: winner '{winner}' holds in {runs-len(flips)}/{runs} perturbations")
    for c, f, top in flips:
        print(f"  flip: {c} x{f:.1f} -> {top}")
    return s

# ---------------------------------------------------------------- Track E
# Measured: bundle_kb (bench/e_bundle_sizes.py, raw minified KB, 2026-11-21).
# perf_log10_pts: log10 of points interactively renderable (~>=20 fps pan/zoom) client-side,
#   from cited benchmarks (see docs/research/E-visualisation.md §3); 1-5 judged scores elsewhere.
E_CRITERIA = {
    "perf":      ("max", "log10 interactive points, client side"),
    "beauty":    ("max", "quality of defaults 1-5"),
    "ndim":      ("max", "encodings x,y,z,colour,size,shape,opacity,facet,time 1-5"),
    "animation": ("max", "time/animation & slider 1-5"),
    "spec":      ("max", "declarative JSON spec, schema, generate from Rust 1-5"),
    "export":    ("max", "PNG/SVG/PDF without a browser, from Rust 1-5"),
    "bundle":    ("min", "standalone HTML payload, raw KB (measured)"),
    "ecosystem": ("max", "maintenance, community, docs 1-5"),
    "licence":   ("max", "Apache-2.0 compatibility 1-5"),
}
E_WEIGHTS = {"perf": 20, "beauty": 15, "ndim": 12, "animation": 10, "spec": 15,
             "export": 12, "bundle": 8, "ecosystem": 5, "licence": 3}
E_OPTIONS = {
    #                      perf  beauty ndim anim spec export bundle eco lic
    "Vega-Lite+vega-embed": dict(perf=5.0, beauty=4.0, ndim=4.0, animation=3.0, spec=5.0, export=5.0, bundle=821,  ecosystem=4.0, licence=5),
    "Apache ECharts(+GL)":  dict(perf=6.5, beauty=5.0, ndim=4.5, animation=5.0, spec=4.0, export=4.0, bundle=1096, ecosystem=5.0, licence=5),
    "Plotly.js":            dict(perf=6.0, beauty=3.5, ndim=5.0, animation=4.0, spec=4.0, export=2.0, bundle=4729, ecosystem=4.0, licence=5),
    "Observable Plot":      dict(perf=4.5, beauty=5.0, ndim=3.5, animation=1.0, spec=2.0, export=3.0, bundle=481,  ecosystem=3.5, licence=5),
    "Mosaic vgplot":        dict(perf=6.5, beauty=4.5, ndim=3.5, animation=1.5, spec=4.0, export=3.0, bundle=841,  ecosystem=3.0, licence=5),
    "deck.gl":              dict(perf=7.0, beauty=3.0, ndim=4.0, animation=4.0, spec=3.0, export=2.0, bundle=2029, ecosystem=4.0, licence=5),
    "regl/WebGPU custom":   dict(perf=7.0, beauty=2.0, ndim=5.0, animation=4.0, spec=3.0, export=2.0, bundle=85,   ecosystem=2.0, licence=5),
    "Perspective":          dict(perf=6.5, beauty=3.0, ndim=3.0, animation=1.0, spec=3.0, export=2.0, bundle=3828, ecosystem=3.0, licence=5),
    "uPlot":                dict(perf=5.5, beauty=3.0, ndim=1.0, animation=1.0, spec=2.0, export=2.0, bundle=50,   ecosystem=3.0, licence=5),
    "Chart.js":             dict(perf=5.0, beauty=3.5, ndim=2.0, animation=4.0, spec=3.0, export=2.0, bundle=205,  ecosystem=5.0, licence=5),
}
E_AXES = (["perf", "bundle"], ["beauty", "ndim", "animation", "spec", "export"])

if __name__ == "__main__":
    report("Track E: visualisation (client-side perf, no server aggregation)", E_OPTIONS, E_CRITERIA, E_WEIGHTS, E_AXES)
    # Scenario: with server-side aggregation (DuckDB M4/LTTB/binning) every library only ever
    # receives <= ~1e5-1e6 marks, so raw client perf matters less; halve its weight.
    w2 = dict(E_WEIGHTS); w2["perf"] = 10
    report("Track E scenario: server-side aggregation in place (perf weight 20->10)", E_OPTIONS, E_CRITERIA, w2, E_AXES)
