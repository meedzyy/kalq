#!/usr/bin/env python3
"""Execute findings, integrity checks, every saved chart and view timing via kalq."""
import json
from build import HERE, PROJECT, call, dump
from example_paths import example_path  # on sys.path via build

FINDINGS=[
 ('imf_outlook','IMF projected real growth in 2030',"SELECT iso3,year,round(value,2) growth_pct FROM imf WHERE iso3 IN ('USA','CHN','IND') AND indicator_code='NGDP_RPCH' AND year=2030 AND is_forecast ORDER BY iso3"),
 ('world_gdp','World nominal GDP (USD trillion)',"SELECT year,round(gdp_usd/1e12,2) usd_trillion FROM panel WHERE iso3='WLD' AND gdp_usd IS NOT NULL ORDER BY year DESC LIMIT 1"),
 ('concentration','The top 20 dominate world nominal output',"SELECT year,round(sum(world_share),2) share_pct FROM gdp_shares WHERE top20 AND year=(SELECT max(rank_year) FROM dim_country) GROUP BY year"),
 ('covid','World real output contracted in 2020',"SELECT year,round(growth,2) growth_pct FROM panel WHERE iso3='WLD' AND year IN (2019,2020,2021) ORDER BY year"),
 ('inflation','Median inflation during the price shock',"SELECT year,round(median(inflation),2) median_pct,count(inflation) n FROM economies WHERE year IN (2019,2022,2023,2024) GROUP BY year ORDER BY year"),
 ('convergence','China and India: real PPP income relative to the US',"SELECT country,year,round(us_income_pct,2) us_pct FROM convergence WHERE iso3 IN ('CHN','IND') AND year IN (2000,2024) ORDER BY country,year"),
 ('ageing','Japan and the world: ageing population',"SELECT country,year,round(age65,2) age65_pct FROM panel WHERE iso3 IN ('JPN','WLD') AND year IN (2000,2024) ORDER BY country,year"),
 ('trade','World trade openness before and after the GFC',"SELECT year,round(exports+imports,2) trade_pct FROM panel WHERE iso3='WLD' AND year IN (2000,2008,2009,2024) ORDER BY year"),
 ('energy','World electricity access expanded',"SELECT year,round(electricity_access,2) access_pct FROM panel WHERE iso3='WLD' AND year IN (2000,2023) ORDER BY year"),
 ('rates','The US rate cycle in annual averages',"SELECT year,round(avg(value),2) fedfunds_pct FROM fred WHERE series='FEDFUNDS' AND year IN (2021,2023,2024) GROUP BY year ORDER BY year"),
 ('labour','Participation gap across reporting economies',"SELECT year,round(median(participation-female_participation),2) gap_pp,count(female_participation) n FROM economies WHERE year IN (2000,2024) GROUP BY year ORDER BY year")]
CHECKS=[
 ('imf_forecast_coverage',"SELECT count(DISTINCT year) FROM imf WHERE iso3='USA' AND indicator_code='NGDP_RPCH' AND is_forecast AND year BETWEEN 2026 AND 2030",5),
 ('imf_race_future',"SELECT count(DISTINCT year) FROM gdp_race WHERE status='IMF projection' AND year BETWEEN 2026 AND 2030",5),
 ('top20_count','SELECT count(*) FROM dim_country WHERE top20',20),
 ('wdi_unique','SELECT count(*) FROM (SELECT iso3,indicator_code,year,count(*) n FROM wdi GROUP BY ALL HAVING n>1)',0),
 ('panel_unique','SELECT count(*) FROM (SELECT iso3,year,count(*) n FROM panel GROUP BY ALL HAVING n>1)',0),
 ('no_aggregates','SELECT count(*) FROM economies WHERE is_aggregate',0),
 ('rank_one','SELECT count(*) FROM dim_country WHERE gdp_rank=1',1),
 ('positive_gdp','SELECT count(*) FROM economies WHERE gdp_usd<=0',0),
 ('valid_years','SELECT count(*) FROM wdi WHERE year<1960 OR year>2100',0),
 ('top20_rank_guard','SELECT count(*) FROM dim_country WHERE top20 AND (is_aggregate OR gdp_rank>20 OR gdp_rank IS NULL)',0),
 ('dimension_unique','SELECT count(*)-count(DISTINCT iso3) FROM dim_country',0),
 ('forecast_guard','SELECT count(*) FROM imf WHERE year>2030',0),
 ('fred_unique','SELECT count(*) FROM (SELECT series,date,count(*) n FROM fred GROUP BY ALL HAVING n>1)',0),
 ('share_guard','SELECT count(*) FROM gdp_shares WHERE world_share<0 OR world_share>100',0)]


def validate():
    report={'checks':[],'findings':[],'charts':[],'timings_ms':{}}
    for id,sql,expected in CHECKS:
        data,ms=call(['query',sql]); actual=data['rows'][0][0]
        report['checks'].append(dict(id=id,sql=sql,actual=actual,expected=expected,status='PASS' if actual==expected else 'FAIL'))
        print(f'{id}: {actual} expected {expected}',flush=True)
    for id,headline,sql in FINDINGS:
        (HERE/'queries').mkdir(exist_ok=True)
        (HERE/'queries'/f'{id}.sql').write_text('-- '+headline+'\n'+sql+';\n')
        data,ms=call(['query',sql])
        report['findings'].append(dict(id=id,headline=headline,sql=sql,columns=data['columns'],rows=data['rows']))
    for view in ('panel','gdp_shares','growth_indices','inflation_rates','debt_dynamics','trade_openness','convergence','demographics','energy_climate','rankings','imf_forecasts'):
        data,ms=call(['query',f'SELECT count(*) FROM {view}'])
        report['timings_ms'][view]=ms
        print(f'kalq query {view}: {ms:.2f} ms; {data["rows"][0][0]} rows',flush=True)
    out=PROJECT/'out'
    out.mkdir(exist_ok=True)
    for path in sorted((PROJECT/'charts').glob('*.yaml')):
        try:
            data,ms=call(['chart','--spec',path,'--out',out/'validation.html'])
            row=dict(name=path.stem,status='PASS' if data['rows'] else 'EMPTY',rows=data['rows'],ms=ms)
        except Exception as e: row=dict(name=path.stem,status='FAIL',error=str(e))
        report['charts'].append(row)
        print('chart',row['name'],row['status'],row.get('error',''),flush=True)
        (out/'validation.html').unlink(missing_ok=True)
    if not any(out.iterdir()): out.rmdir()
    report['dashboards']=[]
    dashboard=json.loads((PROJECT/'dashboards/world-economy.yaml').read_text())
    for page in dashboard['pages']:
        try:
            data,ms=call(['dashboard','render','world-economy','--page',page['id']])
            tiles=[dict(id=t['id'],kind=t['kind'],rows=t.get('meta',{}).get('rows_plotted'),error=t.get('error'),value=t.get('kpi',{}).get('value')) for t in data['tiles']]
            errors=[t for t in tiles if t['error']]
            empty=[t for t in tiles if t['kind'] in ('chart','map') and t['rows']==0]
            row=dict(page=page['id'],status='FAIL' if errors else 'EMPTY' if empty else 'PASS',ms=ms,tiles=tiles)
        except Exception as e: row=dict(page=page['id'],status='FAIL',error=str(e))
        report['dashboards'].append(row)
        print('dashboard',row['page'],row['status'],flush=True)
    data,ms=call(['dashboard','render','world-economy','--page','country','--filters',json.dumps({'country':['India'],'deep_country':['Japan']})])
    names=sorted({s.get('name') for t in data['tiles'] for s in t.get('option',{}).get('series',[]) if s.get('name')})
    report['deep_dive_isolation']=dict(status='PASS' if names==['Japan'] and all(not t.get('error') for t in data['tiles']) else 'FAIL',series_names=names,ms=ms)
    dump(HERE/'validation.json',report)
    # A replay spec understood by the shared runner, plus data-derived snapshots.
    formulas=[dict(id=id,kind='query',expr=sql,expected={'literal':expected},tolerance={'abs':0,'rel':0}) for id,sql,expected in CHECKS]
    dump(HERE/'golden/findings.json',{f['id']:f['rows'] for f in report['findings']})
    dump(HERE/'replay.yaml',dict(version=1,imports={n:example_path(f'{n}.parquet') for n in ('wdi','dim_country','imf','fred')},prepare='build.py',formulas=formulas,chart={'sql':"SELECT year,region,round(median(growth),2) growth FROM economies WHERE year>=2000 GROUP BY year,region ORDER BY year",'mark':'line','x':'year','y':'growth','color':'region'}))
    lines=['# Validation evidence','', 'All commands used `target/debug/kalq --json --threads 4 --memory-limit 1GB --project example-projects/world-economy/kalq-project`. Timings are wall-clock milliseconds, including CLI startup, opening Parquets and registering SQL views; one run, not a warmed benchmark. Generated HTML was removed after each chart check. A CLI PASS confirms HTML generation, not browser visual QA.', '', '## Integrity checks','', '| Check | Status | Actual | Expected |','|---|---|---:|---:|']
    lines += [f"| {r['id']} | {r['status']} | {r['actual']} | {r['expected']} |" for r in report['checks']]
    lines += ['', '## Big view query timings','', '`kalq query "SELECT count(*) FROM <view>"`','', '| View | Wall ms |','|---|---:|']+[f'| {v} | {ms:.2f} |' for v,ms in report['timings_ms'].items()]
    lines += ['', '## Chart generation','', '| Chart | Status | Rows / error |','|---|---|---|']+[f"| {r['name']} | {r['status']} | {r.get('rows',r.get('error','')).__str__().replace('|','/')} |" for r in report['charts']]
    lines += ['', '## Dashboard v2 default-state rendering', '', '| Page | Status | Wall ms |', '|---|---|---:|']+[f"| {r['page']} | {r['status']} | {r.get('ms','')} |" for r in report['dashboards']]
    lines += ['', 'Deep Dive filter isolation: '+report['deep_dive_isolation']['status']+'; global country=India, Deep Dive country=Japan, every plotted series=Japan.', '']
    lines += ['', 'Exact reproduction: `example-projects/.venv/bin/python example-projects/world-economy/build.py --validate`. Empty charts are explicitly not counted as rendered data; unavailable IMF endpoints and withdrawn WDI codes are listed in data/SOURCES.md. Dashboard v2 is authored to the shared contract; the table above records actual render support in the current binary. This does not verify browser slicer interactions.','']
    (HERE/'VALIDATION.md').write_text('\n'.join(lines))
    return report

if __name__=='__main__': validate()
