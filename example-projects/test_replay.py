"""Stdlib unit checks for the replay contract; no local data or kalq required."""
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch
from types import SimpleNamespace
import tempfile
import json

spec = importlib.util.spec_from_file_location('replay', Path(__file__).with_name('replay.py'))
r = importlib.util.module_from_spec(spec)
spec.loader.exec_module(r)

class ReplayTests(unittest.TestCase):
    def test_commands_are_portable(self):
        runner = r.Runner(r.ROOT / 'target/debug/kalq')
        proc = SimpleNamespace(returncode=0, stdout='{"ok":true,"data":{}}')
        with patch.object(r.subprocess, 'run', return_value=proc):
            runner.call(['tables'], project=r.HERE / 'with spaces')
        command = runner.calls[0]['command']
        self.assertNotIn(str(r.ROOT), command)
        self.assertIn("'example-projects/with spaces'", command)

    def test_numeric_tolerances_and_nonfinite(self):
        self.assertTrue(r.matches(10.001, 10, {'abs': .002, 'rel': 0}))
        self.assertTrue(r.matches(101, 100, {'abs': 0, 'rel': .01}))
        self.assertFalse(r.matches(float('nan'), 1, {'abs': 1}))
        self.assertFalse(r.matches(None, 0, {'abs': 1}))
        self.assertFalse(r.matches(True, 1, {}))
        self.assertFalse(r.matches(2, 1, {}))
    def test_vector_tolerances(self):
        self.assertTrue(r.matches([1.,2.], [1.001,2.001], {'abs':.002}))
        self.assertFalse(r.matches([1.], [1.,2.], {'abs':1}))

    def test_analysis_checks(self):
        runner = SimpleNamespace(call=lambda args, **kw: {'params':[10.,.1,1.2]})
        actual = r.execute_formula(runner,{}, {'kind':'analyze','args':['omori','--table','events'], 'value_key':'params.2'},Path('/tmp'))
        self.assertEqual(actual,1.2)
        actual=r.execute_formula(runner,{}, {'kind':'analyze','args':[], 'value_keys':['params.1','params.2']},Path('/tmp'))
        self.assertEqual(actual,[.1,1.2])

    def test_analysis_inputs_have_unique_names(self):
        calls=[]
        def call(args,**kw):
            calls.append(args)
            return {'value':1.}
        r.execute_formula(SimpleNamespace(call=call),{}, {'id':'test','kind':'analyze','input_sql':'SELECT 1 x','args':['pca','--table','replay_input'],'value_key':'value'},Path('/tmp'))
        self.assertIn('replay_test',calls[1])
        self.assertIn('replay_test',calls[2])

    def test_nested_key(self):
        self.assertEqual(r.golden_value({'a': {'Low income': [4, 5]}}, 'a.Low income.1'), 5)
    def test_envelope_shapes(self):
        self.assertEqual(r.scalar({'rows': [[3]]}), 3)
        self.assertEqual(r.scalar({'result': {'rows': [[4]]}}), 4)
        with self.assertRaises(ValueError): r.scalar({'rows': [[1, 2]]})
    def test_missing_raw_skips_without_calling_kalq(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root/'demo').mkdir()
            (root/'demo/replay.yaml').write_text(json.dumps({'imports': {'x':'kalq-project/data/raw/missing.csv'}}))
            runner = r.Runner('/missing/kalq')
            with patch.object(r, 'HERE', root):
                result = r.run_project(runner, 'demo')
            self.assertEqual(result['skipped'], ['kalq-project/data/raw/missing.csv'])
            self.assertEqual(runner.calls, [])

    def test_kalq_failures_are_recorded(self):
        runner = r.Runner('/fake/kalq')
        proc = SimpleNamespace(returncode=1, stdout='{"ok":false,"error":{"code":"engine","message":"broken"}}', stderr='')
        with patch.object(r.subprocess, 'run', return_value=proc):
            with self.assertRaisesRegex(RuntimeError, 'broken'):
                runner.call(['query','SELECT 1'])
        self.assertEqual(runner.calls[0]['status'], 'FAIL')
        self.assertGreaterEqual(runner.calls[0]['seconds'], 0)

    def test_failure_exit_and_skip_exit(self):
        with patch.object(r, 'report'), patch.object(r, 'run_project', return_value={'counts':{'FAIL':1}}), patch.object(r.sys, 'argv', ['replay.py','global-economics']):
            self.assertEqual(r.main(), 1)
        with patch.object(r, 'report'), patch.object(r, 'run_project', return_value={'counts':{}}), patch.object(r.sys, 'argv', ['replay.py','global-economics']):
            self.assertEqual(r.main(), 0)

    def test_literal_checks_need_no_saved_results(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'demo').mkdir()
            formula = dict(id='constant', kind='query', expr='SELECT 1',
                           expected={'literal': 1}, tolerance={})
            spec = dict(imports={}, formulas=[formula], chart={'sql': 'SELECT 1'})
            (root / 'demo/replay.yaml').write_text(json.dumps(spec))
            runner = r.Runner('/unused')
            with patch.object(r, 'HERE', root), patch.object(runner, 'register'), \
                    patch.object(runner, 'call', return_value={'rows': [[1]]}):
                result = r.run_project(runner, 'demo')
            self.assertEqual(result['counts'], {'PASS': 3}, result)

    def test_specs_import_from_inside_their_project(self):
        # Project SQL reads only the project's own data folder: replay inputs live there.
        for path in Path(__file__).parent.glob('*/replay.yaml'):
            data = (path.parent / 'kalq-project' / 'data').resolve()
            for name, rel in json.loads(path.read_text())['imports'].items():
                self.assertTrue((path.parent / rel).resolve().is_relative_to(data), (path, name, rel))

    def test_analysis_inputs_are_written_inside_the_project(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            project = base / 'kalq-project'
            project.mkdir()
            calls = []
            def call(args, **kw):
                calls.append(args)
                if args[0] == 'import':
                    manifest.write_text('path: ' + str(args[1]) + '\n')
                return {'value': 1.}
            manifest = project / 'project.yaml'
            runner = SimpleNamespace(call=call, project=project)
            r.execute_formula(runner, {}, {'id': 'x', 'kind': 'analyze', 'input_sql': 'SELECT 1 v',
                                           'args': ['pca', '--table', 'replay_input'], 'value_key': 'value'}, base)
            out = Path(calls[0][calls[0].index('--out') + 1])
            self.assertEqual(out, project / 'data' / 'raw' / 'replay-x.parquet')
            self.assertEqual(manifest.read_text(), 'path: data/raw/replay-x.parquet\n')

    def test_bundle_snapshot_lives_inside_the_bundle_project(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'demo').mkdir()
            formula = dict(id='constant', kind='query', expr='SELECT 1',
                           expected={'literal': 1}, tolerance={})
            spec = dict(imports={}, formulas=[formula], chart={'sql': 'SELECT 1 x', 'x': 'x'})
            (root / 'demo/replay.yaml').write_text(json.dumps(spec))
            runner = r.Runner('/unused')
            calls, registered = [], []
            def call(args, project=None, **kw):
                calls.append((args, project))
                return {'rows': [[1]]}
            with patch.object(r, 'HERE', root), patch.object(runner, 'call', side_effect=call), \
                    patch.object(runner, 'register', side_effect=lambda p, i: registered.append((p, i))):
                result = r.run_project(runner, 'demo')
            self.assertEqual(result['counts'], {'PASS': 3}, result)
            bundle_project = root / 'demo/kalq-project/out/bundle-project'
            snapshot = next(Path(a[a.index('--out') + 1]) for a, _ in calls
                            if a[0] == 'query' and '--out' in a)
            self.assertEqual(snapshot, bundle_project / 'data' / 'replay-chart.parquet')
            self.assertIn((bundle_project, {'replay_chart': str(snapshot)}), registered)

    def test_prepare_rewrites_each_link_import_at_once(self):
        # kalq import --link stores an absolute path; prepare must make it project-relative
        # before the next kalq call, not only at the end (a failure midway left it absolute).
        replies = {
            'mortality-groups': {'rows': [['AT', 'F']]},
            'prepare-mainshocks': {'rows': [['a', 100., 0., 0., 8.]]},
            'prepare-fit-groups': {'rows': [['a', 365, 40]]},
        }
        for slug in ('actuarial-mortality', 'scientific-research'):
            with self.subTest(slug), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp).resolve() / slug
                project = base / 'kalq-project'
                (project / 'data' / 'raw').mkdir(parents=True)
                (base / 'replay.yaml').write_text((r.HERE / slug / 'replay.yaml').read_text())
                manifest = project / 'project.yaml'
                manifest.write_text('tables:\n')
                seen = []
                def call(args, label='', **kw):
                    seen.append((label, str(base) in manifest.read_text()))
                    if args[0] == 'import':
                        with manifest.open('a') as f:
                            f.write(f'- name: {args[3]}\n  source:\n    path: {Path(args[1]).resolve()}\n')
                    if args[0] == 'analyze' and args[1] == 'actuarial':
                        return {'ages': [0], 'bx': [1.], 'drift': -1., 'sigma': 1., 'kt': [0.], 'years': [1, 2]}
                    if args[0] == 'analyze':
                        return {'params': [1., .5, 1.1]}
                    return replies.get(label, {'rows': []})
                spec = importlib.util.spec_from_file_location('prepare_' + slug.replace('-', '_'),
                                                              r.HERE / slug / 'prepare.py')
                module = importlib.util.module_from_spec(spec)
                spec.loader.exec_module(module)
                order = SimpleNamespace(stdout='[0]')
                with patch.object(module, 'subprocess', SimpleNamespace(run=lambda *a, **k: order), create=True):
                    module.prepare(SimpleNamespace(call=call, project=project), base)
                imports = [i for i, (label, _) in enumerate(seen) if label.startswith('import:')]
                self.assertGreater(len(imports), 2, seen)
                late = [label for label, absolute in seen[imports[0] + 1:] if absolute]
                self.assertEqual(late, [], 'calls that saw an absolute path in project.yaml')
                self.assertNotIn(str(base), manifest.read_text())
                self.assertIn('path: data/raw/replay-', manifest.read_text())

    def test_specs_have_independent_checks(self):
        for path in Path(__file__).parent.glob('*/replay.yaml'):
            spec = json.loads(path.read_text())
            golden = r.load_golden(path.parent, spec)
            for formula in spec['formulas']:
                self.assertTrue({'id','kind','expr','expected','tolerance'} <= formula.keys())
                if 'golden_key' in formula['expected']:
                    r.golden_value(golden, formula['expected']['golden_key'])
            active = [f for f in spec['formulas'] if f.get('status') != 'unsupported']
            self.assertGreaterEqual(len(active), 8, str(path))
            self.assertEqual(len({f['id'] for f in spec['formulas']}), len(spec['formulas']))
            self.assertTrue(all('golden/' not in p for p in spec['imports'].values()))

if __name__ == '__main__': unittest.main()
