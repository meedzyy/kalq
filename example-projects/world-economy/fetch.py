#!/usr/bin/env python3
"""Keyless, resumable source downloads. Only pyarrow is required beyond stdlib.
Run with example-projects/.venv/bin/python example-projects/world-economy/fetch.py.
Raw responses, provenance, and typed Parquets live in ignored kalq-project/data/raw/
(inside the Kalq project, so project SQL may read them).
"""
import argparse
import csv
import gzip
import io
import json
import time
import subprocess
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / '_shared'))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)
INDICATORS = json.loads((HERE / 'indicators.json').read_text())
WEO = ['NGDPD','NGDP_RPCH','PCPIPCH','LUR','GGXWDG_NGDP','BCA_NGDPD','GGXCNL_NGDP','PPPGDP','NGDPDPC','PPPPC']
FRED = {
 'IRSTCB01JPM156N':('JPN','policy','OECD'), 'IRSTCB01GBM156N':('GBR','policy','OECD'),
 'IRSTCB01AUM156N':('AUS','policy','OECD'), 'IRSTCB01CAM156N':('CAN','policy','OECD'),
 'ECBDFR':('EMU','policy','European Central Bank'),
 'FEDFUNDS':('USA','policy','Federal Reserve Board'), 'DFF':('USA','policy','Federal Reserve Board'),
 'IR3TIB01JPM156N':('JPN','short_rate','OECD'), 'IR3TIB01GBM156N':('GBR','short_rate','OECD'),
 'IR3TIB01EZM156N':('EMU','short_rate','OECD'), 'IR3TIB01CAM156N':('CAN','short_rate','OECD'),
 'IR3TIB01AUM156N':('AUS','short_rate','OECD'),
 'DGS10':('USA','yield10','Federal Reserve Board'), 'IRLTLT01JPM156N':('JPN','yield10','OECD'),
 'IRLTLT01GBM156N':('GBR','yield10','OECD'), 'IRLTLT01DEM156N':('DEU','yield10','OECD'),
 'IRLTLT01CAM156N':('CAN','yield10','OECD'), 'IRLTLT01AUM156N':('AUS','yield10','OECD'),
 'DEXJPUS':('JPN','fx','Federal Reserve Board'), 'DEXUSEU':('EMU','fx','Federal Reserve Board'),
 'DEXUSUK':('GBR','fx','Federal Reserve Board'), 'DEXCHUS':('CHN','fx','Federal Reserve Board'),
 'DEXCAUS':('CAN','fx','Federal Reserve Board'), 'DEXUSAL':('AUS','fx','Federal Reserve Board'),
 'DCOILBRENTEU':('WLD','brent','US EIA'), 'CPIAUCSL':('USA','cpi','US BLS')}


def get(url, name, tries=3):
    path = RAW / (name + '.gz')
    meta = RAW / (name + '.meta.json')
    if path.exists() and meta.exists():
        return gzip.decompress(path.read_bytes())
    error_path=RAW/(name+'.error.json')
    if error_path.exists() and not RETRY_UNAVAILABLE:
        raise RuntimeError(json.loads(error_path.read_text())['error'])
    for attempt in range(tries):
        time.sleep(0.4 + attempt)
        try:
            # FRED's CDN stalls for a custom user-agent; use urllib's default.
            req = urllib.request.Request(url)
            if url.startswith('https://api.imf.org/'):
                # System curl uses the macOS trust store (the Python CA bundle may be stale).
                body = subprocess.check_output(['curl','--fail','--silent','--show-error','--max-time','90',url])
            else:
                with urllib.request.urlopen(req, timeout=25) as response:
                    body = response.read()
            # Never cache an HTML denial as source data.
            if body.lstrip().startswith(b'<'):
                raise ValueError('HTML response instead of source data')
            path.write_bytes(gzip.compress(body))
            meta.write_text(json.dumps({'url':url,'fetched_utc':datetime.now(timezone.utc).isoformat()}, indent=2))
            return body
        except Exception as error:
            if attempt == tries-1:
                detail={'url':url,'attempted_utc':datetime.now(timezone.utc).isoformat(),'error':f'{url}: {error}'}
                error_path.write_text(json.dumps(detail,indent=2))
                raise RuntimeError(detail['error']) from error


def wb(code):
    rows = []
    page = 1
    while True:
        url = f'https://api.worldbank.org/v2/country/all/indicator/{code}?format=json&per_page=20000&date=1960:2100&page={page}&source=2'
        response = json.loads(get(url, f'wb-{code}-{page}'))
        if not isinstance(response, list):
            raise ValueError(str(response))
        for r in response[1] or []:
            if r['value'] is not None and r['countryiso3code']:
                rows.append(dict(iso3=r['countryiso3code'],country=r['country']['value'],indicator_code=code,
                                 indicator=r['indicator']['value'],year=int(r['date']),value=float(r['value'])))
        if page >= int(response[0]['pages']):
            break
        page += 1
    print(f'WDI {code}: {len(rows)}', flush=True)
    return rows


def write(name, rows, schema):
    import pyarrow as pa
    import pyarrow.parquet as pq

    table = pa.Table.from_pylist(rows, schema=schema)
    pq.write_table(table, RAW / (name+'.parquet'), compression='zstd')
    return table.num_rows


SDMX='https://api.imf.org/external/sdmx/3.0/data/dataflow/IMF.RES/WEO/+/'


def decode_weo(payload, latest_actual_year):
    """Decode observation positions using this response's dimension dictionaries."""
    rows=[]
    for dataset in payload['data']['dataSets']:
        structure=payload['data']['structures'][dataset.get('structure',0)]
        dims=structure['dimensions']['observation']
        for key,observation in dataset.get('observations',{}).items():
            codes={d['id']:d['values'][int(i)] for d,i in zip(dims,key.split(':'))}
            year=int(codes['TIME_PERIOD'].get('id',codes['TIME_PERIOD'].get('value')))
            if observation[0] is None or not 1960<=year<=2030:
                continue
            rows.append(dict(iso3=codes['COUNTRY']['id'],indicator_code=codes['INDICATOR']['id'],
                             year=year,value=float(observation[0]),is_forecast=year>latest_actual_year))
    return rows


def fetch_weo(cutoff):
    probe=json.loads(get(SDMX+'USA.NGDP_RPCH.A?dimensionAtObservation=AllDimensions','weo-structure'))
    # Keep the fallback boundary stable when replaying cached source vintages.
    cutoff=int(json.loads((RAW/'weo-structure.meta.json').read_text())['fetched_utc'][:4])-1
    structure=probe['data']['structures'][0]
    dims={d['id']:d['values'] for d in structure['dimensions']['observation']}
    available={v['id'] for v in dims['INDICATOR']}
    codes=[c for c in WEO if c in available]
    countries=[v['id'] for v in dims['COUNTRY']]
    metadata=dict(dataflow=structure['links'],requested_indicators=WEO,
                  skipped_indicators=[c for c in WEO if c not in available],
                  available_countries=len(countries),latest_actual_year=cutoff,
                  forecast_rule='No estimates-start attribute in response; year > latest completed actual year',
                  selection_note='Comma country selections work; plus selections returned empty. Server returned extra indicators, filtered to requested codes.',
                  attributes=structure.get('attributes',{}))
    rows=[]
    # Twenty countries x at most ten indicators: bounded response and URL sizes.
    # This server accepts comma selections; plus selections returned empty datasets.
    for offset in range(0,len(countries),20):
        key=','.join(countries[offset:offset+20])+'.'+','.join(codes)+'.A'
        payload=json.loads(get(SDMX+key+'?dimensionAtObservation=AllDimensions',f'weo-comma-batch-{offset//20:02d}'))
        if payload['data']['structures'][0]['links']!=structure['links']:
            raise ValueError('WEO vintage changed during download; clear weo caches and retry')
        rows.extend(r for r in decode_weo(payload,cutoff) if r['indicator_code'] in codes and r['iso3'] in countries[offset:offset+20])
        print('WEO batch',offset//20,len(rows),flush=True)
    if len({(r['iso3'],r['indicator_code'],r['year']) for r in rows}) != len(rows):
        raise ValueError('Duplicate WEO observations across batches')
    if not rows:
        raise ValueError('WEO returned no observations')
    return rows,metadata


def main():
    import pyarrow as pa

    RAW.mkdir(parents=True, exist_ok=True)
    country_response=json.loads(get('https://api.worldbank.org/v2/country?format=json&per_page=400','countries'))
    countries=[dict(iso3=r['id'],iso2=r['iso2Code'],country=r['name'],region=r['region']['value'],income_group=r['incomeLevel']['value'],is_aggregate=r['region']['id']=='NA') for r in country_response[1]]
    failures=[]
    rows=[]
    # Three bounded workers, each delayed and retrying; no bursty pagination.
    def safe(code):
        try: return wb(code)
        except Exception as error:
            failures.append({'source':'WDI','indicator':code,'error':str(error)})
            print('UNAVAILABLE',code,str(error),flush=True)
            return []
    with ThreadPoolExecutor(max_workers=3) as pool:
        for result in pool.map(safe,INDICATORS.values()): rows.extend(result)
    wdi_schema = pa.schema([('iso3',pa.string()),('country',pa.string()),('indicator_code',pa.string()),('indicator',pa.string()),('year',pa.int32()),('value',pa.float64())])
    wdi_n=write('wdi',rows,wdi_schema)
    actual={c['iso3'] for c in countries if not c['is_aggregate']}
    gdp=[r for r in rows if r['indicator_code']=='NY.GDP.MKTP.CD' and r['iso3'] in actual]
    # A common latest year with >= 180 economies avoids ranking early reporters only.
    counts={year:sum(r['year']==year for r in gdp) for year in {r['year'] for r in gdp}}
    rank_year=max(y for y,n in counts.items() if n>=180)
    ranking=sorted([r for r in gdp if r['year']==rank_year],key=lambda r:(-r['value'],r['iso3']))
    ranks={r['iso3']:i+1 for i,r in enumerate(ranking)}
    for c in countries:
        c.update(gdp_rank=ranks.get(c['iso3']),top20=ranks.get(c['iso3'],999)<=20,rank_year=rank_year)
    country_schema=pa.schema([('iso3',pa.string()),('iso2',pa.string()),('country',pa.string()),('region',pa.string()),('income_group',pa.string()),('is_aggregate',pa.bool_()),('gdp_rank',pa.int32()),('top20',pa.bool_()),('rank_year',pa.int32())])
    write('dim_country',countries,country_schema)
    cutoff=datetime.now(timezone.utc).year-1
    imf,imf_metadata=fetch_weo(cutoff)
    cutoff=imf_metadata['latest_actual_year']
    imf_schema=pa.schema([('iso3',pa.string()),('indicator_code',pa.string()),('year',pa.int32()),('value',pa.float64()),('is_forecast',pa.bool_())])
    write('imf',imf,imf_schema)
    fred=[]
    for series,(iso3,kind,provider) in FRED.items():
        try:
            data=get('https://fred.stlouisfed.org/graph/fredgraph.csv?id='+series,'fred-'+series).decode('utf-8-sig')
            for r in csv.DictReader(io.StringIO(data)):
                v=r[series]
                if v not in ('','.','NA'):
                    day=r.get('DATE',r.get('observation_date'))
                    fred.append(dict(iso3=iso3,series=series,kind=kind,date=day,year=int(day[:4]),value=float(v)))
            print('FRED',series,flush=True)
        except Exception as e:
            failures.append({'source':'FRED','indicator':series,'error':str(e)})
            print('UNAVAILABLE FRED',series,str(e),flush=True)
    fred_schema=pa.schema([('iso3',pa.string()),('series',pa.string()),('kind',pa.string()),('date',pa.string()),('year',pa.int32()),('value',pa.float64())])
    write('fred',fred,fred_schema)
    summary=dict(wdi_rows=wdi_n,wdi_indicators=len({r['indicator_code'] for r in rows}),wdi_entities=len({r['iso3'] for r in rows}),countries=len(actual),imf_rows=len(imf),fred_rows=len(fred),rank_year=rank_year,top20=[r['country'] for r in ranking[:20]],forecast_cutoff=cutoff,imf_metadata=imf_metadata,failures=failures)
    (RAW/'summary.json').write_text(json.dumps(summary,indent=2))
    sources=['# Sources and download provenance','', 'Raw responses and Parquets are ignored by git. Each cached response has a UTC fetch timestamp in its adjacent `.meta.json`. A rerun reuses the original vintage; delete individual caches to refresh. Null observations are omitted, never replaced by zero. WDI includes all API economies and aggregates from 1960 through the latest available observation.', '',
    '## Licences and definitions','',
    '- World Bank WDI: [CC BY 4.0](https://datacatalog.worldbank.org/public-licenses), attribution World Bank, World Development Indicators. Source 2 is pinned. Indicator codes and friendly names: `../indicators.json`. CO2 uses the current EN.GHG.CO2.*.CE.AR5 series (excluding land use); total emissions are Mt CO2e, converted to kg using 1e9 for intensity. Legacy EN.ATM.CO2E codes were unavailable.',
    '- IMF SDMX 3.0 / WEO: [IMF copyright and usage](https://www.imf.org/external/terms.htm). IMF data may be reused with attribution under its terms; this is not a blanket CC licence. Forecasts are IMF projections, not outcomes. The response exposes no estimates-start metadata in this vintage. `is_forecast` uses year > latest completed actual year (2025 for this fetch); earlier cells can be provisional. Version, skipped codes and forecast rule are recorded below. NGDPD/PPPGDP are billions of dollars; per-capita series are dollars. DataMapper was replaced after automated requests were denied (403).',
    '- FRED is a distributor, not a blanket licence. Federal Reserve Board, US BLS and US EIA series are US government data (public domain); OECD short/long rate series follow [OECD terms](https://www.oecd.org/en/about/terms-conditions.html) (attribution, third-party exceptions). OECD central bank rates and ECB deposit facility are recorded separately from 3-month interbank proxies. The latter are explicitly not central-bank policy targets. ECBDFR is ECB copyrighted data redistributed by FRED with permission, subject to [ECB reuse terms](https://www.ecb.europa.eu/services/disclaimer/html/index.en.html). FX units vary: DEXUSEU/DEXUSUK/DEXUSAL are USD per foreign unit, the others foreign units per USD; do not sum them.',
    '- GDP ranking uses the latest common year with at least 180 nonaggregate reporting economies. Aggregates are excluded from ranks and country sums to prevent double counting. WLD is used for world totals. Current PPP dollars are not an intertemporal real-income measure; convergence uses constant PPP.', '',
    '## Fetch inventory','', '| Cache | Fetched UTC | URL |','|---|---|---|']
    for p in sorted(RAW.glob('*.meta.json')):
        m=json.loads(p.read_text()); sources.append(f"| {p.name} | {m['fetched_utc']} | {m['url']} |")
    sources+=['','## Failed fetch attempts','', '| Cache | Attempted UTC | URL / error |','|---|---|---|']
    for p in sorted(RAW.glob('*.error.json')):
        m=json.loads(p.read_text()); sources.append(f"| {p.name} | {m['attempted_utc']} | {m['error']} |")
    sources+=['','## Coverage / unavailable endpoints','', '```json',json.dumps(summary,indent=2),'```','', 'FRED series providers:','']+[f'- `{s}`: {provider}; {kind}, {iso3}.' for s,(iso3,kind,provider) in FRED.items()]
    (RAW/'SOURCES.md').write_text('\n'.join(sources)+'\n')
    print(json.dumps(summary,indent=2))

RETRY_UNAVAILABLE=False
if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--retry-unavailable',action='store_true',help='Retry endpoints cached as failed on an earlier run')
    RETRY_UNAVAILABLE=parser.parse_args().retry_unavailable
    main()
