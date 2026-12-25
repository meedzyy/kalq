"""Greedy mainshock selection; all catalogue scans/sequence aggregation run in kalq SQL.

Called by replay.py with its timed Runner. No golden data. A NumPy subprocess preserves reference quicksort tie ordering.
"""
import math
import json
from pathlib import Path
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'_shared'))
from example_paths import import_linked, raw_dir  # noqa: E402  (kalq-project/data/raw)


def distance(a, b):
    lat1, lon1, lat2, lon2 = map(math.radians, (a[2], a[3], b[2], b[3]))
    return 2*6371*math.asin(math.sqrt(math.sin((lat1-lat2)/2)**2 + math.cos(lat1)*math.cos(lat2)*math.sin((lon1-lon2)/2)**2))


def prepare(runner, base):
    clean = "SELECT * REPLACE(round_even(mag*10,0)/10 AS mag) FROM quakes WHERE mag IS NOT NULL AND latitude IS NOT NULL AND longitude IS NOT NULL"
    data = runner.call(['query', "WITH clean AS ("+clean+") SELECT id,epoch(time)/86400,latitude,longitude,mag FROM clean WHERE mag>=7.5 AND time<TIMESTAMPTZ '2026-11-20'-INTERVAL 90 DAY ", '--limit', '1000'], label='prepare-mainshocks')
    rows = (data.get('result') or data)['rows']
    # pandas' reference uses an unstable NumPy quicksort for tied magnitudes.
    # Preserve that exact tie order; a stable SQL ORDER BY changes declustering.
    # Only this tiny candidate ordering uses the existing research environment.
    python = base.parent/'.venv/bin/python'
    if not python.exists(): python = Path(sys.executable)
    code = "import json,sys,numpy as np; a=np.array(json.load(sys.stdin)); n=len(a); print(json.dumps((n-1-a[::-1].argsort(kind='quicksort'))[::-1].tolist()))"
    order = json.loads(subprocess.run([str(python), '-c', code], input=json.dumps([row[4] for row in rows]), text=True, capture_output=True, check=True).stdout)
    rows = [rows[i] for i in order]
    chosen = []
    for row in rows:
        if not any(-30 <= row[1]-c[1] <= 365 and distance(row,c) < 10**(-2.44+.59*c[4])*1.5 for c in chosen):
            chosen.append(row)
    ids = ','.join("'"+r[0].replace("'","''")+"'" for r in chosen)
    query = """WITH clean AS (CLEAN), main AS (SELECT * FROM clean WHERE id IN (IDS)),
seq AS (SELECT m.id,m.mag,least(365,epoch(TIMESTAMPTZ '2026-11-20'-m.time)/86400) window_days,
 count(*) n_aftershocks,count(*) FILTER(WHERE q.mag>=5) n_m50,max(q.mag) largest_aftershock
FROM main m JOIN clean q ON q.time>m.time AND q.time<=least(m.time+INTERVAL 365 DAY,TIMESTAMPTZ '2026-11-20') AND q.mag>=4.5
AND 2*6371*asin(sqrt(pow(sin(radians(q.latitude-m.latitude)/2),2)+cos(radians(m.latitude))*cos(radians(q.latitude))*pow(sin(radians(q.longitude-m.longitude)/2),2)))<=greatest(pow(10,-2.44+.59*m.mag),100)
GROUP BY m.id,m.mag,m.time HAVING count(*)>=20) SELECT * FROM seq""".replace('CLEAN',clean).replace('IDS',ids)
    path=raw_dir(base)/'replay-sequences.parquet'
    runner.call(['query',query,'--out',path],label='prepare-sequences',bounded=True)
    import_linked(runner,path,'seq')
    # Reconstruct every sequence's event times and completeness from raw observations.
    events = """WITH clean AS (CLEAN), main AS (SELECT * FROM clean WHERE id IN (IDS))
SELECT m.id,epoch(q.time-m.time)/86400 t,q.mag,
least(365,epoch(TIMESTAMPTZ '2026-11-20'-m.time)/86400) window_days
FROM main m JOIN clean q
ON q.time>m.time AND q.time<=least(m.time+INTERVAL 365 DAY,TIMESTAMPTZ '2026-11-20') AND q.mag>=4.5
AND 2*6371*asin(sqrt(pow(sin(radians(q.latitude-m.latitude)/2),2)+cos(radians(m.latitude))*cos(radians(q.latitude))*pow(sin(radians(q.longitude-m.longitude)/2),2)))<=greatest(pow(10,-2.44+.59*m.mag),100)""".replace('CLEAN',clean).replace('IDS',ids)
    path=raw_dir(base)/'replay-events.parquet'
    runner.call(['query',events,'--out',path],label='prepare-sequence-events',bounded=True)
    import_linked(runner,path,'sequence_events')
    mc_sql="""WITH counts AS (SELECT id,mag,count(*) n FROM sequence_events WHERE t>1 GROUP BY id,mag),
mc AS (SELECT id,CASE WHEN sum(n)>20 THEN greatest(4.5,round(arg_max(mag,n ORDER BY mag)+0.2,1)) ELSE 4.5 END mc FROM counts GROUP BY id)
SELECT e.id,e.t,e.mag,e.window_days,mc.mc FROM sequence_events e JOIN mc USING(id)"""
    path=raw_dir(base)/'replay-complete-events.parquet'
    runner.call(['query',mc_sql,'--out',path],label='prepare-complete-events',bounded=True)
    import_linked(runner,path,'complete_events')
    path=raw_dir(base)/'replay-kamchatka.parquet'
    runner.call(['query',"SELECT t,mag FROM complete_events WHERE id='us6000qw60'",'--out',path],label='prepare-kamchatka',bounded=True)
    import_linked(runner,path,'kamchatka')
    groups=runner.call(['query',"SELECT id,max(window_days),count(*) FROM complete_events WHERE t>=1 AND mag>=mc GROUP BY id HAVING count(*)>=30 ORDER BY id",'--limit','1000'],label='prepare-fit-groups')
    groups=(groups.get('result') or groups)['rows']
    fits=[]
    for i,(identifier,window,n_fit) in enumerate(groups):
        path=raw_dir(base)/'replay-fit-times.parquet'
        runner.call(['query',"SELECT t FROM complete_events WHERE id='"+identifier.replace("'","''")+"' AND t>=1 AND mag>=mc ORDER BY t",'--out',path],label='times:'+identifier,bounded=True)
        if i==0: import_linked(runner,path,'fit_times')
        fit=runner.call(['analyze','omori','--table','fit_times','--column','t','--from','1','--to',str(window)],label='omori:'+identifier)
        _,c,p=fit['params']
        fits.append([identifier,round(p,4),n_fit,p<=0.2001 or p>=2.999 or c>=2.0])
    import csv
    path=raw_dir(base)/'replay-fits.csv'
    with path.open('w',newline='') as out:
        writer=csv.writer(out);writer.writerow(['id','omori_p','n_fit','omori_at_bound']);writer.writerows(fits)
    import_linked(runner,path,'sequence_fits')
