"""Structural regression checks for the authored showcase (no network needed)."""
import unittest
from build import charts, dashboards, views

class ShowcaseTests(unittest.TestCase):
    def setUp(self):
        self.specs=charts()
        self.dash=dashboards({'rank_year':2025,'top20':['Example country']})

    def test_chart_contract(self):
        self.assertGreaterEqual(len(self.specs),40)
        for name,spec in self.specs.items():
            for key in ('title','subtitle','source_note','source','encodings'):
                self.assertTrue(spec[key],(name,key))
            self.assertIn('sql',spec['source'])
        self.assertEqual(self.specs['development_bubble']['encodings']['time']['field'],'year')
        self.assertEqual(self.specs['gdp_pc_map']['encodings']['geo']['field'],'iso3')

    def test_grid_and_references(self):
        self.assertEqual(len(self.dash['pages']),8)
        ids=[]
        for page in self.dash['pages']:
            self.assertEqual(page['columns'],12)
            self.assertTrue(6<=len(page['tiles'])<=12)
            for i,tile in enumerate(page['tiles']):
                ids.append(tile['id'])
                self.assertTrue(0<=tile['x']<tile['x']+tile['w']<=12)
                if 'chart' in tile: self.assertIn(tile['chart'],self.specs)
                for other in page['tiles'][i+1:]:
                    self.assertFalse(tile['x']<other['x']+other['w'] and other['x']<tile['x']+tile['w'] and tile['y']<other['y']+other['h'] and other['y']<tile['y']+tile['h'])
        self.assertEqual(len(ids),len(set(ids)))
        for f in self.dash['filters']:
            if isinstance(f['scope'],list): self.assertTrue(set(f['scope'])<=set(ids))

    def test_deep_dive_filter_isolation(self):
        deep={t['id'] for p in self.dash['pages'] if p['id']=='country' for t in p['tiles'] if t['kind']=='chart'}
        filters={f['id']:f for f in self.dash['filters']}
        self.assertEqual(set(filters['deep_country']['scope']),deep)
        self.assertFalse(deep & set(filters['country']['scope']))
        for n,spec in self.specs.items():
            if n.startswith('country_'):
                self.assertIn('country',spec['source']['sql'])
                self.assertNotIn('top20',spec['source']['sql'])

    def test_world_kpis_ignore_country_selection(self):
        world_kpis={t['id'] for t in self.dash['pages'][0]['tiles'] if t['kind']=='kpi'} | {'overview_gfc_covid'}
        for f in self.dash['filters']:
            if f['field'] in ('country','region'):
                self.assertFalse(world_kpis & set(f['scope']))

    def test_aggregate_and_forecast_guards(self):
        v={v['name']:v['sql'] for v in views()}
        self.assertIn('NOT is_aggregate',v['economies'])
        self.assertIn("w.iso3='WLD'",v['gdp_shares'])
        self.assertIn('i.year<=2030',v['gdp_race'])
        self.assertIn("indicator_code='NGDPD'",v['gdp_race'])
        self.assertIn('nullif',v['convergence'])
        self.assertIn('is_forecast',v['imf_forecasts'])
        self.assertIn('SDMX 3.0',self.specs['imf_growth']['subtitle'])

if __name__=='__main__': unittest.main()
