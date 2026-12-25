-- World trade openness before and after the GFC
SELECT year,round(exports+imports,2) trade_pct FROM panel WHERE iso3='WLD' AND year IN (2000,2008,2009,2024) ORDER BY year;
