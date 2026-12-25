-- The US rate cycle in annual averages
SELECT year,round(avg(value),2) fedfunds_pct FROM fred WHERE series='FEDFUNDS' AND year IN (2021,2023,2024) GROUP BY year ORDER BY year;
