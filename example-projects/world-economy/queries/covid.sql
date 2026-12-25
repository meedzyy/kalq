-- World real output contracted in 2020
SELECT year,round(growth,2) growth_pct FROM panel WHERE iso3='WLD' AND year IN (2019,2020,2021) ORDER BY year;
