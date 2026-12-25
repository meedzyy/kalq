# Great-earthquake aftershock statistics 2000-2026, and where the 2025 M8.8 Kamchatka sequence sits

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/scientific-research/golden query "SELECT n_events_total, n_events_m7, max_mag FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — USGS ComCat earthquake catalogue, public domain.

> **Status: exploratory original analysis, not peer-reviewed.** All numbers below come from
> `analysis.py` run on 2026-11-21 against the USGS ComCat catalogue fetched the same day. The values
> are regenerated into `golden/findings.json` and act as golden outputs for the platform's end-to-end tests.

## Research question
Using one uniform, openly available catalogue (USGS ComCat, M >= 2.5, 2000-01-01 to 2026-11-19, 707,771
earthquakes), how do the Gutenberg-Richter b-value, Omori-Utsu decay exponent p, aftershock productivity
and Bath's-law magnitude gap of all great (M >= 7.5) mainshocks compare? Where does the **29 July 2025
Mw 8.8 Kamchatka** megathrust sequence fall in that distribution, and did b drop in the two years before
these mainshocks (the "b-value precursor" hypothesis)?

## Hypotheses
- H1. Aftershock decay is close to Omori (p ~ 1) and the Kamchatka 2025 p sits inside the global spread.
- H2. Productivity follows log10 N(M >= 5) ~ alpha * Mmain with alpha ~ b ~ 1 (self-similarity), so
  N(M >= Mmain - 2) does not depend on Mmain.
- H3. Bath's law: the largest aftershock is ~1.2 magnitude units smaller than the mainshock.
- H4 (precursor). b in the last 2 years before a great mainshock (within one rupture length) is lower than the
  earlier background b in the same area.
- H5. Long-term global b at M >= 5 has no trend. If there is one, it comes from changes in the catalogue
  (magnitude type), not from physics.

## Prior work (what is known)
- Gutenberg & Richter (1944), *BSSA* 34:185: frequency-magnitude law. Aki (1965), *Bull. ERI* 43:237 and
  Utsu (1965): maximum-likelihood b. Shi & Bolt (1982), *BSSA* 72:1677: b uncertainty.
- Wiemer & Wyss (2000), *BSSA* 90:859: maximum-curvature magnitude of completeness (Mc).
- Utsu, Ogata & Matsu'ura (1995), *J. Phys. Earth* 43:1: Omori-Utsu law review. Ogata (1983),
  *J. Phys. Earth* 31:115: MLE fitting. Kagan (2004), *BSSA* 94:1207: short-term aftershock incompleteness.
- Bath (1965), *Tectonophysics* 2:483: Bath's law. Helmstetter et al. (2005), *JGR* 110: productivity scaling.
- Page et al. (2016), *BSSA* 106:2290: global regional generic aftershock parameters from ComCat
  (a, b, p, c by tectonic region). This is the closest prior study. Our set of sequences extends
  theirs by roughly 11 years and includes the 2015-2026 events.
- Schorlemmer, Wiemer & Wyss (2005), *Nature* 437:539: b depends on faulting style and stress.
  Gulia & Wiemer (2019), *Nature* 574:193: foreshock traffic-light system based on b changes.
- Kamchatka 2025: Nanjo et al. (2025), arXiv:2511.10750, found ~20 yr ETAS quiescence plus a 10-day
  activation, with no b-value analysis. Liu et al. (2026, *Science*) and the USGS rapid characterisation
  (pubs.usgs.gov/publication/70273333) cover the rupture. The USGS aftershock forecast reports
  sequence-specific forecasts but not the fitted parameters. Triantafyllou et al., EGU26-16933, cover
  real-time foreshock forecasting.
- Literature check (web, 2026-11-21) found **no published systematic comparison of the Kamchatka 2025
  Omori p, b and productivity against all M >= 7.5 sequences of 2000-2026 in one uniform catalogue**, and
  no multi-event test of the 2-year pre-mainshock b drop on ComCat. Those two pieces are the new angle
  here. The other results reproduce known laws and serve as sanity checks.

## Data
| Table | Source | Licence | Rows |
|---|---|---|---|
| `quakes` | USGS ComCat FDSN event service, `https://earthquake.usgs.gov/fdsnws/event/1/query?format=csv&minmagnitude=2.5&eventtype=earthquake` | Public domain (US Government work) | 707,771 |
| `regions` | `kalq-project/data/regions.csv`, 20 hand-drawn lon/lat rectangles with priority (written by `analysis.py`) | this repo (Apache-2.0) | 20 |

`fetch.py` downloads 323 monthly CSV chunks into `kalq-project/data/raw/csv/` and splits any month that hits the
20k-row API cap. It is re-runnable: completed months are cached. It then writes `kalq-project/data/raw/quakes.parquet`
(about 155 MB on disk in total). Columns: time, latitude, longitude, depth, mag, magType, nst, gap,
dmin, rms, net, id, updated, place, type, horizontalError, depthError, magError, magNst, status,
locationSource, magSource.

## Method
1. Each event is assigned to a region (first matching rectangle) and a depth class: shallow < 70 km,
   intermediate 70-300 km, deep > 300 km.
2. b-values use the Aki-Utsu MLE with half-bin correction (dM = 0.1). Mc = max(maxc + 0.2, 4.5) per
   region, or a fixed 5.0 for the global yearly series. Uncertainty follows Shi & Bolt.
3. Mainshocks are all M >= 7.5 events up to 2026-08-21, declustered greedily: an event is dropped when it
   falls within 1.5 x the rupture length of a larger, already-chosen event, between 30 days before and
   365 days after it. Rupture length L follows Wells & Coppersmith (1994): 10^(-2.44+0.59M) km.
4. Aftershocks are all M >= 4.5 events within max(L, 100 km) of the epicentre, 0 to 365 days after the
   mainshock (shorter if the data end sooner). The sequence Mc is maxc on t > 1 day.
   Omori-Utsu K/(t+c)^p is fitted by MLE (Ogata 1983) on [1 d, T] for M >= Mc. Only fits with
   n >= 50 and no parameter at its bound are kept.
5. Productivity is the OLS of log10 N(M >= 5.0, 365 d) on Mmain. The residual of a sequence measures
   excess productivity.
6. Precursor test: within max(L, 100 km), b over the last 2 years before the mainshock (including
   foreshocks) is compared with b over everything earlier (from 2000), at Mc = 4.5. The test is Utsu's
   (1992) AIC difference (dAIC > 2 = significant).

## Findings (exploratory original analysis, not peer-reviewed)
| # | Finding | Key numbers (`golden/findings.json`) |
|---|---|---|
| F1 | **Kamchatka 2025 is the 3rd most productive sequence of 2000-2026**, behind only the two M9.1 events (Tohoku 2011, Sumatra 2004). For its magnitude it produced 1.6x the expected number of aftershocks; it also produced 1.23x more M >= 5 aftershocks than the other M8.8 event (Maule 2010: 402). | 494 M>=5 aftershocks in 365 d, productivity residual +0.205 log10, rank 3 of 99 |
| F2 | **Kamchatka 2025 decays more slowly than typical.** p = 0.876 +- 0.022, against a median of 0.964 (IQR 0.851-1.096) over 35 well-constrained great sequences. That puts it at the 34th percentile. Formally it is 4 of its own standard errors below the median, but it stays inside the inter-sequence scatter. Maule 2010 has p = 1.03. | `kamchatka2025_omori_p`, `omori_p_median` |
| F3 | Kamchatka 2025 aftershocks: b = 1.18 +- 0.03 (Mc 4.7), equal to the median aftershock b of all great sequences (1.18). The largest aftershock (M7.8, 18 Sep 2025) gives a Bath gap of 1.0, against a global mean of 1.25 (median 1.3), consistent with Bath's law. | `kamchatka2025_b`, `bath_dm_mean` |
| F4 | **No systematic b-value precursor.** In 48 testable great mainshocks, b over the 2 years before was lower than background in only 35% of cases. The median change was +0.08 (higher, not lower; sign test p = 0.06), and **0 of 48** showed a significant drop (Utsu dAIC > 2). Kamchatka 2025 had b 1.03 vs 1.14 background, a drop that is not significant (dAIC 0.9). In 100-event windows, the last window ending before the 20 Jul 2025 M7.4 foreshock had b = 1.50, the 9th lowest of 10. The low-b window (0.85) appears only once the foreshocks are included. | `precursor_*`, `kamchatka_last_prefs_window_b` |
| F5 | Productivity scales as alpha = 1.02 +- 0.12, about equal to b, so N(M >= Mmain - 2) is independent of Mmain (slope -0.06, p = 0.53). This is self-similar aftershock production, as expected. | `productivity_alpha`, `relative_productivity_slope` |
| F6 | **Global b at M >= 5 shows a catalogue step, not a physical trend.** The 2000-2004 mean is 0.93; the 2006-2025 mean is 1.14. The naive 2000-2025 trend is +0.088 per decade (p = 6e-5), but after 2006 it is only +0.019 per decade (p = 0.36). b correlates with the share of Mww magnitudes (r = 0.49), yet the step comes before Mww adoption (2011). Long ComCat b-value series must therefore be split or homogenised. | `global_b_*`, `corr_b_vs_mww_share` |
| F7 | Regional b (M >= 4.7) ranges from 0.75 (Macquarie) and 0.88 (Western US) to 1.21 (Kuril-Kamchatka) and 1.24 (Himalaya-Myanmar-China). Deep events (> 300 km) have b = 0.74, against 1.12 for shallow and 1.13 for intermediate. | `region_bvalues.csv`, `depth_bvalues.csv` |

## Limitations
- ComCat mixes magnitude types (mb, Mww, ML, Md). b-values on mixed types are biased, which is the point
  of F6. No conversion to a homogeneous Mw was attempted.
- Regions are coarse rectangles, not Flinn-Engdahl or slab-model polygons. Aftershock zones are circles,
  not rupture polygons, so background seismicity leaks into the windows; Mc >= 4.5 reduces this.
- Fitting from 1 day onward avoids the worst short-term incompleteness but makes c unidentifiable
  (it often sits at its 1e-4 d bound; p is still constrained). ETAS would separate secondary
  triggering; plain Omori-Utsu does not.
- The precursor test uses a fixed Mc = 4.5. Completeness before ~2009 is worse in some regions. The 2-year
  window and the radius are single choices with no sensitivity sweep.
- Only 2 deep or intermediate sequences passed the fit filter, so p cannot be compared by depth class.

## Reproduce
```bash
example-projects/.venv/bin/python example-projects/scientific-research/fetch.py      # ~10-20 min, ~155 MB
example-projects/.venv/bin/python example-projects/scientific-research/analysis.py   # ~15 s
```
Live data change: ComCat revises events, so a re-fetch can move the golden values slightly. Tolerances
should be about 1% on counts and +-0.02 on b and p, or the fetch should be pinned to the `--end` date.

## Golden outputs
`golden/findings.json` (scalar asserts), `region_bvalues.csv`, `depth_bvalues.csv`,
`global_b_by_year.csv`, `region_year_bvalues.csv` (region x year b, animated line/bar race),
`grid5_year_counts.csv` (5-degree grid x year counts, **time-animated map**), `aftershock_sequences.csv`
(99 mainshocks: Omori K/c/p, b, productivity, Bath), `pre_mainshock_bvalue.csv`, `kamchatka_rolling_b.csv`.

## Platform features exercised
- **Import at scale:** 323 CSV chunks (multi-file glob import), plus 1 Parquet of 708k rows; schema inference
  of ISO-8601 timestamps with timezone.
- **Remote source with cache:** FDSN REST API with paging and split-on-cap, cached to Parquet (spec 4.1).
- **Formulas:** COUNTIFS, AVERAGEIFS, MAXIFS, LET/LAMBDA, structured refs, cross-table lookups (range join
  to `regions`), date functions (YEAR, date diff in days).
- **SQL:** window functions, range/spatial joins (haversine), GROUP BY region x year, QUALIFY.
- **Analysis library:** MLE fitting (Omori-Utsu custom likelihood), linear regression, Mann-Whitney and
  binomial tests, quantiles.
- **Visuals:** time-animated world map (`grid5_year_counts`: lon, lat, size = n, colour = depth, frame =
  year), log-log Omori decay plot, frequency-magnitude plot (log-y), small multiples per region,
  4-D scatter of sequences (x = Mmain, y = p, size = productivity, colour = region).
- **Export:** reproducible bundle with the golden CSVs and an HTML dashboard.
