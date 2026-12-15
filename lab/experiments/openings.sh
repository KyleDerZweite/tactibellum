#!/usr/bin/env bash
# One held-out, seat-swapped self-play experiment. Run from the repository root.
set -euo pipefail
cargo build --locked --profile sim -p tb-tools
run=$(mktemp -d target/openings.XXXXXX)
python3 -m lab matrices "$run/games.jsonl" --per-split "${1:-2}"
python3 -m lab arena "$run/games.jsonl" > "$run/report.json"
echo "$run/report.json"
