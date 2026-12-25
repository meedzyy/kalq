"""Download raw data for the actuarial-mortality showcase into kalq-project/data/raw/.

Source: Eurostat dissemination API (SDMX 2.1, SDMX-CSV output), no login.
Licence: Eurostat re-use policy, CC BY 4.0 (Commission Decision 2011/833/EU).

  demo_magec   deaths by single year of age, sex, country, year
  demo_pjan    population on 1 January by single year of age, sex
  demo_mlexpec official life expectancy by age/sex (used only to validate our life tables)

Re-runnable; ~40 MB total. Use --skip-existing to keep files already present.
"""
from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

import requests

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
BASE = "https://ec.europa.eu/eurostat/api/dissemination/sdmx/2.1/data"
START = "2000"
UA = {"User-Agent": "open-data-platform-example-projects/0.1"}

# dataset -> SDMX key (dimension order differs per dataset; empty = all)
DATASETS = {
    "demo_magec": "A.NR.M+F..",          # freq.unit.sex.age.geo
    "demo_pjan": "A.NR..M+F.",           # freq.unit.age.sex.geo
    "demo_mlexpec": "A.YR.M+F.Y_LT1+Y65.",  # freq.unit.sex.age.geo  (e0 and e65)
}


def get(url: str, params: dict, tries: int = 5) -> bytes:
    for i in range(tries):
        try:
            r = requests.get(url, params=params, headers=UA, timeout=300)
            if r.status_code == 200 and r.content.startswith(b"DATAFLOW"):
                return r.content
            print(f"  HTTP {r.status_code}: {r.content[:200]!r}; retry {i + 1}", file=sys.stderr)
        except requests.RequestException as e:  # pragma: no cover - network
            print(f"  {e}; retry {i + 1}", file=sys.stderr)
        time.sleep(5 * (i + 1))
    raise RuntimeError(f"failed: {url}")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--skip-existing", action="store_true")
    args = ap.parse_args()
    RAW.mkdir(parents=True, exist_ok=True)
    for ds, key in DATASETS.items():
        p = RAW / f"{ds}.csv"
        if args.skip_existing and p.exists():
            print("keep", p.name)
            continue
        content = get(f"{BASE}/{ds}/{key}", {"format": "SDMX-CSV", "startPeriod": START})
        p.write_bytes(content)
        print(f"{ds:14s} {len(content) / 1e6:6.1f} MB -> {p.name}")
    total = sum(p.stat().st_size for p in RAW.iterdir()) / 1e6
    print(f"done; kalq-project/data/raw = {total:.1f} MB")


if __name__ == "__main__":
    main()
