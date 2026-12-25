# Key computations as platform formulas

Tables (see `project.yaml`):

- `wdi`: long table with columns `iso3, country, indicator, code, year, value`.
- `countries`: columns `iso3, name, region, income_group, lending_type`.
- `cs`: the country cross-section computed in F4–F6. It is `golden/country_cross_section.csv`.

The golden value each formula must reproduce is given in brackets, with its key in `golden/findings.json` or the golden CSV.

---

### F1. Median interest/revenue, low-income countries, 2023 [Low income 2023 = 10.1176 in `income_group_trajectories.csv`]
```excel
=MEDIAN(FILTER(wdi[value], (wdi[indicator]="int_rev") * (wdi[year]=2023) *
        (XLOOKUP(wdi[iso3], countries[iso3], countries[income_group])="Low income")))
```
```sql
SELECT median(w.value) FROM wdi w JOIN countries c USING (iso3)
WHERE w.indicator='int_rev' AND w.year=2023 AND c.income_group='Low income';
```

### F2. Share of low-income countries with interest > 10% of revenue, 2023 [0.6667]
```excel
=COUNTIFS(wdi_x[indicator],"int_rev", wdi_x[year],2023, wdi_x[income_group],"Low income", wdi_x[value],">10")
 / COUNTIFS(wdi_x[indicator],"int_rev", wdi_x[year],2023, wdi_x[income_group],"Low income")
```
`wdi_x` is `wdi` joined to `countries` (lookup column `income_group = XLOOKUP([@iso3], countries[iso3], countries[income_group])`).
```sql
SELECT avg((value > 10)::INT) FROM wdi_x
WHERE indicator='int_rev' AND year=2023 AND income_group='Low income';
```

### F3. Cross-table derived column: interest as % of GDP
```excel
=[@int_rev] * [@rev_gdp] / 100          -- in the pivoted panel table
```
```sql
SELECT iso3, year, int_rev * rev_gdp / 100 AS int_gdp
FROM (PIVOT wdi ON indicator USING first(value) GROUP BY iso3, year);
```

### F4. Pre-hike baseline interest burden (2019–2021 mean, ≥2 obs) [`cs[int_rev_pre]`]
```excel
=IF(COUNTIFS(wdi[iso3],[@iso3], wdi[indicator],"int_rev", wdi[year],">=2019", wdi[year],"<=2021")>=2,
    AVERAGEIFS(wdi[value], wdi[iso3],[@iso3], wdi[indicator],"int_rev", wdi[year],">=2019", wdi[year],"<=2021"),
    NA())
```
```sql
SELECT iso3, CASE WHEN count(*)>=2 THEN avg(value) END AS int_rev_pre
FROM wdi WHERE indicator='int_rev' AND year BETWEEN 2019 AND 2021 GROUP BY iso3;
```

### F5. Interest-burden shock [`cs[d_int_rev]`, all-country median 0.5614]
```excel
=SUMIFS(wdi[value], wdi[iso3],[@iso3], wdi[indicator],"int_rev", wdi[year],2023) - [@int_rev_pre]
=MEDIAN(cs[d_int_rev])
```
```sql
SELECT s.iso3, s.value - b.int_rev_pre AS d_int_rev
FROM wdi s JOIN base b USING (iso3) WHERE s.indicator='int_rev' AND s.year=2023;
```

### F6. Growth gap: GDP per capita growth 2024–25 minus 2015–19 [`cs[g_gap]`; HIC median −1.079]
```excel
=AVERAGEIFS(wdi[value], wdi[iso3],[@iso3], wdi[indicator],"gdppc_growth", wdi[year],">=2024")
 - AVERAGEIFS(wdi[value], wdi[iso3],[@iso3], wdi[indicator],"gdppc_growth", wdi[year],">=2015", wdi[year],"<=2019")
=MEDIAN(FILTER(cs[g_gap], cs[income_group]="High income"))
```
```sql
SELECT iso3,
  avg(value) FILTER (WHERE year BETWEEN 2024 AND 2025) -
  avg(value) FILTER (WHERE year BETWEEN 2015 AND 2019) AS g_gap
FROM wdi WHERE indicator='gdppc_growth' GROUP BY iso3;
```

### F7. GDP-weighted world interest burden, balanced panel [2021 = 8.4865, 2023 = 12.0820]
```excel
=SUMPRODUCT((bal[year]=2023) * bal[int_rev] * bal[gdp_usd]) / SUMIFS(bal[gdp_usd], bal[year], 2023)
```
`bal` holds the panel rows for countries with `COUNTIFS(panel[iso3],[@iso3], panel[year],">=2015", panel[year],"<=2023", panel[int_rev],"<>")=9`.
```sql
WITH bal AS (SELECT * FROM panel WHERE year BETWEEN 2015 AND 2023
             AND int_rev IS NOT NULL AND gdp_usd IS NOT NULL
             QUALIFY count(*) OVER (PARTITION BY iso3) = 9)
SELECT year, sum(int_rev*gdp_usd)/sum(gdp_usd) FROM bal GROUP BY year ORDER BY year;
```

### F8. Simple slope, growth gap on shock [m1_slope = −0.00911]
```excel
=SLOPE(cs_core[g_gap], cs_core[d_int_rev])
=RSQ(cs_core[g_gap], cs_core[d_int_rev])
```
```sql
SELECT regr_slope(g_gap, d_int_rev), regr_r2(g_gap, d_int_rev) FROM cs_core;
```

### F9. Multiple regression with fixed effects and robust SEs [m2_slope_d_int_rev = 0.00803, SE 0.06957]
```excel
=REGRESS(cs_core, "g_gap ~ d_int_rev + int_rev_pre + cpi_w + C(income_group)", "HC3")   -- proposed platform function
=LINEST(cs_core[g_gap], cs_core[[d_int_rev]:[dummies]], TRUE, TRUE)                   -- Excel-compatible (non-robust SEs)
```
```sql
-- platform SQL extension (statsmodels-equivalent output table)
SELECT * FROM ols('cs_core', 'g_gap ~ d_int_rev + int_rev_pre + cpi_w + C(income_group)', cov => 'HC3');
```

### F10. Bootstrap CI of the LMIC slope [boot_ci_lmic = (−0.4228, −0.0049); seed 20261121, 2000 reps]
```excel
=BOOTSTRAP(LAMBDA(t, SLOPE(t[g_gap], t[d_int_rev])), FILTER(cs_core, cs_core[lmic]=1), 2000, 20261121)
=PERCENTILE.INC(boot_lmic, {0.025, 0.975})
```
```sql
SELECT quantile_cont(s, [0.025, 0.975]) FROM bootstrap('cs_core_lmic', 2000, seed => 20261121,
       stat => 'regr_slope(g_gap, d_int_rev)') AS t(s);
```

### F11. Permutation test, LMIC vs HIC slope [perm_p_value = 0.787]
```excel
=PERMTEST(LAMBDA(t, g, SLOPE(FILTER(t[g_gap],g=1),FILTER(t[d_int_rev],g=1)) - SLOPE(FILTER(t[g_gap],g=0),FILTER(t[d_int_rev],g=0))),
          cs_lmic_hic, cs_lmic_hic[lmic], 2000, 20261121)
```

### F12. Monte Carlo implied growth cost [mc_growth_cost_p50_pp LMIC = −0.0794]
```excel
=LET(b, RANDCHOICE(boot_lmic, 20000), s, RANDCHOICE(FILTER(cs_core[d_int_rev], cs_core[lmic]=1), 20000),
     MEDIAN(b * s))
```

### F13. Annual mean of monthly FRED series [fedfunds_avg_2023 = 5.0242]
```excel
=AVERAGEIFS(fedfunds[FEDFUNDS], fedfunds[observation_date], ">=2023-01-01", fedfunds[observation_date], "<=2023-12-31")
```
```sql
SELECT year(observation_date) y, avg(FEDFUNDS) FROM fedfunds GROUP BY y HAVING y=2023;
```

Bootstrap and Monte Carlo results match the golden values only when the platform implements the same RNG stream as numpy's `default_rng(PCG64)`, in the same draw order. If it does not, tests should compare them at a statistical tolerance (for example ±0.05 on CI bounds). Every other formula is deterministic and should match to 1e-6.
