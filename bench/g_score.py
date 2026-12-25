#!/usr/bin/env python3
"""Track G scoring: per-domain crate choice.  python3 bench/g_score.py
Measured inputs: 90-day downloads and last-release date from crates.io (bench/g_crate_meta.py,
2026-11-21). Judged inputs (1-5): coverage of the MVP function list, pure-Rust/no system BLAS
(cross-platform + wasm builds), performance evidence (cited in G-analysis-libraries.md)."""
import math, os, sys, datetime
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e_score import report

TODAY = datetime.date(2026, 11, 21)
def age(d): return (TODAY - datetime.date.fromisoformat(d)).days

CRIT = {
    "coverage":   ("max", "MVP functions covered 1-5"),
    "perf":       ("max", "performance evidence 1-5"),
    "pure_rust":  ("max", "no C/Fortran deps, builds everywhere incl. wasm 1-5"),
    "adoption":   ("max", "log10 90-day downloads (measured)"),
    "staleness":  ("min", "days since last release (measured)"),
    "licence":    ("max", "Apache-2.0 compatible 1-5"),
}
W = {"coverage": 30, "perf": 20, "pure_rust": 15, "adoption": 15, "staleness": 10, "licence": 10}
AXES = (["perf"], ["coverage", "pure_rust", "adoption", "licence"])

def opt(cov, perf, pure, dl90, updated, lic=5):
    return dict(coverage=cov, perf=perf, pure_rust=pure, adoption=math.log10(dl90), staleness=age(updated), licence=lic)

DOMAINS = {
  "dense linear algebra": {
    "faer 0.24":            opt(4.5, 5.0, 5, 1_845_972, "2026-06-24"),
    "nalgebra 0.35":        opt(4.0, 3.5, 5, 18_887_930, "2026-05-24"),
    "ndarray-linalg 0.18":  opt(4.0, 4.5, 2, 545_212, "2026-01-12"),   # needs LAPACK/BLAS
  },
  "statistics / distributions / ML": {
    "statrs 0.19":          opt(3.5, 4.0, 5, 13_013_942, "2026-08-11"),
    "linfa 0.8":            opt(3.5, 3.5, 4, 591_136, "2025-12-23"),
    "smartcore 0.7":        opt(3.5, 3.0, 5, 133_535, "2026-10-26"),
  },
  "ODE solvers": {
    "diffsol 0.20":                 opt(5.0, 5.0, 4, 49_382, "2026-11-13"),  # BDF/SDIRK/ERK, sparse, sensitivities
    "ode_solvers 0.6":              opt(3.0, 3.5, 5, 396_822, "2026-06-07"),  # RK4, DOPRI5, DOP853 (non-stiff)
    "differential-equations 0.7":   opt(4.0, 3.5, 5, 6_745, "2026-10-11"),
  },
  "optimisation / fitting": {
    "argmin 0.11":                  opt(4.5, 4.0, 5, 1_592_446, "2025-09-28"),
    "levenberg-marquardt 0.15":     opt(2.5, 4.5, 5, 429_477, "2025-08-03"),
    "peroxide 0.43":                opt(4.0, 3.0, 5, 174_893, "2026-08-02"),
  },
  "PRNG for Monte Carlo": {
    "rand_xoshiro (Xoshiro256++)":  opt(5.0, 5.0, 5, 49_657_255, "2026-11-18"),
    "rand_pcg (Pcg64Mcg)":          opt(4.5, 4.5, 5, 127_239_454, "2026-11-18"),
    "rand ChaCha12 (StdRng)":       opt(4.5, 3.5, 5, 670_870_547, "2026-11-15"),
  },
  "time series": {
    "augurs 0.10 (ETS/MSTL/...)":   opt(4.5, 4.0, 4, 23_823, "2026-10-27"),
    "DuckDB SQL windows only":      opt(2.5, 5.0, 5, 2_858_309, "2026-11-20"),
    "hand-rolled on faer":          opt(2.0, 4.0, 5, 1_845_972, "2026-06-24"),
  },
}

if __name__ == "__main__":
    for d, opts in DOMAINS.items():
        report(f"Track G: {d}", opts, CRIT, W, AXES)
