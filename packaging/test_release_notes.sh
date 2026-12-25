#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

# Use the workflow's awk program so this check follows changes to extraction.
program=$(sed -n "s/^ *awk '\(.*\)' CHANGELOG.md > release-notes.md$/\1/p" .github/workflows/release.yml)
export TAG=v0.1.0-alpha.1
notes=$(awk "$program" CHANGELOG.md)
grep -q '[^[:space:]]' <<< "$notes"
with_links=$({ cat CHANGELOG.md; printf '\n[Unreleased]: link\n'; } | awk "$program")
[[ "$with_links" == "$notes" ]]
