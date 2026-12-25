# Key computations as platform formulas

Tables: `quakes` (kalq-project/data/raw/quakes.parquet), `regions` (kalq-project/data/regions.csv), `seq` (golden/aftershock_sequences.csv,
or produced by the Omori step). Computed columns on `quakes` (`region`, `year`) are defined first. Excel-syntax
formulas use structured references; each has an equivalent SQL (DuckDB dialect). Expected values refer to
`golden/findings.json`.

### 1. Year column (computed column)
```
quakes[year] = YEAR(quakes[@time])
```
```sql
ALTER TABLE quakes ADD COLUMN year INTEGER; UPDATE quakes SET year = year(time);
```

### 2. Region lookup (range join against `regions`, first match by priority)
```
quakes[region] = LET(m, FILTER(regions[region],
      (regions[lon_min] <= quakes[@longitude]) * (quakes[@longitude] < regions[lon_max]) *
      (regions[lat_min] <= quakes[@latitude])  * (quakes[@latitude]  < regions[lat_max])),
      IFERROR(INDEX(m, 1), "Other"))
```
```sql
SELECT q.*, coalesce((SELECT r.region FROM regions r
   WHERE q.longitude >= r.lon_min AND q.longitude < r.lon_max
     AND q.latitude  >= r.lat_min AND q.latitude  < r.lat_max
   ORDER BY r.priority LIMIT 1), 'Other') AS region
FROM quakes q;
```

### 3. Count of M>=4.5 events in Japan  (expect `count_m45_japan` = 11660)
```
=COUNTIFS(quakes[mag], ">=4.5", quakes[region], "Japan")
```
```sql
SELECT count(*) FROM quakes WHERE mag >= 4.5 AND region = 'Japan';
```

### 4. M>=4.5 events in Kuril-Kamchatka during 2025  (expect 1892)
```
=COUNTIFS(quakes[mag], ">=4.5", quakes[region], "Kuril-Kamchatka", quakes[year], 2025)
```
```sql
SELECT count(*) FROM quakes WHERE mag >= 4.5 AND region = 'Kuril-Kamchatka' AND year = 2025;
```

### 5. Mean depth of M>=4.5 events  (expect `mean_depth_m45_global_km` = 63.856)
```
=AVERAGEIFS(quakes[depth], quakes[mag], ">=4.5")
```
```sql
SELECT avg(depth) FROM quakes WHERE mag >= 4.5;
```

### 6. Aki-Utsu maximum-likelihood b-value above Mc (global, M>=5.0)  (expect `global_b_m50_all_years` = 1.0974, years < 2026)
```
=LET(mc, 5.0, dm, 0.1,
     mbar, AVERAGEIFS(quakes[mag], quakes[mag], ">=" & mc, quakes[year], "<2026"),
     LOG10(EXP(1)) / (mbar - (mc - dm/2)))
```
```sql
SELECT log10(exp(1)) / (avg(mag) - (5.0 - 0.05)) AS b FROM quakes WHERE mag >= 5.0 AND year < 2026;
```

### 7. Reusable b-value LAMBDA, by region (region_bvalues.csv)
```
BVALUE = LAMBDA(mags, mc, LOG10(EXP(1)) / (AVERAGE(FILTER(mags, mags >= mc)) - (mc - 0.05)))
=BVALUE(FILTER(quakes[mag], quakes[region] = "Kuril-Kamchatka"), 4.7)          → 1.2095
```
```sql
SELECT region, log10(exp(1)) / (avg(mag) - (4.7 - 0.05)) AS b, count(*) AS n
FROM quakes WHERE mag >= 4.7 GROUP BY region ORDER BY b;
```

### 8. Shi & Bolt standard error of b
```
=LET(x, FILTER(quakes[mag], quakes[mag] >= 5), n, ROWS(x), b, BVALUE(quakes[mag], 5),
     2.30 * b^2 * SQRT(SUMPRODUCT((x - AVERAGE(x))^2) / (n * (n - 1))))
```
```sql
WITH s AS (SELECT mag FROM quakes WHERE mag >= 5)
SELECT 2.30 * power(log10(exp(1)) / (avg(mag) - 4.95), 2) * sqrt(var_pop(mag) * count(*) / (count(*) * (count(*) - 1))) FROM s;
```

### 9. Maximum-curvature completeness magnitude (mode of 0.1-binned magnitudes + 0.2)
```
=LET(m, ROUND(FILTER(quakes[mag], quakes[region] = "Japan"), 1), MODE.SNGL(m) + 0.2)
```
```sql
SELECT mode(round(mag, 1)) + 0.2 AS mc FROM quakes WHERE region = 'Japan';
```

### 10. Great-earthquake aftershock window (haversine radius, 0-365 days)  for Kamchatka 2025
```
=LET(lat0, 52.4948, lon0, 160.2395, t0, DATEVALUE("2025-07-29 23:24:52"), R, MAX(10^(-2.44+0.59*8.8), 100),
     d, 2*6371*ASIN(SQRT(SIN(RADIANS(quakes[latitude]-lat0)/2)^2 +
          COS(RADIANS(lat0))*COS(RADIANS(quakes[latitude]))*SIN(RADIANS(quakes[longitude]-lon0)/2)^2)),
     dt, quakes[time] - t0,
     COUNTIFS(d, "<=" & R, dt, ">0", dt, "<=365", quakes[mag], ">=5"))                 → 494
```
```sql
SELECT count(*) FROM quakes q, (SELECT * FROM quakes WHERE id = 'us6000qw60') m
WHERE q.mag >= 5 AND q.time > m.time AND q.time <= m.time + INTERVAL 365 DAY
  AND 2*6371*asin(sqrt(pow(sin(radians(q.latitude-m.latitude)/2),2) + cos(radians(m.latitude))*cos(radians(q.latitude))*pow(sin(radians(q.longitude-m.longitude)/2),2)))
      <= greatest(pow(10, -2.44 + 0.59*m.mag), 100);
```

### 11. Median Omori p of well-constrained great sequences  (expect `omori_p_median` = 0.9639)
```
=MEDIAN(FILTER(seq[omori_p], (seq[n_fit] >= 50) * NOT(seq[omori_at_bound]) * ISNUMBER(seq[omori_p])))
```
```sql
SELECT median(omori_p) FROM seq WHERE n_fit >= 50 AND NOT omori_at_bound AND omori_p IS NOT NULL;
```

### 12. Productivity law alpha (slope of log10 N(M>=5) on Mmain, full-year windows)  (expect 1.0176)
```
=SLOPE(LOG10(FILTER(seq[n_m50], (seq[n_m50] > 0) * (seq[window_days] >= 364.9))),
             FILTER(seq[mag],   (seq[n_m50] > 0) * (seq[window_days] >= 364.9)))
```
```sql
SELECT regr_slope(log10(n_m50), mag) FROM seq WHERE n_m50 > 0 AND window_days >= 364.9;
```

### 13. Bath's law mean magnitude gap  (expect `bath_dm_mean` = 1.2515)
```
=AVERAGE(seq[mag] - seq[largest_aftershock])
```
```sql
SELECT avg(mag - largest_aftershock) FROM seq;
```

### 14. Animated-map aggregation: 5-degree grid x year (grid5_year_counts.csv)
```
=GROUPBY(HSTACK(quakes[year], FLOOR(quakes[longitude], 5), FLOOR(quakes[latitude], 5)),
         HSTACK(quakes[mag], quakes[mag], quakes[depth]), HSTACK(COUNTA, MAX, AVERAGE),,, , quakes[mag] >= 4.5)
```
```sql
SELECT year, CAST(floor(longitude/5)*5 AS INT) lon5, CAST(floor(latitude/5)*5 AS INT) lat5,
       count(*) n, max(mag) max_mag, round(avg(depth), 1) mean_depth
FROM quakes WHERE mag >= 4.5 GROUP BY ALL ORDER BY ALL;
```

### 15. Omori-Utsu MLE (needs the platform's `FIT` / optimisation toolkit, spec 4.4)
```
=FIT.MLE(LAMBDA(t, K, c, p, K / (t + c)^p), seq_times[t], {"c", 0.0001, 10; "p", 0.2, 3}, "poisson_process", 1, 365)
```
SQL has no optimiser. Use a Python cell (`analysis.omori_fit`) or a WASM UDF.
