# Contributing with a coding agent

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the relevant crate, guide and tests.
Keep changes focused, preserve public interfaces where possible and document user-visible changes.
Add a regression test before fixing a bug. Prefer vectorised operations in hot paths and
explain any new dependencies, including their licences.

Run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`
and `cargo test`. Report what changed, which checks ran and any remaining issues.
Keep private data, credentials and generated outputs out of contributions.
