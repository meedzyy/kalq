#!/usr/bin/env python3
"""Build the showcase using CLI registrations and declarative SQL views/specs.
No analysis is computed in Python: findings and validations execute kalq SQL.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE=Path(__file__).resolve().parent
ROOT=HERE.parents[1]
sys.path.insert(0,str(HERE.parent/'_shared'))
from example_paths import manifest_path, raw_dir  # noqa: E402
PROJECT=HERE/'kalq-project'
BINARY=ROOT/'target/debug/kalq'

def dump(path, obj):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text(json.dumps(obj,indent=2)+'\n')

def call(args, project=PROJECT):
    cmd=[str(BINARY),'--json','--threads','4','--memory-limit','1GB','--project',str(project)]+[str(x) for x in args]
    start=time.perf_counter()
    p=subprocess.run(cmd,cwd=ROOT,text=True,capture_output=True,timeout=180)
    elapsed=round((time.perf_counter()-start)*1000,2)
    try: payload=json.loads(p.stdout)
    except ValueError: raise RuntimeError(p.stderr or p.stdout)
    if p.returncode or not payload.get('ok'): raise RuntimeError(str(payload.get('error',payload)))
    return payload['data'],elapsed

def views():
    codes=json.loads((HERE/'indicators.json').read_text())
    pivot=',\n'.join(f"max(value) FILTER (WHERE indicator_code='{code}') AS {name}" for name,code in codes.items())
    return [
    dict(name='panel',sql=f"WITH wide AS (SELECT iso3,year,{pivot} FROM wdi GROUP BY iso3,year) SELECT w.*,c.country,c.iso2,c.region,c.income_group,c.top20,c.gdp_rank,c.is_aggregate FROM wide w JOIN dim_country c USING(iso3)"),
    dict(name='economies',sql='SELECT * FROM panel WHERE NOT is_aggregate'),
    dict(name='gdp_shares',sql="SELECT e.*,100*e.gdp_usd/nullif(w.gdp_usd,0) world_share FROM economies e LEFT JOIN panel w ON w.iso3='WLD' AND w.year=e.year"),
    dict(name='growth_indices',sql='SELECT *,100*gdp_real/nullif(max(gdp_real) FILTER(WHERE year=2015) OVER(PARTITION BY iso3),0) real_index_2015 FROM economies'),
    dict(name='fred_annual',sql="SELECT iso3,year,kind,avg(value) value FROM fred WHERE series<>'DFF' GROUP BY iso3,year,kind"),
    dict(name='inflation_rates',sql="WITH f AS (SELECT * FROM fred_annual WHERE kind IN ('policy','short_rate') QUALIFY row_number() OVER(PARTITION BY iso3,year ORDER BY CASE WHEN kind='policy' THEN 0 ELSE 1 END)=1) SELECT e.*,f.value rate,CASE WHEN f.kind='policy' THEN 'Central bank / policy rate' ELSE '3-month interbank proxy' END rate_definition,e.inflation-f.value inflation_minus_rate FROM economies e LEFT JOIN f ON e.iso3=f.iso3 AND e.year=f.year"),
    dict(name='debt_dynamics',sql='SELECT *,debt-lag(debt) OVER(PARTITION BY iso3 ORDER BY year) debt_change,interest_revenue*revenue/100 interest_gdp,revenue-expense operating_balance FROM economies'),
    dict(name='trade_openness',sql='SELECT *,exports+imports trade_open,exports-imports net_exports_share FROM economies'),
    dict(name='convergence',sql="SELECT e.*,100*e.gdp_pc_ppp_real/nullif(u.gdp_pc_ppp_real,0) us_income_pct FROM economies e LEFT JOIN panel u ON u.iso3='USA' AND e.year=u.year"),
    dict(name='demographics',sql='SELECT *,participation-female_participation participation_gap FROM economies'),
    dict(name='energy_climate',sql='SELECT *,co2_mt*1e9/nullif(gdp_real,0) co2_kg_per_real_usd,energy_use*population/nullif(gdp_real,0) energy_kg_per_real_usd FROM economies'),
    dict(name='rankings',sql='SELECT *,rank() OVER(PARTITION BY year ORDER BY gdp_usd DESC NULLS LAST) annual_rank FROM economies WHERE gdp_usd IS NOT NULL'),
    dict(name='imf_forecasts',sql="SELECT i.*,c.country,c.region,c.top20,c.is_aggregate,CASE WHEN is_forecast THEN 'Forecast' ELSE 'History / estimates' END status FROM imf i LEFT JOIN dim_country c USING(iso3)"),
    dict(name='gdp_race',sql="SELECT iso3,country,region,year,gdp_usd/1e12 gdp_tn,'WDI history' status FROM economies WHERE year>=1980 AND gdp_usd IS NOT NULL UNION ALL SELECT i.iso3,c.country,c.region,i.year,i.value/1000 gdp_tn,'IMF projection' status FROM imf i JOIN dim_country c USING(iso3) WHERE i.indicator_code='NGDPD' AND NOT c.is_aggregate AND i.year>(SELECT max(year) FROM economies WHERE gdp_usd IS NOT NULL) AND i.year<=2030"),
    dict(name='regional_contributions',sql="SELECT e.*,100*(e.gdp_real-lag(e.gdp_real) OVER(PARTITION BY e.iso3 ORDER BY e.year))/nullif(w.gdp_real,0) contribution FROM economies e LEFT JOIN panel w ON w.iso3='WLD' AND w.year=e.year-1"),
    ]

CHARTS={}
SOURCE='World Bank WDI (CC BY 4.0); vintage and endpoint coverage: data/SOURCES.md.'

def chart(name,title,mark,sql,x=None,y=None,color=None,subtitle=None,**extra):
    enc={k:{'field':v} for k,v in [('x',x),('y',y),('color',color)] if v}
    for k in ('size','time','z','facet_col','geo'):
        if k in extra: enc[k]={'field':extra.pop(k)}
    if 'tooltip' in extra: enc['tooltip']=[{'field':f} for f in extra.pop('tooltip')]
    if 'agg' in extra: enc['y']['aggregate']=extra.pop('agg')
    if 'logx' in extra: enc['x']['scale']={'type':'log','zero':False}; extra.pop('logx')
    spec=dict(mark=mark,title=title,subtitle=subtitle or 'Observed values; gaps indicate missing observations. Country comparisons exclude aggregates.',source_note=SOURCE,theme='light',palette='colorblind',source={'sql':sql},encodings=enc,max_marks=20000)
    # Numeric rounding in SQL + ECharts native precision avoid float noise.
    spec['raw_option']={'xAxis':{'axisLabel':{'formatter':'{value}'}},'yAxis':{'axisLabel':{'formatter':'{value}'}}} if mark in ('line','bar','area','scatter','bubble','bar_race','heatmap') else {}
    spec.update(extra)
    CHARTS[name]=spec


def charts():
    latest='(SELECT max(rank_year) FROM dim_country)'
    top='top20 AND year>=1980'
    recent=f'top20 AND year={latest}'
    def lines(name,title,field,view='economies',where=top,**kw):
        chart(name,title,'line',f'SELECT country,iso3,region,year,round({field},2) {field} FROM {view} WHERE {where} AND {field} IS NOT NULL ORDER BY year', 'year',field,'country',**kw)
    chart('gdp_rank_race','The changing weight of economies','bar_race','SELECT iso3,country,region,year,round(gdp_tn,3) gdp_tn,status FROM gdp_race QUALIFY rank() OVER(PARTITION BY year ORDER BY gdp_tn DESC)<=20','country','gdp_tn','region',time='year',subtitle='1980–2030 where supplied: WDI history, IMF future nominal GDP; USD trillion. No synthetic forecasts.')
    chart('development_bubble','Income, longevity and population','bubble','SELECT iso3,country,region,year,round(gdp_pc_ppp,0) gdp_pc_ppp,round(life_expectancy,1) life_expectancy,population FROM economies WHERE year>=1990 AND gdp_pc_ppp>0 AND life_expectancy IS NOT NULL AND population>0','gdp_pc_ppp','life_expectancy','region',size='population',time='year',logx=True,subtitle='Current PPP dollars per person (log scale); life expectancy in years; bubble area represents population.')
    for name,field,title in [('gdp_pc_map','gdp_pc','GDP per person (current USD)'),('growth_map','growth','Real GDP growth (%)'),('inflation_map','inflation','Consumer price inflation (%)'),('debt_map','debt','Central government debt (% GDP)'),('renewables_map','renewables','Renewables (% final energy)'),('life_map','life_expectancy','Life expectancy (years)')]:
        chart(name,title,'choropleth',f'SELECT iso3,country,region,year,round({field},2) {field} FROM economies WHERE year=(SELECT max(year) FROM (SELECT year FROM economies WHERE {field} IS NOT NULL GROUP BY year HAVING count(*)>={'30' if field=='debt' else '100'})) AND {field} IS NOT NULL',color=field,geo='iso3',color_scale={'type':'diverging' if field in ('growth','inflation') else 'sequential'})
    chart('gdp_ranking','Largest economies in the ranking year','bar',f'SELECT iso3,country,region,year,round(gdp_usd/1e12,2) gdp_tn FROM economies WHERE {recent} ORDER BY gdp_tn DESC','country','gdp_tn','region')
    lines('gdp_growth','Growth across the top 20','growth')
    lines('gdp_share','Share of world nominal GDP (%)','world_share','gdp_shares')
    lines('real_index','Real output: 2015 = 100','real_index_2015','growth_indices')
    lines('investment','Fixed investment (% GDP)','investment')
    lines('productivity','Output per worker (constant PPP dollars)','productivity')
    lines('rd','Research and development (% GDP)','rd')
    chart('growth_ridges','Growth distributions through the decades','ridgeline',"SELECT iso3,country,year,CAST(floor(year/10)*10 AS INTEGER)::VARCHAR AS decade_label,round(growth,1) growth FROM economies WHERE year>=1960 AND growth BETWEEN -30 AND 30",'growth',color='decade_label',subtitle='Unweighted country-year growth distribution by decade; tails outside ±30% excluded.')
    chart('growth_facets','Growth by region','line',"SELECT region,year,round(median(growth),2) growth FROM economies WHERE year>=1980 GROUP BY region,year ORDER BY year",'year','growth',facet_col='region',facet_opts={'columns':3,'shared_y':True,'shared_x':True},subtitle='Unweighted median among reporting economies in each region.')
    lines('inflation','Inflation histories (%)','inflation')
    chart('inflation_heatmap','Inflation across countries and time','heatmap',"SELECT country,iso3,region,year,round(inflation,1) inflation FROM economies WHERE top20 AND year>=2000 AND inflation IS NOT NULL",'year','country','inflation',color_scale={'type':'diverging','mid':0})
    lines('rates','Policy rates and interbank proxies (%)','rate','inflation_rates',where='year>=1990',subtitle='Central-bank rates where available; otherwise OECD 3-month interbank proxy. Annual observation means.',source_note='FRED: Federal Reserve Board / OECD. Annual observation means; terms and vintage in data/SOURCES.md.')
    chart('policy_paths','Central bank rates across major economies','line',"SELECT f.iso3,coalesce(c.country,f.iso3) country,f.year,round(f.value,2) rate FROM fred_annual f LEFT JOIN dim_country c USING(iso3) WHERE f.kind='policy' AND f.year>=1990 ORDER BY year",'year','rate','country',subtitle='OECD central bank series, ECB deposit facility and US effective fed funds. Definitions differ; annual observation means.',source_note='FRED / OECD, ECB, Federal Reserve Board; see source-specific reuse terms in data/SOURCES.md.')
    chart('inflation_rate_scatter','Inflation versus the rate environment','scatter',f'SELECT iso3,country,region,year,round(inflation,2) inflation,round(rate,2) rate FROM inflation_rates WHERE year={latest} AND inflation IS NOT NULL AND rate IS NOT NULL','rate','inflation','region')
    for name,series,title in [('brent_calendar','DCOILBRENTEU','Brent daily price calendar (USD/barrel)'),('yield_calendar','DGS10','US 10-year Treasury yield calendar (%)')]:
        chart(name,title,'calendar',f"SELECT iso3,year,date,round(value,2) value FROM fred WHERE series='{series}' AND year=(SELECT max(year) FROM fred WHERE series='{series}' AND year<=(SELECT max(rank_year) FROM dim_country))",'date','value',subtitle='Most recent daily calendar year not after the GDP ranking year. Reported trading days only; no imputation.',source_note='FRED; US EIA / Federal Reserve Board, public domain. Only reported trading days; no imputation.')
    chart('yields','Ten-year sovereign bond yields','line',"SELECT f.iso3,c.country,f.year,round(avg(f.value),2) yield10 FROM fred f LEFT JOIN dim_country c USING(iso3) WHERE kind='yield10' AND year>=1990 GROUP BY f.iso3,c.country,f.year ORDER BY year",'year','yield10','country',source_note='FRED; Federal Reserve Board and OECD. Annual observation means; see data/SOURCES.md.')
    chart('fx','Major exchange rates, first 2000 observation = 100','line',"WITH b AS (SELECT *,first_value(value) OVER(PARTITION BY series ORDER BY date) base FROM fred WHERE kind='fx' AND year>=2000) SELECT iso3,series,year,round(avg(value/base*100),2) fx_index FROM b GROUP BY iso3,series,year ORDER BY year",'year','fx_index','series',subtitle='Original quotation direction retained: an increase has different meanings across series. Indexed annual observation means.',source_note='FRED / Federal Reserve Board. Source definitions in data/SOURCES.md.')
    chart('us_cpi','US consumer prices: 1982–84 = 100','line',"SELECT iso3,year,date,round(value,2) cpi FROM fred WHERE series='CPIAUCSL' AND year>=1980 ORDER BY date",'date','cpi',source_note='FRED / US Bureau of Labor Statistics. Seasonally adjusted monthly CPI, public domain.')
    lines('trade','Trade openness (% GDP)','trade_open','trade_openness')
    lines('current_account','Current account (% GDP)','current_account')
    lines('fdi','Net FDI inflows (% GDP)','fdi')
    lines('reserves','Reserves (months of imports)','reserves_months')
    chart('trade_balance','Exports and imports in the ranking year','bar',f"SELECT iso3,country,region,year,'Exports' flow,round(exports,1) share FROM economies WHERE {recent} UNION ALL SELECT iso3,country,region,year,'Imports' flow,round(imports,1) share FROM economies WHERE {recent}",'country','share','flow')
    lines('debt','Central government debt (% GDP)','debt','debt_dynamics')
    lines('debt_change','Annual change in debt (percentage points)','debt_change','debt_dynamics')
    lines('interest','Interest payments (% government revenue)','interest_revenue')
    lines('revenue','Government revenue excluding grants (% GDP)','revenue')
    lines('expense','Government expense (% GDP)','expense')
    chart('debt_growth','Debt and growth: association, not causation','scatter',f'SELECT iso3,country,region,year,round(debt,1) debt,round(growth,2) growth FROM economies WHERE year=(SELECT max(year) FROM economies WHERE debt IS NOT NULL AND growth IS NOT NULL) AND debt IS NOT NULL AND growth IS NOT NULL','debt','growth','region')
    lines('unemployment','Unemployment (% labour force)','unemployment')
    lines('participation','Labour force participation (%)','participation')
    lines('female_participation','Female labour force participation (%)','female_participation')
    lines('ageing','Population aged 65 and over (%)','age65')
    lines('fertility','Fertility (births per woman)','fertility')
    lines('life','Life expectancy at birth (years)','life_expectancy')
    chart('population_tree','Population of the top 20 economies','treemap',f'SELECT iso3,country,region,year,round(population/1e6,1) population_m FROM economies WHERE {recent}','country','population_m',subtitle='Area is population in millions; membership is selected by GDP, not population rank.')
    lines('renewables','Renewables (% final energy consumption)','renewables')
    lines('energy','Energy use (kg oil equivalent per person)','energy_use')
    lines('co2','CO₂ emissions (tonnes per person)','co2_pc')
    lines('carbon_intensity','CO₂ kg per constant GDP dollar','co2_kg_per_real_usd','energy_climate')
    lines('electricity','Access to electricity (% population)','electricity_access')
    chart('macro_parallel','Macroeconomic profiles','parallel',f'SELECT iso3,country,region,year,round(growth,1) growth,round(inflation,1) inflation,round(unemployment,1) unemployment,round(investment,1) investment FROM economies WHERE top20 AND year=(SELECT max(year) FROM economies WHERE top20 AND growth IS NOT NULL AND inflation IS NOT NULL AND unemployment IS NOT NULL AND investment IS NOT NULL) AND growth IS NOT NULL AND inflation IS NOT NULL AND unemployment IS NOT NULL AND investment IS NOT NULL','growth','inflation','region',tooltip=['growth','inflation','unemployment','investment'])
    chart('macro_matrix','Macroeconomic scatter matrix','scatter_matrix',f'SELECT iso3,country,region,year,round(growth,1) growth,round(inflation,1) inflation,round(investment,1) investment FROM economies WHERE top20 AND year=(SELECT max(year) FROM economies WHERE top20 AND growth IS NOT NULL AND inflation IS NOT NULL AND investment IS NOT NULL) AND growth IS NOT NULL AND inflation IS NOT NULL AND investment IS NOT NULL',color='region',tooltip=['growth','inflation','investment'])
    chart('development_3d','Income, longevity and urbanisation','scatter3d',f'SELECT iso3,country,region,year,round(gdp_pc_ppp,0) gdp_pc_ppp,round(life_expectancy,1) life_expectancy,round(urban,1) urban FROM economies WHERE year=(SELECT max(year) FROM economies WHERE gdp_pc_ppp>0 AND life_expectancy IS NOT NULL AND urban IS NOT NULL) AND gdp_pc_ppp>0 AND life_expectancy IS NOT NULL AND urban IS NOT NULL','gdp_pc_ppp','life_expectancy','region',z='urban')
    chart('renewables_polar','Renewables around the top 20','polar_bar',f'SELECT iso3,country,region,year,round(renewables,1) renewables FROM economies WHERE top20 AND year=(SELECT max(year) FROM economies WHERE top20 AND renewables IS NOT NULL) AND renewables IS NOT NULL','country','renewables')
    chart('gdp_contributions','Regional contributions to real output growth','bar',"SELECT year,region,round(sum(contribution),2) contribution FROM regional_contributions WHERE year>=2000 GROUP BY year,region ORDER BY year",'year','contribution','region',style={'stack':True},subtitle='Sum of country changes in constant USD divided by prior world GDP; non-additivity and missing reporting may leave a residual.')
    chart('gfc_covid','World output through two shocks','line',"SELECT iso3,country,year,round(growth,2) growth FROM panel WHERE iso3='WLD' AND year>=2000 ORDER BY year",'year','growth',annotations=[{'kind':'xline','x':2008,'label':'2008 GFC'},{'kind':'xline','x':2020,'label':'2020 COVID'}],subtitle='World aggregate real growth (%). Event markers describe timing, not causal estimates.')
    chart('life_slope','Longevity before and after the pandemic','line',"SELECT iso3,country,region,year,round(life_expectancy,1) life_expectancy FROM economies WHERE top20 AND year IN (2019,2023) ORDER BY year",'year','life_expectancy','country',subtitle='Slopegraph-style comparison of 2019 and 2023, years; only reported endpoints.')
    lines('convergence','Real PPP income relative to the United States (%)','us_income_pct','convergence')
    chart('imf_growth','IMF real growth: history and forecasts','line',"SELECT iso3,country,region,year,status,round(value,2) growth FROM imf_forecasts WHERE indicator_code='NGDP_RPCH' AND top20 AND year>=2010 ORDER BY year",'year','growth','country',facet_col='status',subtitle='IMF WEO SDMX 3.0. Forecasts use the documented latest-actual-year fallback; earlier estimates can be provisional.',source_note='IMF WEO SDMX 3.0; IMF reuse terms and vintage: data/SOURCES.md.')
    # Sources retain country and year so a single-country slicer drives all eight.
    for name,field,title in [('country_gdp','gdp_usd/1e9','Nominal GDP (USD billion)'),('country_growth','growth','Real GDP growth (%)'),('country_prices','inflation','Inflation (%)'),('country_trade','exports+imports','Trade openness (% GDP)'),('country_debt','debt','Central government debt (% GDP)'),('country_people','life_expectancy','Life expectancy (years)'),('country_energy','renewables','Renewables (% final energy)'),('country_income','gdp_pc_ppp_real','Real PPP GDP per person')]:
        chart(name,title,'line',f'SELECT iso3,country,region,year,round({field},2) value FROM economies WHERE year>=1960 ORDER BY year','year','value','country',subtitle='Country Deep Dive: choose one country using the page slicer. Missing years are not interpolated.')
    return CHARTS


def dashboards(summary):
    page_defs=[('overview','Overview',['gdp_pc_map','gdp_ranking','gdp_share','gfc_covid']),('growth','Growth & Productivity',['gdp_growth','real_index','investment','productivity','rd','growth_ridges','convergence','growth_facets']),('prices','Prices & Rates',['inflation','inflation_heatmap','rates','inflation_rate_scatter','brent_calendar','yield_calendar','yields','us_cpi','policy_paths']),('trade','Trade & External',['trade','current_account','fdi','reserves','trade_balance','fx']),('fiscal','Fiscal & Debt',['debt','debt_change','interest','revenue','expense','debt_growth']),('people','Labour & People',['unemployment','participation','female_participation','ageing','fertility','life','population_tree','life_slope']),('climate','Energy & Climate',['renewables','energy','co2','carbon_intensity','electricity','renewables_polar']),('country','Country Deep Dive',[n for n in CHARTS if n.startswith('country_')])]
    pages=[]
    for id,title,names in page_defs:
        tiles=[]
        offset=0
        if id=='overview':
            for i,(key,label,sql,suffix) in enumerate([
             ('world_gdp','World GDP','SELECT year,round(gdp_usd/1e12,2) v FROM panel WHERE iso3=\'WLD\' AND gdp_usd IS NOT NULL ORDER BY year',' tn USD'),
             ('top20_share','Top 20 share of world GDP','SELECT year,round(sum(world_share),2) v FROM gdp_shares WHERE top20 GROUP BY year ORDER BY year','%'),
             ('median_growth','Median country growth','SELECT year,round(median(growth),2) v FROM economies GROUP BY year HAVING count(growth)>=100 ORDER BY year','%'),
             ('median_inflation','Median country inflation','SELECT year,round(median(inflation),2) v FROM economies GROUP BY year HAVING count(inflation)>=100 ORDER BY year','%')]):
                tiles.append(dict(id=key,kind='kpi',x=i*3,y=0,w=3,h=2,title=label,sql=sql,format={'kind':'number','decimals':2,'suffix':suffix}))
            offset=2
        for i,name in enumerate(names):
            tiles.append(dict(id=id+'_'+name,kind='map' if CHARTS[name]['mark']=='choropleth' else 'chart',x=(i%2)*6,y=offset+(i//2)*5,w=6,h=5,title=CHARTS[name]['title'],chart=name))
        pages.append(dict(id=id,title=title,columns=12,tiles=tiles))
    pages[0]['tiles'].append(dict(id='source_status',kind='text',x=0,y=12,w=12,h=2,markdown='**Coverage:** World KPIs use WLD or all reporting economies; regional aggregates are not summed with countries. Median KPIs are unweighted. '+('IMF DataMapper is unavailable in this fetch: forecasts through 2030 are pending; no extrapolated values are substituted.' if not summary.get('imf_rows') else 'IMF forecasts through 2030 use the latest-actual-year fallback documented in data/SOURCES.md.')))
    ordinary=[t['id'] for p in pages if p['id']!='country' for t in p['tiles'] if t['kind'] not in ('kpi','text') and t['id']!='overview_gfc_covid']
    deep=[t['id'] for p in pages if p['id']=='country' for t in p['tiles']]
    filters=[dict(id='country',field='country',label='Country',kind='list',source='SELECT country FROM dim_country WHERE NOT is_aggregate ORDER BY country',default=summary['top20'],scope=ordinary),
             dict(id='region',field='region',label='Region',kind='list',source='SELECT DISTINCT region FROM dim_country WHERE NOT is_aggregate ORDER BY 1',default=[],scope=ordinary),
             dict(id='year',field='year',label='Year',kind='range',default=[2000,summary['rank_year']],scope='all'),
             dict(id='deep_country',field='country',label='Deep Dive country',kind='single',source='SELECT country FROM dim_country WHERE NOT is_aggregate ORDER BY country',default=[summary['top20'][0]],scope=deep)]
    # Include raw-series explorer on Prices page, driven by an indicator slicer.
    pages[2]['tiles'].append(dict(id='indicator_table',kind='table',x=0,y=25,w=12,h=4,title='WDI indicator explorer',sql='SELECT iso3,country,indicator,year,round(value,2) value FROM wdi'))
    filters[0]['scope'].append('indicator_table')
    filters.append(dict(id='indicator',field='indicator',label='WDI indicator',kind='single',source='SELECT DISTINCT indicator FROM wdi ORDER BY 1',default=['GDP (current US$)'],scope=['indicator_table']))
    pages[-1]['tiles'].append(dict(id='country_slicer',kind='slicer',filter='deep_country',x=0,y=20,w=12,h=1))
    return dict(name='world-economy',title='Economic analysis of the world',version=2,theme='auto',cross_filter=True,filters=filters,pages=pages)


def base_manifest():
    return dict(name='world-economy',version=1,tables=[dict(name=n,source={'path':manifest_path(f'{n}.parquet')},format='parquet') for n in ('wdi','dim_country','imf','fred')],formulas=[])


def prepare(runner,base):
    """Shared replay.py hook: restore authored views/charts after runner init."""
    manifest=base/'kalq-project/project.yaml'
    project=base_manifest()
    project['views']=views()
    project['timezone']='UTC'
    project['formats']={v['name']:{'year':dict(kind='number',decimals=0,thousands=False)} for v in views()}
    specs=charts()
    project['charts']=[dict(name=n,spec_path='charts/'+n+'.yaml') for n in specs]
    manifest.write_text(json.dumps(project,indent=2)+'\n')


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--validate',action='store_true')
    args=parser.parse_args()
    summary=json.loads((raw_dir(HERE)/'summary.json').read_text())
    # This example owns its generated manifest; recreate registrations on rerun.
    (PROJECT/'project.yaml').unlink(missing_ok=True)
    call(['init',PROJECT,'--name','world-economy'])
    for name in ('wdi','dim_country','imf','fred'):
        call(['import',raw_dir(HERE)/f'{name}.parquet','--name',name,'--link'])
    project=base_manifest()
    project.update(views=views(),timezone='UTC')
    specs=charts()
    project['charts']=[dict(name=n,spec_path='charts/'+n+'.yaml') for n in specs]
    project['formats']={view['name']:{'year':dict(kind='number',decimals=0,thousands=False)} for view in views()}
    dump(PROJECT/'project.yaml',project)
    if not summary['imf_rows']:
        specs['gdp_rank_race']['subtitle']+=' IMF unavailable in this fetch; timeline ends at WDI history.'
        specs['imf_growth']['subtitle']='IMF endpoint unavailable in this fetch: no forecast observations. Retry fetch.py --retry-unavailable.'
    specs['gdp_rank_race']['source_note']='World Bank WDI + IMF WEO (only where available); no extrapolation. Vintage and terms: data/SOURCES.md.'
    for name,spec in specs.items(): dump(PROJECT/f'charts/{name}.yaml',spec)
    dump(PROJECT/'dashboards/world-economy.yaml',dashboards(summary))
    if args.validate:
        from validate import validate
        report=validate()
        if any(r['status']=='FAIL' for key in ('checks','charts','dashboards') for r in report[key]):
            raise SystemExit(1)
    print(f'Built {len(specs)} chart specs, 8 pages, {len(views())} views.')

if __name__=='__main__': main()
