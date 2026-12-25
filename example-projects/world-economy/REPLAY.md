# World economy replay

Follow [Get the data](README.md#get-the-data) first. From the repository root run

```sh
python3 example-projects/world-economy/replay.py
```

The wrapper uses [replay.yaml](replay.yaml) with the shared replay runner.
It checks the local tables, saves a formula, renders a chart and verifies
a chart bundle. Results, commands and timings go to `kalq-project/data/raw/REPLAY.md`.

## CLI calls made by the wrapper

These commands are a reference. The wrapper also prepares the SQL views
and chart registry between import and evaluation.

```sh
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project init example-projects/world-economy/kalq-project --name world-economy
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project import example-projects/world-economy/kalq-project/data/raw/wdi.parquet --name wdi --link
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project import example-projects/world-economy/kalq-project/data/raw/dim_country.parquet --name dim_country --link
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project import example-projects/world-economy/kalq-project/data/raw/imf.parquet --name imf --link
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project import example-projects/world-economy/kalq-project/data/raw/fred.parquet --name fred --link
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(DISTINCT year) FROM imf WHERE iso3='"'"'USA'"'"' AND indicator_code='"'"'NGDP_RPCH'"'"' AND is_forecast AND year BETWEEN 2026 AND 2030'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project eval 'SELECT count(DISTINCT year) FROM imf WHERE iso3='"'"'USA'"'"' AND indicator_code='"'"'NGDP_RPCH'"'"' AND is_forecast AND year BETWEEN 2026 AND 2030' --syntax sql --save imf_forecast_coverage
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(DISTINCT year) FROM gdp_race WHERE status='"'"'IMF projection'"'"' AND year BETWEEN 2026 AND 2030'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM dim_country WHERE top20'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM (SELECT iso3,indicator_code,year,count(*) n FROM wdi GROUP BY ALL HAVING n>1)'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM (SELECT iso3,year,count(*) n FROM panel GROUP BY ALL HAVING n>1)'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM economies WHERE is_aggregate'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM dim_country WHERE gdp_rank=1'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM economies WHERE gdp_usd<=0'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM wdi WHERE year<1960 OR year>2100'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM dim_country WHERE top20 AND (is_aggregate OR gdp_rank>20 OR gdp_rank IS NULL)'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*)-count(DISTINCT iso3) FROM dim_country'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM imf WHERE year>2030'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM (SELECT series,date,count(*) n FROM fred GROUP BY ALL HAVING n>1)'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT count(*) FROM gdp_shares WHERE world_share<0 OR world_share>100'
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project chart --sql 'SELECT year,region,round(median(growth),2) growth FROM economies WHERE year>=2000 GROUP BY year,region ORDER BY year' --out example-projects/world-economy/kalq-project/out/showcase.html --save showcase --x year --y growth --mark line --color region
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project query 'SELECT year,region,round(median(growth),2) growth FROM economies WHERE year>=2000 GROUP BY year,region ORDER BY year' --out example-projects/world-economy/kalq-project/out/bundle-project/data/replay-chart.parquet
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project/out/bundle-project init example-projects/world-economy/kalq-project/out/bundle-project --name out
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project/out/bundle-project import example-projects/world-economy/kalq-project/out/bundle-project/data/replay-chart.parquet --name replay_chart --link
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project/out/bundle-project chart replay_chart --out example-projects/world-economy/kalq-project/out/bundle-project/out/chart.html --save showcase --x year --y growth --mark line --color region
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project/out/bundle-project bundle --out example-projects/world-economy/kalq-project/out/showcase.zip
target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project verify-bundle example-projects/world-economy/kalq-project/out/showcase.zip
```
