# Consecutive-prime biases below 10^9: testing the Lemke Oliver-Soundararajan conjecture term by term

## Try it

From the extracted release folder, run this in Terminal or PowerShell.
On Windows use `.\kalq.exe` in place of `./kalq`.

```sh
./kalq --project example-projects/mathematical-research/golden query "SELECT pi_1e9, max_gap, twin_pairs_below_1e9 FROM findings"
```

This reads the saved results offline. The full analysis below requires rebuilding its inputs.

**Data source and licence** — Prime numbers computed locally by generate.py. No third-party input. Kalq code is Apache-2.0.

> **Status: exploratory original analysis, not peer-reviewed.** Every number below is produced by
> `generate.py` + `analysis.py` (deterministic) and stored in `golden/findings.json`. These are the golden
> outputs the platform must reproduce.

## Research question
Lemke Oliver & Soundararajan (2016) conjectured an explicit asymptotic for how often consecutive primes
(p_n, p_{n+1}) fall into residue classes (a, b) mod q:

pi(x; q, (a,b)) = li(x)/phi(q)^2 * (1 + c1 * loglog x / log x + c2 / log x + O((log x)^{-7/4})),

where c1 and c2 are explicit. Over all 50,847,534 primes below 10^9:
1. How much of the observed bias do the first-order term (c1) and the full conjecture (c1 + c2) explain
   for q = 3, 4 and 10?
2. Does the residual shrink at least as fast as the conjectured (log x)^{-7/4}?
3. The conjecture says that, at order 1/log x, the diagonal counts pi(x;10,(a,a)) do not depend on a,
   and that the symmetric sums (a,b)+(b,a) depend only on q/(q, b-a). For q = 10 the latter is the same
   for every pair. **How large are the splittings that the conjecture leaves in its error term, and how
   fast do they decay?**

Alongside these, the run checks known facts that the same 50.8M-row table must reproduce (pi(10^9),
twin primes, maximal gaps, Cramér ratio, Firoozbakht) and compares gap frequencies with the
Hardy-Littlewood/Gallagher model.

## Hypotheses
- H1. The full LO-S formula (c1 + c2) explains most (> 75%) of the diagonal deficit at 10^9.
- H2. The residual decays like (log x)^{-theta} with theta >= 7/4.
- H3. The q = 10 splittings (diagonal: a in {1,9} vs {3,7}; off-diagonal: b-a = +-4 vs +-2 mod 10) are
  of size about (log x)^{-7/4}, which is about 0.005 at 10^9.

## Prior work
- R. J. Lemke Oliver & K. Soundararajan, "Unexpected biases in the distribution of consecutive primes",
  *PNAS* 113 (2016) 4446-4454, arXiv:1603.03720. States the Main Conjecture, Conjecture 1.1 (explicit
  diagonal / symmetric forms, used verbatim here) and the 10^8-prime table for q = 10.
- G. H. Hardy & J. E. Littlewood (1923), *Acta Math.* 44: k-tuple conjecture and twin constant C2.
  P. X. Gallagher (1976), *Mathematika* 23: Poisson gap model from Hardy-Littlewood.
- H. Cramér (1936), *Acta Arith.* 2; A. Granville (1995), *Scand. Actuar. J.*: Cramér model and its correction.
- T. Oliveira e Silva, S. Herzog & S. Pardi (2014), *Math. Comp.* 83: maximal gaps to 4e18.
  OEIS A002386/A005250 (record gaps), A007508 (twin counts; pi_2(10^9) = 3,424,506).
- A. Odlyzko, M. Rubinstein & M. Wolf (1999), *Exp. Math.* 8: jumping champions.
- M. Wolf (2014), *Phys. Rev. E* 89, 022922: nearest-neighbour spacing of primes.
- Literature check (web, 2026-11-21): LO-S compared their conjecture with data numerically, mainly up to
  the first 10^8 primes, and noted lower-order terms that do not have an easy description. We did
  not find a published **checkpoint-by-checkpoint measurement of the decay rate of the residual, or of
  the two q = 10 splittings**. That measurement is the new contribution here. Everything else reproduces
  known values and serves as a correctness check.

## Data (self-generated)
`generate.py` runs a segmented, odd-only Eratosthenes sieve in numpy (~8 s of sieving, ~20 s total,
~1.3 GB peak). It writes `kalq-project/data/raw/prime_gaps.parquet`, **50,847,534 rows**, 75 MB (zstd, delta-encoded):

| column | type | meaning |
|---|---|---|
| n | uint32 | index (p_1 = 2) |
| p | uint32 | the prime p_n < 10^9 |
| gap | uint16 | p_{n+1} - p_n (the last row's gap reaches the first prime above 10^9) |

The table is deterministic. Its integrity checks are sum(gap[:-1]) = 999,999,935 (last prime minus 2) and
pi(10^9) = 50,847,534.

## Method
- Counts at 11 checkpoints x in {1,3} x 10^k, k = 4..9 (`los_bias.csv`). Normalised bias is
  count * phi(q)^2 / (number of pairs with p_n <= x) - 1, compared with the LO-S prediction from
  Conjecture 1.1 (diagonal, plus the mean of each symmetric off-diagonal pair). The c2 terms use
  eq. (1.1) and (1.2) of the paper. Primes dividing q are skipped.
- Residual decay exponent: OLS of log|residual| on log log x for x >= 10^5.
- Hardy-Littlewood/Gallagher prediction for gap d: integral from 3 to x of S(d) e^{-d/log t} / log^2 t dt, where
  S(d) = 2 C2 * product over odd p | d of (p-1)/(p-2).
- Maximal gaps are found with a running maximum; Cramér ratio = g / log^2 p.

## Findings (exploratory original analysis, not peer-reviewed)
| # | Finding | Numbers (`golden/findings.json`) |
|---|---|---|
| F1 | **The LO-S formula explains about 83% of the diagonal deficit at 10^9 for all three moduli.** For q = 10 the observed diagonal bias averages -0.2830; the full conjecture gives -0.2359, and c1 alone gives -0.2194. For q = 3: observed -0.1098, prediction -0.0910. For q = 4: observed -0.1021, prediction -0.0840. | `los_q*_frac_bias_explained_1e9` = 0.829 / 0.823 / 0.834 |
| F2 | **The residual always has the same sign: the true bias is stronger than predicted, at every checkpoint 10^4..10^9.** For q = 3 and q = 4 it decays like (log x)^{-2.02} and (log x)^{-1.77} (R^2 0.99 / 0.98), consistent with the conjectured O((log x)^{-7/4}). For q = 10 the mean diagonal residual decays only like (log x)^{-1.12} over 10^5..10^9. Residual x log x is still -0.97 at 10^9, so q = 10 has not reached the asymptotic regime of the error term by 10^9. | `los_q*_resid_decay_theta`, `los_q10_resid_times_logx_1e9` |
| F3 | **Two q = 10 splittings that are absent at the conjecture's 1/log x order are 6-7x the (log x)^{-7/4} scale at 10^9.** (a) Diagonal: (1,1),(9,9) beat (3,3),(7,7) by 0.0314 in normalised bias (2,328,414 vs 2,229,686 pairs, a 4.4% gap). (b) Symmetric off-diagonal: pairs with b-a = +-4 mod 10 beat pairs with b-a = +-2 by 0.0359. For comparison, (log 10^9)^{-7/4} = 0.0050. | `los_q10_diag_split_1e9`, `los_q10_offdiag_split_1e9` |
| F4 | **Both splittings decay like about C/(log x)^2,** with fitted exponents 1.82 (diagonal) and 2.34 (off-diagonal) over 10^5..10^9. At 10^9, split x log^2 x = 13.5 and 15.4. They are therefore compatible with the conjecture's error term, but they carry a large explicit 1/log^2 x term that a refined (third-order) LO-S expansion would need to include. A heuristic explanation: the order-1/log x dependence on the smallest gap representative h0 cancels in symmetric sums (2+8 = 4+6), but the h0^2 terms do not (68 vs 52). For the diagonal, the excluded intermediate residues depend on a (for example p+4 ≡ 5 mod 10 when a = 1). | `los_q10_*_split_decay_theta`, `*_times_log2x_1e9` |
| F5 | Checks against known values: pi(10^9) = 50,847,534. Twin pairs = 3,424,506, against a Hardy-Littlewood integral of 3,425,308 (ratio 0.99977). The 30 maximal gaps include the largest, 282 after 436,273,009. The maximum Cramér ratio for p > 1000 is 0.7395 (gap 210 at 20,831,323). There are 0 Firoozbakht violations. Gap 6 is the most common (6,089,791). Gaps 2 and 4 are nearly tied (3,424,506 vs 3,424,679). | `pi_1e9`, `twin_*`, `max_cramer_ratio_*` |
| F6 | The naive Hardy-Littlewood/Gallagher gap model under-predicts small gaps and over-predicts large ones at 10^9. The observed/predicted ratio is 1.11 (d = 2), 1.21 (d = 6), 1.10 (d = 30) and 0.86 (d = 60), falling by 0.0062 per unit d. The d = 2 ratio drifts down slowly: 1.149 at 10^7, 1.123 at 10^8, 1.108 at 10^9. Normalised gaps g/log p (p > 10^6) have mean 1.000 but variance 0.747, not the 1.0 of Cramér's exponential model. | `hl_ratio_*`, `normalised_gap_var` |

## Limitations
- The range ends at 10^9 (log x <= 20.7), so decay exponents fitted over 10^5..10^9 span less than a factor
  of 2 in log x. They are indicative only. Extending to 10^12 (about 37.6 billion primes, which needs
  streaming aggregation rather than a stored table) would sharpen them, and makes a natural platform
  scale test.
- Normalisation uses the actual number of pairs instead of li(x). The difference is below 4e-5 relative at
  10^9 but reaches about 4e-3 at 10^5.
- Individual c2(q; (a,b)) values (eq. 2.23 of LO-S) were not implemented, only the closed forms for diagonal
  and symmetric sums. Ordered-pair asymmetries are therefore not tested.
- "New" means not found in the sources we checked. A specialist may know of unpublished or
  less-indexed computations.

## Reproduce
```bash
example-projects/.venv/bin/python example-projects/mathematical-research/generate.py   # ~20 s, 75 MB Parquet
example-projects/.venv/bin/python example-projects/mathematical-research/analysis.py   # ~1-4 min, ~2 GB RAM
```

## Golden outputs
`findings.json`, `pi_checkpoints.csv`, `gap_histogram.csv` (130 distinct gaps), `maximal_gaps.csv` (30),
`normalised_gap_quantiles.csv`, `los_bias.csv` (q x pair x checkpoint), `los_residual_fit.csv`,
`los_q10_splittings.csv`, `mod10_pairs_1e9.csv` (4x4 transition counts), `gap_vs_hardy_littlewood.csv`.

## Platform features exercised
- **Scale:** 50.8M-row Parquet with delta-encoded uint32 columns. Computed columns over the full table
  (p mod q, next-row LEAD), COUNTIFS with 3 criteria over 50M rows, and cumulative counts at checkpoints.
- **Window functions:** LEAD/LAG (consecutive pairs), running MAX (record gaps), running COUNT.
- **Formulas:** MOD, LN, LET/LAMBDA (reusable `LOS_PRED`), SUMPRODUCT, FILTER, MAXIFS, XLOOKUP, numeric
  integration (`INTEGRATE` from the analysis library) and special functions (`LI` = logarithmic integral).
- **Python kernel:** sieve generator writing Arrow/Parquet, which tests the kernel-to-catalog handoff.
- **Visuals:** heatmap of the 4x4 mod-10 transition matrix; log-log residual decay plot with fitted power
  law; animated bar chart of the gap histogram with frame = checkpoint x (from `los_bias`/`gap_vs_hardy_littlewood`);
  record-gap scatter against log^2 p with the Cramér line.
- **Export:** bundle with the Parquet (75 MB), which tests large-attachment handling.
