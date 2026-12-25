"""Reference analysis of consecutive prime gaps below 10^9.

Inputs : kalq-project/data/raw/prime_gaps.parquet  (from generate.py; 50,847,534 rows)
Outputs: golden/*.csv and golden/findings.json

Parts
 1. Exact counts (pi(x), twin primes, gap histogram) - checks against published values.
 2. Maximal (record) gaps, Cramer-Shanks-Granville ratio  g / log^2 p, Firoozbakht check.
 3. Lemke Oliver-Soundararajan (2016) Conjecture 1.1 for consecutive residues mod q in {3,4,10}:
    measured normalised bias vs. the conjectured secondary terms at checkpoints 10^4..10^9,
    and the decay exponent of the residual (conjecture: O((log x)^-7/4) relative to the main term).
 4. Gap-size frequencies vs the Hardy-Littlewood/Gallagher model  N(d;x) ~ int S(d) e^{-d/log t} / log^2 t dt.
Deterministic; ~2 GB peak RAM; single-threaded numpy.
"""
from __future__ import annotations

import json
from math import gcd, log
from pathlib import Path
import sys

import numpy as np
import pandas as pd
import pyarrow.parquet as pq
from scipy import integrate, special, stats

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "_shared"))
from example_paths import raw_dir  # noqa: E402

RAW = raw_dir(HERE) / "prime_gaps.parquet"  # kalq-project/data/raw (inside the Kalq project)
GOLD = HERE / "golden"
GOLD.mkdir(exist_ok=True)
C2 = 0.6601618158468695739  # twin prime constant
CHECKPOINTS = [10**4, 3 * 10**4, 10**5, 3 * 10**5, 10**6, 3 * 10**6, 10**7, 3 * 10**7, 10**8, 3 * 10**8, 10**9]


def li(x):
    return float(special.expi(np.log(x)))


def phi(n):
    r, m, p = n, n, 2
    while p * p <= m:
        if m % p == 0:
            while m % p == 0:
                m //= p
            r -= r // p
        p += 1
    if m > 1:
        r -= r // m
    return r


def vonmangoldt(n):
    for p in range(2, n + 1):
        if n % p == 0:
            m = n
            while m % p == 0:
                m //= p
            return log(p) if m == 1 else 0.0
    return 0.0


def prime_factors(n):
    f, p = set(), 2
    while p * p <= n:
        while n % p == 0:
            f.add(p); n //= p
        p += 1
    if n > 1:
        f.add(n)
    return f


def singular_series(d):
    if d % 2:
        return 0.0
    s = 2 * C2
    for p in prime_factors(d):
        if p > 2:
            s *= (p - 1) / (p - 2)
    return s


def los_prediction(q, a, b, x):
    """Lemke Oliver-Soundararajan Conjecture 1.1, normalised: pi(x;q,(a,b)) * phi(q)^2 / li(x) - 1
    for a==b; for a!=b returns the prediction for the symmetric mean of (a,b) and (b,a)."""
    f = phi(q)
    L, LL = log(x), log(log(x))
    if a == b:
        c2 = (f * log(q / (2 * np.pi)) + log(2 * np.pi) - f * sum(log(p) / (p - 1) for p in prime_factors(q))) / 2
        return -(f - 1) / 2 * LL / L + c2 / L
    m = q // gcd(q, (b - a) % q)
    return LL / (2 * L) + (log(2 * np.pi) - f * vonmangoldt(m) / phi(m)) / (2 * L)


def main():
    t = pq.read_table(RAW)
    p = t.column("p").to_numpy().astype(np.int64)
    g = t.column("gap").to_numpy().astype(np.int64)
    del t
    LIMIT = 10**9
    F: dict = {}
    F["pi_1e9"] = int(len(p))
    F["max_gap"] = int(g[:-1].max())
    F["max_gap_start"] = int(p[np.argmax(g[:-1])])
    F["twin_pairs_below_1e9"] = int((g[:-1] == 2).sum())
    F["hl_twin_prediction"] = round(2 * C2 * integrate.quad(lambda u: 1 / log(u) ** 2, 2, LIMIT, limit=200)[0], 1)
    F["twin_ratio_obs_over_hl"] = round(F["twin_pairs_below_1e9"] / F["hl_twin_prediction"], 6)
    F["mean_gap"] = round(float(g[:-1].mean()), 6)
    F["sum_gaps_check"] = int(g[:-1].sum())  # = last prime - 2
    # pi(x) at checkpoints
    rows = []
    for x in CHECKPOINTS:
        n = int(np.searchsorted(p, x, side="right"))
        rows.append(dict(x=x, pi_x=n, li_x=round(li(x), 3), li_minus_pi=round(li(x) - n, 3), x_over_logx=round(x / log(x), 3)))
    pd.DataFrame(rows).to_csv(GOLD / "pi_checkpoints.csv", index=False)

    # ------------------------------------------------------------ 1. gap histogram + jumping champions
    hist = np.bincount(g[:-1])
    gh = pd.DataFrame({"gap": np.nonzero(hist)[0], "count": hist[np.nonzero(hist)[0]]})
    gh.to_csv(GOLD / "gap_histogram.csv", index=False)
    F["n_distinct_gaps"] = int(len(gh))
    F["most_common_gap"] = int(gh.loc[gh["count"].idxmax(), "gap"])
    F["count_gap_6"] = int(hist[6]); F["count_gap_2"] = int(hist[2]); F["count_gap_4"] = int(hist[4])
    # last x where gap 2 ties/leads gap 6 (jumping champion transition)
    c2c = np.cumsum(g[:-1] == 2); c6c = np.cumsum(g[:-1] == 6)
    lead = np.nonzero(c2c >= c6c)[0]
    F["last_prime_where_gap2_count_ge_gap6"] = int(p[lead[-1]]) if len(lead) else None

    # normalised gaps g/log p vs Exp(1) (Cramer model); from p>=1e6
    sel = p[:-1] >= 10**6
    z = g[:-1][sel] / np.log(p[:-1][sel])
    F["normalised_gap_mean"] = round(float(z.mean()), 6)
    F["normalised_gap_var"] = round(float(z.var()), 6)
    F["normalised_gap_ks_vs_exp1"] = round(float(stats.kstest(z[::50], "expon").statistic), 6)
    zq = pd.DataFrame({"q": np.round(np.linspace(0.01, 0.99, 99), 2)})
    zq["normalised_gap_quantile"] = np.quantile(z, zq.q).round(6)
    zq["exp1_quantile"] = (-np.log(1 - zq.q)).round(6)
    zq.to_csv(GOLD / "normalised_gap_quantiles.csv", index=False)

    # ------------------------------------------------------------ 2. maximal gaps
    gm = np.maximum.accumulate(g[:-1])
    rec = np.nonzero(np.r_[True, gm[1:] > gm[:-1]])[0]
    mg = pd.DataFrame({"gap": g[rec], "p_start": p[rec]})
    mg["log2_p"] = np.log(mg.p_start.clip(lower=3)) ** 2
    mg["cramer_ratio"] = (mg.gap / mg.log2_p).round(6)
    mg["log2_p"] = mg.log2_p.round(4)
    mg.to_csv(GOLD / "maximal_gaps.csv", index=False)
    F["n_maximal_gaps"] = int(len(mg))
    big = mg[mg.p_start > 1000]
    F["max_cramer_ratio_p_gt_1000"] = float(big.cramer_ratio.max())
    F["max_cramer_ratio_at_p"] = int(big.loc[big.cramer_ratio.idxmax(), "p_start"])
    # Firoozbakht: p_{n+1}^{1/(n+1)} < p_n^{1/n}  <=>  log p_{n+1}/(n+1) < log p_n / n ; only needs checking at maximal gaps
    n_idx = rec + 1
    lhs = np.log(p[rec + 1]) / (n_idx + 1)
    rhs = np.log(p[rec]) / n_idx
    F["firoozbakht_violations_at_records"] = int((lhs >= rhs).sum())
    # Wolf / Cramer-type fit G(x) vs log^2: slope of record gap vs log^2 p for p>1e4
    lr = stats.linregress(np.log(big.p_start) ** 2, big.gap)
    F["record_gap_vs_log2p_slope"] = round(lr.slope, 5)

    # ------------------------------------------------------------ 3. Lemke Oliver - Soundararajan
    los_rows, resid_rows = [], []
    for q in (3, 4, 10):
        start = np.searchsorted(p, q + 1)  # skip primes dividing q
        rr = (p % q)
        units = [a for a in range(1, q) if gcd(a, q) == 1]
        idx = {a: i for i, a in enumerate(units)}
        lut = np.full(q, -1); [lut.__setitem__(a, i) for a, i in idx.items()]
        f = len(units)
        code = lut[rr[start:-1]] * f + lut[rr[start + 1:]]
        ps = p[start:-1]
        for x in CHECKPOINTS:
            k = int(np.searchsorted(ps, x, side="right"))
            cnt = np.bincount(code[:k], minlength=f * f)
            npairs = k
            for a in units:
                for b in units:
                    if b < a:
                        continue
                    if a == b:
                        obs = cnt[idx[a] * f + idx[a]]
                        obs_norm = obs * f * f / npairs - 1
                    else:
                        obs = (cnt[idx[a] * f + idx[b]] + cnt[idx[b] * f + idx[a]]) / 2
                        obs_norm = obs * f * f / npairs - 1
                    pred = los_prediction(q, a, b, x)
                    los_rows.append(dict(q=q, a=a, b=b, kind="diag" if a == b else "sym_offdiag", x=x, n_pairs=npairs,
                                         count=float(obs), obs_norm_bias=round(obs_norm, 6), los_pred=round(pred, 6),
                                         resid=round(obs_norm - pred, 6), first_order_only=round(
                                             (-(f - 1) / 2 if a == b else 0.5) * log(log(x)) / log(x), 6)))
    los = pd.DataFrame(los_rows)
    los.to_csv(GOLD / "los_bias.csv", index=False)
    # q=10 raw 4x4 table at 1e9 (compare with LO-S table at first 1e8 primes)
    start = np.searchsorted(p, 11)
    lut = np.full(10, -1); lut[[1, 3, 7, 9]] = [0, 1, 2, 3]
    code = lut[p[start:-1] % 10] * 4 + lut[p[start + 1:] % 10]
    m10 = np.bincount(code, minlength=16).reshape(4, 4)
    pd.DataFrame(m10, index=[1, 3, 7, 9], columns=[1, 3, 7, 9]).rename_axis("a").to_csv(GOLD / "mod10_pairs_1e9.csv")
    F["mod10_count_11_1e9"] = int(m10[0, 0]); F["mod10_count_19_1e9"] = int(m10[0, 3]); F["mod10_count_91_1e9"] = int(m10[3, 0])
    F["mod10_diag_share_1e9"] = round(float(np.trace(m10) / m10.sum()), 6)

    at9 = los[los.x == 10**9]
    for q in (3, 4, 10):
        d = at9[(at9.q == q) & (at9.kind == "diag")]
        F[f"los_q{q}_diag_obs_mean_1e9"] = round(float(d.obs_norm_bias.mean()), 6)
        F[f"los_q{q}_diag_pred_1e9"] = round(float(d.los_pred.mean()), 6)
        F[f"los_q{q}_diag_first_order_1e9"] = round(float(d.first_order_only.mean()), 6)
    # residual decay: |mean diag residual| ~ A (log x)^-theta, fitted over checkpoints, per q
    for q in (3, 4, 10):
        d = los[(los.q == q) & (los.kind == "diag")].groupby("x").agg(r=("resid", "mean"), pred=("los_pred", "mean"),
                                                                       obs=("obs_norm_bias", "mean")).reset_index()
        d = d[d.x >= 10**5]
        Lx = np.log(d.x.to_numpy().astype(float))
        fit = stats.linregress(np.log(Lx), np.log(np.abs(d.r)))
        F[f"los_q{q}_resid_decay_theta"] = round(-fit.slope, 4)
        F[f"los_q{q}_resid_decay_r2"] = round(fit.rvalue**2, 4)
        F[f"los_q{q}_resid_times_logx_1e9"] = round(float(d.r.iloc[-1] * Lx[-1]), 5)
        # fraction of the bias explained: 1 - |resid|/|obs|
        F[f"los_q{q}_frac_bias_explained_1e9"] = round(float(1 - abs(d.r.iloc[-1]) / abs(d.obs.iloc[-1])), 4)
        # Is the residual a constant/log x (missed c2)? fit r = k / log x + k2 loglog/ log^2 ...
        k = np.polyfit(1 / Lx, d.r.to_numpy(), 1)
        resid_rows.append(dict(q=q, slope_vs_inv_logx=round(k[0], 5), intercept=round(k[1], 6)))
    pd.DataFrame(resid_rows).to_csv(GOLD / "los_residual_fit.csv", index=False)

    # q=10 "second-order splittings" that the Main Conjecture puts entirely into O((log x)^-7/4):
    #  (A) diagonal: a in {1,9} vs a in {3,7}   (conjecture: c2(q;(a,a)) independent of a)
    #  (B) symmetric off-diagonal pairs with b-a = +-2 (mod 10) vs b-a = +-4 (mod 10) (conjecture: identical, eq. 1.2)
    s10 = los[los.q == 10]
    sp_rows = []
    for x, d in s10.groupby("x"):
        dg = d[d.kind == "diag"].set_index("a").obs_norm_bias
        od = d[d.kind == "sym_offdiag"]
        cls = ((od.b - od.a) % 10).map({2: "pm2", 8: "pm2", 4: "pm4", 6: "pm4"})
        sA = float(dg.loc[[1, 9]].mean() - dg.loc[[3, 7]].mean())
        sB = float(od[cls == "pm4"].obs_norm_bias.mean() - od[cls == "pm2"].obs_norm_bias.mean())
        sp_rows.append(dict(x=x, diag_split_19_minus_37=round(sA, 6), offdiag_split_pm4_minus_pm2=round(sB, 6),
                            log_x=round(log(x), 6), los_error_scale=round(log(x) ** -1.75, 6)))
    sp = pd.DataFrame(sp_rows)
    sp.to_csv(GOLD / "los_q10_splittings.csv", index=False)
    s5 = sp[sp.x >= 10**5]
    for col, key in (("diag_split_19_minus_37", "diag"), ("offdiag_split_pm4_minus_pm2", "offdiag")):
        fit = stats.linregress(np.log(s5.log_x), np.log(np.abs(s5[col])))
        F[f"los_q10_{key}_split_1e9"] = float(sp[col].iloc[-1])
        F[f"los_q10_{key}_split_decay_theta"] = round(-fit.slope, 4)
        F[f"los_q10_{key}_split_decay_r2"] = round(fit.rvalue**2, 4)
        F[f"los_q10_{key}_split_times_log2x_1e9"] = round(float(sp[col].iloc[-1] * log(10**9) ** 2), 4)
    F["los_error_scale_logx_pow_m175_1e9"] = round(log(10**9) ** -1.75, 6)

    # ------------------------------------------------------------ 4. Hardy-Littlewood / Gallagher gap model
    rows = []
    for x in (10**7, 10**8, 10**9):
        k = int(np.searchsorted(p, x, side="right"))
        h = np.bincount(g[1:k - 1], minlength=400)  # skip the gap 1 (2->3)
        for d in range(2, 121, 2):
            S = singular_series(d)
            pred = integrate.quad(lambda u: S * np.exp(-d / log(u)) / log(u) ** 2, 3, x, limit=200)[0]
            rows.append(dict(x=x, d=d, observed=int(h[d]), singular_series=round(S, 6), hl_gallagher_pred=round(pred, 2),
                             ratio=round(h[d] / pred, 6) if pred else np.nan))
    hl = pd.DataFrame(rows)
    hl.to_csv(GOLD / "gap_vs_hardy_littlewood.csv", index=False)
    h9 = hl[hl.x == 10**9]
    F["hl_ratio_d2_1e9"] = float(h9[h9.d == 2].ratio.iloc[0])
    F["hl_ratio_d6_1e9"] = float(h9[h9.d == 6].ratio.iloc[0])
    F["hl_ratio_d30_1e9"] = float(h9[h9.d == 30].ratio.iloc[0])
    F["hl_ratio_d60_1e9"] = float(h9[h9.d == 60].ratio.iloc[0])
    # linear trend of the ratio in d (d <= 60, all d with count > 1000)
    hh = h9[(h9.d <= 60)]
    fit = stats.linregress(hh.d, hh.ratio)
    F["hl_ratio_slope_per_unit_d_1e9"] = round(fit.slope, 6)
    F["hl_ratio_intercept_1e9"] = round(fit.intercept, 6)
    F["hl_ratio_slope_r2_1e9"] = round(fit.rvalue**2, 4)
    # how the d=2 ratio drifts with x (convergence rate)
    r2 = hl[hl.d == 2].set_index("x").ratio
    F["hl_ratio_d2_1e7"] = float(r2.loc[10**7]); F["hl_ratio_d2_1e8"] = float(r2.loc[10**8])
    # smoothed improvement: replace e^{-d/log t} with the exact geometric (1-1/log t)^(d-1)? report as comparison
    (GOLD / "findings.json").write_text(json.dumps(F, indent=2))
    print(json.dumps(F, indent=2))
    print(los[(los.x == 10**9)].to_string())
    print(pd.read_csv(GOLD / "los_residual_fit.csv"))
    print(h9.head(16).to_string())


if __name__ == "__main__":
    main()
