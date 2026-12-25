-- World electricity access expanded
SELECT year,round(electricity_access,2) access_pct FROM panel WHERE iso3='WLD' AND year IN (2000,2023) ORDER BY year;
