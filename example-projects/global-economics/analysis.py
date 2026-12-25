"""Reference implementation: the interest-burden shock of the 2022-2024 rate cycle
and subsequent growth, by income group.

Reads kalq-project/data/raw/ (see fetch.py), writes golden/*.csv, golden/findings.json and charts/.
Deterministic (fixed RNG seed). Light compute: a few seconds on a laptop.

Exploratory original analysis, not peer-reviewed.
"""
from __future__ import annotations

import json
from pathlib import Path
import sys

import numpy as np
import pandas as pd
import statsmodels.formula.api as smf

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
GOLD = HERE / "golden"
CHARTS = HERE / "charts"
SEED = 20261121
N_BOOT = 2000
N_PERM = 2000

PRE_HIKE = (2019, 2021)      # baseline interest burden window
SHOCK_YEAR = 2023            # interest burden after the hikes (best 2023/24 coverage)
BASE_GROWTH = (2015, 2019)   # pre-pandemic trend growth window
POST_GROWTH = (2024, 2025)   # subsequent growth window (after the shock year)
INCOME_ORDER = ["Low income", "Lower middle income", "Upper middle income", "High income"]


def load() -> tuple[pd.DataFrame, pd.DataFrame]:
    wdi = pd.read_csv(RAW / "wdi_long.csv")
    meta = pd.read_csv(RAW / "wb_countries.csv")
    meta = meta[meta.region != "Aggregates"].copy()
    wdi = wdi[wdi.iso3.isin(meta.iso3)]
    return wdi, meta


def window_mean(wide: pd.DataFrame, ind: str, lo: int, hi: int, min_obs: int = 1) -> pd.Series:
    sub = wide.loc[:, (ind, slice(None))]
    sub.columns = sub.columns.droplevel(0)
    cols = [y for y in sub.columns if lo <= y <= hi]
    s = sub[cols]
    return s.mean(axis=1).where(s.notna().sum(axis=1) >= min_obs)


def main() -> None:
    GOLD.mkdir(exist_ok=True)
    CHARTS.mkdir(exist_ok=True)
    rng = np.random.default_rng(SEED)
    wdi, meta = load()

    # ---------------------------------------------------------------- 1. panel
    panel = wdi.pivot_table(index=["iso3", "year"], columns="indicator", values="value").reset_index()
    panel = panel.merge(meta[["iso3", "name", "region", "income_group"]], on="iso3", how="inner")
    # cross-table formula: interest as % of GDP = interest % revenue * revenue % GDP / 100
    panel["int_gdp"] = panel["int_rev"] * panel["rev_gdp"] / 100

    # ------------------------------------------- 2. income-group trajectories
    traj = (panel[panel.year.between(2010, 2024)]
            .groupby(["income_group", "year"])
            .agg(n_countries=("int_rev", "count"),
                 median_int_rev=("int_rev", "median"),
                 mean_int_rev=("int_rev", "mean"),
                 share_over_10pct=("int_rev", lambda s: float((s.dropna() > 10).mean()) if s.notna().any() else np.nan),
                 median_gdp_growth=("gdp_growth", "median"))
            .reset_index())
    traj = traj[traj.income_group.isin(INCOME_ORDER)]
    traj.round(4).to_csv(GOLD / "income_group_trajectories.csv", index=False)

    # GDP-weighted world interest burden (SUMPRODUCT / SUMIFS style)
    # balanced panel: only countries observed in every year 2015-2023, so the
    # weighted series is not driven by countries entering/leaving the sample
    w = panel[panel.year.between(2015, 2023)].dropna(subset=["int_rev", "gdp_usd"])
    full = w.groupby("iso3").year.nunique()
    w = w[w.iso3.isin(full[full == 9].index)]
    world = (w.assign(wx=w.int_rev * w.gdp_usd).groupby("year")
             .agg(wx=("wx", "sum"), wsum=("gdp_usd", "sum"), n=("iso3", "count")))
    world["gdp_weighted_int_rev"] = world.wx / world.wsum
    world = world.loc[2015:2023, ["n", "gdp_weighted_int_rev"]].reset_index()
    world.round(4).to_csv(GOLD / "world_weighted_interest_burden.csv", index=False)

    # ------------------------------------------------ 3. country cross-section
    wide = panel.set_index(["iso3", "year"]).drop(columns=["name", "region", "income_group"]).unstack("year")
    cs = pd.DataFrame(index=wide.index)
    cs["int_rev_pre"] = window_mean(wide, "int_rev", *PRE_HIKE, min_obs=2)
    cs["int_rev_shock"] = wide[("int_rev", SHOCK_YEAR)]
    cs["d_int_rev"] = cs.int_rev_shock - cs.int_rev_pre
    cs["int_gdp_pre"] = window_mean(wide, "int_gdp", *PRE_HIKE, min_obs=2)
    cs["d_int_gdp"] = wide[("int_gdp", SHOCK_YEAR)] - cs.int_gdp_pre
    cs["g_base"] = window_mean(wide, "gdppc_growth", *BASE_GROWTH, min_obs=4)
    cs["g_post"] = window_mean(wide, "gdppc_growth", *POST_GROWTH, min_obs=2)
    cs["g_gap"] = cs.g_post - cs.g_base
    cs["cpi_2223"] = window_mean(wide, "cpi", 2022, 2023, min_obs=2)
    cs["gfcf_base"] = window_mean(wide, "gfcf_gdp", *BASE_GROWTH, min_obs=4)
    cs["gfcf_post"] = window_mean(wide, "gfcf_gdp", 2023, 2024, min_obs=1)
    cs["d_gfcf"] = cs.gfcf_post - cs.gfcf_base
    cs["ext_ds_pre"] = window_mean(wide, "ext_ds_gni", *PRE_HIKE, min_obs=2)
    cs["d_ext_ds"] = wide[("ext_ds_gni", SHOCK_YEAR)] - cs.ext_ds_pre
    cs = cs.reset_index().merge(meta[["iso3", "name", "region", "income_group"]], on="iso3")
    cs["lmic"] = cs.income_group.isin(["Low income", "Lower middle income"]).astype(int)
    cs["hic"] = (cs.income_group == "High income").astype(int)
    cs.round(4).to_csv(GOLD / "country_cross_section.csv", index=False)

    core = cs.dropna(subset=["d_int_rev", "g_gap", "int_rev_pre", "cpi_2223"]).copy()
    # winsorise inflation at 1/99 pct to limit hyperinflation leverage
    lo, hi = core.cpi_2223.quantile([0.01, 0.99])
    core["cpi_w"] = core.cpi_2223.clip(lo, hi)

    # ----------------------------------------------------------- 4. regressions
    models = {
        "m1_simple": "g_gap ~ d_int_rev",
        "m2_controls": "g_gap ~ d_int_rev + int_rev_pre + cpi_w + C(income_group)",
        "m3_interaction": "g_gap ~ d_int_rev * lmic + int_rev_pre + cpi_w",
    }
    reg_rows, fits = [], {}
    for name, f in models.items():
        fit = smf.ols(f, data=core).fit(cov_type="HC3")
        fits[name] = fit
        for term in fit.params.index:
            reg_rows.append({"model": name, "term": term, "coef": fit.params[term],
                             "se_hc3": fit.bse[term], "p": fit.pvalues[term],
                             "n": int(fit.nobs), "r2": fit.rsquared})
    # robustness: Huber robust regression and dropping the Sri Lanka default outlier
    import statsmodels.api as sm
    rlm = smf.rlm(models["m2_controls"], data=core, M=sm.robust.norms.HuberT()).fit()
    for term in rlm.params.index:
        reg_rows.append({"model": "m4_huber_rlm", "term": term, "coef": rlm.params[term],
                         "se_hc3": rlm.bse[term], "p": rlm.pvalues[term], "n": int(rlm.nobs), "r2": np.nan})
    fit_nolka = smf.ols(models["m2_controls"], data=core[core.iso3 != "LKA"]).fit(cov_type="HC3")
    fits["m5_no_lka"] = fit_nolka
    fits["m4_huber_rlm"] = rlm
    for term in fit_nolka.params.index:
        reg_rows.append({"model": "m5_no_lka", "term": term, "coef": fit_nolka.params[term],
                         "se_hc3": fit_nolka.bse[term], "p": fit_nolka.pvalues[term],
                         "n": int(fit_nolka.nobs), "r2": fit_nolka.rsquared})
    pd.DataFrame(reg_rows).round(6).to_csv(GOLD / "regressions.csv", index=False)

    # crowding-out channel: did investment fall where interest burden rose?
    inv = cs.dropna(subset=["d_int_rev", "d_gfcf", "int_rev_pre"])
    fit_inv = smf.ols("d_gfcf ~ d_int_rev + int_rev_pre + C(income_group)", data=inv).fit(cov_type="HC3")

    # external debt service (LMIC-only, better coverage than fiscal data)
    ext = cs.dropna(subset=["d_ext_ds", "g_gap", "ext_ds_pre"])
    fit_ext = smf.ols("g_gap ~ d_ext_ds + ext_ds_pre + C(income_group)", data=ext).fit(cov_type="HC3")

    # ------------------------------------------- 5. bootstrap slopes per group
    groups = {"LMIC (low + lower-middle)": core[core.lmic == 1],
              "UMIC": core[core.income_group == "Upper middle income"],
              "HIC": core[core.hic == 1],
              "All": core}
    boot_rows = []
    boot_store = {}
    for g, df in groups.items():
        x, y = df.d_int_rev.to_numpy(), df.g_gap.to_numpy()
        n = len(df)
        slope = np.polyfit(x, y, 1)[0]
        bs = np.empty(N_BOOT)
        for b in range(N_BOOT):
            idx = rng.integers(0, n, n)
            xb, yb = x[idx], y[idx]
            bs[b] = np.polyfit(xb, yb, 1)[0] if xb.std() > 0 else np.nan
        bs = bs[~np.isnan(bs)]
        boot_store[g] = bs
        boot_rows.append({"group": g, "n": n, "slope": slope,
                          "boot_ci_lo": np.percentile(bs, 2.5), "boot_ci_hi": np.percentile(bs, 97.5),
                          "share_boot_negative": float((bs < 0).mean()),
                          "median_d_int_rev": float(np.median(x)),
                          "median_g_gap": float(np.median(y))})
    boot = pd.DataFrame(boot_rows)

    # permutation test of the LMIC-vs-HIC slope difference
    def slope(df):
        return np.polyfit(df.d_int_rev, df.g_gap, 1)[0]
    two = core[(core.lmic == 1) | (core.hic == 1)].copy()
    obs_diff = slope(two[two.lmic == 1]) - slope(two[two.hic == 1])
    labels = two.lmic.to_numpy()
    perm = np.empty(N_PERM)
    for i in range(N_PERM):
        lab = rng.permutation(labels)
        perm[i] = slope(two[lab == 1]) - slope(two[lab == 0])
    p_perm = float((np.abs(perm) >= abs(obs_diff)).mean())
    boot.round(5).to_csv(GOLD / "bootstrap_slopes.csv", index=False)

    # ------------------- 6. Monte Carlo: implied growth cost of the shock, by group
    # Draw slope from the group's bootstrap and the shock from the group's empirical
    # d_int_rev distribution; growth cost = slope * shock (pp per year, per capita).
    mc_rows = []
    for g in ["LMIC (low + lower-middle)", "UMIC", "HIC"]:
        bs = boot_store[g]
        shocks = groups[g].d_int_rev.to_numpy()
        draws = rng.choice(bs, 20000) * rng.choice(shocks, 20000)
        mc_rows.append({"group": g, "mean_pp": draws.mean(), "p05_pp": np.percentile(draws, 5),
                        "p50_pp": np.percentile(draws, 50), "p95_pp": np.percentile(draws, 95),
                        "prob_cost_gt_0_5pp": float((draws < -0.5).mean())})
    mc = pd.DataFrame(mc_rows)
    mc.round(5).to_csv(GOLD / "monte_carlo_growth_cost.csv", index=False)

    # ------------------------------------------------ 7. group summary table
    summ = (core.groupby("income_group")
            .agg(n=("iso3", "count"),
                 median_int_rev_pre=("int_rev_pre", "median"),
                 median_int_rev_2023=("int_rev_shock", "median"),
                 median_d_int_rev=("d_int_rev", "median"),
                 share_d_gt_2pp=("d_int_rev", lambda s: float((s > 2).mean())),
                 median_g_base=("g_base", "median"),
                 median_g_post=("g_post", "median"),
                 median_g_gap=("g_gap", "median"))
            .reindex(INCOME_ORDER).reset_index())
    summ.round(4).to_csv(GOLD / "income_group_summary.csv", index=False)

    # top movers (for the narrative + a chart label set)
    movers = core.nlargest(15, "d_int_rev")[["iso3", "name", "income_group", "int_rev_pre",
                                             "int_rev_shock", "d_int_rev", "g_gap"]]
    movers.round(3).to_csv(GOLD / "top15_interest_burden_increase.csv", index=False)

    # FRED context: the rate cycle itself
    ff = pd.read_csv(RAW / "fred_FEDFUNDS.csv")
    ff.columns = ["date", "fedfunds"]
    ff["date"] = pd.to_datetime(ff.date)
    ff_annual = ff.groupby(ff.date.dt.year).fedfunds.mean()

    # ---------------------------------------------------------------- findings
    m2, m3 = fits["m2_controls"], fits["m3_interaction"]
    b_l = boot.set_index("group")
    f = {
        "meta": {"pre_hike_window": PRE_HIKE, "shock_year": SHOCK_YEAR,
                 "base_growth_window": BASE_GROWTH, "post_growth_window": POST_GROWTH,
                 "seed": SEED, "n_boot": N_BOOT, "n_perm": N_PERM,
                 "label": "exploratory original analysis, not peer-reviewed"},
        "n_countries_core": int(len(core)),
        "fedfunds_avg_2021": round(float(ff_annual.loc[2021]), 4),
        "fedfunds_avg_2023": round(float(ff_annual.loc[2023]), 4),
        "world_gdp_weighted_int_rev_2021_balanced": float(world.set_index("year").loc[2021, "gdp_weighted_int_rev"]),
        "world_gdp_weighted_int_rev_2023_balanced": float(world.set_index("year").loc[2023, "gdp_weighted_int_rev"]),
        "median_d_int_rev_all": float(core.d_int_rev.median()),
        "share_countries_d_int_rev_positive": float((core.d_int_rev > 0).mean()),
        "median_d_int_rev_by_group": summ.set_index("income_group").median_d_int_rev.round(4).dropna().to_dict(),
        "median_int_rev_2023_by_group": summ.set_index("income_group").median_int_rev_2023.round(4).dropna().to_dict(),
        "median_g_gap_by_group": summ.set_index("income_group").median_g_gap.round(4).dropna().to_dict(),
        "m1_slope": float(fits["m1_simple"].params["d_int_rev"]),
        "m1_p": float(fits["m1_simple"].pvalues["d_int_rev"]),
        "m2_slope_d_int_rev": float(m2.params["d_int_rev"]),
        "m2_se_d_int_rev": float(m2.bse["d_int_rev"]),
        "m2_p_d_int_rev": float(m2.pvalues["d_int_rev"]),
        "m2_r2": float(m2.rsquared),
        "m4_huber_slope_d_int_rev": float(fits["m4_huber_rlm"].params["d_int_rev"]),
        "m4_huber_p_d_int_rev": float(fits["m4_huber_rlm"].pvalues["d_int_rev"]),
        "m5_no_lka_slope_d_int_rev": float(fits["m5_no_lka"].params["d_int_rev"]),
        "m5_no_lka_p_d_int_rev": float(fits["m5_no_lka"].pvalues["d_int_rev"]),
        "share_over_10pct_2023_by_group": traj[traj.year == 2023].set_index("income_group").share_over_10pct.round(4).to_dict(),
        "world_balanced_panel_n": int(world.n.iloc[0]),
        "m3_slope_hic_umic": float(m3.params["d_int_rev"]),
        "m3_extra_slope_lmic": float(m3.params["d_int_rev:lmic"]),
        "m3_p_interaction": float(m3.pvalues["d_int_rev:lmic"]),
        "boot_slope_lmic": float(b_l.loc["LMIC (low + lower-middle)", "slope"]),
        "boot_ci_lmic": [float(b_l.loc["LMIC (low + lower-middle)", "boot_ci_lo"]),
                         float(b_l.loc["LMIC (low + lower-middle)", "boot_ci_hi"])],
        "boot_slope_hic": float(b_l.loc["HIC", "slope"]),
        "boot_ci_hic": [float(b_l.loc["HIC", "boot_ci_lo"]), float(b_l.loc["HIC", "boot_ci_hi"])],
        "perm_slope_diff_lmic_minus_hic": float(obs_diff),
        "perm_p_value": p_perm,
        "investment_slope_d_gfcf_on_d_int_rev": float(fit_inv.params["d_int_rev"]),
        "investment_p": float(fit_inv.pvalues["d_int_rev"]),
        "investment_n": int(fit_inv.nobs),
        "ext_debt_service_slope": float(fit_ext.params["d_ext_ds"]),
        "ext_debt_service_p": float(fit_ext.pvalues["d_ext_ds"]),
        "ext_debt_service_n": int(fit_ext.nobs),
        "mc_growth_cost_p50_pp": mc.set_index("group").p50_pp.round(5).to_dict(),
        "mc_growth_cost_mean_pp": mc.set_index("group").mean_pp.round(5).to_dict(),
    }
    f = json.loads(json.dumps(f, default=float))
    (GOLD / "findings.json").write_text(json.dumps(f, indent=2))

    make_charts(panel, core, traj)
    print(json.dumps(f, indent=2))


def make_charts(panel: pd.DataFrame, core: pd.DataFrame, traj: pd.DataFrame) -> None:
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib.animation import FuncAnimation, PillowWriter

    colors = dict(zip(INCOME_ORDER, ["#c0392b", "#e67e22", "#2980b9", "#27ae60"]))

    fig, ax = plt.subplots(figsize=(7, 4.2))
    for g in INCOME_ORDER:
        t = traj[traj.income_group == g]
        ax.plot(t.year, t.median_int_rev, marker="o", ms=3, label=g, color=colors[g])
    ax.set(title="Median government interest payments, % of revenue", xlabel="", ylabel="%")
    ax.legend(frameon=False, fontsize=8)
    fig.tight_layout(); fig.savefig(CHARTS / "interest_burden_by_income_group.png", dpi=120); plt.close(fig)

    fig, ax = plt.subplots(figsize=(6.5, 4.5))
    for g in INCOME_ORDER:
        d = core[core.income_group == g]
        ax.scatter(d.d_int_rev, d.g_gap, s=18, alpha=.75, color=colors[g], label=g)
    ax.axhline(0, color="#999", lw=.6); ax.axvline(0, color="#999", lw=.6)
    ax.set(xlabel=f"Change in interest/revenue, {SHOCK_YEAR} vs {PRE_HIKE[0]}-{PRE_HIKE[1]} (pp)",
           ylabel=f"GDP pc growth {POST_GROWTH[0]}-{POST_GROWTH[1]} minus {BASE_GROWTH[0]}-{BASE_GROWTH[1]} (pp)",
           title="Interest-burden shock vs subsequent growth gap")
    ax.legend(frameon=False, fontsize=7)
    fig.tight_layout(); fig.savefig(CHARTS / "shock_vs_growth_gap.png", dpi=120); plt.close(fig)

    # animated time chart: interest burden vs growth, one frame per year
    years = list(range(2015, 2025))
    sub = panel[panel.year.isin(years)].dropna(subset=["int_rev", "gdp_growth"])
    fig, ax = plt.subplots(figsize=(6, 4.2))

    def draw(i):
        ax.clear()
        d = sub[sub.year == years[i]]
        for g in INCOME_ORDER:
            dd = d[d.income_group == g]
            ax.scatter(dd.int_rev, dd.gdp_growth.clip(-15, 15), s=16, alpha=.7, color=colors[g], label=g)
        ax.set(xlim=(0, 60), ylim=(-15, 15), xlabel="Interest payments, % of revenue",
               ylabel="Real GDP growth, % (clipped)", title=f"{years[i]}")
        ax.legend(frameon=False, fontsize=7, loc="lower right")

    anim = FuncAnimation(fig, draw, frames=len(years))
    anim.save(CHARTS / "animated_interest_vs_growth.gif", writer=PillowWriter(fps=1.5), dpi=80)
    plt.close(fig)


if __name__ == "__main__":
    main()
