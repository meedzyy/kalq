#!/usr/bin/env python3
"""Tracks F/G: pull latest version, licence, last-update date and downloads for
candidate Rust crates from the crates.io API (stdlib only).
python3 bench/g_crate_meta.py [crate ...]  -> markdown table on stdout."""
import json, sys, time, urllib.request

CRATES = sys.argv[1:] or """
statrs linfa linfa-linear linfa-clustering smartcore faer nalgebra ndarray ndarray-linalg
argmin argmin-math ode_solvers diffsol differential-equations rand rand_distr rand_xoshiro rand_pcg rayon
splines interp enterpolation peroxide polyfit-rs augurs augurs-ets augurs-mstl changepoint
rustfft realfft uom kalman_filter levenberg-marquardt rmpfit hypors
chainladder actuarial lifetables rslife
wasmtime wasmtime-wasi extism wasmer wit-bindgen cargo-component abi_stable libloading stabby
arrow arrow-ipc duckdb libduckdb-sys jupyter-protocol runtimelib
plotters resvg tiny-skia gifski
""".split()

def get(c):
    req = urllib.request.Request(f"https://crates.io/api/v1/crates/{c}",
                                 headers={"User-Agent": "research-bench-script (crate metadata)"})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            d = json.load(r)
    except Exception as e:
        return {"crate": c, "error": str(e)}
    k = d["crate"]; v = d["versions"][0] if d.get("versions") else {}
    return {"crate": c, "version": k.get("max_stable_version") or k.get("newest_version"),
            "updated": (k.get("updated_at") or "")[:10], "license": v.get("license"),
            "downloads": k.get("downloads"), "recent": k.get("recent_downloads")}

print("| crate | latest | licence | updated | all-time dl | 90-day dl |\n|---|---|---|---|---|---|")
for c in CRATES:
    m = get(c); time.sleep(1.0)  # crates.io crawler policy: <=1 req/s
    if "error" in m:
        print(f"| {c} | n/a ({m['error'][:30]}) | | | | |"); continue
    print(f"| {c} | {m['version']} | {m['license']} | {m['updated']} | {m['downloads']:,} | {m['recent']:,} |")
