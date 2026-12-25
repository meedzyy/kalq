#!/usr/bin/env python3
"""Replay showcase computations with kalq. Specs are JSON-compatible YAML (stdlib only).

Run: python3 example-projects/replay.py [project ...] [--kalq /path/to/kalq]
Every run rebuilds registrations, records timings and writes REPLAY.md. Missing
raw inputs skip a project. Unsupported entries never count as passes.
"""
import argparse
from collections import Counter
from datetime import datetime, timezone
import json
import math
import os
from pathlib import Path
import shlex
import subprocess
import sys
import time

sys.dont_write_bytecode = True

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(HERE / '_shared'))
from example_paths import manifest_path, raw_dir  # noqa: E402
PROJECTS = ('global-economics', 'actuarial-mortality', 'scientific-research', 'mathematical-research')
MAX_FILE = 5 * 1024 * 1024


def load_golden(base, spec):
    if any('golden_key' in f.get('expected', {}) for f in spec['formulas']):
        return json.loads((base / 'golden/findings.json').read_text())
    return {}


def golden_value(value, key):
    for part in key.split('.'):
        value = value[int(part)] if isinstance(value, list) else value[part]
    return value


def matches(actual, expected, tolerance):
    if isinstance(actual, list) and isinstance(expected, list):
        return len(actual) == len(expected) and all(matches(a,b,tolerance) for a,b in zip(actual,expected))
    if isinstance(actual, bool) or isinstance(expected, bool):
        return type(actual) is type(expected) and actual == expected
    if isinstance(actual, (int, float)) and isinstance(expected, (int, float)):
        return math.isfinite(actual) and math.isfinite(expected) and math.isclose(
            actual, expected, abs_tol=tolerance.get('abs', 0), rel_tol=tolerance.get('rel', 0))
    return type(actual) is type(expected) and actual == expected


def scalar(data):
    rows = (data.get('result') or data)['rows']
    if len(rows) != 1 or len(rows[0]) != 1:
        raise ValueError('Expected exactly one row and one column; got ' + repr(rows)[:200])
    return rows[0][0]


def environment():
    # The binaries embed rpaths for libduckdb; don't paper over a broken build.
    return os.environ.copy()


class Runner:
    def __init__(self, binary):
        self.binary = str(Path(binary).resolve())
        self.calls = []
        self.project = None

    def call(self, args, project=None, label=None, bounded=False):
        project = project or self.project
        cmd = [self.binary, '--json', '--threads', '4', '--memory-limit', '1GB']
        if project:
            cmd += ['--project', str(project)]
        cmd += [str(a) for a in args]
        # Reports are public. Record commands relative to the working directory.
        display = [part.removeprefix(str(ROOT) + os.sep) for part in cmd]
        if os.path.isabs(display[0]):
            display[0] = Path(display[0]).name
        command = shlex.join(display)
        start = time.perf_counter()
        # Enforce the artifact ceiling in the child as well as checking after it.
        preexec = None
        if bounded and os.name == 'posix':
            import resource
            def cap():
                resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_FILE, MAX_FILE))
            preexec = cap
        try:
            proc = subprocess.run(cmd, cwd=ROOT, env=environment(), text=True,
                                  capture_output=True, timeout=300, preexec_fn=preexec)
            try:
                envelope = json.loads(proc.stdout)
            except json.JSONDecodeError:
                raise RuntimeError(proc.stderr.strip() or proc.stdout.strip() or f'exit {proc.returncode}')
            if proc.returncode or not envelope.get('ok'):
                raise RuntimeError(json.dumps(envelope.get('error', envelope)))
            data = envelope['data']
        except Exception as error:
            self.calls.append(dict(label=label or args[0], seconds=time.perf_counter()-start,
                                   status='FAIL', command=command, error=str(error)))
            raise
        self.calls.append(dict(label=label or args[0], seconds=time.perf_counter()-start,
                               status='PASS', command=command))
        return data

    def register(self, project, imports):
        self.call(['init', project, '--name', project.parent.name], project=project, label='init')
        for name, path in imports.items():
            self.call(['import', path, '--name', name, '--link'], project=project, label='import:'+name)
        # kalq import --link canonicalizes paths. Rewrite just generated source
        # path scalars to relative paths; keep the native kalq manifest schema.
        manifest = project / 'project.yaml'
        text = manifest.read_text()
        for path in imports.values():
            absolute = str(Path(path).resolve())
            text = text.replace(absolute, os.path.relpath(absolute, project))
        manifest.write_text(text)


def sql(spec, expr):
    return ('WITH ' + spec['ctes'] + '\n' if spec.get('ctes') else '') + expr


def execute_formula(runner, spec, formula, base):
    if formula['kind'] == 'analyze':
        args=formula['args']
        if formula.get('input_sql'):
            # Inside the project's data folder: project SQL (and bundles) may read only that.
            path = raw_dir(base)/('replay-'+formula['id']+'.parquet')
            runner.call(['query',sql(spec,formula['input_sql']),'--out',path], label='input:'+formula['id'],bounded=True)
            name='replay_'+formula['id']
            runner.call(['import',path,'--name',name,'--link'],label='input-import:'+formula['id'])
            manifest=runner.project/'project.yaml' if hasattr(runner,'project') else None
            if manifest and manifest.exists():
                manifest.write_text(manifest.read_text().replace(str(path), manifest_path(path.name)))
            args=[name if a=='replay_input' else a for a in args]
        data = runner.call(['analyze']+args,label=formula.get('id','analysis'))
        if 'value_keys' in formula:
            return [golden_value(data,key) for key in formula['value_keys']]
        return golden_value(data,formula['value_key'])
    args = [formula['kind'], sql(spec,formula['expr']) if formula['kind']=='query' else formula['expr']]
    if formula.get('table'): args += ['--table',formula['table']]
    return scalar(runner.call(args,label=formula['id']))


def run_project(runner, name):
    base = HERE / name
    spec = json.loads((base / 'replay.yaml').read_text())
    missing = [p for p in spec['imports'].values() if not (base / p).is_file()]
    result = dict(name=name, rows=[], calls=[], counts={}, skipped=missing)
    if missing:
        print(f'{name}: SKIP (missing {", ".join(missing)})')
        return result
    start = len(runner.calls)
    runner.project = base / 'kalq-project'
    out = runner.project / 'out'
    out.mkdir(parents=True, exist_ok=True)
    # Only generated manifests are replaced. Other project content is preserved.
    manifest = runner.project / 'project.yaml'
    if manifest.exists():
        manifest.unlink()
    try:
        runner.register(runner.project, {k: str(base/v) for k,v in spec['imports'].items()})
        if spec.get('prepare'):
            import importlib.util
            module_spec = importlib.util.spec_from_file_location('showcase_prepare', base/spec['prepare'])
            module = importlib.util.module_from_spec(module_spec)
            module_spec.loader.exec_module(module)
            module.prepare(runner, base)
        golden = load_golden(base, spec)
        print(f'\n{name}\n{"status":12} {"formula":32} {"actual":22} expected')
        saved_formula = False
        for formula in spec['formulas']:
            row = dict(id=formula['id'])
            if formula.get('status') == 'unsupported':
                row.update(status='UNSUPPORTED', reason=formula['reason'])
            else:
                try:
                    expected_spec = formula['expected']
                    expected = (golden_value(golden, expected_spec['golden_key'])
                                if 'golden_key' in expected_spec else expected_spec['literal'])
                    actual = execute_formula(runner,spec,formula,base)
                    if not saved_formula and formula['kind'] != 'analyze':
                        save_args = ['eval', sql(spec, formula['expr']), '--syntax', 'sql'] if formula['kind']=='query' else ['eval',formula['expr']]
                        if formula.get('table'): save_args += ['--table',formula['table']]
                        saved = scalar(runner.call(save_args+['--save',formula['id']],label='save:'+formula['id']))
                        if not matches(saved, expected, formula['tolerance']):
                            raise ValueError('Saved formula result differs: '+repr(saved))
                        saved_formula = True
                    row.update(actual=actual, expected=expected,
                               status='PASS' if matches(actual, expected, formula['tolerance']) else 'FAIL')
                except Exception as error:
                    row.update(status='FAIL', error=str(error))
            result['rows'].append(row)
            print(f'{row["status"]:12} {row["id"]:32} {str(row.get("actual", "")):22} {row.get("expected", row.get("error", row.get("reason", "")))}')
        chart = spec['chart']
        chart_sql = sql(spec, chart['sql'])
        args = ['chart','--sql',chart_sql,'--out',out/'showcase.html','--save','showcase']
        for key in ('x','y','mark','color','time'):
            if key in chart: args += ['--'+key,chart[key]]
        try:
            runner.call(args, label='animated-chart', bounded=True)
            result['rows'].append(dict(id='animated-chart',status='PASS'))
        except Exception as error:
            result['rows'].append(dict(id='animated-chart',status='FAIL',error=str(error)))
        # Full source bundles would exceed the requested 5 MB ceiling (raw
        # Parquets alone are 30/72 MB). Bundle an independently recomputed chart
        # dataset with its saved animated chart. Main projects retain raw links.
        try:
            bundle_project = out/'bundle-project'
            # The snapshot lives in the bundle project's own data folder: a bundle reads
            # only files inside its project.
            snapshot = bundle_project/'data'/'replay-chart.parquet'
            snapshot.parent.mkdir(parents=True, exist_ok=True)
            runner.call(['query',chart_sql,'--out',snapshot], label='bundle-snapshot', bounded=True)
            bp_manifest = bundle_project/'project.yaml'
            if bp_manifest.exists(): bp_manifest.unlink()
            runner.register(bundle_project, {'replay_chart': str(snapshot)})
            args = ['chart','replay_chart','--out',bundle_project/'out/chart.html','--save','showcase']
            for key in ('x','y','mark','color','time'):
                if key in chart: args += ['--'+key,chart[key]]
            runner.call(args,project=bundle_project,label='bundle-chart',bounded=True)
            archive = out/'showcase.zip'
            runner.call(['bundle','--out',archive],project=bundle_project,label='bundle',bounded=True)
            runner.call(['verify-bundle',archive],label='verify-bundle')
            result['rows'].append(dict(id='bundle+verify',status='PASS'))
        except Exception as error:
            result['rows'].append(dict(id='bundle+verify',status='FAIL',error=str(error)))
    except Exception as error:
        result['rows'].append(dict(id='setup',status='FAIL',error=str(error)))
        print(name + ': FAIL setup: ' + str(error))
    result['calls'] = runner.calls[start:]
    result['counts'] = dict(Counter(row['status'] for row in result['rows']))
    return result


def report(results):
    lines = ['# Showcase replay', '', 'Generated by `python3 example-projects/replay.py` at '+datetime.now(timezone.utc).isoformat()+'.', '',
             'Build: `CARGO_BUILD_JOBS=4 cargo build -p kalq-cli`. Run all projects with `python3 example-projects/replay.py`; optionally name projects or pass `--kalq PATH`.', '',
             'Specs use JSON-compatible YAML so the runner has no third-party dependencies. Golden inputs are never imported. All comparisons use explicit absolute/relative tolerances; rounded reference values use half their last displayed unit.', '',
             '| Project | Formula pass | Formula fail | Unsupported | Chart | Bundle + verify |',
             '|---|---:|---:|---:|---|---|']
    for result in results:
        if result['skipped']:
            lines.append(f'| {result["name"]} | SKIP | — | — | SKIP | SKIP |')
            continue
        formulas=[r for r in result['rows'] if r['id'] not in ('animated-chart','bundle+verify')]
        counts=Counter(r['status'] for r in formulas)
        statuses={r['id']:r['status'] for r in result['rows']}
        lines.append(f'| {result["name"]} | {counts["PASS"]} | {counts["FAIL"]} | {counts["UNSUPPORTED"]} | {statuses.get("animated-chart","FAIL")} | {statuses.get("bundle+verify","FAIL")} |')
    lines += ['', '## Artifact and bundle scope', '',
              '`kalq-project/project.yaml` is generated by kalq init/import and links to relative source paths inside the project: raw inputs live in `kalq-project/data/raw/` (fetch.py or generate.py writes them there), because project SQL may read only the project\'s own data and .cache folders. Derived computations are CTEs in replay.yaml because CLI invocations use fresh in-memory engines. Charts are saved under kalq-project/charts; HTML, snapshot bundle projects and ZIPs under kalq-project/out are ignored.', '',
              'To respect the 5 MB file ceiling, each bundle contains a kalq-query-produced chart aggregate, its project manifest, saved animated chart and dashboard. It is a reproducible chart snapshot, not a portable full raw research dataset. The main project and replay spec reproduce calculations from raw data. Snapshot Parquet lives in the bundle project\'s own data folder (kalq-project/out/bundle-project/data/replay-chart.parquet) and is regenerated, never copied from golden. Every generated file-writing kalq call is capped at 5 MB on POSIX. The first supported formula is also saved natively through kalq eval --save in each project.', '',
              'The scientific preparation step uses the existing example-projects/.venv NumPy only to reproduce pandas quicksort tie ordering of the small mainshock candidate list; catalogue scans, rounding and sequence aggregation run in kalq SQL. Without that environment, the selected Python needs NumPy. The replay runner itself uses only the standard library. Equal-magnitude ordering changes greedy declustering and is part of this reference contract. Earthquake magnitude rounding uses round_even(mag*10,0)/10, matching NumPy, and year extraction explicitly uses UTC.', '',
              '## Results', '']
    for result in results:
        lines += ['### '+result['name'], '']
        if result['skipped']:
            lines += ['SKIP: missing '+', '.join(result['skipped']), '']
            continue
        lines += ['| Formula / artifact | Status | Actual | Expected / detail |','|---|---|---|---|']
        for row in result['rows']:
            detail=row.get('error',row.get('reason',row.get('expected','')))
            lines.append('| '+ ' | '.join(str(v).replace('|','\\|').replace('\n',' ') for v in (row['id'],row['status'],row.get('actual',''),detail))+' |')
        lines += ['', '### '+result['name']+' timings', '', '| kalq call | Seconds | Process status |', '|---|---:|---|']
        for call in result['calls']:
            lines.append(f'| {call["label"]} | {call["seconds"]:.4f} | {call["status"]} |')
        lines += ['', 'Exact commands (run from repository root):', '', '```sh']
        lines += [call['command'] for call in result['calls']]
        lines += ['```','']
    lines += ['## Backlog', '']
    for result in results:
        for row in result['rows']:
            if row['status']=='UNSUPPORTED': lines.append(f'- **{result["name"]}/{row["id"]}**: {row["reason"]}')
    if not any(row['status']=='UNSUPPORTED' for result in results for row in result['rows']):
        lines.append('All showcase checks are supported in this replay.')
    lines += ['', 'Unsupported entries identify showcase operations not yet wired into replay, including compound workflows beyond the available kernels. Unsupported is never PASS. HC0–HC3, SVD/PCA, Lee–Carter, MLE, bootstrap/permutation and quadrature kernels are now available; remaining unsupported checks retain their specific compound-workflow requirements.', '', '## Earlier replay findings', '',
              '- An earlier macOS build lacked a runtime search path for DuckDB. Repro: `target/debug/kalq --help` gives `Library not loaded: @rpath/libduckdb.dylib` / `no LC_RPATH\'s found`. Workaround: `DYLD_LIBRARY_PATH=target/duckdb-download/aarch64-apple-darwin/v2.0.1 target/debug/kalq --help`. Current builds embed a library search path.', '',
              '- An earlier replay found that dynamic PIVOT worked in kalq query but failed when kalq chart wrapped it in a temporary view. Repro: `target/debug/kalq --project example-projects/global-economics/kalq-project chart --sql "WITH panel AS (PIVOT wdi ON indicator USING first(value) GROUP BY iso3,year) SELECT year,avg(int_rev) burden FROM panel GROUP BY year" --mark line --x year --y burden --out example-projects/global-economics/kalq-project/out/repro.html` (with the macOS library path above). Error: `PIVOT statements with pivot elements extracted from the data cannot be used in views`. Workaround: explicitly enumerate indicator values in PIVOT IN, as replay.yaml does.', '',
              '- Reproducibility pitfall: DuckDB inherits the system time zone (for example Asia/Tokyo). `kalq --project example-projects/scientific-research/kalq-project query "SELECT current_setting(\'TimeZone\')"` returns that zone; year(time) gives 1,890 Kamchatka M>=4.5 events for 2025 versus the UTC reference 1,892. The replay explicitly extracts year(time AT TIME ZONE \'UTC\'); a project-level timezone setting would prevent silent calendar shifts.', '',
              'Comparison mismatches and failed kalq calls are recorded above with exact commands; they are not automatically classified as engine bugs.', '']
    (HERE/'REPLAY.md').write_text('\n'.join(lines))


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('projects', nargs='*')
    parser.add_argument('--kalq', default=str(ROOT/'target/debug/kalq'))
    args=parser.parse_args()
    names=args.projects or PROJECTS
    for name in names:
        if name not in PROJECTS: parser.error('Unknown project: '+name)
    runner=Runner(args.kalq)
    results=[run_project(runner,name) for name in names]
    report(results)
    return int(any(result['counts'].get('FAIL',0) for result in results))

if __name__=='__main__': sys.exit(main())
