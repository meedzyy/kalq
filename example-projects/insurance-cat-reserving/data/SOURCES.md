# Data Sources & Provenance — Natural Catastrophe Tail Risk & Schedule P Actuarial Reserving

Check the terms for each input before use. The download script records
local provenance and writes Parquet files under `kalq-project/data/raw/`.

| Name | Provider | URL |
|---|---|---|
| `noaa_billions` | NOAA NCEI | `https://www.ncei.noaa.gov/access/billions/events-US-1980-2024.csv` |
| `cas_ppauto` | CAS Loss Reserve Database (Meyers & Shi — Private Passenger Auto) | `https://www.casact.org/sites/default/files/2021-04/ppauto_pos.csv` |
| `cas_wkcomp` | CAS Loss Reserve Database (Meyers & Shi — Workers Compensation) | `https://www.casact.org/sites/default/files/2021-04/wkcomp_pos.csv` |
| `cas_comauto` | CAS Loss Reserve Database (Meyers & Shi — Commercial Auto) | `https://www.casact.org/sites/default/files/2021-04/comauto_pos.csv` |
