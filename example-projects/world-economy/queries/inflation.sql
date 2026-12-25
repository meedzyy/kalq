-- Median inflation during the price shock
SELECT year,round(median(inflation),2) median_pct,count(inflation) n FROM economies WHERE year IN (2019,2022,2023,2024) GROUP BY year ORDER BY year;
