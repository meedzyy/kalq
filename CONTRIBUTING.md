# Contributing to Kalq

Kalq is pre-alpha. Small fixes, clearer tutorials and reproducible bug reports are welcome.
Read the [code of conduct](CODE_OF_CONDUCT.md) and report security issues [privately](SECURITY.md).

## From branch to pull request

1. Fork [Kalq](https://github.com/meedzyy/kalq), clone your fork and create a focused branch from current `main` with `git switch -c fix/short-description`.
2. Add a regression test, make the change and update affected examples or guides. Use current stable Rust. Run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test`. For example changes also run `python3 example-projects/test_replay.py` and, with Kalq built, `python3 example-projects/test_examples.py` (each example on small synthetic fixtures, no network).
3. Review the diff, stage only intended files, then sign off each commit, for example `git commit -s -m "fix: handle blank CSV headings"`. The sign-off certifies the [Developer Certificate of Origin](https://developercertificate.org/).
4. Push the branch to your fork. Open a pull request against `main` explaining the problem, fix, test results and any limitations. Link the issue and respond to review. Keep sensitive data and generated files out of the PR.

## Ground rules
- **Commits:** [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `perf:`, `refactor:`, `test:`, `chore:`).
- **Versioning:** [SemVer](https://semver.org/). The plugin API is versioned separately.
- **Big changes need an RFC/ADR first.** Open a PR adding `docs/adr/NNNN-title.md` using the [template](docs/adr/0000-template.md).
- **Performance is a feature.** PRs touching hot paths must include benchmark results (`bench/`).
- **Tests required.** Every bug fix comes with a failing-then-passing test.
- **Cross-platform.** CI must be green on macOS, Linux and Windows.
- **A red test job may not be your change.** The test job downloads one pinned DuckDB extension (checked against a fixed checksum) from `extensions.duckdb.org`. If that download is unavailable the job fails closed; re-run it before looking for a bug in your pull request.

## Licensing
By contributing you agree your contributions are licensed under Apache-2.0 (inbound = outbound). Sign off commits with `git commit -s` ([DCO](https://developercertificate.org/)).
