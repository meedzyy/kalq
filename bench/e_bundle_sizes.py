#!/usr/bin/env python3
"""Track E: measure standalone-HTML payload of candidate chart libraries.

Downloads the published minified browser bundle(s) of each library from jsDelivr
(pinned versions, as of 2026-11-21) and reports raw bytes and gzip -9 bytes.
Stdlib only:  python3 bench/e_bundle_sizes.py [--json]
A standalone single-file HTML export must inline these bytes (raw, or base64 for
wasm => x1.33), so "raw" is the number that matters for file size, gzip for
transfer / zip bundles.
"""
import gzip, json, sys, urllib.request

CDN = "https://cdn.jsdelivr.net/npm/"
STACKS = {
    "vega-lite (vega+vega-lite+vega-embed)": [
        "vega@6.4.0/build/vega.min.js",
        "vega-lite@6.5.0/build/vega-lite.min.js",
        "vega-embed@7.4.0/build/vega-embed.min.js"],
    "vega runtime only (precompiled spec)": ["vega@6.4.0/build/vega.min.js"],
    "echarts full": ["echarts@6.1.0/dist/echarts.min.js"],
    "echarts simple": ["echarts@6.1.0/dist/echarts.simple.min.js"],
    "echarts + echarts-gl": ["echarts@6.1.0/dist/echarts.min.js",
                             "echarts-gl@2.1.0/dist/echarts-gl.min.js"],
    "plotly.js (dist-min, all traces)": ["plotly.js-dist-min@4.3.0/plotly.min.js"],
    "observable plot (+d3)": ["@observablehq/plot@0.6.19/dist/plot.umd.min.js",
                              "d3@7.9.2/dist/d3.min.js"],
    "deck.gl (full UMD)": ["deck.gl@9.4.1/dist.min.js"],
    "perspective (js+server wasm+viewer+datagrid+d3fc)": [
        "@finos/perspective@3.8.0/dist/cdn/perspective.js",
        "@finos/perspective@3.8.0/dist/wasm/perspective-js.wasm",
        "@finos/perspective@3.8.0/dist/wasm/perspective-server.wasm",
        "@finos/perspective-viewer@3.8.0/dist/cdn/perspective-viewer.js",
        "@finos/perspective-viewer@3.8.0/dist/wasm/perspective-viewer.wasm",
        "@finos/perspective-viewer-datagrid@3.8.0/dist/cdn/perspective-viewer-datagrid.js",
        "@finos/perspective-viewer-d3fc@3.8.0/dist/cdn/perspective-viewer-d3fc.js"],
    "uplot": ["uplot@1.6.32/dist/uPlot.iife.min.js"],
    "chart.js": ["chart.js@4.6.1/dist/chart.umd.min.js"],
    "regl (custom WebGL base)": ["regl@2.1.1/dist/regl.min.js"],
    "apache-arrow JS (data decode)": ["apache-arrow@21.2.0/Arrow.es2015.min.js"],
}

def fetch(path):
    with urllib.request.urlopen(CDN + path, timeout=60) as r:
        return r.read()

def main():
    cache, rows = {}, []
    for name, files in STACKS.items():
        raw = gz = 0
        for f in files:
            if f not in cache:
                cache[f] = fetch(f)
            b = cache[f]
            raw += len(b)
            gz += len(gzip.compress(b, 9))
        rows.append({"stack": name, "raw_kb": round(raw / 1024), "gzip_kb": round(gz / 1024)})
    if "--json" in sys.argv:
        print(json.dumps(rows, indent=1)); return
    print(f"{'stack':55s} {'raw KB':>8s} {'gzip KB':>8s}")
    for r in sorted(rows, key=lambda r: r["raw_kb"]):
        print(f"{r['stack']:55s} {r['raw_kb']:8d} {r['gzip_kb']:8d}")

if __name__ == "__main__":
    main()
