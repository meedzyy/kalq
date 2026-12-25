-- World nominal GDP (USD trillion)
SELECT year,round(gdp_usd/1e12,2) usd_trillion FROM panel WHERE iso3='WLD' AND gdp_usd IS NOT NULL ORDER BY year DESC LIMIT 1;
