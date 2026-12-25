-- IMF projected real growth in 2030
SELECT iso3,year,round(value,2) growth_pct FROM imf WHERE iso3 IN ('USA','CHN','IND') AND indicator_code='NGDP_RPCH' AND year=2030 AND is_forecast ORDER BY iso3;
