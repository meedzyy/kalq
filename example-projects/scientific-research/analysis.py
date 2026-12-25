"""Reference analysis: Gutenberg-Richter b-values and Omori-Utsu aftershock decay of
great (M>=7.5) earthquakes 2000-2025 in the USGS ComCat catalogue, by tectonic region,
including the 2025-07-29 M8.8 Kamchatka sequence.

Inputs : kalq-project/data/raw/quakes.parquet   (from fetch.py)
Outputs: kalq-project/data/regions.csv (region rectangles lookup table, small, versioned)
         golden/*.csv, golden/findings.json

All numerics are deterministic (no RNG except a seeded bootstrap).
"""
from __future__ import annotations

import json
from pathlib import Path
import sys

import numpy as np
import pandas as pd
from scipy import optimize, stats

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import data_dir, raw_dir  # noqa: E402

RAW = raw_dir(HERE) / "quakes.parquet"  # kalq-project/data/raw (inside the Kalq project)
GOLD = HERE / "golden"
GOLD.mkdir(exist_ok=True)

DM = 0.1             # magnitude bin width
OMORI_START_DAYS = 1.0  # skip first day: short-term aftershock incompleteness (Kagan 2004)
MC_GLOBAL = 4.5      # nominal global completeness floor used for non-regional work
DATA_END = pd.Timestamp("2026-11-20", tz="UTC")

# Region lookup: first matching row wins (priority = row order). lon/lat in degrees.
REGIONS = [
    ("New Zealand", 165, 180, -48, -37),
    ("Tonga-Fiji-Kermadec", 172, 180, -37, -13),
    ("Tonga-Fiji-Kermadec", -180, -172, -37, -13),
    ("Japan", 128, 146, 30, 46),
    ("Kuril-Kamchatka", 146, 166, 42, 62),
    ("Alaska-Aleutians", -180, -129, 50, 72),
    ("Alaska-Aleutians", 166, 180, 48, 60),
    ("Western US", -128, -113, 31, 50),
    ("Hawaii", -161, -154, 18, 23),
    ("Mexico-Central America", -118, -77, 7, 31),
    ("Caribbean", -77, -59, 10, 21),
    ("Andes North", -82, -68, -18, 7),
    ("Chile-Argentina", -76, -62, -46, -18),
    ("Philippines-Taiwan", 117, 128, 5, 26),
    ("Indonesia", 90, 141, -12, 7),
    ("PNG-Solomon-Vanuatu", 141, 172, -25, 0),
    ("Scotia-South Sandwich", -70, -20, -64, -50),
    ("Macquarie", 155, 165, -65, -48),
    ("Mediterranean-Turkey-Iran", -10, 63, 28, 46),
    ("Himalaya-Myanmar-China", 63, 105, 20, 45),
]


def assign_region(lon: np.ndarray, lat: np.ndarray) -> np.ndarray:
    out = np.full(len(lon), "Other", dtype=object)
    done = np.zeros(len(lon), bool)
    for name, x0, x1, y0, y1 in REGIONS:
        m = (~done) & (lon >= x0) & (lon < x1) & (lat >= y0) & (lat < y1)
        out[m] = name
        done |= m
    return out


# ---------------------------------------------------------------- statistics helpers
def mc_maxc(m: np.ndarray, corr: float = 0.2) -> float:
    """Maximum-curvature completeness (Wiemer & Wyss 2000) + correction."""
    bins = np.round(m / DM) * DM
    vals, counts = np.unique(np.round(bins, 1), return_counts=True)
    return float(np.round(vals[np.argmax(counts)] + corr, 1))


def b_mle(m: np.ndarray, mc: float):
    """Aki (1965)/Utsu MLE with binning correction; Shi & Bolt (1982) std error."""
    x = m[m >= mc - 1e-9]
    n = len(x)
    if n < 2:
        return np.nan, np.nan, n
    mean = x.mean()
    b = np.log10(np.e) / (mean - (mc - DM / 2))
    se = 2.30 * b * b * np.sqrt(((x - mean) ** 2).sum() / (n * (n - 1)))
    return float(b), float(se), n


def utsu_test(m1, m2, mc):
    """Utsu (1992) AIC-based test that two samples share a b-value; returns dAIC and approx p."""
    b1, _, n1 = b_mle(m1, mc)
    b2, _, n2 = b_mle(m2, mc)
    n = n1 + n2
    b = b_mle(np.concatenate([m1[m1 >= mc], m2[m2 >= mc]]), mc)[0]
    dA = -2 * n * np.log(n) + 2 * n1 * np.log(n1 + n2 * b1 / b2) + 2 * n2 * np.log(n1 * b2 / b1 + n2) - 2
    return float(dA), float(np.exp(-dA / 2 - 2))


def haversine_km(lat1, lon1, lat2, lon2):
    p = np.pi / 180
    a = np.sin((lat2 - lat1) * p / 2) ** 2 + np.cos(lat1 * p) * np.cos(lat2 * p) * np.sin((lon2 - lon1) * p / 2) ** 2
    return 2 * 6371.0 * np.arcsin(np.sqrt(a))


def rupture_length_km(m):
    """Wells & Coppersmith (1994) all-slip-type subsurface rupture length."""
    return 10 ** (-2.44 + 0.59 * m)


def omori_fit(t: np.ndarray, S: float, T: float):
    """Ogata (1983) MLE of the Omori-Utsu law n(t)=K/(t+c)^p on [S,T] days."""
    t = t[(t >= S) & (t <= T)]
    N = len(t)

    def A(c, p):
        if abs(p - 1) < 1e-8:
            return np.log(T + c) - np.log(S + c)
        return ((T + c) ** (1 - p) - (S + c) ** (1 - p)) / (1 - p)

    def nll(theta):
        c, p = np.exp(theta[0]), theta[1]
        K = N / A(c, p)
        return -(N * np.log(K) - p * np.log(t + c).sum() - N)

    best = None
    for c0 in (0.01, 0.1, 1.0):
        for p0 in (0.8, 1.1):
            r = optimize.minimize(nll, [np.log(c0), p0], method="L-BFGS-B",
                                  bounds=[(np.log(1e-4), np.log(10)), (0.2, 3.0)])
            if best is None or r.fun < best.fun:
                best = r
    c, p = float(np.exp(best.x[0])), float(best.x[1])
    K = N / A(c, p)
    # p standard error from the numerical Hessian of the profile likelihood (1-D in p, c fixed)
    h = 1e-3
    f0, fp, fm = nll([np.log(c), p]), nll([np.log(c), p + h]), nll([np.log(c), p - h])
    curv = (fp - 2 * f0 + fm) / h**2
    p_se = float(1 / np.sqrt(curv)) if curv > 0 else np.nan
    return dict(K=float(K), c=c, p=p, p_se=p_se, n_fit=N)


# ---------------------------------------------------------------- load
def load() -> pd.DataFrame:
    df = pd.read_parquet(RAW, columns=["time", "latitude", "longitude", "depth", "mag", "magType", "id", "net"])
    df = df.dropna(subset=["mag", "latitude", "longitude"]).copy()
    df["mag"] = df["mag"].round(1)
    df["region"] = assign_region(df["longitude"].to_numpy(), df["latitude"].to_numpy())
    df["year"] = df["time"].dt.year
    df["depth_class"] = pd.cut(df["depth"].fillna(0), [-10, 70, 300, 1000], labels=["shallow", "intermediate", "deep"]).astype(str)
    return df


def main():
    df = load()
    pd.DataFrame(REGIONS, columns=["region", "lon_min", "lon_max", "lat_min", "lat_max"]).assign(
        priority=lambda d: np.arange(1, len(d) + 1)).to_csv(data_dir(HERE) / "regions.csv", index=False)
    F: dict[str, float | int | str] = {}
    F["n_events_total"] = int(len(df))
    F["n_events_m45"] = int((df.mag >= 4.5).sum())
    F["n_events_m7"] = int((df.mag >= 7.0).sum())
    F["max_mag"] = float(df.mag.max())
    F["max_mag_id"] = str(df.loc[df.mag.idxmax(), "id"])

    # ------------------------------------------------ 1. regional b-values (M>=4.5 floor, maxc per region)
    rows = []
    for (reg), g in df.groupby("region"):
        m = g.mag.to_numpy()
        m45 = m[m >= MC_GLOBAL]
        if len(m45) < 200:
            continue
        mc = max(mc_maxc(m45), MC_GLOBAL)
        b, se, n = b_mle(m, mc)
        rows.append(dict(region=reg, n_all=len(g), mc=mc, n_used=n, b=round(b, 4), b_se=round(se, 4),
                         mean_depth_km=round(float(g.depth.mean()), 2)))
    rb = pd.DataFrame(rows).sort_values("b")
    rb.to_csv(GOLD / "region_bvalues.csv", index=False)
    F["b_region_min"] = float(rb.b.iloc[0]); F["b_region_min_name"] = rb.region.iloc[0]
    F["b_region_max"] = float(rb.b.iloc[-1]); F["b_region_max_name"] = rb.region.iloc[-1]

    # by depth class, global, Mc=5.0
    rows = []
    for dc, g in df.groupby("depth_class"):
        b, se, n = b_mle(g.mag.to_numpy(), 5.0)
        rows.append(dict(depth_class=dc, mc=5.0, n_used=n, b=round(b, 4), b_se=round(se, 4)))
    bd = pd.DataFrame(rows)
    bd.to_csv(GOLD / "depth_bvalues.csv", index=False)
    for r in bd.itertuples():
        F[f"b_global_{r.depth_class}_m50"] = r.b

    # ------------------------------------------------ 2. global b-value per year (Mc = 5.0) and trend
    rows = []
    for y, g in df[df.time < pd.Timestamp("2026-01-01", tz="UTC")].groupby("year"):
        b, se, n = b_mle(g.mag.to_numpy(), 5.0)
        rows.append(dict(year=int(y), n_m50=n, b=round(b, 4), b_se=round(se, 4),
                         share_mww=round(float((g.magType[g.mag >= 5.0].str.lower() == "mww").mean()), 4),
                         share_mb=round(float((g.magType[g.mag >= 5.0].str.lower() == "mb").mean()), 4),
                         share_any_mw=round(float(g.magType[g.mag >= 5.0].str.lower().str.startswith("mw").mean()), 4)))
    by = pd.DataFrame(rows)
    by.to_csv(GOLD / "global_b_by_year.csv", index=False)
    lr = stats.linregress(by.year, by.b)
    F["global_b_m50_all_years"] = round(b_mle(df[df.time < pd.Timestamp("2026-01-01", tz="UTC")].mag.to_numpy(), 5.0)[0], 4)
    F["global_b_trend_per_decade"] = round(lr.slope * 10, 4)
    F["global_b_trend_pvalue"] = float(lr.pvalue)
    F["corr_b_vs_mww_share"] = round(float(np.corrcoef(by.b, by.share_mww)[0, 1]), 4)
    F["corr_b_vs_mb_share"] = round(float(np.corrcoef(by.b, by.share_mb)[0, 1]), 4)
    F["global_b_mean_2000_2004"] = round(float(by[by.year <= 2004].b.mean()), 4)
    F["global_b_mean_2006_2025"] = round(float(by[by.year >= 2006].b.mean()), 4)
    lr_late = stats.linregress(by[by.year >= 2006].year, by[by.year >= 2006].b)
    F["global_b_trend_per_decade_2006_2025"] = round(lr_late.slope * 10, 4)
    F["global_b_trend_pvalue_2006_2025"] = float(lr_late.pvalue)

    # region x year b (for animated chart), only cells with >=50 events above region Mc
    mc_map = dict(zip(rb.region, rb.mc))
    rows = []
    for (reg, y), g in df[df.region.isin(mc_map)].groupby(["region", "year"]):
        b, se, n = b_mle(g.mag.to_numpy(), mc_map[reg])
        if n >= 50:
            rows.append(dict(region=reg, year=int(y), mc=mc_map[reg], n_used=n, b=round(b, 4), b_se=round(se, 4)))
    pd.DataFrame(rows).to_csv(GOLD / "region_year_bvalues.csv", index=False)

    # 5-degree grid x year counts for the time-animated map (M>=4.5)
    g45 = df[df.mag >= 4.5]
    grid = (g45.assign(lon5=(np.floor(g45.longitude / 5) * 5).astype(int), lat5=(np.floor(g45.latitude / 5) * 5).astype(int))
            .groupby(["year", "lon5", "lat5"]).agg(n=("mag", "size"), max_mag=("mag", "max"), mean_depth=("depth", "mean"))
            .reset_index())
    grid["mean_depth"] = grid.mean_depth.round(1)
    grid.to_csv(GOLD / "grid5_year_counts.csv", index=False)

    # ------------------------------------------------ 3. great-earthquake aftershock sequences
    t_end_main = DATA_END - pd.Timedelta(days=365)
    big = df[(df.mag >= 7.5) & (df.time < DATA_END - pd.Timedelta(days=90))].sort_values("mag", ascending=False)
    chosen = []
    for r in big.itertuples():
        clash = False
        for c in chosen:
            d = haversine_km(r.latitude, r.longitude, c.latitude, c.longitude)
            dt = (r.time - c.time).total_seconds() / 86400
            if d < rupture_length_km(c.mag) * 1.5 and -30 <= dt <= 365:
                clash = True
                break
        if not clash:
            chosen.append(r)
    lat_all, lon_all = df.latitude.to_numpy(), df.longitude.to_numpy()
    t_all = df.time.dt.tz_convert(None).to_numpy()
    seq_rows = []
    for r in sorted(chosen, key=lambda r: r.time):
        L = rupture_length_km(r.mag)
        R = max(L, 100.0)
        T = min(365.0, (DATA_END - r.time).total_seconds() / 86400)
        dist = haversine_km(r.latitude, r.longitude, lat_all, lon_all)
        dt = (t_all - np.datetime64(r.time.tz_convert(None))) / np.timedelta64(1, "D")
        sel = (dist <= R) & (dt > 0) & (dt <= T)
        sel &= df.mag.to_numpy() >= MC_GLOBAL      # analyse the globally-complete part only
        a = df.loc[sel]
        at = dt[sel]
        am = a.mag.to_numpy()
        if len(am) < 20:
            continue
        mc_seq = max(mc_maxc(am[at > 1.0]) if (at > 1.0).sum() > 20 else MC_GLOBAL, MC_GLOBAL)
        b, bse, nb = b_mle(am, mc_seq)
        keep = am >= mc_seq
        fit = omori_fit(at[keep], S=OMORI_START_DAYS, T=T) if keep.sum() >= 30 else dict(K=np.nan, c=np.nan, p=np.nan, p_se=np.nan, n_fit=int(keep.sum()))
        n_prod = int((am >= r.mag - 2.0).sum())
        n_m5 = int((am >= 5.0).sum())
        seq_rows.append(dict(
            id=r.id, time=r.time.strftime("%Y-%m-%dT%H:%M:%SZ"), lat=r.latitude, lon=r.longitude, depth_km=r.depth,
            mag=r.mag, region=r.region, depth_class=r.depth_class, radius_km=round(R, 1), window_days=round(T, 1),
            n_aftershocks=int(len(am)), mc_seq=mc_seq, b=round(b, 4), b_se=round(bse, 4),
            omori_p=round(fit["p"], 4), omori_p_se=round(fit["p_se"], 4) if fit["p_se"] == fit["p_se"] else np.nan,
            omori_c_days=round(fit["c"], 5), omori_K=round(fit["K"], 3), n_fit=fit["n_fit"],
            n_ge_mainminus2=n_prod, n_m50=n_m5, largest_aftershock=float(am.max()), bath_dm=round(r.mag - am.max(), 2),
        ))
    seq = pd.DataFrame(seq_rows)
    seq.to_csv(GOLD / "aftershock_sequences.csv", index=False)

    ok = seq.dropna(subset=["omori_p"])
    seq["omori_at_bound"] = (seq.omori_p <= 0.2001) | (seq.omori_p >= 2.999) | (seq.omori_c_days >= 2.0)
    seq.to_csv(GOLD / "aftershock_sequences.csv", index=False)
    ok = ok[(ok.n_fit >= 50) & ~seq.loc[ok.index, "omori_at_bound"]]
    F["n_mainshocks_m75"] = int(len(seq))
    F["n_sequences_omori_fit"] = int(len(ok))
    F["omori_p_median"] = round(float(ok.omori_p.median()), 4)
    F["omori_p_iqr_low"] = round(float(ok.omori_p.quantile(0.25)), 4)
    F["omori_p_iqr_high"] = round(float(ok.omori_p.quantile(0.75)), 4)
    F["aftershock_b_median"] = round(float(seq[seq.n_aftershocks >= 50].b.median()), 4)
    F["bath_dm_mean"] = round(float(seq.bath_dm.mean()), 4)
    F["bath_dm_median"] = round(float(seq.bath_dm.median()), 4)
    # productivity scaling log10 N(M>=5.0, 365 d) = alpha*Mm + k  (only full-year windows)
    pr = seq[(seq.n_m50 > 0) & (seq.window_days >= 364.9)]
    lr2 = stats.linregress(pr.mag, np.log10(pr.n_m50))
    F["productivity_alpha"] = round(lr2.slope, 4)
    F["productivity_alpha_se"] = round(lr2.stderr, 4)
    F["productivity_r"] = round(lr2.rvalue, 4)
    seq["prod_resid"] = np.where(seq.n_m50 > 0, np.log10(seq.n_m50.clip(lower=1)) - (lr2.intercept + lr2.slope * seq.mag), np.nan).round(4)
    # self-similar check: N(>=Mm-2) should not depend on Mm if alpha == b
    lr3 = stats.linregress(seq.mag, np.log10(seq.n_ge_mainminus2 + 1))
    F["relative_productivity_slope"] = round(lr3.slope, 4)
    F["relative_productivity_slope_p"] = float(lr3.pvalue)
    # shallow vs non-shallow p
    sh, nsh = ok[ok.depth_class == "shallow"].omori_p, ok[ok.depth_class != "shallow"].omori_p
    F["omori_p_median_shallow"] = round(float(sh.median()), 4)
    F["n_omori_fit_deeper"] = int(len(nsh))
    # Kamchatka 2025
    k = seq[(seq.time.str.startswith("2025-07-29")) & (seq.mag >= 8.5)]
    if len(k):
        k = k.iloc[0]
        F["kamchatka2025_id"] = k.id
        F["kamchatka2025_mag"] = float(k.mag)
        F["kamchatka2025_n_aftershocks"] = int(k.n_aftershocks)
        F["kamchatka2025_mc"] = float(k.mc_seq)
        F["kamchatka2025_b"] = float(k.b)
        F["kamchatka2025_b_se"] = float(k.b_se)
        F["kamchatka2025_omori_p"] = float(k.omori_p)
        F["kamchatka2025_omori_p_se"] = float(k.omori_p_se)
        F["kamchatka2025_omori_c_days"] = float(k.omori_c_days)
        F["kamchatka2025_n_ge_mainminus2"] = int(k.n_ge_mainminus2)
        F["kamchatka2025_n_m50"] = int(k.n_m50)
        F["kamchatka2025_m50_rank"] = int((seq.n_m50 > k.n_m50).sum() + 1)
        F["kamchatka2025_bath_dm"] = float(k.bath_dm)
        F["kamchatka2025_prod_resid_log10"] = round(float(seq.loc[seq.id == k.id, "prod_resid"].iloc[0]), 4)

        F["kamchatka2025_p_minus_median_in_se"] = round(float((k.omori_p - ok.omori_p.median()) / k.omori_p_se), 3)
        F["kamchatka2025_p_percentile"] = round(float(stats.percentileofscore(ok.omori_p, k.omori_p)), 2)
    seq.to_csv(GOLD / "aftershock_sequences.csv", index=False)

    # ------------------------------------------------ 4. pre-mainshock b-value change (precursor test)
    pre_rows = []
    for r in chosen:
        R = max(rupture_length_km(r.mag), 100.0)
        dist = haversine_km(r.latitude, r.longitude, lat_all, lon_all)
        dt = (t_all - np.datetime64(r.time.tz_convert(None))) / np.timedelta64(1, "D")
        area = dist <= R
        recent = df.mag.to_numpy()[area & (dt < 0) & (dt >= -730)]        # last 2 years (incl. foreshocks)
        backg = df.mag.to_numpy()[area & (dt < -730)]                       # everything earlier since 2000
        mc = MC_GLOBAL
        nr, nb = (recent >= mc).sum(), (backg >= mc).sum()
        if nr >= 30 and nb >= 50:
            b_r, se_r, _ = b_mle(recent, mc)
            b_b, se_b, _ = b_mle(backg, mc)
            dA, pval = utsu_test(recent, backg, mc)
            pre_rows.append(dict(id=r.id, time=r.time.strftime("%Y-%m-%d"), mag=r.mag, region=r.region,
                                 n_recent=int(nr), b_recent=round(b_r, 4), n_background=int(nb), b_background=round(b_b, 4),
                                 delta_b=round(b_r - b_b, 4), utsu_dAIC=round(dA, 3), signif_drop=bool(dA > 2 and b_r < b_b)))
    pre = pd.DataFrame(pre_rows).sort_values("time")
    pre.to_csv(GOLD / "pre_mainshock_bvalue.csv", index=False)
    F["precursor_n_tested"] = int(len(pre))
    F["precursor_frac_b_lower"] = round(float((pre.delta_b < 0).mean()), 4)
    F["precursor_n_signif_drop"] = int(pre.signif_drop.sum())
    F["precursor_median_delta_b"] = round(float(pre.delta_b.median()), 4)
    F["precursor_sign_test_p"] = float(stats.binomtest(int((pre.delta_b < 0).sum()), len(pre), 0.5).pvalue)
    kk = pre[pre.time == "2025-07-29"]
    if len(kk):
        F["kamchatka2025_b_recent"] = float(kk.b_recent.iloc[0])
        F["kamchatka2025_b_background"] = float(kk.b_background.iloc[0])
        F["kamchatka2025_pre_dAIC"] = float(kk.utsu_dAIC.iloc[0])

    # Kamchatka rolling b (100-event non-overlapping windows, M>=4.5, 300 km of epicentre)
    if "kamchatka2025_id" in F:
        e = df[df.id == F["kamchatka2025_id"]].iloc[0]
        d = haversine_km(e.latitude, e.longitude, lat_all, lon_all)
        kz = df[(d <= 300) & (df.mag >= 4.5)].sort_values("time")
        rows = []
        for i in range(0, len(kz) - 99, 100):
            w = kz.iloc[i:i + 100]
            b, se, n = b_mle(w.mag.to_numpy(), 4.5)
            rows.append(dict(t_start=w.time.iloc[0].strftime("%Y-%m-%d"), t_end=w.time.iloc[-1].strftime("%Y-%m-%d"),
                             n=n, b=round(b, 4), b_se=round(se, 4)))
        kr = pd.DataFrame(rows)
        kr.to_csv(GOLD / "kamchatka_rolling_b.csv", index=False)
        pre_w = kr[kr.t_end < "2025-07-20"]          # windows ending before the M7.4 foreshock day
        F["kamchatka_last_prefs_window_b"] = float(pre_w.b.iloc[-1])
        F["kamchatka_last_prefs_window_rank_low"] = int((pre_w.b < pre_w.b.iloc[-1]).sum() + 1)
        F["kamchatka_n_prefs_windows"] = int(len(pre_w))
        F["kamchatka_300km_m45_events"] = int(len(kz))

    # ------------------------------------------------ simple count checks (formula-friendly)
    F["count_m45_japan"] = int(((df.mag >= 4.5) & (df.region == "Japan")).sum())
    F["count_m45_kuril_kamchatka_2025"] = int(((df.mag >= 4.5) & (df.region == "Kuril-Kamchatka") & (df.year == 2025)).sum())
    F["mean_depth_m45_global_km"] = round(float(df.loc[df.mag >= 4.5, "depth"].mean()), 4)
    yc = df[df.mag >= 4.5].groupby("year").size()
    F["year_max_m45_count"] = int(yc.idxmax()); F["year_max_m45_count_n"] = int(yc.max())

    (GOLD / "findings.json").write_text(json.dumps(F, indent=2, default=float))
    print(json.dumps(F, indent=2, default=float))
    print(seq[["time", "mag", "region", "n_aftershocks", "mc_seq", "b", "omori_p", "omori_c_days", "n_fit", "bath_dm"]].to_string())
    print(pre.to_string())


if __name__ == "__main__":
    main()
