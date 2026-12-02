#!/bin/bash
# Scripted UI perf run (plan E11.1, NFR-2): the app against the mock with 10k torrents,
# scrolling continuously and re-sorting every 5 s for $1 seconds (default 120). Prints
# frame-interval percentiles and exits non-zero if p95 > 8 ms or p99 > 16 ms.
# Needs a display (Wayland or X11) and a GPU; run it locally, not on a headless CI runner.
set -euo pipefail
secs=${1:-120}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build --release -q -p blackbird-app -p blackbird-testkit
tmp=$(mktemp -d)
trap 'kill $mock 2>/dev/null || true; rm -rf "$tmp"' EXIT
target/release/blackbird-testkit mock --torrents 10000 --tcp 127.0.0.1:15994 >"$tmp/mock.log" 2>&1 &
mock=$!
sleep 1
printf 'default_profile = "perf"\n\n[[profile]]\nname = "perf"\nurl = "scgi://127.0.0.1:15994"\n' >"$tmp/config.toml"
BLACKBIRD_MULTI_INSTANCE=1 BLACKBIRD_PERF_RUN="$secs" BLACKBIRD_CONFIG="$tmp/config.toml" \
  BLACKBIRD_STATE="$tmp/state.toml" BLACKBIRD_CRASH_DIR="$tmp/crash" target/release/blackbird-desktop
