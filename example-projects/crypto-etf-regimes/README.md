# Bitcoin and Ethereum volatility around the spot ETF launch

How did Bitcoin’s volatility, drawdowns and correlation with equities change
after the US spot ETF launch? Compare Bitcoin and Ethereum returns, inspect
rolling correlations and simulate tail risk with the fitted volatility.

## Get the data

**Bring your own data.** Run `fetch.py` to download the inputs. It needs
internet access. Check each provider's terms before downloading, using
or redistributing data or results.

Coinbase, S&P Dow Jones Indices, Nasdaq, Cboe and the Federal Reserve Board
supply the crypto, equity, volatility, dollar and Treasury series through
FRED at the Federal Reserve Bank of St. Louis.
See [source notes](data/SOURCES.md) for details.

From the repository root, build Kalq with `cargo build` and use a Python
environment with `pandas` and `pyarrow`. Then run

```sh
python3 example-projects/crypto-etf-regimes/fetch.py
python3 example-projects/crypto-etf-regimes/build.py
target/debug/kalq-studio --project example-projects/crypto-etf-regimes/kalq-project
```

The download stays inside the Kalq project, in `kalq-project/data/raw/`. The build generates
local results in `golden/findings.json`. This exploratory analysis has
no bundled observations or saved results.
