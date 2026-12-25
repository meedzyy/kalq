-- The top 20 dominate world nominal output
SELECT year,round(sum(world_share),2) share_pct FROM gdp_shares WHERE top20 AND year=(SELECT max(rank_year) FROM dim_country) GROUP BY year;
