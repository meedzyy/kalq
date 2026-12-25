# Key computations as platform formulas

Table `primes` = kalq-project/data/raw/prime_gaps.parquet (columns `n`, `p`, `gap`; 50,847,534 rows). The next prime is
`p + gap`, so consecutive-pair statistics need no self-join. Each formula has an equivalent SQL (DuckDB) and
the golden value it must reproduce (`golden/findings.json`).

Computed columns used below:
```
primes[r10]      = MOD(primes[@p], 10)
primes[r10_next] = MOD(primes[@p] + primes[@gap], 10)
```
```sql
CREATE VIEW pr AS SELECT *, p % 10 AS r10, (p + gap) % 10 AS r10_next, p % 3 AS r3, (p + gap) % 3 AS r3_next FROM primes;
```

### 1. pi(10^9)  (expect 50,847,534)
```
=ROWS(primes[p])
```
```sql
SELECT count(*) FROM primes;
```

### 2. Twin-prime pairs below 10^9  (expect 3,424,506)
```
=COUNTIFS(primes[gap], 2, primes[p], "<" & 10^9 - 2)
```
```sql
SELECT count(*) FROM primes WHERE gap = 2 AND p < 1e9 - 2;
```

### 3. Hardy-Littlewood twin prediction 2*C2*integral of 1/ln^2 t from 2 to 10^9  (expect 3,425,308.2)
```
=LET(C2, 0.6601618158468696, 2*C2*INTEGRATE(LAMBDA(t, 1/LN(t)^2), 2, 10^9))
```
SQL: not expressible. Use the analysis library (`scipy.integrate.quad`) or the platform's `INTEGRATE`.

### 4. Most common gap (jumping champion at 10^9)  (expect 6, count 6,089,791)
```
=LET(g, UNIQUE(primes[gap]), c, COUNTIFS(primes[gap], g), XLOOKUP(MAX(c), c, g))
```
```sql
SELECT gap, count(*) c FROM primes WHERE n < 50847534 GROUP BY gap ORDER BY c DESC LIMIT 1;
```

### 5. Maximal gap and where it starts  (expect 282 at 436,273,009)
```
=MAX(DROP(primes[gap], -1))
=XLOOKUP(282, primes[gap], primes[p])
```
```sql
SELECT gap, p FROM primes WHERE n < 50847534 ORDER BY gap DESC, p LIMIT 1;
```

### 6. Record (maximal) gaps via running maximum  (expect 30 rows, maximal_gaps.csv)
```
primes[is_record] = primes[@gap] > MAX(TAKE(primes[gap], ROW()-1))      // incremental: SCAN(0, primes[gap], LAMBDA(a, g, MAX(a, g)))
=ROWS(FILTER(primes[p], primes[gap] > VSTACK(0, DROP(SCAN(0, primes[gap], LAMBDA(a, g, MAX(a, g))), -1))))
```
```sql
SELECT count(*) FROM (
  SELECT gap, max(gap) OVER (ORDER BY n ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS prev_max
  FROM primes WHERE n < 50847534) WHERE gap > coalesce(prev_max, 0);
```

### 7. Cramér-Shanks-Granville ratio maximum for p > 1000  (expect 0.739466 at p = 20,831,323)
```
=MAXIFS(primes[gap] / LN(primes[p])^2, primes[p], ">1000")
```
```sql
SELECT max(gap / pow(ln(p), 2)) FROM primes WHERE p > 1000 AND n < 50847534;
```

### 8. Mod-10 consecutive pair (1,1) count below 10^9  (expect 2,328,414)
```
=COUNTIFS(primes[r10], 1, primes[r10_next], 1, primes[p], ">10")
```
```sql
SELECT count(*) FROM pr WHERE r10 = 1 AND r10_next = 1 AND p > 10;
```

### 9. Full 4x4 transition matrix mod 10 (mod10_pairs_1e9.csv), a pivot
```
=PIVOTBY(primes[r10], primes[r10_next], primes[p], COUNTA,,,,, primes[p] > 10)
```
```sql
PIVOT (SELECT r10 AS a, r10_next AS b FROM pr WHERE p > 10) ON b USING count(*) GROUP BY a ORDER BY a;
```

### 10. Normalised diagonal bias, q = 3, at x = 10^9  (expect -0.109851 for (1,1); los_bias.csv)
```
=LET(sel, (primes[p] > 3), npairs, SUM(--sel),
     cnt, COUNTIFS(primes[p], ">3", primes[r3], 1, primes[r3_next], 1),
     cnt * 2^2 / npairs - 1)
```
```sql
SELECT count(*) FILTER (WHERE r3 = 1 AND r3_next = 1) * 4.0 / count(*) - 1 FROM pr WHERE p > 3;
```

### 11. LO-S Conjecture 1.1 diagonal prediction as a LAMBDA  (q = 10, x = 10^9 → -0.235945)
```
LOS_DIAG = LAMBDA(q, phiq, sum_logp_over_pm1, x,
   LET(L, LN(x), LL, LN(L),
       c2, (phiq*LN(q/(2*PI())) + LN(2*PI()) - phiq*sum_logp_over_pm1) / 2,
       -(phiq-1)/2 * LL/L + c2/L))
=LOS_DIAG(10, 4, LN(2)/1 + LN(5)/4, 10^9)
```
```sql
SELECT -(4-1)/2.0 * ln(ln(1e9))/ln(1e9) + ((4*ln(10/(2*pi())) + ln(2*pi()) - 4*(ln(2) + ln(5)/4)) / 2) / ln(1e9);
```

### 12. Residual decay exponent theta (fit log|resid| on log log x, x >= 1e5; q = 3 → 2.0242)
```
=LET(t, FILTER(los, (los[q]=3) * (los[kind]="diag") * (los[x] >= 1e5)),
     r, GROUPBY(CHOOSECOLS(t, 5), CHOOSECOLS(t, 10), AVERAGE),
     -SLOPE(LN(ABS(CHOOSECOLS(r, 2))), LN(LN(CHOOSECOLS(r, 1)))))
```
```sql
WITH r AS (SELECT x, avg(resid) r FROM los WHERE q = 3 AND kind = 'diag' AND x >= 1e5 GROUP BY x)
SELECT -regr_slope(ln(abs(r)), ln(ln(x))) FROM r;
```

### 13. q = 10 off-diagonal splitting (+-4 minus +-2 classes) at 10^9  (expect 0.035949)
```
=LET(t, FILTER(los, (los[q]=10) * (los[kind]="sym_offdiag") * (los[x]=1e9)),
     d, MOD(CHOOSECOLS(t,3) - CHOOSECOLS(t,2), 10), v, CHOOSECOLS(t, 8),
     AVERAGE(FILTER(v, (d=4)+(d=6))) - AVERAGE(FILTER(v, (d=2)+(d=8))))
```
```sql
SELECT avg(obs_norm_bias) FILTER (WHERE (b-a) % 10 IN (4,6)) - avg(obs_norm_bias) FILTER (WHERE (b-a) % 10 IN (2,8))
FROM los WHERE q = 10 AND kind = 'sym_offdiag' AND x = 1e9;
```

### 14. Normalised gap variance g/ln p for p > 10^6  (expect 0.746937, population variance)
```
=VAR.P(FILTER(DROP(primes[gap],-1) / LN(DROP(primes[p],-1)), DROP(primes[p],-1) >= 10^6))
```
```sql
SELECT var_pop(gap / ln(p)) FROM primes WHERE p >= 1e6 AND n < 50847534;
```
