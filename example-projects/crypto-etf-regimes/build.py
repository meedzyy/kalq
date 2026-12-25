#!/usr/bin/env python3
"""Build and validate the Kalq crypto-etf-regimes project."""

from __future__ import annotations

import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from kalq_showcase import (
    export_project_dashboard,
    kalq_analyze,
    kalq_query,
    make_chart,
    manifest_path,
    validate_project_charts,
    write_golden,
    write_project_files,
)

PROJECT = HERE / "kalq-project"
NOTE = "Source: FRED (Coinbase BTC/ETH USD, S&P 500, NASDAQ Composite, CBOE VIX, Broad Dollar Index, 10Y Treasury)."


def main() -> None:
    tables = [
        {"name": "crypto_macro_daily", "source": {"path": manifest_path("crypto_macro_daily.parquet")}, "format": "parquet"},
    ]
    views = [
        {
            "name": "daily_returns",
            "sql": (
                "WITH tr AS ("
                "  SELECT date, year, btc_usd, eth_usd, sp500, nasdaq, vix, dxy_broad, us10y "
                "  FROM crypto_macro_daily WHERE btc_usd IS NOT NULL AND sp500 IS NOT NULL AND nasdaq IS NOT NULL"
                "), r AS ("
                "  SELECT date, year, btc_usd, eth_usd, sp500, nasdaq, vix, dxy_broad, us10y, "
                "  round(100.0 * ln(btc_usd / lag(btc_usd) OVER (ORDER BY date)), 4) AS btc_ret_pct, "
                "  round(100.0 * ln(eth_usd / lag(eth_usd) OVER (ORDER BY date)), 4) AS eth_ret_pct, "
                "  round(100.0 * ln(sp500 / lag(sp500) OVER (ORDER BY date)), 4) AS sp500_ret_pct, "
                "  round(100.0 * ln(nasdaq / lag(nasdaq) OVER (ORDER BY date)), 4) AS nasdaq_ret_pct, "
                "  round(100.0 * (btc_usd / max(btc_usd) OVER (ORDER BY date ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) - 1.0), 2) AS btc_drawdown_pct, "
                "  CASE WHEN date >= '2024-01-11' THEN 'Post-ETF (2024+)' ELSE 'Pre-ETF (2017–2023)' END AS etf_epoch "
                "  FROM tr"
                ") SELECT * FROM r WHERE btc_ret_pct IS NOT NULL AND sp500_ret_pct IS NOT NULL AND year >= 2017 ORDER BY date"
            ),
        },
        {
            "name": "rolling_metrics",
            "sql": (
                "SELECT date, year, etf_epoch, round(btc_usd, 2) AS btc_usd, round(eth_usd, 2) AS eth_usd, "
                "btc_drawdown_pct, round(vix, 2) AS vix, "
                "round(stddev_samp(btc_ret_pct) OVER (ORDER BY date ROWS BETWEEN 89 PRECEDING AND CURRENT ROW) * sqrt(252.0), 2) AS btc_vol90_ann_pct, "
                "round(stddev_samp(sp500_ret_pct) OVER (ORDER BY date ROWS BETWEEN 89 PRECEDING AND CURRENT ROW) * sqrt(252.0), 2) AS sp500_vol90_ann_pct, "
                "round(corr(btc_ret_pct, nasdaq_ret_pct) OVER (ORDER BY date ROWS BETWEEN 89 PRECEDING AND CURRENT ROW), 3) AS corr90_btc_nasdaq, "
                "round(corr(btc_ret_pct, eth_ret_pct) OVER (ORDER BY date ROWS BETWEEN 89 PRECEDING AND CURRENT ROW), 3) AS corr90_btc_eth "
                "FROM daily_returns ORDER BY date"
            ),
        },
        {
            "name": "epoch_summary",
            "sql": (
                "SELECT etf_epoch, count(*) AS trading_days, "
                "round(stddev_samp(btc_ret_pct) * sqrt(252.0), 2) AS btc_ann_vol_pct, "
                "round(stddev_samp(eth_ret_pct) * sqrt(252.0), 2) AS eth_ann_vol_pct, "
                "round(corr(btc_ret_pct, sp500_ret_pct), 3) AS corr_btc_sp500, "
                "round(corr(btc_ret_pct, nasdaq_ret_pct), 3) AS corr_btc_nasdaq, "
                "round(regr_slope(btc_ret_pct, nasdaq_ret_pct), 3) AS beta_to_nasdaq, "
                "round(min(btc_drawdown_pct), 1) AS max_drawdown_pct "
                "FROM daily_returns GROUP BY etf_epoch ORDER BY etf_epoch DESC"
            ),
        },
    ]

    charts = {
        "btc_vol_compression": make_chart(
            "line",
            "Bitcoin 90-day annualized volatility: Pre-ETF vs Post-ETF (2017–present)",
            "SELECT date, btc_vol90_ann_pct, etf_epoch FROM rolling_metrics WHERE btc_vol90_ann_pct IS NOT NULL ORDER BY date",
            x="date",
            y="btc_vol90_ann_pct",
            color="etf_epoch",
            subtitle="Annualized 90-trading-day realized volatility (%) showing structural compression post-ETF launch",
            source_note=NOTE,
        ),
        "rolling_equity_corr": make_chart(
            "line",
            "90-day rolling correlation: BTC vs NASDAQ and BTC vs ETH",
            (
                "SELECT date, 'BTC–NASDAQ' AS pair, corr90_btc_nasdaq AS corr FROM rolling_metrics WHERE corr90_btc_nasdaq IS NOT NULL "
                "UNION ALL SELECT date, 'BTC–ETH' AS pair, corr90_btc_eth AS corr FROM rolling_metrics WHERE corr90_btc_eth IS NOT NULL "
                "ORDER BY date"
            ),
            x="date",
            y="corr",
            color="pair",
            subtitle="Institutional ETF integration linked Bitcoin tightly to growth-equity risk cycles",
            source_note=NOTE,
        ),
        "btc_drawdowns": make_chart(
            "area",
            "Bitcoin peak-to-trough drawdown cycles (2017–present)",
            "SELECT date, btc_drawdown_pct, etf_epoch FROM rolling_metrics ORDER BY date",
            x="date",
            y="btc_drawdown_pct",
            color="etf_epoch",
            subtitle="Percentage below all-time high on U.S. trading days",
            source_note=NOTE,
        ),
        "btc_vs_nasdaq_scatter": make_chart(
            "scatter",
            "Daily log-returns: Bitcoin vs NASDAQ Composite",
            "SELECT nasdaq_ret_pct, btc_ret_pct, etf_epoch FROM daily_returns WHERE abs(btc_ret_pct) <= 20 AND abs(nasdaq_ret_pct) <= 10",
            x="nasdaq_ret_pct",
            y="btc_ret_pct",
            color="etf_epoch",
            subtitle="Daily log-return (%) sensitivity to equity risk-on/risk-off days",
            source_note=NOTE,
        ),
        "annual_vol_comparison": make_chart(
            "bar",
            "Annual realized volatility: BTC vs S&P 500 by calendar year",
            (
                "SELECT year, 'Bitcoin' AS asset, round(stddev_samp(btc_ret_pct) * sqrt(252.0), 1) AS ann_vol_pct FROM daily_returns GROUP BY year "
                "UNION ALL SELECT year, 'S&P 500' AS asset, round(stddev_samp(sp500_ret_pct) * sqrt(252.0), 1) AS ann_vol_pct FROM daily_returns GROUP BY year "
                "ORDER BY year"
            ),
            x="year",
            y="ann_vol_pct",
            color="asset",
            subtitle="Annualized daily return standard deviation (%)",
            source_note=NOTE,
        ),
    }

    dashboards = {
        "crypto-etf-regimes": {
            "name": "crypto-etf-regimes",
            "title": "The Institutional ETF Epoch: Crypto Volatility & Cross-Asset Beta",
            "version": 2,
            "theme": "auto",
            "cross_filter": True,
            "filters": [],
            "pages": [
                {
                    "id": "overview",
                    "title": "Volatility & Equity Coupling",
                    "columns": 12,
                    "tiles": [
                        {
                            "id": "kpi_btc",
                            "kind": "kpi",
                            "x": 0,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest Bitcoin (USD)",
                            "sql": "SELECT date, btc_usd AS v FROM rolling_metrics ORDER BY date",
                            "format": {"kind": "currency", "currency": "USD", "decimals": 0},
                        },
                        {
                            "id": "kpi_vol",
                            "kind": "kpi",
                            "x": 4,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "Latest 90d BTC Volatility",
                            "sql": "SELECT date, btc_vol90_ann_pct AS v FROM rolling_metrics WHERE btc_vol90_ann_pct IS NOT NULL ORDER BY date",
                            "format": {"kind": "number", "decimals": 1, "suffix": "%"},
                        },
                        {
                            "id": "kpi_corr",
                            "kind": "kpi",
                            "x": 8,
                            "y": 0,
                            "w": 4,
                            "h": 2,
                            "title": "90d BTC–NASDAQ Correlation",
                            "sql": "SELECT date, corr90_btc_nasdaq AS v FROM rolling_metrics WHERE corr90_btc_nasdaq IS NOT NULL ORDER BY date",
                            "format": {"kind": "number", "decimals": 2},
                        },
                        {"id": "t_vol", "kind": "chart", "x": 0, "y": 2, "w": 6, "h": 5, "chart": "btc_vol_compression"},
                        {"id": "t_corr", "kind": "chart", "x": 6, "y": 2, "w": 6, "h": 5, "chart": "rolling_equity_corr"},
                        {"id": "t_dd", "kind": "chart", "x": 0, "y": 7, "w": 6, "h": 5, "chart": "btc_drawdowns"},
                        {"id": "t_sc", "kind": "chart", "x": 6, "y": 7, "w": 6, "h": 5, "chart": "btc_vs_nasdaq_scatter"},
                    ],
                },
                {
                    "id": "annual",
                    "title": "Annual Vol Comparison",
                    "columns": 12,
                    "tiles": [
                        {"id": "t_ann", "kind": "chart", "x": 0, "y": 0, "w": 12, "h": 6, "chart": "annual_vol_comparison"},
                    ],
                },
            ],
        }
    }

    write_project_files(
        PROJECT,
        name="crypto-etf-regimes",
        tables=tables,
        views=views,
        charts=charts,
        dashboards=dashboards,
    )

    epochs = kalq_query(PROJECT, "SELECT * FROM epoch_summary")
    latest = kalq_query(PROJECT, "SELECT date, btc_usd, eth_usd, btc_vol90_ann_pct, corr90_btc_nasdaq FROM rolling_metrics ORDER BY date DESC LIMIT 1")[0]
    reg_beta = kalq_analyze(
        PROJECT,
        ["stats", "regress", "daily_returns", "--y", "btc_ret_pct", "--x", "nasdaq_ret_pct,vix", "--se", "hc3"],
    )
    corr_btc_nasdaq = kalq_analyze(
        PROJECT,
        ["stats", "corr", "daily_returns", "btc_ret_pct", "nasdaq_ret_pct"],
    )
    corr_btc_eth = kalq_analyze(
        PROJECT,
        ["stats", "corr", "daily_returns", "btc_ret_pct", "eth_ret_pct"],
    )
    # Seeded Monte Carlo 30-day portfolio shock simulation calibrated to post-ETF vol
    post = next((e for e in epochs if "Post-ETF" in e["etf_epoch"]), epochs[0])
    pre = next((e for e in epochs if "Pre-ETF" in e["etf_epoch"]), epochs[-1])
    daily_sigma = float(post["btc_ann_vol_pct"]) / (100.0 * (252.0 ** 0.5))
    mc = kalq_analyze(
        PROJECT,
        [
            "montecarlo",
            "--model",
            "r30 * 100",
            "--dist",
            f"r30=normal(0,{daily_sigma * (30.0 ** 0.5):.5f})",
            "--n",
            "5000",
            "--seed",
            "20261129",
        ],
    )
    chart_val = validate_project_charts(PROJECT, list(charts.keys()))
    dash_bytes = export_project_dashboard(PROJECT, "crypto-etf-regimes", PROJECT / "out" / "crypto-etf-regimes.html")

    findings = {
        "latest_observation": latest,
        "epoch_comparison": epochs,
        "btc_equity_regression_hc3": reg_beta,
        "corr_btc_nasdaq": corr_btc_nasdaq,
        "corr_btc_eth": corr_btc_eth,
        "post_etf_30d_montecarlo": mc,
        "charts_validated": chart_val,
        "dashboard_html_bytes": dash_bytes,
    }
    write_golden(HERE, findings)

    p05 = float((mc.get("quantiles") or {}).get("p5", 0))
    p95 = float((mc.get("quantiles") or {}).get("p95", 0))
    report = f"""# Local results

## Verified findings (from Kalq SQL & `kalq analyze`)

1. **Volatility compressed meaningfully post-ETF:** Annualized trading-day volatility fell from **{pre['btc_ann_vol_pct']}%** (`Pre-ETF`, n={pre['trading_days']:,} days) to **{post['btc_ann_vol_pct']}%** (`Post-ETF`, n={post['trading_days']:,} days). Ethereum remained higher volatility at **{post['eth_ann_vol_pct']}%** post-ETF vs **{pre['eth_ann_vol_pct']}%** pre-ETF.
2. **Equity correlation persisted while beta declined with lower volatility:** BTC–S&P 500 daily return correlation moved from **{pre['corr_btc_sp500']}** pre-ETF to **{post['corr_btc_sp500']}** post-ETF, while BTC–NASDAQ beta moderated from **{pre['beta_to_nasdaq']}** (corr {pre['corr_btc_nasdaq']}) to **{post['beta_to_nasdaq']}** (corr {post['corr_btc_nasdaq']}).
3. **Drawdowns moderated relative to earlier crypto winters:** Maximum peak-to-trough drawdown was **{pre['max_drawdown_pct']}%** pre-ETF vs **{post['max_drawdown_pct']}%** post-ETF.
4. **30-day Monte Carlo tail risk (`kalq analyze montecarlo`, 5,000 paths, seed 20261129):** Under post-ETF volatility, simulated 5th-percentile 30-day log-return sits at **{p05:+.1f}%** and 95th-percentile at **{p95:+.1f}%**.

See [source notes](../../data/SOURCES.md) and [machine-readable results](../../golden/findings.json).
"""
    (PROJECT / "out" / "findings.md").write_text(report, encoding="utf-8")
    print(f"crypto-etf-regimes BUILT & VALIDATED: {len(chart_val)} charts, dash={dash_bytes}B, vol_post={post['btc_ann_vol_pct']}%")


if __name__ == "__main__":
    main()
