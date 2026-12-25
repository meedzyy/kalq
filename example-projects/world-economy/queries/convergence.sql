-- China and India: real PPP income relative to the US
SELECT country,year,round(us_income_pct,2) us_pct FROM convergence WHERE iso3 IN ('CHN','IND') AND year IN (2000,2024) ORDER BY country,year;
