#!/usr/bin/env python3
"""Run world-economy through the shared replay runner without editing its allowlist.
The shared runner writes example-projects/REPLAY.md: redirect that report into this project.
"""
import importlib.util
from pathlib import Path
import shutil
import sys
sys.dont_write_bytecode=True
HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location('shared_replay',HERE.parent/'replay.py')
shared=importlib.util.module_from_spec(spec)
spec.loader.exec_module(shared)

def main():
    shared.PROJECTS=(*shared.PROJECTS,'world-economy')
    runner=shared.Runner(shared.ROOT/'target/debug/kalq')
    result=shared.run_project(runner,'world-economy')
    if result['skipped']:
        return 0
    lines=['# World economy replay', '', 'Executed through `example-projects/replay.py` Runner and run_project, using the project wrapper.', '', '| Check | Status | Actual |', '|---|---|---|']
    lines += [f"| {r['id']} | {r['status']} | {r.get('actual',r.get('error',''))} |" for r in result['rows']]
    lines += ['', '## Exact commands and timings', '', '| Call | ms | Status |', '|---|---:|---|']
    lines += [f"| {r['label']} | {r['seconds']*1000:.2f} | {r['status']} |" for r in result['calls']]
    lines += ['', '```sh']+[r['command'] for r in result['calls']]+['```','']
    (shared.raw_dir(HERE)/'REPLAY.md').write_text('\n'.join(lines))
    shutil.rmtree(HERE/'kalq-project/out',ignore_errors=True)
    (HERE/'kalq-project/charts/showcase.yaml').unlink(missing_ok=True)
    # Restore the authored chart registry after the runner adds its test chart.
    from build import prepare
    prepare(runner,HERE)
    return int(bool(result['counts'].get('FAIL',0)))

if __name__=='__main__': sys.exit(main())
