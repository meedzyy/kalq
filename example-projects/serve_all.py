#!/usr/bin/env python3
"""Build and serve a local static hub for all Kalq deep-analysis showcase dashboards,
or launch interactive `kalq-studio` on any showcase project.

Usage:
  example-projects/.venv/bin/python example-projects/serve_all.py --build-site
  example-projects/.venv/bin/python example-projects/serve_all.py --serve --port 8787
  example-projects/.venv/bin/python example-projects/serve_all.py --studio climate-warming
"""

from __future__ import annotations

import argparse
import html
import http.server
import os
import shutil
import socketserver
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE / "_shared"))
from example_paths import raw_dir  # noqa: E402

SITE = HERE / "site"
KALQ_BIN = Path(os.environ.get("KALQ_BIN") or (ROOT / "target" / "debug" / "kalq"))
STUDIO_BIN = Path(os.environ.get("KALQ_STUDIO_BIN") or (ROOT / "target" / "debug" / "kalq-studio"))

BYOD = set((HERE / "_shared/bring-your-own-data.txt").read_text().splitlines())

SHOWCASES = [
    ("world-economy", "Economic Analysis of the World", "world-economy", "Macro / WDI + IMF WEO + FRED"),
    ("climate-warming", "Global Surface Warming Acceleration (1880–2026)", "climate-warming", "Climate / NASA GISTEMP + Mauna Loa CO2"),
    ("energy-transition", "Global Electricity Decarbonisation & Solar/Wind Surge", "energy-transition", "Energy / Ember + Energy Institute"),
    ("global-carbon-kaya", "Global Carbon Budget & Kaya Identity Decomposition", "global-carbon-kaya", "Carbon / Global Carbon Project"),
    ("exoplanet-demographics", "NASA Exoplanet Demographics & Fulton Radius Valley", "exoplanet-demographics", "Astrophysics / NASA Exoplanet Archive"),
    ("us-housing-lockin", "The U.S. Mortgage Rate Lock-In Paradox (10 Metros)", "us-housing-lockin", "Housing / FRED Case-Shiller + PMMS"),
    ("global-health-preston", "Global Child Survival, Immunization & Preston Curve", "global-health-preston", "Health / UN IGME + WHO-UNICEF + WB"),
    ("crypto-etf-regimes", "Crypto Institutional ETF Epoch & Cross-Asset Beta", "crypto-etf-regimes", "Markets / FRED BTC, ETH, S&P, NASDAQ"),
    ("yield-curve-credit", "Yield Curve Inversions vs Credit Spreads & VIX", "yield-curve-credit", "Credit / FRED T10Y2Y, BAA10Y, VIX"),
    ("borlaug-land-sparing", "Testing the Borlaug Hypothesis: Cereal Yields & Land Sparing", "borlaug-land-sparing", "Agriculture / FAOSTAT + World Bank"),
    ("insurance-cat-reserving", "Catastrophe Tail Risk & Schedule P Actuarial Reserving", "insurance-cat-reserving", "Actuarial / NOAA NCEI + CAS Schedule P"),
    ("actuarial-mortality", "European Mortality A/E & Lee–Carter Years Lost (2022–2024)", None, "Actuarial / Eurostat SDMX 2.1"),
    ("global-economics", "2022–2024 Interest-Burden Shock & Growth Penalty", None, "Macro / World Bank WDI"),
    ("scientific-research", "Great-Earthquake Aftershocks & 2025 Mw 8.8 Kamchatka", None, "Geophysics / USGS ComCat"),
    ("mathematical-research", "Consecutive-Prime Biases Below 10^9 (LO-S Conjecture)", None, "Number Theory / 50.8M Primes"),
]


def build_site() -> Path:
    SITE.mkdir(parents=True, exist_ok=True)
    cards_html = []
    exported = 0
    for slug, title, dash_name, domain in SHOWCASES:
        proj_dir = HERE / slug / "kalq-project"
        href = None
        # Keep locally fetched results out of the shareable static hub.
        if slug not in BYOD and dash_name and (proj_dir / "project.yaml").exists():
            cached = proj_dir / "out" / f"{dash_name}.html"
            dest = SITE / f"{slug}.html"
            if not cached.exists():
                cached.parent.mkdir(parents=True, exist_ok=True)
                proc = subprocess.run(
                    [str(KALQ_BIN), "--project", str(proj_dir), "dashboard", "export", dash_name, "--out", str(cached)],
                    capture_output=True,
                    text=True,
                )
                if proc.returncode != 0:
                    print(f"[WARN] skipped {slug}: {proc.stderr.strip() or proc.stdout.strip()}", file=sys.stderr)
                    cached = None
            if cached and cached.exists():
                shutil.copy2(cached, dest)
                href = f"{slug}.html"
                exported += 1

        badge = '<span class="tag ok">Interactive HTML</span>' if href else '<span class="tag">CLI / Studio Project</span>'
        link_btn = (
            f'<a class="btn" href="{html.escape(href)}">Open Dashboard →</a>'
            if href
            else f'<span class="cmd">kalq-studio --project example-projects/{html.escape(slug)}/kalq-project</span>'
        )
        if slug in BYOD:
            badge = '<span class="tag">Bring your own data</span>'
            link_btn = f'Follow “Get the data” in example-projects/{slug}/README.md before opening Studio.'
        cards_html.append(
            f"""<article class="card">
  <div class="meta"><span class="domain">{html.escape(domain)}</span>{badge}</div>
  <h2>{html.escape(title)}</h2>
  <p class="cli"><code>kalq-studio --project example-projects/{html.escape(slug)}/kalq-project</code></p>
  <div class="foot">{link_btn}</div>
</article>"""
        )

    index_html = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Kalq Deep Analysis Showcase Hub (15 Projects)</title>
<style>
  :root {{ --bg:#0b0f19; --card:#131a2a; --border:#243047; --text:#eef2ff; --muted:#9aa8c7; --accent:#6366f1; --ok:#10b981; }}
  @media (prefers-color-scheme: light) {{ :root {{ --bg:#f8fafc; --card:#ffffff; --border:#e2e8f0; --text:#0f172a; --muted:#475569; --accent:#4f46e5; --ok:#059669; }} }}
  body {{ margin:0; font-family:-apple-system,BlinkMacSystemFont,"Inter",sans-serif; background:var(--bg); color:var(--text); line-height:1.5; }}
  header {{ max-width:1180px; margin:0 auto; padding:40px 24px 16px; }}
  h1 {{ margin:0 0 8px; font-size:28px; letter-spacing:-0.02em; }}
  header p {{ margin:0; color:var(--muted); max-width:74ch; }}
  main {{ max-width:1180px; margin:0 auto; padding:16px 24px 56px; display:grid; grid-template-columns:repeat(auto-fill,minmax(330px,1fr)); gap:16px; }}
  .card {{ background:var(--card); border:1px solid var(--border); border-radius:12px; padding:18px; display:flex; flex-direction:column; gap:10px; }}
  .meta {{ display:flex; justify-content:space-between; align-items:center; gap:8px; font-size:12px; }}
  .domain {{ color:var(--muted); font-weight:600; }}
  .tag {{ font-size:11px; padding:2px 8px; border-radius:999px; border:1px solid var(--border); color:var(--muted); }}
  .tag.ok {{ color:var(--ok); border-color:color-mix(in srgb, var(--ok) 40%, transparent); }}
  h2 {{ margin:0; font-size:16px; line-height:1.35; }}
  .cli {{ margin:0; font-size:12px; color:var(--muted); overflow-x:auto; }}
  code {{ font-family:ui-monospace,SFMono-Regular,Menlo,monospace; }}
  .foot {{ margin-top:auto; padding-top:8px; }}
  .btn {{ display:inline-block; background:var(--accent); color:#fff; text-decoration:none; font-size:13px; font-weight:600; padding:7px 12px; border-radius:8px; }}
  .cmd {{ font-size:12px; color:var(--muted); }}
</style>
</head>
<body>
<header>
  <h1>Kalq Deep Analysis Showcase Hub</h1>
  <p>15 research projects built with Kalq SQL, Excel-style formulas, semantic measures, native statistical/actuarial engines, and ECharts dashboards ({exported} exported to standalone offline HTML here).</p>
</header>
<main>
{"".join(cards_html)}
</main>
</body>
</html>
"""
    index_path = SITE / "index.html"
    index_path.write_text(index_html, encoding="utf-8")
    print(f"Built static hub: {index_path} ({exported} standalone dashboards)")
    return index_path


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--build-site", action="store_true", help="Export standalone HTML dashboards into example-projects/site/")
    ap.add_argument("--serve", action="store_true", help="Build (if needed) and serve example-projects/site/ on localhost")
    ap.add_argument("--port", type=int, default=8787)
    ap.add_argument("--studio", type=str, help="Launch interactive kalq-studio on the named example project")
    args = ap.parse_args()

    if args.studio:
        proj = HERE / args.studio / "kalq-project"
        if not (proj / "project.yaml").exists():
            raise SystemExit(f"Project not found: {proj}")
        if args.studio in BYOD and not raw_dir(proj.parent).is_dir():
            legacy = proj.parent / "data" / "raw"
            hint = f" Found {legacy}: move it (mv, not a symlink) to {raw_dir(proj.parent)}." if legacy.is_dir() else ""
            raise SystemExit(f"Bring your own data. Follow Get the data in {proj.parent / 'README.md'} first.{hint}")
        os.execv(str(STUDIO_BIN), [str(STUDIO_BIN), "--project", str(proj)])

    if args.build_site or not (SITE / "index.html").exists():
        build_site()

    if args.serve:
        os.chdir(SITE)
        handler = http.server.SimpleHTTPRequestHandler
        with socketserver.TCPServer(("127.0.0.1", args.port), handler) as httpd:
            print(f"Serving Kalq Showcase Hub at http://127.0.0.1:{args.port}/ (Ctrl+C to stop)")
            httpd.serve_forever()


if __name__ == "__main__":
    main()
