-- Japan and the world: ageing population
SELECT country,year,round(age65,2) age65_pct FROM panel WHERE iso3 IN ('JPN','WLD') AND year IN (2000,2024) ORDER BY country,year;
