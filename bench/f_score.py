#!/usr/bin/env python3
"""Track F scoring: plugin / kernel boundary mechanisms.
Uses the MCDA helper in bench/e_score.py.   python3 bench/f_score.py
Evidence for perf scores: bench/f_arrow_ipc.py, bench/f_wasm_overhead/, bench/f_duckdb_udf.py.
Mechanisms are not mutually exclusive; we score them per *role* so the architecture can
pick the best mechanism for each role (sandboxed functions vs language kernels)."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from e_score import report

CRIT = {
    "isolation":  ("max", "crash containment 1-5"),
    "security":   ("max", "sandbox + enforceable permission manifest 1-5"),
    "latency":    ("max", "per-call overhead (UDF called per batch inside a query) 1-5"),
    "throughput": ("max", "bulk Arrow data movement across the boundary 1-5"),
    "reach":      ("max", "languages supported in practice 1-5"),
    "simplicity": ("max", "effort to ship in MVP 1-5"),
    "maturity":   ("max", "stability of spec/tooling in Nov 2026 1-5"),
    "licence":    ("max", "Apache-2.0 compatibility 1-5"),
}
OPTS = {
    "wasmtime + WIT components":     dict(isolation=5, security=5, latency=5, throughput=4.0, reach=3.5, simplicity=3.0, maturity=4.0, licence=5),
    "Extism (wasm, byte ABI)":       dict(isolation=5, security=4, latency=4, throughput=3.0, reach=4.0, simplicity=4.5, maturity=4.0, licence=5),
    "Wasmer (+WASIX)":               dict(isolation=5, security=4, latency=5, throughput=4.0, reach=3.0, simplicity=3.5, maturity=3.0, licence=5),
    "native dylib (C ABI)":          dict(isolation=1, security=1, latency=5, throughput=5.0, reach=4.0, simplicity=3.0, maturity=4.0, licence=5),
    "DuckDB loadable extension":     dict(isolation=1, security=1, latency=5, throughput=5.0, reach=2.0, simplicity=3.0, maturity=3.5, licence=5),
    "embedded interpreter (PyO3..)": dict(isolation=1, security=1, latency=3, throughput=4.0, reach=2.0, simplicity=3.0, maturity=5.0, licence=5),
    "subprocess + Arrow IPC stdio":  dict(isolation=5, security=2.5, latency=2, throughput=4.0, reach=4.5, simplicity=5.0, maturity=4.0, licence=5),
    "Jupyter protocol kernel":       dict(isolation=5, security=2, latency=1, throughput=2.0, reach=5.0, simplicity=3.0, maturity=5.0, licence=5),
}
AXES = (["latency", "throughput"], ["isolation", "security", "reach", "simplicity", "maturity"])

ROLE_FN = {"isolation": 15, "security": 20, "latency": 15, "throughput": 10, "reach": 10, "simplicity": 10, "maturity": 15, "licence": 5}
ROLE_KERNEL = {"isolation": 20, "security": 5, "latency": 5, "throughput": 15, "reach": 25, "simplicity": 15, "maturity": 10, "licence": 5}

if __name__ == "__main__":
    report("Track F role 1: sandboxed function/importer/exporter/visual plugins", OPTS, CRIT, ROLE_FN, AXES)
    report("Track F role 2: language kernels (Python/R/Julia/JS...)", OPTS, CRIT, ROLE_KERNEL, AXES)
