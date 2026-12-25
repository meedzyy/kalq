# Sources and download provenance

Raw responses and Parquets are ignored by git. Each cached response has a UTC fetch timestamp in its adjacent `.meta.json`. A rerun reuses the original vintage; delete individual caches to refresh. Null observations are omitted, never replaced by zero. WDI includes all API economies and aggregates from 1960 through the latest available observation.

## Licences and definitions

- World Bank WDI: [CC BY 4.0](https://datacatalog.worldbank.org/public-licenses), attribution World Bank, World Development Indicators. Source 2 is pinned. Indicator codes and friendly names: `../indicators.json`. CO2 uses the current EN.GHG.CO2.*.CE.AR5 series (excluding land use); total emissions are Mt CO2e, converted to kg using 1e9 for intensity. Legacy EN.ATM.CO2E codes were unavailable.
- IMF SDMX 3.0 / WEO: [IMF copyright and usage](https://www.imf.org/external/terms.htm). IMF data may be reused with attribution under its terms; this is not a blanket CC licence. Forecasts are IMF projections, not outcomes. The fetch script records its forecast cutoff, WEO version and skipped codes in `kalq-project/data/raw/summary.json`. Earlier estimates can be provisional. NGDPD/PPPGDP are billions of dollars; per-capita series are dollars. DataMapper was replaced after automated requests were denied (403).
- FRED is a distributor, not a blanket licence. Federal Reserve Board, US BLS and US EIA series are US government data (public domain); OECD short/long rate series follow [OECD terms](https://www.oecd.org/en/about/terms-conditions.html) (attribution, third-party exceptions). OECD central bank rates and ECB deposit facility are recorded separately from 3-month interbank proxies. The latter are explicitly not central-bank policy targets. ECBDFR is ECB copyrighted data redistributed by FRED with permission, subject to [ECB reuse terms](https://www.ecb.europa.eu/services/disclaimer/html/index.en.html). FX units vary: DEXUSEU/DEXUSUK/DEXUSAL are USD per foreign unit, the others foreign units per USD; do not sum them.
- GDP ranking uses the latest common year with at least 180 nonaggregate reporting economies. Aggregates are excluded from ranks and country sums to prevent double counting. WLD is used for world totals. Current PPP dollars are not an intertemporal real-income measure; convergence uses constant PPP.

## Local provenance

Run `fetch.py` to record request URLs, timestamps and endpoint coverage
under `kalq-project/data/raw/`. The [indicator dictionary](../indicators.json) lists WDI codes.
See [fetch.py](../fetch.py) for IMF requests and the FRED series mapping.

## FRED series providers

- `IRSTCB01JPM156N`: OECD; policy, JPN.
- `IRSTCB01GBM156N`: OECD; policy, GBR.
- `IRSTCB01AUM156N`: OECD; policy, AUS.
- `IRSTCB01CAM156N`: OECD; policy, CAN.
- `ECBDFR`: European Central Bank; policy, EMU.
- `FEDFUNDS`: Federal Reserve Board; policy, USA.
- `DFF`: Federal Reserve Board; policy, USA.
- `IR3TIB01JPM156N`: OECD; short_rate, JPN.
- `IR3TIB01GBM156N`: OECD; short_rate, GBR.
- `IR3TIB01EZM156N`: OECD; short_rate, EMU.
- `IR3TIB01CAM156N`: OECD; short_rate, CAN.
- `IR3TIB01AUM156N`: OECD; short_rate, AUS.
- `DGS10`: Federal Reserve Board; yield10, USA.
- `IRLTLT01JPM156N`: OECD; yield10, JPN.
- `IRLTLT01GBM156N`: OECD; yield10, GBR.
- `IRLTLT01DEM156N`: OECD; yield10, DEU.
- `IRLTLT01CAM156N`: OECD; yield10, CAN.
- `IRLTLT01AUM156N`: OECD; yield10, AUS.
- `DEXJPUS`: Federal Reserve Board; fx, JPN.
- `DEXUSEU`: Federal Reserve Board; fx, EMU.
- `DEXUSUK`: Federal Reserve Board; fx, GBR.
- `DEXCHUS`: Federal Reserve Board; fx, CHN.
- `DEXCAUS`: Federal Reserve Board; fx, CAN.
- `DEXUSAL`: Federal Reserve Board; fx, AUS.
- `DCOILBRENTEU`: US EIA; brent, WLD.
- `CPIAUCSL`: US BLS; cpi, USA.
