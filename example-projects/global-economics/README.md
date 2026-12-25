# The interest-burden shock of the 2022–2024 rate cycle and what came after

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/global-economics/golden query "SELECT n_countries_core, fedfunds_avg_2021, fedfunds_avg_2023 FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — World Bank WDI and country API, CC BY 4.0. Federal Reserve Board series via FRED, public domain.

> **Status:** exploratory original analysis, not peer-reviewed. These numbers come from
> `analysis.py` run on the World Bank WDI vintage downloaded on 2026-11-21 (WDI last
> updated 2026-11-11). They are also the golden outputs that the platform has to reproduce.

## Research question

When global policy rates rose in 2022–2024 (US fed funds averaged 0.08% in 2021 and 5.02% in 2023),
how much did **government interest payments as a share of revenue** rise in each country?
And did the countries with the biggest rise grow more slowly **afterwards** (real GDP per capita
growth 2024–2025) than their own pre-pandemic baseline (2015–2019)? Does the answer differ
between low/lower-middle-income and high-income countries?

## Hypotheses

- **H1 (incidence):** the rise in interest burden is regressive. It is largest in low-income countries.
- **H2 (growth penalty):** across countries, a bigger 2021→2023 rise in interest/revenue predicts
  a more negative growth gap in 2024–2025 versus 2015–2019, after controlling for the starting
  burden, the 2022–23 inflation surge and income group.
- **H3 (heterogeneity):** the penalty is steeper for LMICs (low + lower-middle income) than for
  high-income countries (HICs).
- **H4 (channel):** a rising interest burden crowds out investment (a fall in gross fixed capital
  formation as a share of GDP).

## Prior work (what is already known)

- UNCTAD *A World of Debt* (2024, 2025 and 2026 editions) documents record net interest bills in
  developing countries: about $921 bn in 2024 and $995 bn in 2025. A record 61 developing countries
  spent ≥10% of revenue on interest in 2024, and 3.4–3.7 bn people live in countries that spend more
  on interest than on health or education.
  <https://unctad.org/publication/world-of-debt>,
  <https://unctad.org/system/files/official-document/osginf2026d11_en.pdf>
- UNDP data insights on debt in developing economies give a median interest/revenue share of about
  8.6% projected for 2024. <https://data.undp.org/insights/debt-in-developing-economies>
- World Bank *Global Economic Prospects* (June 2026, ch. 3) and the *International Debt Report*
  describe debt-service pressure in EMDEs.
- Most of the debt–growth literature is about debt **stocks** and thresholds. Examples:
  Reinhart–Rogoff, and Gómez-Puig, Sosvilla-Rivero & Martínez-Zarzoso (2022, *JIFMIM* 77), who find
  heterogeneous effects of −0.027 to −0.006. IMF WP/26/51 (2026) puts the median debt-overhang
  threshold near 64% of GDP and explicitly flags interest payments as a possibly omitted channel.

**What is new here.** A quick web check on 2026-11-21 found no published cross-country estimate that
links the *change* in interest/revenue across the 2022–24 hiking cycle (a flow shock, not a debt
stock) to *realised* 2024–2025 growth relative to each country's own pre-pandemic trend, split by
income group, with bootstrap and permutation inference. This project also builds a balanced-panel,
GDP-weighted world interest-burden index that cannot be distorted by countries entering or leaving
the sample (China, for example, drops out of WDI after 2021).

## Data sources

| Table | Source | URL | Licence |
|---|---|---|---|
| `wdi_long` (9 indicators, 2000–2025) | World Bank WDI API v2 | `https://api.worldbank.org/v2/country/all/indicator/{code}?format=json` | CC BY 4.0 |
| `countries` (income group, region) | World Bank country API | `https://api.worldbank.org/v2/country?format=json` | CC BY 4.0 |
| `fedfunds`, `dgs10` | FRED, St. Louis Fed | `https://fred.stlouisfed.org/graph/fredgraph.csv?id=FEDFUNDS` | public domain (FRED series from the Federal Reserve Board) |

WDI indicators: `GC.XPN.INTP.RV.ZS` (interest, % revenue), `GC.REV.XGRT.GD.ZS` (revenue, % GDP),
`NY.GDP.MKTP.KD.ZG`, `NY.GDP.PCAP.KD.ZG`, `FP.CPI.TOTL.ZG`, `NE.GDI.FTOT.ZS`, `GC.DOD.TOTL.GD.ZS`,
`DT.TDS.DECT.GN.ZS` (external debt service, % GNI) and `NY.GDP.MKTP.CD`.
The raw download is about 19 MB. `fetch.py` keeps both the raw JSON and a tidy long CSV.

The IMF DataMapper API (`/api/v1/...`) was tried first and returned `Blob not found` or
`Access Denied` on 2026-11-21, so it is not used.

## Method

1. **Panel:** pivot the long WDI table to country × year. Derived column:
   `int_gdp = int_rev × rev_gdp / 100` (a cross-table formula).
2. **Shock:** `d_int_rev` = interest/revenue in 2023 minus the 2019–2021 mean (at least 2 years required).
   2023 is used because 2024 fiscal coverage is thin (91 countries against 108 for 2023).
3. **Outcome:** `g_gap` = mean real GDP per capita growth over 2024–2025 minus the 2015–2019 mean
   (at least 4 baseline years required). The outcome window lies strictly after the shock year.
4. **Regressions (OLS, HC3 SEs):** m1 `g_gap ~ d_int_rev`. m2 adds the starting burden,
   winsorised 2022–23 CPI inflation and income-group fixed effects. m3 adds `d_int_rev × LMIC`.
   Robustness: m4 Huber robust regression and m5 without Sri Lanka (a defaulter and extreme outlier).
5. **Channel checks:** `d_gfcf ~ d_int_rev` (investment), and the growth gap against the change in
   external debt service/GNI. The second check has better LMIC coverage.
6. **Inference:** 2,000 bootstrap resamples of the slope within each group. A 2,000-draw
   permutation test of slope(LMIC) − slope(HIC).
7. **Monte Carlo:** 20,000 draws of (bootstrap slope × empirical shock) per group give the
   distribution of the implied growth cost in percentage points per year.
8. **Descriptives:** per-group medians and the share of countries with interest above 10% of
   revenue (AVERAGEIFS/COUNTIFS style). GDP-weighted world interest/revenue on a balanced panel of
   99 countries, 2015–2023 (SUMPRODUCT/SUMIFS).

Seed `20261121`. Core sample: **101 countries** with all required fields.

## Findings (exploratory original analysis, not peer-reviewed)

1. **The shock was large in aggregate.** On a balanced 99-country panel, GDP-weighted
   interest/revenue rose from **8.49% (2021) to 12.08% (2023)**, +3.6 pp. The rise was concentrated
   in 2022–23. The large US weight drives much of it (US: 11.4% → 18.0%).
2. **H1 confirmed: the rise was regressive.** Median rise in interest/revenue, 2019–21 → 2023:
   **low income +3.72 pp** (7 of 8 countries rose more than 2 pp), lower-middle +0.61, upper-middle
   +0.56, high income +0.39. In 2023, **66.7% of low-income countries** spent more than 10% of
   revenue on interest (16.7% in 2021). The figures for the other groups were 47.6% (LMC),
   45.2% (UMC) and 12.8% (HIC).
3. **H2 not supported: no detectable short-run growth penalty across countries.** The m2 slope is
   **+0.008 pp of growth gap per pp of interest-burden rise** (HC3 SE 0.070, p = 0.91, n = 101).
   The result holds under Huber regression (+0.008, p = 0.86) and without Sri Lanka (−0.013,
   p = 0.88). Income group explains most of the variation (R² = 0.28). High-income countries grew
   **1.08 pp/yr slower** than their 2015–19 baseline, while LMCs grew 0.96 pp faster.
4. **H3: weak evidence of a steeper LMIC slope, not significant.** The bootstrap slope for LMICs is
   **−0.064** (95% percentile CI −0.42 to −0.005, n = 28). For HICs it is −0.092 (CI −0.41 to
   +0.19). The LMIC−HIC slope difference is +0.027, permutation p = 0.79. In the Monte Carlo, the
   median implied growth cost of the 2021→23 shock is **−0.08 pp/yr for LMICs**, and −0.004 pp/yr
   for HICs. The LMIC 5–95% range is −0.93 to +0.67, and P(cost > 0.5 pp) = 12%.
5. **H4 not supported, at least so far.** A rising interest burden does not predict a falling
   investment share (slope +0.11, p = 0.45, n = 100). The change in external debt service/GNI does
   not predict the growth gap either (+0.13, p = 0.17, n = 116).

**Interpretation.** Through 2025, the 2022–24 interest shock appears as a distributional and
fiscal-space problem, hitting low-income budgets hardest. It does not yet show up as a
cross-country growth penalty you can measure. Two explanations fit this: the growth cost is lagged
(fiscal consolidation and arrears take years to bite), or it is masked by the post-COVID rebound
and commodity cycles. Re-running the analysis with 2026–2027 WDI data is the natural follow-up.

## Limitations

- Coverage: fiscal interest data exist for only 101 of about 217 economies. Low-income n = 8, and
  China and India are missing for 2023. Selection into reporting may be correlated with fiscal stress.
- The 2025 GDP values are early WDI estimates and will be revised.
- Cross-sectional associations are not causal. Commodity prices, conflict, IMF programmes and
  post-COVID rebound timing are not modelled.
- WDI interest covers the central government only. Definitions differ across countries.
- A two-year outcome window is short for fiscal-to-growth transmission.

## Reproduce

```bash
uv venv example-projects/.venv --python 3.12
uv pip install --python example-projects/.venv pandas numpy scipy statsmodels requests pyyaml matplotlib
cd example-projects/global-economics
../.venv/bin/python fetch.py          # ~19 MB into kalq-project/data/raw/
../.venv/bin/python analysis.py       # golden/*.csv, golden/findings.json, charts/
```

Outputs: `golden/income_group_trajectories.csv`, `world_weighted_interest_burden.csv`,
`country_cross_section.csv`, `regressions.csv`, `bootstrap_slopes.csv`,
`monte_carlo_growth_cost.csv`, `income_group_summary.csv`, `top15_interest_burden_increase.csv`,
`findings.json`. Charts: `charts/interest_burden_by_income_group.png`, `shock_vs_growth_gap.png`,
and `animated_interest_vs_growth.gif`, an animated scatter with one frame per year from 2015 to 2024.

## Platform features exercised

- [x] Import JSON from a REST API (WDI pages) and CSV (FRED, tidy long table)
- [x] API connector with pagination and retry (`fetch.py` → future `import api` command)
- [x] Long → wide pivot and joins (WDI ⨝ country metadata ⨝ FRED annualised)
- [x] Cross-table formulas (`int_gdp = int_rev * rev_gdp / 100`, windowed means, deltas)
- [x] SUMIFS / AVERAGEIFS / COUNTIFS / MEDIAN-IF style grouped aggregates
- [x] SUMPRODUCT-style GDP-weighted average over a balanced panel
- [x] Stats and regression: OLS with HC3 robust SEs, categorical fixed effects, interaction, Huber RLM
- [x] Bootstrap CIs, a permutation test, Monte Carlo simulation (seeded, so results are deterministic)
- [x] Charts: line, scatter, and an **animated time chart** (GIF, one frame per year)
- [x] Export bundle: golden CSVs + `findings.json` + charts + `project.yaml`
