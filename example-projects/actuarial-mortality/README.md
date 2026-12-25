# Has European mortality returned to its pre-2020 trend? Age-band A/E, Lee–Carter "years of progress lost", and improvement rates, 2022–2024

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/actuarial-mortality/golden query "SELECT n_countries, ae_pooled_all_bands_2024 FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — Eurostat mortality and population tables, CC BY 4.0.

> **Status:** exploratory original analysis, not peer-reviewed. All numbers come from
> `analysis.py` run on the Eurostat data downloaded on 2026-11-21. They are also the golden
> outputs that the platform has to reproduce.

## Research question

Headline life expectancy in Europe is back above its 2019 level. Eurostat puts the EU at 81.4 in
2023 and 81.7 in 2024 (provisional). But has mortality returned to where the **pre-2020 trend**
would have put it by 2024? Which **age bands** still run above trend? An actuary pricing annuities
or setting an improvement scale needs that answer. The question is about the trend, not about 2019
as a fixed baseline.

## Hypotheses

- **H1:** In 2024, pooled deaths still exceed the Lee–Carter trend expectation (A/E > 1),
  even though e0 is above its 2019 level.
- **H2:** The remaining gap is concentrated at older ages (75+), where COVID-19 and its harvesting
  effects were largest.
- **H3:** Countries remain short of their trend life expectancy in 2024. Measured in years of
  pre-2020 progress, the shortfall is "a couple of years".
- **H4:** Annual improvement rates for 2019–2024 sit below the 2010–2019 rates in every age band.

## Prior work

- Eurostat news releases: EU life expectancy at birth was **81.4** in 2023, above 2019, and an
  estimated **81.7** in 2024. In 2023, 18 of 26 countries were above 2019, and AT, EE, FI, DE, EL and
  NL were below.
  <https://ec.europa.eu/eurostat/web/products-eurostat-news/w/ddn-20250314-3>,
  <https://ec.europa.eu/eurostat/web/products-eurostat-news/w/ddn-20250911-1>
- OECD *Health at a Glance: Europe 2024*: e65 fell from 20.2 to 19.2 between 2019 and 2021 and was
  back at 20.2 in 2023. <https://www.oecd.org/en/publications/health-at-a-glance-europe-2024_b3704e14-en.html>
- Schöley et al. (2022), *Nature Human Behaviour* 6:1649: life-expectancy bounce-back in Western
  Europe in 2021 and sustained deficits in Eastern Europe and the US.
  <https://www.nature.com/articles/s41562-022-01450-3>
- Lee–Carter counterfactual baselines for 2020: *Scientific Reports* (2023)
  <https://www.nature.com/articles/s41598-023-35592-9>. Post-COVID regional Lee–Carter
  forecasts for France found 70–74 still outside the forecast bounds after 2022 (arXiv 2509.24087).
  Li–Lee multi-population models of the COVID shock: Insurance: Mathematics and Economics (2025).
- In the UK, the CMI Mortality Projections Model (CMI_2023/2024) handles 2020–22 with reduced
  weights. This is the actuarial practice that motivates an A/E-by-band view.

**What is new here.** A web check on 2026-11-21 found official headline e0 comparisons against
2019, plus single-country or pre-2023 Lee–Carter exercises. It found no harmonised 25-country
study that builds **its own single-age life tables from raw Eurostat deaths and exposures through
2024** and reports **deaths-weighted A/E by age band against a country-specific Lee–Carter trend**.
The same study also reports the shortfall as **"years of pre-2020 mortality progress lost"** (the
k_t gap divided by the drift), with Monte Carlo prediction intervals and a country-level sign
test. The finding that the 45–64 band is now *ahead* of trend while ages 0–44 are well *behind* it
does not appear in the sources checked.

## Data sources

| Table | Eurostat dataset | URL (SDMX 2.1 REST, SDMX-CSV) | Licence |
|---|---|---|---|
| `deaths` | `demo_magec`: deaths by single age, sex | `https://ec.europa.eu/eurostat/api/dissemination/sdmx/2.1/data/demo_magec/A.NR.M+F..?format=SDMX-CSV&startPeriod=2000` | CC BY 4.0 (Eurostat re-use policy) |
| `population` | `demo_pjan`: population on 1 January by single age, sex | `.../demo_pjan/A.NR..M+F.?format=SDMX-CSV&startPeriod=2000` | CC BY 4.0 |
| `lexp_official` | `demo_mlexpec`: official life expectancy (validation only) | `.../demo_mlexpec/A.YR.M+F.Y_LT1+Y65.?format=SDMX-CSV&startPeriod=2000` | CC BY 4.0 |

The download is 33 MB with no login. **Countries (25):** AT BE BG CH CZ DE DK EE EL ES FI FR HR IE IT LT
LV NL NO PL PT RO SE SI SK. CY, LU and MT (population under 1 M) were left out deliberately because
their single-age rates are too noisy. HU dropped out automatically: its 2007–2011 population data use
an 85+ open age group, which leaves fewer than the required 12 years in the fit window.

## Method

1. **Exposure:** E(x,t) = ½[P(x, 1 Jan t) + P(x, 1 Jan t+1)]. Ages 0–89 are single years and
   90+ is the open group. Only country–sex–years with all 91 age cells are kept.
2. **Rates:** m(x,t) = D(x,t)/E(x,t). For model fitting, zero-death cells use 0.5 deaths.
3. **Life table (single age):** a_x = 0.5, with a₀ from Andreev–Kingkade (2015).
   q = m/(1+(1−a)m), and the open interval uses L = l/m. Outputs are e0 and e65.
   **Validation:** mean |e0 − Eurostat e0| = **0.084 years** over 996 country-sex-years. The
   maximum, 1.35, is IE males 2008, which coincides with a population revision.
4. **Lee–Carter** for each country × sex, fitted on 2005–2019: log m = a_x + b_x k_t by SVD with
   Σb = 1. k follows a random walk with drift. Projections use a Lee–Miller jump-off at the
   observed 2019 rates.
5. **A/E:** expected deaths = projected m × observed exposure. A/E is pooled by age band for
   2022–2024 and computed per country for 2024. CIs come from Poisson counts and from a
   2,000-draw bootstrap over countries.
6. **Years of progress lost:** k_obs(t) is solved so that Σ E·exp(jump + b(k−k₂₀₁₉)) = Σ D,
   using Newton's method. Years lost = (k_obs − k_forecast)/|drift|.
7. **Monte Carlo:** 1,000 k-paths per country-sex, combining drift parameter uncertainty and the
   random-walk innovation. They give 90% prediction intervals for e0 and e65 in 2022–2024.
8. **Improvement rates by band:** rates within each band are standardised to the 2019 age mix,
   pooled across countries. Annual improvement is −slope(log m) over 2010–2019, compared with
   −Δlog m/5 over 2019–2024.

Seed `20261121`. The full run takes under 1 minute of CPU.

## Findings (exploratory original analysis, not peer-reviewed)

1. **The headline recovery is real.** Pooled 25-country period e0 for **females went from 83.87
   (2019) to 82.87 (2021) to 84.16 (2024)**. For **males it went from 78.44 to 77.26 to 79.00**.
   e65 in 2024 is 0.18 years (F) and 0.30 years (M) above 2019.
2. **H1 confirmed: deaths remain above the pre-2020 trend in 2024, though the gap is closing.**
   Pooled A/E (all ages, both sexes) was **1.114 in 2022, and 1.029 in 2024**. The median country
   is **1.9 (F) and 1.5 (M) years of pre-2020 mortality progress behind trend in 2024**. It was
   9.2 (F) and 6.1 (M) years behind in 2022, and 2.6 and 2.2 in 2023.
3. **H2 partly rejected: the gap is at the young and the 75–84 band, while late middle age is
   ahead of trend.** 2024 A/E by band, pooled, with country-bootstrap 95% CIs:
   **0–14: 1.127 (1.093–1.156)**, **15–44: 1.109 (1.080–1.135)**, 45–64: **0.988
   (0.974–1.005)**, 65–74: 1.037 (1.021–1.049), **75–84: 1.058 (1.038–1.070)**, 85+: 1.015
   (1.001–1.024).
4. **H3: there is a systematic but individually small e0 shortfall against trend.** In 2024,
   **38 of 50 country-sex series (76%) have e0 below the Lee–Carter projection** (sign test
   p = 0.0003). The median gap is **−0.26 years for females and −0.44 for males**. No series falls
   below its 90% Monte Carlo prediction interval, so the shortfall is visible across countries but
   not within any single one. Western countries trail their trend more than Eastern ones: the
   median gap is −0.44 in the West and −0.22 in the East. The largest 2024 all-age A/E values are
   **NL 1.094, EE 1.060 and FI 1.053**. Several countries are now *below* trend: BG 0.932, EL 0.961,
   CZ 0.972, SE 0.977, CH 0.995 and RO 0.997.
5. **H4 mostly confirmed, with one exception.** Annual improvement fell sharply at 75–84 between
   2010–19 and 2019–24 (**F 1.64% → 0.58%, M 1.82% → 0.78%**). At 0–14, improvement turned
   negative (F 1.85% → −0.69%). At 15–44 it collapsed (M 2.13% → 0.24%). **At 45–64, improvement
   accelerated** (F 0.97% → 1.51%, M 1.57% → 1.78%).

**Actuarial reading.** An improvement scale calibrated on 2010–19 overstates recent improvement
at 75–84 by about 1 pp a year and understates it at 45–64. Treating 2024 as "back on trend" would
overstate expected deaths at 45–64 and understate them at 75–84. For pricing, this argues for
age-specific rather than uniform post-COVID adjustments.

## Limitations

- Mortality comes from period life tables. The exposure approximation (mean of the 1-January
  populations) ignores migration timing. Census rebasing creates population breaks, for example DE
  2023 (flag `b`) and IE 2008.
- `demo_magec` uses completed age at death. Eurostat's own life tables use somewhat different
  conventions. Validation shows small differences of about 0.08 years on average.
- Lee–Carter with a single b_x is a stylised trend model. The 2005–2019 drift includes the
  2010s slowdown in some countries. Conclusions about trend gaps depend on the choice of fit window.
- The 0–14 and 15–44 A/E ratios rest on comparatively few deaths. They are also sensitive to
  pre-2020 improvement having been rapid, so extrapolating it inflates the expected-deaths denominator.
- Not cause-specific. The analysis cannot separate COVID-19 from heat waves, drug deaths,
  healthcare backlogs or cohort effects.
- 2024 Eurostat data may be revised.

## Reproduce

```bash
cd example-projects/actuarial-mortality
../.venv/bin/python fetch.py       # ~33 MB into kalq-project/data/raw/
../.venv/bin/python analysis.py    # golden/*.csv, golden/findings.json, charts/
```

Golden tables: `life_expectancy_by_country.csv`, `pooled_europe_life_expectancy.csv`,
`ae_by_age_band_pooled.csv`, `ae_2024_by_country.csv`, `ae_2024_bootstrap_ci.csv`,
`lee_carter_kt_gap.csv`, `e0_vs_trend_prediction_intervals.csv`, `improvement_rates_by_band.csv`,
`validation_vs_eurostat_e0.csv`, `findings.json`. Charts: `charts/pooled_e0.png`,
`ae_by_band.png`, and `animated_mortality_ratio.gif`, an animated age profile of m(x,t)/m(x,2019)
from 2005 to 2024.

## Platform features exercised

- [x] Import CSV from a REST API (Eurostat SDMX-CSV with dimension-key filters)
- [x] Parsing and cleaning: Eurostat age codes (`Y_LT1`, `Y_OPEN`) → integer age with top-coding
- [x] Joins: deaths ⨝ population ⨝ population(t+1) (self-join with a year offset) ⨝ official e0
- [x] Cross-table formulas: exposure = average of two population rows; m = D/E; A/E
- [x] SUMIFS-style aggregates: expected and actual deaths by age band, pooled rates
- [x] Actuarial toolkit: single-age life table (q, l, d, L, T, e) with a₀ rule and open interval
- [x] Stats: SVD-based Lee–Carter fit, random walk with drift, Newton solve, log-linear trend slopes, binomial sign test
- [x] Monte Carlo prediction intervals and country bootstrap (seeded)
- [x] Charts: line, grouped bar, and an **animated time chart** (age profile by year, GIF)
- [x] Export bundle: golden CSVs + `findings.json` + charts + `project.yaml`
