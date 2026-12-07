#!/usr/bin/env sh
# Writes the synthetic 5,000-Table, 50,000-Field Project (single-file storage)
# used for the scale demo. The output is never committed: it goes under
# `target/`, which is git-ignored. Usage: examples/generate-scale-project.sh [dir]
set -eu
cd "$(dirname "$0")/.."
dir="${1:-target/scale-project}"
cargo run --release -p kpdb-app --example sample_project -- "$dir" full
echo "Open $dir in KpDbPlanner (or run: kpdb validate -p $dir)"
