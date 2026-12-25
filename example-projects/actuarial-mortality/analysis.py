"""Reference implementation: has European mortality returned to its pre-2020 trend?

Builds single-age period life tables from raw Eurostat deaths and population,
fits a Lee-Carter model per country and sex on 2005-2019, projects 2020-2024 with
a random walk with drift (plus Monte Carlo prediction intervals), and measures:
  * actual/expected (A/E) deaths by age band, 2022-2024
  * observed vs trend-projected life expectancy at birth and at 65
  * "years of mortality progress lost": the gap between observed and projected
    Lee-Carter period index k_t, expressed in years of pre-2020 drift
  * annual mortality improvement rates by age band, 2010-2019 vs 2019-2024

Reads kalq-project/data/raw/ (see fetch.py); writes golden/*.csv, golden/findings.json, charts/.
Deterministic (fixed seed). Exploratory original analysis, not peer-reviewed.
"""
from __future__ import annotations

import json
from pathlib import Path
import sys

import numpy as np
import pandas as pd
from scipy.stats import binomtest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE)  # kalq-project/data/raw (inside the Kalq project)
GOLD = HERE / "golden"
CHARTS = HERE / "charts"
SEED = 20261121
N_SIM = 1000

# EU27 + Switzerland + Norway, excluding populations < 1 million (CY, LU, MT)
# whose single-age rates are too noisy for a per-country Lee-Carter fit.
COUNTRIES = ["AT", "BE", "BG", "CH", "CZ", "DE", "DK", "EE", "EL", "ES", "FI", "FR", "HR",
             "HU", "IE", "IT", "LT", "LV", "NL", "NO", "PL", "PT", "RO", "SE", "SI", "SK"]
FIT = (2005, 2019)
YEARS = list(range(2005, 2025))
POST = [2022, 2023, 2024]
MAX_AGE = 90                       # ages 0..89 single, 90+ open
AGES = np.arange(MAX_AGE + 1)
BANDS = [(0, 14, "0-14"), (15, 44, "15-44"), (45, 64, "45-64"),
         (65, 74, "65-74"), (75, 84, "75-84"), (85, MAX_AGE, "85+")]
EAST = {"BG", "CZ", "EE", "HR", "HU", "LT", "LV", "PL", "RO", "SI", "SK"}


# --------------------------------------------------------------------- data
def age_num(a: str) -> float:
    if a == "Y_LT1":
        return 0
    if a == "Y_OPEN":
        return 999
    if a.startswith("Y") and a[1:].isdigit():
        return int(a[1:])
    return np.nan


def load_counts(path: Path) -> pd.DataFrame:
    d = pd.read_csv(path, usecols=["sex", "age", "geo", "TIME_PERIOD", "OBS_VALUE"])
    d = d[d.geo.isin(COUNTRIES)].rename(columns={"TIME_PERIOD": "year", "OBS_VALUE": "n"})
    d["x"] = d.age.map(age_num)
    d = d.dropna(subset=["x"])
    d["x"] = d.x.clip(upper=MAX_AGE).astype(int)          # 90..99 and open -> 90+
    return d.groupby(["geo", "sex", "year", "x"], as_index=False).n.sum()


def build_rates() -> pd.DataFrame:
    deaths = load_counts(RAW / "demo_magec.csv").rename(columns={"n": "D"})
    pop = load_counts(RAW / "demo_pjan.csv").rename(columns={"n": "P"})
    pop_next = pop.assign(year=pop.year - 1).rename(columns={"P": "P_next"})
    e = pop.merge(pop_next, on=["geo", "sex", "year", "x"])
    e["E"] = (e.P + e.P_next) / 2                          # mid-year exposure approximation
    m = deaths.merge(e[["geo", "sex", "year", "x", "E"]], on=["geo", "sex", "year", "x"])
    m = m[m.year.isin(YEARS)]
    # keep only complete country-sex-years (all 91 age cells present, positive exposure)
    ok = m.groupby(["geo", "sex", "year"]).x.transform("count") == len(AGES)
    m = m[ok & (m.E > 0)].copy()
    m["m"] = m.D / m.E
    return m


# --------------------------------------------------------------- life table
def a0_andreev_kingkade(m0: np.ndarray, male: bool) -> np.ndarray:
    """Andreev & Kingkade (2015) a0 from m0 (vectorised)."""
    if male:
        return np.where(m0 < 0.02300, 0.14929 - 1.99545 * m0,
                        np.where(m0 < 0.08307, 0.02832 + 3.26201 * m0, 0.29915))
    return np.where(m0 < 0.01724, 0.14903 - 2.05527 * m0,
                    np.where(m0 < 0.06891, 0.04667 + 3.88089 * m0, 0.31411))


def life_expectancy(mx: np.ndarray, male: bool, at: tuple[int, ...] = (0, 65)) -> np.ndarray:
    """Single-age period life table; mx shape (..., 91). Returns e_x for ages in `at`."""
    mx = np.clip(mx, 1e-9, None)
    ax = np.full(mx.shape, 0.5)
    ax[..., 0] = a0_andreev_kingkade(mx[..., 0], male)
    qx = mx / (1 + (1 - ax) * mx)
    qx = np.clip(qx, 0, 1)
    qx[..., -1] = 1.0
    lx = np.ones(mx.shape)
    lx[..., 1:] = np.cumprod(1 - qx[..., :-1], axis=-1)
    dx = lx * qx
    Lx = lx - (1 - ax) * dx
    Lx[..., -1] = lx[..., -1] / mx[..., -1]                # open interval
    Tx = np.flip(np.cumsum(np.flip(Lx, -1), -1), -1)
    return np.stack([Tx[..., a] / lx[..., a] for a in at], axis=-1)


# --------------------------------------------------------------- Lee-Carter
def fit_lee_carter(logm: np.ndarray):
    """logm: (ages, years). Returns a_x, b_x (sum 1), k_t (sum 0)."""
    a = logm.mean(axis=1)
    U, S, Vt = np.linalg.svd(logm - a[:, None], full_matrices=False)
    b, k = U[:, 0], S[0] * Vt[0]
    s = b.sum()
    b, k = b / s, k * s
    return a, b, k


def main() -> None:
    GOLD.mkdir(exist_ok=True)
    CHARTS.mkdir(exist_ok=True)
    rng = np.random.default_rng(SEED)
    m = build_rates()

    lt_rows, ae_rows, kt_rows, sim_rows, valid_rows = [], [], [], [], []
    for (geo, sex), g in m.groupby(["geo", "sex"]):
        male = sex == "M"
        D = g.pivot(index="x", columns="year", values="D").reindex(AGES)
        E = g.pivot(index="x", columns="year", values="E").reindex(AGES)
        fit_years = [y for y in range(FIT[0], FIT[1] + 1) if y in D.columns]
        if len(fit_years) < 12 or not all(y in D.columns for y in [2019] + POST):
            continue
        M = D / E
        # zero-death cells (children in small countries) would give log(0); use 0.5 deaths
        M_fit = D.clip(lower=0.5) / E

        # observed life tables
        for y in D.columns:
            e0, e65 = life_expectancy(M[y].to_numpy(), male)
            lt_rows.append({"geo": geo, "sex": sex, "year": int(y), "e0": e0, "e65": e65,
                            "deaths": float(D[y].sum()), "exposure": float(E[y].sum())})

        # Lee-Carter on fit window
        logm = np.log(M_fit[fit_years].to_numpy())
        a, b, k = fit_lee_carter(logm)
        # Lee-Miller jump-off: project from observed 2019 log rates, not the fitted ones
        jump = np.log(M_fit[fit_years[-1]].to_numpy())
        n = len(fit_years)
        drift = (k[-1] - k[0]) / (n - 1)
        sigma = np.std(np.diff(k) - drift, ddof=1)
        last = fit_years[-1]
        horizon = {y: y - last for y in range(last + 1, 2025)}

        for y, h in horizon.items():
            k_hat = k[-1] + drift * h
            m_hat = np.exp(jump + b * (k_hat - k[-1]))
            # implied k from observed rates: deaths-matching (Lee-Carter second stage)
            obs = M[y].to_numpy()
            k_obs = solve_k(jump - b * k[-1], b, D[y].to_numpy(), E[y].to_numpy(), k0=k[-1])
            kt_rows.append({"geo": geo, "sex": sex, "year": y, "k_forecast": k_hat, "k_observed": k_obs,
                            "drift": drift, "sigma": sigma,
                            "years_progress_lost": (k_obs - k_hat) / -drift if drift < 0 else np.nan})
            e0h, e65h = life_expectancy(m_hat, male)
            e0o, e65o = life_expectancy(obs, male)
            exp_deaths = m_hat * E[y].to_numpy()
            for lo, hi, lab in BANDS:
                sl = slice(lo, hi + 1)
                ae_rows.append({"geo": geo, "sex": sex, "year": y, "band": lab,
                                "actual": float(D[y].to_numpy()[sl].sum()),
                                "expected": float(exp_deaths[sl].sum())})
            # Monte Carlo prediction interval for e0/e65 (k random walk + drift uncertainty)
            if y in POST:
                se_drift = sigma / np.sqrt(n - 1)
                d_sim = drift + se_drift * rng.standard_normal(N_SIM)
                k_sim = k[-1] + d_sim * h + sigma * np.sqrt(h) * rng.standard_normal(N_SIM)
                e_sim = life_expectancy(np.exp(jump[None, :] + b[None, :] * (k_sim[:, None] - k[-1])), male)
                sim_rows.append({"geo": geo, "sex": sex, "year": y,
                                 "e0_obs": e0o, "e0_proj": e0h,
                                 "e0_pi05": np.percentile(e_sim[:, 0], 5), "e0_pi95": np.percentile(e_sim[:, 0], 95),
                                 "e65_obs": e65o, "e65_proj": e65h,
                                 "e65_pi05": np.percentile(e_sim[:, 1], 5), "e65_pi95": np.percentile(e_sim[:, 1], 95),
                                 "e0_below_pi": bool(e0o < np.percentile(e_sim[:, 0], 5)),
                                 "e65_below_pi": bool(e65o < np.percentile(e_sim[:, 1], 5))})

    lt = pd.DataFrame(lt_rows)
    ae = pd.DataFrame(ae_rows)
    kt = pd.DataFrame(kt_rows)
    sim = pd.DataFrame(sim_rows)
    countries_used = sorted(lt.geo.unique())

    # ----------------------------------------------- validation vs Eurostat
    off = pd.read_csv(RAW / "demo_mlexpec.csv", usecols=["sex", "age", "geo", "TIME_PERIOD", "OBS_VALUE"])
    off = off[off.age == "Y_LT1"].rename(columns={"TIME_PERIOD": "year", "OBS_VALUE": "e0_eurostat"})
    val = lt.merge(off[["geo", "sex", "year", "e0_eurostat"]], on=["geo", "sex", "year"])
    val["diff"] = val.e0 - val.e0_eurostat

    # ------------------------------------------------------------ A/E tables
    ae_post = ae[ae.year.isin(POST)]
    ae_band = (ae_post.groupby(["year", "band", "sex"])[["actual", "expected"]].sum().reset_index())
    ae_band["ae"] = ae_band.actual / ae_band.expected
    # Poisson CI on the pooled actual count (expected treated as fixed)
    ae_band["ae_lo"] = (ae_band.actual - 1.96 * np.sqrt(ae_band.actual)) / ae_band.expected
    ae_band["ae_hi"] = (ae_band.actual + 1.96 * np.sqrt(ae_band.actual)) / ae_band.expected
    band_order = {lab: i for i, (_, _, lab) in enumerate(BANDS)}
    ae_band = ae_band.sort_values(["year", "sex", "band"], key=lambda s: s.map(band_order) if s.name == "band" else s)

    ae_country = (ae[ae.year == 2024].groupby(["geo", "band"])[["actual", "expected"]].sum().reset_index())
    ae_country["ae"] = ae_country.actual / ae_country.expected
    ae_country_w = ae_country.pivot(index="geo", columns="band", values="ae")[[b[2] for b in BANDS]]
    tot24 = ae[ae.year == 2024].groupby("geo")[["actual", "expected"]].sum()
    ae_country_w["all_ages"] = tot24.actual / tot24.expected
    ae_country_w["bloc"] = ["East" if g in EAST else "West" for g in ae_country_w.index]
    ae_country_w = ae_country_w.reset_index().sort_values("all_ages", ascending=False)

    # bootstrap over countries: CI for the pooled 2024 A/E by band (country = resampling unit)
    cb = ae[ae.year == 2024].groupby(["geo", "band"])[["actual", "expected"]].sum()
    geos = np.array(countries_used)
    boot = {lab: [] for _, _, lab in BANDS}
    for _ in range(2000):
        pick = rng.choice(geos, len(geos))
        sub = cb.loc[pd.IndexSlice[pick, :], :].groupby(level="band").sum()
        for lab in boot:
            boot[lab].append(sub.loc[lab, "actual"] / sub.loc[lab, "expected"])
    boot_tab = pd.DataFrame({"band": list(boot), "ae_2024_pooled": [
        cb.xs(lab, level="band").actual.sum() / cb.xs(lab, level="band").expected.sum() for lab in boot],
        "boot_lo": [np.percentile(v, 2.5) for v in boot.values()],
        "boot_hi": [np.percentile(v, 97.5) for v in boot.values()]})

    # ---------------------------------------- improvement rates by age band
    agg = m.assign(band=pd.cut(m.x, [-1] + [b[1] for b in BANDS], labels=[b[2] for b in BANDS]))
    # direct age-standardisation within band would be better; crude band rates are
    # used here but computed on a fixed 2019 age mix inside each band (indirect weights)
    w2019 = agg[agg.year == 2019].groupby(["geo", "sex", "x"]).E.sum().rename("w")
    agg = agg.merge(w2019, on=["geo", "sex", "x"])
    agg["d_std"] = agg.m * agg.w
    std = agg.groupby(["sex", "band", "year"], observed=True)[["d_std", "w"]].sum()
    std["m_std"] = std.d_std / std.w
    std = std.reset_index()
    imp_rows = []
    for (sex, band), s in std.groupby(["sex", "band"], observed=True):
        s = s.set_index("year").m_std
        pre = -np.polyfit(np.arange(2010, 2020), np.log(s.loc[2010:2019]), 1)[0]
        post = -(np.log(s.loc[2024]) - np.log(s.loc[2019])) / 5
        imp_rows.append({"sex": sex, "band": band, "improvement_2010_2019": pre,
                         "improvement_2019_2024": post, "difference": post - pre})
    imp = pd.DataFrame(imp_rows)

    # pooled-European life expectancy (all countries used, exposure-weighted rates)
    pooled = m.groupby(["sex", "year", "x"])[["D", "E"]].sum().reset_index()
    pooled["m"] = pooled.D / pooled.E
    pl_rows = []
    for (sex, y), s in pooled.groupby(["sex", "year"]):
        e0, e65 = life_expectancy(s.sort_values("x").m.to_numpy(), sex == "M")
        pl_rows.append({"sex": sex, "year": y, "e0": e0, "e65": e65})
    pooled_lt = pd.DataFrame(pl_rows)

    # ------------------------------------------------------- write golden
    lt.round(4).to_csv(GOLD / "life_expectancy_by_country.csv", index=False)
    pooled_lt.round(4).to_csv(GOLD / "pooled_europe_life_expectancy.csv", index=False)
    ae_band.round(5).to_csv(GOLD / "ae_by_age_band_pooled.csv", index=False)
    ae_country_w.round(4).to_csv(GOLD / "ae_2024_by_country.csv", index=False)
    boot_tab.round(5).to_csv(GOLD / "ae_2024_bootstrap_ci.csv", index=False)
    kt.round(5).to_csv(GOLD / "lee_carter_kt_gap.csv", index=False)
    sim.round(4).to_csv(GOLD / "e0_vs_trend_prediction_intervals.csv", index=False)
    imp.round(6).to_csv(GOLD / "improvement_rates_by_band.csv", index=False)
    val.round(4).to_csv(GOLD / "validation_vs_eurostat_e0.csv", index=False)

    k24 = kt[kt.year == 2024]
    s24 = sim[sim.year == 2024]
    s24 = s24.assign(gap_e0=s24.e0_obs - s24.e0_proj, gap_e65=s24.e65_obs - s24.e65_proj)
    abt = ae_band.set_index(["year", "sex", "band"]).ae
    pt = pooled_lt.set_index(["sex", "year"])
    f = {
        "meta": {"countries": countries_used, "fit_window": FIT, "post_years": POST,
                 "max_age_open": MAX_AGE, "n_sim": N_SIM, "seed": SEED,
                 "label": "exploratory original analysis, not peer-reviewed"},
        "n_countries": len(countries_used),
        "validation_e0_mean_abs_diff_vs_eurostat": float(val["diff"].abs().mean()),
        "validation_e0_max_abs_diff_vs_eurostat": float(val["diff"].abs().max()),
        "pooled_e0_2019": {s: float(pt.loc[(s, 2019), "e0"]) for s in "FM"},
        "pooled_e0_2021": {s: float(pt.loc[(s, 2021), "e0"]) for s in "FM"},
        "pooled_e0_2024": {s: float(pt.loc[(s, 2024), "e0"]) for s in "FM"},
        "pooled_e65_2024_minus_2019": {s: float(pt.loc[(s, 2024), "e65"] - pt.loc[(s, 2019), "e65"]) for s in "FM"},
        "ae_pooled_all_bands_2024": float(ae[ae.year == 2024].actual.sum() / ae[ae.year == 2024].expected.sum()),
        "ae_pooled_all_bands_2022": float(ae[ae.year == 2022].actual.sum() / ae[ae.year == 2022].expected.sum()),
        "ae_2024_by_band_F": {b[2]: float(abt.loc[(2024, "F", b[2])]) for b in BANDS},
        "ae_2024_by_band_M": {b[2]: float(abt.loc[(2024, "M", b[2])]) for b in BANDS},
        "ae_2024_bootstrap": {r.band: [float(r.ae_2024_pooled), float(r.boot_lo), float(r.boot_hi)]
                              for r in boot_tab.itertuples()},
        "median_years_progress_lost_2024": {s: float(k24[k24.sex == s].years_progress_lost.median()) for s in "FM"},
        "median_years_progress_lost_2022": {s: float(kt[(kt.year == 2022) & (kt.sex == s)].years_progress_lost.median()) for s in "FM"},
        "median_e0_gap_vs_trend_2024": {s: float(s24[s24.sex == s].gap_e0.median()) for s in "FM"},
        "median_e65_gap_vs_trend_2024": {s: float(s24[s24.sex == s].gap_e65.median()) for s in "FM"},
        "share_country_sex_e0_gap_negative_2024": float((s24.gap_e0 < 0).mean()),
        "sign_test_p_e0_gap_2024": float(binomtest(int((s24.gap_e0 < 0).sum()), len(s24), 0.5).pvalue),
        "n_country_sex_2024": int(len(s24)),
        "share_country_sex_e0_below_90pi_2024": float(s24.e0_below_pi.mean()),
        "share_country_sex_e65_below_90pi_2024": float(s24.e65_below_pi.mean()),
        "median_e0_gap_2024_east": float(s24[s24.geo.isin(EAST)].gap_e0.median()),
        "median_e0_gap_2024_west": float(s24[~s24.geo.isin(EAST)].gap_e0.median()),
        "countries_ae_2024_gt_1_05": ae_country_w[ae_country_w.all_ages > 1.05].geo.tolist(),
        "countries_ae_2024_lt_1_00": ae_country_w[ae_country_w.all_ages < 1.00].geo.tolist(),
        "improvement_rates": {f"{r.sex}_{r.band}": [round(r.improvement_2010_2019, 6), round(r.improvement_2019_2024, 6)]
                              for r in imp.itertuples()},
    }
    f = json.loads(json.dumps(f, default=float))
    (GOLD / "findings.json").write_text(json.dumps(f, indent=2))
    make_charts(lt, pooled_lt, ae_band, M_all=m)
    print(json.dumps(f, indent=2))


def solve_k(a: np.ndarray, b: np.ndarray, D: np.ndarray, E: np.ndarray, k0: float = 0.0) -> float:
    """Find k such that sum(E * exp(a + b k)) = sum(D)  (Newton iterations)."""
    k, target = k0, D.sum()
    for _ in range(50):
        mm = np.exp(a + b * k)
        f = (E * mm).sum() - target
        fp = (E * mm * b).sum()
        step = np.clip(f / fp, -5, 5)
        k -= step
        if abs(step) < 1e-10:
            break
    return k


def make_charts(lt, pooled_lt, ae_band, M_all) -> None:
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib.animation import FuncAnimation, PillowWriter

    fig, ax = plt.subplots(figsize=(6.5, 4))
    for sex, c in [("F", "#8e44ad"), ("M", "#16a085")]:
        s = pooled_lt[pooled_lt.sex == sex]
        ax.plot(s.year, s.e0, marker="o", ms=3, color=c, label={"F": "Females", "M": "Males"}[sex])
    ax.axvspan(2019.5, 2021.5, color="#ddd", alpha=.6)
    ax.set(title="Pooled Europe (25 countries): period life expectancy at birth", ylabel="years")
    ax.legend(frameon=False)
    fig.tight_layout(); fig.savefig(CHARTS / "pooled_e0.png", dpi=120); plt.close(fig)

    fig, ax = plt.subplots(figsize=(7, 4))
    bands = [b[2] for b in BANDS]
    xs = np.arange(len(bands))
    for i, (y, sex) in enumerate([(2022, "F"), (2022, "M"), (2024, "F"), (2024, "M")]):
        s = ae_band[(ae_band.year == y) & (ae_band.sex == sex)].set_index("band").reindex(bands)
        ax.bar(xs + (i - 1.5) * .2, s.ae, width=.2, label=f"{y} {sex}")
    ax.axhline(1, color="k", lw=.8)
    ax.set_xticks(xs, bands)
    ax.set(ylim=(0.8, 1.25), ylabel="Actual / Lee-Carter expected deaths",
           title="Deaths vs pre-2020 trend, pooled 25 countries")
    ax.legend(frameon=False, fontsize=8, ncol=2)
    fig.tight_layout(); fig.savefig(CHARTS / "ae_by_band.png", dpi=120); plt.close(fig)

    # animated: age-specific log mortality curve, pooled, 2005..2024
    pooled = M_all.groupby(["year", "x"])[["D", "E"]].sum().reset_index()
    pooled["m"] = pooled.D / pooled.E
    years = sorted(pooled.year.unique())
    ref = pooled[pooled.year == 2019].set_index("x").m
    fig, ax = plt.subplots(figsize=(6, 4))

    def draw(i):
        ax.clear()
        s = pooled[pooled.year == years[i]].set_index("x").m
        ax.plot(ref.index, ref / ref, color="#999", lw=.8)
        ax.plot(s.index, s / ref, color="#c0392b")
        ax.set(ylim=(0.6, 1.5), xlabel="age", ylabel="m(x, year) / m(x, 2019)",
               title=f"Age-specific mortality relative to 2019: {years[i]}")

    FuncAnimation(fig, draw, frames=len(years)).save(
        CHARTS / "animated_mortality_ratio.gif", writer=PillowWriter(fps=2), dpi=80)
    plt.close(fig)


if __name__ == "__main__":
    main()
