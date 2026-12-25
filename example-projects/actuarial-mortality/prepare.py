"""Compose mortality showcase workflows from Rust Lee–Carter fits and DuckDB SQL.

No golden inputs. Country is the bootstrap sampling unit. Prediction endpoints
propagate the analytic normal kt quantiles, rather than NumPy Monte Carlo draws.
"""
import csv
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'_shared'))
from example_paths import import_linked, raw_dir  # noqa: E402  (kalq-project/data/raw)


def prepare(runner, base):
    spec=json.loads((base/'replay.yaml').read_text())
    def save(query,name):
        path=raw_dir(base)/('replay-'+name+'.parquet')
        runner.call(['query',query,'--out',path],label='prepare:'+name,bounded=True)
        import_linked(runner,path,name)
    save('WITH '+spec['ctes']+" SELECT geo,sex,yr AS year,x,D,E FROM rates WHERE sex IN ('F','M')",'mortality_rates')
    groups=runner.call(['query',"SELECT geo,sex FROM mortality_rates GROUP BY geo,sex HAVING count(DISTINCT year) FILTER(WHERE year<=2019)>=12 AND count(DISTINCT year) FILTER(WHERE year IN (2022,2023,2024))=3 ORDER BY geo,sex",'--limit','1000'],label='mortality-groups')
    groups=(groups.get('result') or groups)['rows']
    # Match the reference: missing training years are compressed into observed periods.
    factors=[]
    for index,(geo,sex) in enumerate(groups):
        path=raw_dir(base)/'replay-mortality-fit.parquet'
        runner.call(['query',f"SELECT x,dense_rank() OVER(ORDER BY year) period,greatest(D,0.5) D,E FROM mortality_rates WHERE geo='{geo}' AND sex='{sex}' AND year<=2019 ORDER BY x,year",'--out',path],label='panel:'+geo+sex,bounded=True)
        if index==0:import_linked(runner,path,'mortality_fit')
        fit=runner.call(['analyze','actuarial','leecarter','--table','mortality_fit','--age','x','--year','period','--deaths','D','--exposure','E','--horizon','5'],label='leecarter:'+geo+sex)
        factors.extend([geo,sex,x,b,fit['drift'],fit['sigma'],fit['kt'][-1],len(fit['years'])] for x,b in zip(fit['ages'],fit['bx']))
    path=raw_dir(base)/'replay-mortality-factors.csv'
    with path.open('w',newline='') as out:
        writer=csv.writer(out);writer.writerow(['geo','sex','x','b','drift','sigma','klast','fit_periods']);writer.writerows(factors)
    import_linked(runner,path,'mortality_factors')
    save("""SELECT r.*,f.b,f.drift,f.sigma,f.klast,f.fit_periods,ln(greatest(j.D,0.5)/j.E) jump,
exp(ln(greatest(j.D,0.5)/j.E)+b*drift*(r.year-2019)) mhat,
exp(ln(greatest(j.D,0.5)/j.E)+b*(drift*(r.year-2019)+1.6448536269514722*sigma*sqrt((r.year-2019)+pow(r.year-2019,2)/(fit_periods-1)))) m_upper,
r.E*exp(ln(greatest(j.D,0.5)/j.E)+b*drift*(r.year-2019)) D_exp
FROM mortality_rates r JOIN mortality_factors f USING(geo,sex,x)
JOIN mortality_rates j ON r.geo=j.geo AND r.sex=j.sex AND r.x=j.x AND j.year=2019 WHERE r.year>2019""",'mortality_projection')
    # The showcase's second-stage Newton root, vectorised over all country/sex/years.
    save("""WITH RECURSIVE k AS (
SELECT geo,sex,year,0 iteration,max(klast) kt FROM mortality_projection GROUP BY geo,sex,year
UNION ALL
SELECT k.geo,k.sex,k.year,k.iteration+1,k.kt-least(5,greatest(-5,
(sum(p.E*exp(p.jump+p.b*(k.kt-p.klast)))-sum(p.D))/sum(p.b*p.E*exp(p.jump+p.b*(k.kt-p.klast)))))
FROM k JOIN mortality_projection p USING(geo,sex,year) WHERE k.iteration<50 GROUP BY k.geo,k.sex,k.year,k.iteration,k.kt)
SELECT k.geo,k.sex,k.year,k.kt k_observed,max(p.klast+p.drift*(p.year-2019)) k_forecast,
(k.kt-max(p.klast+p.drift*(p.year-2019)))/-max(p.drift) years_progress_lost
FROM k JOIN mortality_projection p USING(geo,sex,year) WHERE k.iteration=50 GROUP BY k.geo,k.sex,k.year,k.kt""",'mortality_kt')
    # Life tables use the same explicit sex-specific infant convention as the reference.
    save("""WITH rates AS (
SELECT geo,sex,year,x,unnest(['observed','forecast','lower']) variant,unnest([D/E,mhat,m_upper]) m FROM mortality_projection),
a AS (SELECT *,CASE WHEN x<>0 THEN 0.5 WHEN sex='M' THEN CASE WHEN m<0.023 THEN 0.14929-1.99545*m WHEN m<0.08307 THEN 0.02832+3.26201*m ELSE 0.29915 END ELSE CASE WHEN m<0.01724 THEN 0.14903-2.05527*m WHEN m<0.06891 THEN 0.04667+3.88089*m ELSE 0.31411 END END ax FROM rates),
q AS (SELECT *,CASE WHEN x=90 THEN 1 ELSE least(m/(1+(1-ax)*m),1) END qx FROM a),
l AS (SELECT *,coalesce(exp(sum(ln(nullif(1-qx,0))) OVER(PARTITION BY geo,sex,year,variant ORDER BY x ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING)),1) lx FROM q),
life AS (SELECT geo,sex,year,variant,sum(CASE WHEN x=90 THEN lx/m ELSE lx-(1-ax)*lx*qx END) e0 FROM l GROUP BY ALL)
SELECT geo,sex,year,max(e0) FILTER(WHERE variant='observed') e0,max(e0) FILTER(WHERE variant='forecast') e0_forecast,max(e0) FILTER(WHERE variant='lower') e0_lower FROM life GROUP BY geo,sex,year""",'mortality_life')
    save("""WITH RECURSIVE counts AS (SELECT count(*) n,count(*) FILTER(WHERE e0<e0_forecast) negative FROM mortality_life WHERE year=2024),
prob AS (SELECT n,least(negative,n-negative) cutoff,0 j,pow(0.5,n) mass FROM counts
UNION ALL SELECT n,cutoff,j+1,mass*(n-j)/(j+1) FROM prob WHERE j<cutoff)
SELECT least(1,2*sum(mass)) p FROM prob""",'mortality_sign_test')
