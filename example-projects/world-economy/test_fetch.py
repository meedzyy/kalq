"""SDMX decoding regression tests, independent of the network."""
import unittest
from fetch import decode_weo

class SdmxTests(unittest.TestCase):
    def test_dimension_indices_nulls_and_forecast_boundary(self):
        dims=[{'id':k,'values':[{'id':v} for v in values]} for k,values in
              [('INDICATOR',['NGDPD']),('COUNTRY',['CHN','USA']),('TIME_PERIOD',['2025','2026','2031']),('FREQUENCY',['A'])]]
        payload={'data':{'structures':[{'dimensions':{'observation':dims}}],
                         'dataSets':[{'structure':0,'observations':{'0:1:0:0':['12.5'],'0:0:1:0':['14'],'0:1:1:0':[None],'0:1:2:0':['20']}}]}}
        rows=decode_weo(payload,2025)
        self.assertEqual([(r['iso3'],r['year'],r['value'],r['is_forecast']) for r in rows],
                         [('USA',2025,12.5,False),('CHN',2026,14.0,True)])

if __name__=='__main__': unittest.main()
