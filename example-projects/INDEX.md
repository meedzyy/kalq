# Example projects

Start with [Sales](sales/README.md). Everything you need for this tiny shop is included. [Garden](garden/README.md) is a second small one: five vegetables over six months.

Ten research projects have a **Try it** command for saved results that run
offline. The snapshots show earlier exploratory calculations and may reflect
partial years or data revisions.

The five projects marked **bring your own data** include code and project
definitions only. Check each provider's terms, then follow **Get the data**
in the project README. Running `fetch.py` requires internet access.

To rebuild full projects, follow each README to fetch or generate the raw inputs
and prepare the data before opening `kalq-project`. This can require network
access, Python packages, disk space and a source build. Check the source terms
before redistributing any data. The tools below assume the full inputs are ready.

Each example is self-contained: `fetch.py` (or `generate.py`) writes its inputs
into the Kalq project itself, under `<example>/kalq-project/data/raw/`
(gitignored), and every `project.yaml` names its files relative to the project.
Kalq project SQL reads only the project's own `data/` and `.cache/` folders, so
inputs kept anywhere else cannot be opened, rendered or bundled. If you fetched
data before this layout, run `fetch.py` again (or move the old
`<example>/data/raw/` folder to `<example>/kalq-project/data/raw/` with `mv`;
a symlink to the old folder leads outside the project and is refused).

## Where Kalq Projects Are Served

Kalq is **local-first** (no mandatory cloud backend):
1. **Interactive Studio (`kalq-studio`)** — run `target/debug/kalq-studio --project example-projects/<slug>/kalq-project` (or `example-projects/.venv/bin/python example-projects/serve_all.py --studio <slug>`). Binds `http://127.0.0.1:<port>/?token=...` and opens the full interactive Studio (virtual grid, formula bar, notebook, chart builder, multi-page dashboards, clean & model tabs).
2. **Static Offline HTML Showcase Hub** — run `example-projects/.venv/bin/python example-projects/serve_all.py --serve --port 8787` to export available dashboards for projects with bundled results into `example-projects/site/` and browse them at `http://127.0.0.1:8787/`.
3. **Native Desktop App & MCP** — `app/desktop/` (Tauri v2 shell) and `target/debug/kalq-mcp --project example-projects/<slug>/kalq-project --read-only`.

## Research dashboards

| # | Project | Domain & Public Sources | Reported finding or data requirement |
|---:|---|---|---|
| 1 | [`climate-warming`](climate-warming/README.md) | NASA GISTEMP v4 + NOAA Mauna Loa CO₂ | Post-2015 warming jumped to **0.331 °C/dec** (HC3 hinge +0.227 °C/dec, p = 1.8e-5); Arctic amplification **3.26×** |
| 2 | [`energy-transition`](energy-transition/README.md) | OWID / Ember + Energy Institute | Global wind+solar share reached **17.28%**, lowering grid carbon intensity; coal share dominates `key-drivers` |
| 3 | [`global-carbon-kaya`](global-carbon-kaya/README.md) | OWID / Global Carbon Budget | Global fossil CO₂ at **39.00 Gt**; Kaya decomposition shows energy efficiency (`E/Y`) outpaced fuel switching (`C/E`) |
| 4 | [`exoplanet-demographics`](exoplanet-demographics/README.md) | NASA Exoplanet Archive (`pscomppars` TAP) | **6,473 worlds**; sharp Fulton Radius Valley (1.55–1.95 R⊕), mass–radius scaling & host `[Fe/H]` Fischer–Valenti effect |
| 5 | [`us-housing-lockin`](us-housing-lockin/README.md) | FRED Case-Shiller (National + 10 Metros) + PMMS | **bring your own data** |
| 6 | [`global-health-preston`](global-health-preston/README.md) | UN IGME + WHO-UNICEF + World Bank (OWID) | Modern Preston Curve (`R² = 0.741`) + post-COVID DTP3 & measles recovery gaps quantified across nations |
| 7 | [`crypto-etf-regimes`](crypto-etf-regimes/README.md) | FRED daily BTC, ETH, S&P 500, NASDAQ, VIX | **bring your own data** |
| 8 | [`yield-curve-credit`](yield-curve-credit/README.md) | FRED `T10Y2Y`, `T10Y3M`, `BAA10Y`, `VIX`, `USREC` | **bring your own data** |
| 9 | [`borlaug-land-sparing`](borlaug-land-sparing/README.md) | FAOSTAT + World Bank (OWID) | Yield intensification spared **1.57 billion ha** since 1961, while 1990–2020 regression confirms governance is still needed |
| 10 | [`insurance-cat-reserving`](insurance-cat-reserving/README.md) | NOAA NCEI Disasters + CAS Schedule P Triangles | **bring your own data** |

## Further studies

- [`world-economy`](world-economy/README.md) — World Bank WDI + IMF WEO + FRED macro dashboard · **bring your own data**
- [`actuarial-mortality`](actuarial-mortality/README.md) — 25-country European single-age life tables & Lee–Carter A/E (Eurostat)
- [`global-economics`](global-economics/README.md) — 2022–2024 interest-burden flow shock & post-shock growth penalty (WDI)
- [`scientific-research`](scientific-research/README.md) — 707k-event USGS ComCat aftershocks & 2025 Mw 8.8 Kamchatka megathrust
- [`mathematical-research`](mathematical-research/README.md) — 50.8M primes below 10⁹ testing Lemke Oliver–Soundararajan biases
