#!/usr/bin/env bash
# Regenerates golden/<ver>.txt for every version (or the ones given as arguments):
#   Rust samples -> candidate frames -> real game codecs (Oracle.java) -> golden file.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../../.."
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target-proto}"
vers=("$@"); [ ${#vers[@]} -eq 0 ] && vers=(26.1.2 26.2 26.3)
cd "${GOLEM_CARGO_ROOT:-$root}"
heavy cargo build -q -p golem-proto --example golden_candidates
for v in "${vers[@]}"; do
  cand="$CARGO_TARGET_DIR/golden-cand-$v.txt"
  "$CARGO_TARGET_DIR/debug/examples/golden_candidates" "$v" > "$cand"
  "$here/run.sh" "$v" "$cand" "$here/$v.txt" 2>&1 | grep -E "^oracle:|Exception|error:" || true
done
