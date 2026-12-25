"""Download raw data for the global-economics showcase into kalq-project/data/raw/.

Sources (no login required):
  * World Bank World Development Indicators API v2 (CC BY 4.0)
  * World Bank country metadata (income group, region)
  * FRED (St. Louis Fed) public CSV endpoint for the policy-rate context series

Re-runnable: existing files are overwritten; use --skip-existing to keep them.
Total download is roughly 15 MB.
"""
from __future__ import annotations

import argparse
import csv
import json
import subprocess
import sys
import time
from pathlib import Path

import requests

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
WB = "https://api.worldbank.org/v2"
YEARS = "2000:2025"

# short name -> WDI code
INDICATORS = {
    "int_rev": "GC.XPN.INTP.RV.ZS",      # interest payments, % of revenue
    "rev_gdp": "GC.REV.XGRT.GD.ZS",      # revenue excl. grants, % of GDP
    "gdp_growth": "NY.GDP.MKTP.KD.ZG",   # real GDP growth, %
    "gdppc_growth": "NY.GDP.PCAP.KD.ZG", # real GDP per capita growth, %
    "cpi": "FP.CPI.TOTL.ZG",             # CPI inflation, %
    "gfcf_gdp": "NE.GDI.FTOT.ZS",        # gross fixed capital formation, % of GDP
    "debt_gdp": "GC.DOD.TOTL.GD.ZS",     # central government debt, % of GDP
    "ext_ds_gni": "DT.TDS.DECT.GN.ZS",   # total external debt service, % of GNI
    "gdp_usd": "NY.GDP.MKTP.CD",         # GDP, current US$ (weights)
}
FRED_SERIES = ["FEDFUNDS", "DGS10"]
UA = {"User-Agent": "open-data-platform-example-projects/0.1"}


def get(url: str, params: dict | None = None, tries: int = 5) -> requests.Response:
    for i in range(tries):
        try:
            r = requests.get(url, params=params, headers=UA, timeout=90)
            if r.status_code == 200 and r.content:
                return r
            print(f"  HTTP {r.status_code} for {url}; retry {i + 1}", file=sys.stderr)
        except requests.RequestException as e:  # pragma: no cover - network
            print(f"  {e}; retry {i + 1}", file=sys.stderr)
        time.sleep(2 * (i + 1))
    raise RuntimeError(f"failed: {url}")


def fetch_indicator(code: str) -> list[dict]:
    rows: list[dict] = []
    page, pages = 1, 1
    while page <= pages:
        r = get(f"{WB}/country/all/indicator/{code}",
                {"format": "json", "date": YEARS, "per_page": 20000, "page": page})
        meta, data = r.json()
        pages = int(meta["pages"])
        rows.extend(data or [])
        page += 1
    return rows


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-existing", action="store_true")
    args = ap.parse_args()
    RAW.mkdir(parents=True, exist_ok=True)

    # 1. country metadata (JSON as served)
    meta_path = RAW / "wb_countries.json"
    if not (args.skip_existing and meta_path.exists()):
        r = get(f"{WB}/country", {"format": "json", "per_page": 400})
        meta_path.write_text(json.dumps(r.json()[1], indent=1))
        print("countries ->", meta_path.name)
    countries = json.loads(meta_path.read_text())
    with open(RAW / "wb_countries.csv", "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["iso3", "name", "region", "income_group", "lending_type"])
        for c in countries:
            w.writerow([c["id"], c["name"], c["region"]["value"].strip(),
                        c["incomeLevel"]["value"].strip(), c["lendingType"]["value"].strip()])

    # 2. WDI indicators: raw JSON per indicator + one tidy long CSV
    long_path = RAW / "wdi_long.csv"
    with open(long_path, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["iso3", "country", "indicator", "code", "year", "value"])
        for short, code in INDICATORS.items():
            jpath = RAW / f"wdi_{short}.json"
            if args.skip_existing and jpath.exists():
                rows = json.loads(jpath.read_text())
            else:
                rows = fetch_indicator(code)
                jpath.write_text(json.dumps(rows))
                print(f"{code:22s} {len(rows):6d} rows -> {jpath.name}")
            for r in rows:
                if r["value"] is None or not r["countryiso3code"]:
                    continue
                w.writerow([r["countryiso3code"], r["country"]["value"], short, code,
                            int(r["date"]), r["value"]])
    print("tidy ->", long_path.name)

    # 3. FRED context series (CSV as served)
    for sid in FRED_SERIES:
        p = RAW / f"fred_{sid}.csv"
        if args.skip_existing and p.exists():
            continue
        # FRED's CDN sometimes stalls python-requests clients; curl is reliable.
        url = f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={sid}"
        out = subprocess.run(["curl", "-sSf", "-m", "60", "--retry", "3", url],
                             capture_output=True, check=True).stdout
        p.write_bytes(out)
        print("FRED", sid, "->", p.name)

    total = sum(p.stat().st_size for p in RAW.iterdir()) / 1e6
    print(f"done; kalq-project/data/raw = {total:.1f} MB")


if __name__ == "__main__":
    main()
