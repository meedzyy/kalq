"""Every example project opens, builds its views, charts and dashboards, and bundles.

Runs on small synthetic fixtures, never on fetched data and never over the network. Each
example's fixture file, `_shared/fixtures/<example>.json`, maps every input file its
`kalq-project/project.yaml` names (relative to the project) to a SQL query that writes a few
rows with the right columns. The test copies each `kalq-project` (without `out/`, `.cache/`
or `data/raw/`) into a temporary folder, writes the fixtures there with `kalq query --out`,
and runs the real CLI on the copy: nothing is written inside example-projects.

Needs a built kalq (`KALQ_BIN`, default `target/debug/kalq`); skips without one. Standard
library only. Run from the repository root:

    python3 example-projects/test_examples.py            # unittest
    python3 example-projects/test_examples.py --report   # markdown table, one row per example
"""
from __future__ import annotations

import ast
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
FIXTURES = HERE / '_shared' / 'fixtures'
KALQ = Path(os.environ.get('KALQ_BIN') or ROOT / 'target' / 'debug' / 'kalq')
EXAMPLES = sorted(p.parent.parent.name for p in HERE.glob('*/kalq-project/project.yaml'))
CHECKS = ('open', 'views', 'charts', 'dashboards', 'bundle')
# Dashboards whose offline export Kalq refuses whatever the data: a list slicer over every
# country exceeds the offline exporter's 8-value limit. They must still render page by page.
EXPORT_LIMIT = 'offline export supports at most 8 distinct values per list slicer'
KNOWN_EXPORT_LIMITS = {('world-economy', 'world-economy')}


class KalqError(RuntimeError):
    pass


def kalq(project: Path, *args) -> tuple[object, list[str]]:
    """Run kalq on `project`; return (data, warnings) or raise KalqError."""
    cmd = [str(KALQ), '--json', '--threads', '2', '--memory-limit', '1GB',
           '--project', str(project), *map(str, args)]
    proc = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
    try:
        envelope = json.loads(proc.stdout)
    except json.JSONDecodeError:
        raise KalqError((proc.stderr or proc.stdout or f'exit {proc.returncode}').strip()[:600])
    if proc.returncode or not envelope.get('ok'):
        raise KalqError(json.dumps(envelope.get('error', envelope))[:600])
    return envelope.get('data'), envelope.get('warnings') or []


def fixture_spec(slug: str) -> dict[str, str]:
    spec = json.loads((FIXTURES / f'{slug}.json').read_text())
    return {path: '\n'.join(sql) if isinstance(sql, list) else sql
            for path, sql in spec['files'].items()}


def write_fixtures(slug: str, project: Path, gen: Path) -> int:
    """Write each fixture file inside `project` (refusing any path that leaves it)."""
    root = project.resolve()
    spec = fixture_spec(slug)
    for rel, sql in spec.items():
        out = (project / rel).resolve()
        if not out.is_relative_to(root / 'data'):
            raise ValueError(f'{slug}: fixture {rel} is outside the project data folder')
        out.parent.mkdir(parents=True, exist_ok=True)
        kalq(gen, 'query', sql, '--out', out)
    return len(spec)


def copy_project(slug: str, dest: Path) -> Path:
    source = HERE / slug / 'kalq-project'
    project = dest / slug / 'kalq-project'

    def ignore(folder, names):
        # Only the project's own outputs, cache and raw inputs; a deeper `out` or `raw` is kept.
        rel = Path(folder).relative_to(source)
        skip = {'__pycache__'} | ({'out', '.cache'} if rel == Path('.') else set())
        skip |= {'raw'} if rel == Path('data') else set()
        return [n for n in names if n in skip]

    shutil.copytree(source, project, ignore=ignore)
    return project


def prove(slug: str, work: Path, gen: Path) -> dict:
    """Run every check on a fresh copy of `slug`; each check is 'PASS (detail)' or 'FAIL: ...'."""
    row: dict = {'example': slug}
    project = copy_project(slug, work)
    try:
        row['fixtures'] = write_fixtures(slug, project, gen)
    except (KalqError, ValueError, OSError) as e:
        row['fixtures'] = f'FAIL: {e}'
        return {**row, **{c: 'not run (no fixtures)' for c in CHECKS}}
    return run_checks(slug, project, row)


def run_checks(slug: str, project: Path, row: dict) -> dict:
    """Open, views, charts, dashboards and bundle on a project whose inputs are in place."""

    def check(name, fn):
        try:
            row[name] = 'PASS' + (f' ({fn()})' if fn else '')
        except (KalqError, AssertionError, OSError, ValueError) as e:
            row[name] = f'FAIL: {e}'

    def opened():
        tables, warnings = kalq(project, 'tables')
        assert not warnings, '; '.join(warnings)[:600]
        empty = [t['name'] for t in tables if not t.get('columns')]
        assert not empty, f'tables without columns: {empty}'
        return f'{len(tables)} tables'

    def views():
        # Tables register as views too; every one must return rows from the fixtures, and no
        # view of the manifest may have failed to register.
        listed, warnings = kalq(project, 'tables')
        failed = [w for w in warnings if w.startswith('view ')]
        assert not failed, '; '.join(failed)[:600]
        tables = {t['name'] for t in listed}
        data, _ = kalq(project, 'query',
                       'SELECT view_name FROM duckdb_views() WHERE NOT internal ORDER BY 1')
        names = [r[0] for r in data['rows']]
        empty = []
        for name in names:
            out, _ = kalq(project, 'query', 'SELECT count(*) FROM "' + name.replace('"', '""') + '"')
            if not out['rows'][0][0]:
                empty.append(name)
        assert not empty, f'views with no rows: {empty}'
        views = [n for n in names if n not in tables]
        return f'{len(views)} views, all non-empty' if views else 'no views in project'

    def charts():
        specs = sorted((project / 'charts').glob('*.yaml'))
        empty = []
        for spec in specs:
            html = project / 'out' / 'charts' / f'{spec.stem}.html'
            data, warnings = kalq(project, 'chart', '--spec', spec, '--out', html)
            assert not warnings, f'{spec.stem}: ' + '; '.join(warnings)[:600]
            assert html.stat().st_size > 1024, f'{spec.stem}: HTML too small'
            if not data.get('rows'):
                empty.append(spec.stem)
        assert not empty, f'charts with no rows: {empty}'
        return f'{len(specs)} charts, all with rows'

    def dashboards():
        listed, _ = kalq(project, 'dashboard', 'list')
        if not listed:
            return 'none in project'
        pages, exported, limits = 0, 0, []
        for d in listed:
            name = d['name']
            # Every page renders (the Studio path) with no tile error.
            for page in d.get('pages') or [{'id': None}]:
                args = ['--page', page['id']] if page['id'] else []
                data, _ = kalq(project, 'dashboard', 'render', name, *args)
                errors = {t['id']: t['error'] for t in data['tiles'] if t.get('error')}
                assert not errors, f'{name}/{page["id"]}: {errors}'[:600]
                pages += 1
            # ... and exports to one offline HTML file.
            html = project / 'out' / f'{name}.html'
            try:
                _, warnings = kalq(project, 'dashboard', 'export', name, '--out', html)
            except KalqError as e:
                if (slug, name) in KNOWN_EXPORT_LIMITS and EXPORT_LIMIT in str(e):
                    limits.append(name)
                    continue
                raise
            assert not warnings, f'{name}: ' + '; '.join(warnings)[:600]
            assert html.stat().st_size > 2048, f'{name}: HTML too small'
            exported += 1
        detail = f'{len(listed)} dashboards, {pages} pages rendered, {exported} exported'
        if limits:
            detail += f'; offline export refused for {", ".join(limits)} (list slicer over 8 values)'
        return detail

    def bundle():
        archive = project / 'out' / 'bundle.zip'
        for args in (('bundle', '--out', archive), ('verify-bundle', archive)):
            _, warnings = kalq(project, *args)
            assert not warnings, f'{args[0]}: ' + '; '.join(warnings)[:600]
        return f'{archive.stat().st_size // 1024} KiB, verified'

    for name, fn in zip(CHECKS, (opened, views, charts, dashboards, bundle)):
        check(name, fn)
    return row


def prove_all(examples=EXAMPLES) -> list[dict]:
    with tempfile.TemporaryDirectory(prefix='kalqex1-') as tmp:
        work = Path(tmp)
        gen = work / '_fixture-writer'
        kalq(gen, 'init', gen, '--name', 'fixture-writer')
        return [prove(slug, work, gen) for slug in examples]


class ExampleProjectTests(unittest.TestCase):
    def test_every_example_has_a_fixture_file(self):
        self.assertGreaterEqual(len(EXAMPLES), 15)
        for slug in EXAMPLES:
            self.assertTrue(fixture_spec(slug), slug)
            for rel in fixture_spec(slug):
                self.assertFalse(rel.startswith(('/', '..')), f'{slug}: {rel}')

    @unittest.skipUnless(KALQ.is_file(), f'kalq binary not built ({KALQ}); set KALQ_BIN')
    def test_examples_open_build_and_bundle_on_synthetic_fixtures(self):
        for row in prove_all():
            with self.subTest(example=row['example']):
                failed = {k: v for k, v in row.items() if isinstance(v, str) and v.startswith('FAIL')}
                self.assertEqual(failed, {})


def raw_names(tree: ast.Module) -> set[str]:
    """Module-level names bound to the raw folder or a path under it (`RAW = raw_dir(HERE)`)."""
    names: set[str] = set()
    for node in tree.body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1 and isinstance(node.targets[0], ast.Name):
            used = {n.id for n in ast.walk(node.value) if isinstance(n, ast.Name)}
            if 'raw_dir' in used or used & names:
                names.add(node.targets[0].id)
    return names


def raw_folder_problem(script: Path) -> str | None:
    """Why `script`'s main() might write into kalq-project/data/raw before creating it."""
    tree = ast.parse(script.read_text())
    raw = raw_names(tree)
    funcs = {f.name: f for f in tree.body if isinstance(f, ast.FunctionDef)}
    if not raw or 'main' not in funcs:
        return 'no raw folder name or no main()'

    def touches(node, seen=()):
        # Uses a raw-folder name, or calls a function of this script that does.
        for n in ast.walk(node):
            if isinstance(n, ast.Name) and n.id in raw:
                return True
            if (isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id in funcs
                    and n.func.id not in seen and touches(funcs[n.func.id], seen + (n.func.id,))):
                return True
        return False

    def creates(stmt):
        c = stmt.value if isinstance(stmt, ast.Expr) else None
        return (isinstance(c, ast.Call) and isinstance(c.func, ast.Attribute) and c.func.attr == 'mkdir'
                and isinstance(c.func.value, ast.Name) and c.func.value.id in raw
                and any(k.arg == 'parents' and getattr(k.value, 'value', None) is True for k in c.keywords))

    for stmt in funcs['main'].body:
        if creates(stmt):
            return None
        if touches(stmt):
            return f'line {stmt.lineno} uses the raw folder before main() creates it (mkdir parents)'
    return 'main() never creates the raw folder (mkdir parents)'


class FreshCloneTests(unittest.TestCase):
    """A fresh clone has no kalq-project/data/raw (gitignored): writers must create it."""

    def test_fetch_and_generate_scripts_create_the_raw_folder_first(self):
        scripts = sorted([*HERE.glob('*/fetch.py'), *HERE.glob('*/generate.py')])
        self.assertGreaterEqual(len(scripts), 15)
        problems = {str(s.relative_to(HERE)): raw_folder_problem(s) for s in scripts}
        self.assertEqual({k: v for k, v in problems.items() if v}, {})

    def test_guard_sees_a_late_mkdir(self):
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / 'fetch.py'
            script.write_text('RAW = raw_dir(HERE)\nOUT = RAW / "x"\ndef save():\n    OUT.write_text("x")\n'
                              'def main():\n    save()\n    RAW.mkdir(parents=True, exist_ok=True)\n')
            self.assertIn('line 6', raw_folder_problem(script))
            script.write_text('RAW = raw_dir(HERE)\ndef main():\n    RAW.mkdir(exist_ok=True)\n    (RAW / "x").touch()\n')
            self.assertIn('line 3', raw_folder_problem(script))


def report(rows: list[dict]) -> str:
    lines = ['| Example | Fixture files | Open | Views | Charts | Dashboards | Bundle |',
             '|---|---:|---|---|---|---|---|']
    for r in rows:
        lines.append('| ' + ' | '.join(str(r.get(k, '')).replace('|', '\\|').replace('\n', ' ')
                                        for k in ('example', 'fixtures', *CHECKS)) + ' |')
    return '\n'.join(lines)


if __name__ == '__main__':
    if '--report' in sys.argv:
        if not KALQ.is_file():
            sys.exit(f'kalq binary not built: {KALQ}')
        names = [a for a in sys.argv[1:] if not a.startswith('--')] or EXAMPLES
        rows = prove_all(names)
        print(report(rows))
        sys.exit(int(any(str(v).startswith('FAIL') for r in rows for v in r.values())))
    unittest.main()
