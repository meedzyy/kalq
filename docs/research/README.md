# Research Sprint (Phase 1)

| Track | Topic | Output |
|---|---|---|
| A | Competitive feature matrix + reusable OSS | `A-competitive-matrix.md` |
| B | Data engine (DuckDB / Polars / DataFusion / hybrid) | `B-engine.md` + ADR |
| C | Formula languages, shared IR, cross-table/file refs | `C-formula-languages.md` + ADR |
| D | Execution model (vectorised vs incremental recalc) | `D-execution-model.md` + ADR |
| E | Visualisation stack | `E-visualisation.md` + ADR |
| F | Plugins & language kernels | `F-plugins-kernels.md` + ADR |
| G | Analysis libraries (stats, stochastic, actuarial, scientific) | `G-analysis-libraries.md` + ADR |

**Method for every speed-vs-quality decision:** weighted criteria, then measured benchmarks (scripts in `/bench`), then normalised weighted score, then Pareto frontier, then ±30% weight-sensitivity check. Pick the robust Pareto-optimal option.
