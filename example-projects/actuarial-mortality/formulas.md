# Key computations as platform formulas

Tables (see `project.yaml`):

- `deaths(geo, sex, age, year, D)` and `population(geo, sex, age, year, P)` come from the raw
  Eurostat CSVs, with `age` parsed to an integer and top-coded at 90.
- `rates(geo, sex, year, x, D, E, m)` is derived (F2–F3).
- `lt` is a life-table sheet with one row per age.

The golden value each formula must reproduce is given in brackets.

---

### F1. Parse Eurostat age codes and top-code at 90
```excel
=LET(a, [@age], n, IF(a="Y_LT1", 0, IF(a="Y_OPEN", 999, VALUE(MID(a, 2, 3)))), MIN(n, 90))
```
```sql
SELECT *, least(CASE age WHEN 'Y_LT1' THEN 0 WHEN 'Y_OPEN' THEN 999
                ELSE try_cast(substr(age, 2) AS INT) END, 90) AS x
FROM deaths_raw WHERE age NOT IN ('TOTAL', 'UNK');
-- then GROUP BY geo, sex, year, x and SUM(OBS_VALUE)
```

### F2. Mid-year exposure (self-join with the next year's population)
```excel
=( [@P] + SUMIFS(population[P], population[geo],[@geo], population[sex],[@sex],
                 population[x],[@x], population[year],[@year]+1) ) / 2
```
```sql
SELECT p.geo, p.sex, p.year, p.x, (p.P + n.P) / 2 AS E
FROM population p JOIN population n
  ON n.geo=p.geo AND n.sex=p.sex AND n.x=p.x AND n.year=p.year+1;
```

### F3. Central death rate
```excel
=[@D] / [@E]
```
```sql
SELECT *, D / E AS m FROM deaths JOIN exposure USING (geo, sex, year, x);
```

### F4. Life table columns (single age, one row per x; sheet `lt`)
```excel
a_x : =IF([@x]=0, IF([@m]<0.023, 0.14929-1.99545*[@m], IF([@m]<0.08307, 0.02832+3.26201*[@m], 0.29915)), 0.5)   -- males
q_x : =IF([@x]=90, 1, [@m] / (1 + (1-[@a_x])*[@m]))
l_x : =IF([@x]=0, 1, OFFSET([@l_x],-1,0) * (1 - OFFSET([@q_x],-1,0)))
d_x : =[@l_x] * [@q_x]
L_x : =IF([@x]=90, [@l_x]/[@m], [@l_x] - (1-[@a_x])*[@d_x])
T_x : =SUM(INDEX(lt[L_x], ROW()-ROW(lt[#Headers])):INDEX(lt[L_x], ROWS(lt)))
e_x : =[@T_x] / [@l_x]
```
```sql
-- window-function version
WITH q AS (SELECT *, CASE WHEN x=90 THEN 1 ELSE m/(1+(1-a)*m) END AS q FROM lt_in),
l AS (SELECT *, exp(sum(ln(1-q)) OVER (PARTITION BY geo,sex,year ORDER BY x
                 ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING)) AS l FROM q),
L AS (SELECT *, CASE WHEN x=90 THEN coalesce(l,1)/m ELSE coalesce(l,1)-(1-a)*coalesce(l,1)*q END AS Lx FROM l)
SELECT geo, sex, year, x,
       sum(Lx) OVER (PARTITION BY geo,sex,year ORDER BY x DESC) / coalesce(l,1) AS e_x
FROM L;
```
[Pooled female e0 2024 = 84.1646 in `pooled_europe_life_expectancy.csv`. Mean |e0 − Eurostat| = 0.0839.]

### F5. Pooled Europe rates (exposure-weighted)
```excel
=SUMIFS(rates[D], rates[sex],"F", rates[year],2024, rates[x],[@x])
 / SUMIFS(rates[E], rates[sex],"F", rates[year],2024, rates[x],[@x])
```
```sql
SELECT sex, year, x, sum(D)/sum(E) AS m FROM rates GROUP BY ALL;
```

### F6. Lee–Carter fit (per country, sex; years 2005–2019)
```excel
=LEECARTER(FILTER(rates, (rates[geo]="FR")*(rates[sex]="F")*(rates[year]<=2019)), "x", "year", "m")
   -- proposed platform function; returns a_x, b_x (sum 1), k_t (sum 0), drift, sigma
```
```python
a = logm.mean(1); U,S,Vt = svd(logm - a[:,None]); b = U[:,0]/U[:,0].sum(); k = S[0]*Vt[0]*U[:,0].sum()
drift = (k[-1]-k[0])/(n-1)
```
[`lee_carter_kt_gap.csv`, columns drift and sigma]

### F7. Expected deaths and A/E by age band, pooled [2024 F 75–84 A/E = 1.05842]
```excel
=SUMIFS(proj[D],   proj[year],2024, proj[sex],"F", proj[x],">=75", proj[x],"<=84")
 / SUMIFS(proj[D_exp], proj[year],2024, proj[sex],"F", proj[x],">=75", proj[x],"<=84")
```
`proj[D_exp] = EXP([@jump] + [@b_x]*([@k_hat]-[@k_2019])) * [@E]`
```sql
SELECT year, sex, band, sum(D)/sum(D_exp) AS ae
FROM proj WHERE year IN (2022,2023,2024) GROUP BY ALL;
```

### F8. All-ages pooled A/E [ae_pooled_all_bands_2024 = 1.02922; 2022 = 1.11385]
```excel
=SUMIFS(proj[D], proj[year],2024) / SUMIFS(proj[D_exp], proj[year],2024)
```
```sql
SELECT sum(D)/sum(D_exp) FROM proj WHERE year=2024;
```

### F9. Years of mortality progress lost [median 2024: F 1.884, M 1.539]
```excel
=([@k_observed] - [@k_forecast]) / -[@drift]
=MEDIAN(FILTER(kt[years_progress_lost], (kt[year]=2024)*(kt[sex]="F")))
```
```sql
SELECT sex, median((k_observed - k_forecast) / -drift) FROM kt WHERE year=2024 GROUP BY sex;
```
k_observed is found with `=GOALSEEK(SUMPRODUCT(E, EXP(jump + b*(k-k2019))) = SUM(D), k)`.

### F10. Share of series below trend, and sign test [0.76; p = 0.000306]
```excel
=COUNTIFS(pi[year],2024, pi[gap_e0],"<0") / COUNTIFS(pi[year],2024)
=2*BINOM.DIST(MIN(k, n-k), n, 0.5, TRUE)        -- k=38, n=50
```
```sql
SELECT avg((e0_obs < e0_proj)::INT) FROM pi WHERE year=2024;
```

### F11. Monte Carlo 90% prediction interval for e0 (per country-sex)
```excel
=LET(d, drift + sigma/SQRT(n-1)*NORM.S.INV(RAND.SEEDED(1000)),
     k, k2019 + d*h + sigma*SQRT(h)*NORM.S.INV(RAND.SEEDED(1000)),
     PERCENTILE.INC(MAP(k, LAMBDA(kk, LIFEEXP(EXP(jump + b*(kk-k2019)), "M"))), {0.05, 0.95}))
```

### F12. Age-standardised band improvement rate, 2010–2019 vs 2019–2024 [M 75–84: 0.018179 → 0.007844]
```excel
pre  : =-SLOPE(LN(FILTER(std[m_std], (std[sex]="M")*(std[band]="75-84")*(std[year]>=2010)*(std[year]<=2019))), SEQUENCE(10,1,2010))
post : =-(LN(XLOOKUP(2024, ...)) - LN(XLOOKUP(2019, ...))) / 5
```
`m_std = SUMPRODUCT(m, w2019) / SUM(w2019)` within each band, where `w2019` is the 2019 exposure by country × age.
```sql
SELECT sex, band, -regr_slope(ln(m_std), year) FROM std WHERE year BETWEEN 2010 AND 2019 GROUP BY ALL;
```

### F13. Country bootstrap CI for pooled A/E [2024 15–44: 1.1094, CI 1.0802–1.1346]
```excel
=BOOTSTRAP(LAMBDA(t, SUM(t[actual])/SUM(t[expected])), FILTER(ae24, ae24[band]="15-44"), 2000, 20261121, "geo")
```

Bootstrap and Monte Carlo outputs (F11 and F13) reproduce exactly only when the platform uses numpy's PCG64 stream in the same draw order. If it does not, tests should assert them at a statistical tolerance (±0.02 on A/E CI bounds, ±0.3 years on PI bounds). Every other formula is deterministic, and tests should match it to 1e-6.
