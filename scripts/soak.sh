#!/bin/bash
# Soak test (plan E11.1): the app against the mock with 10k torrents for $1 seconds
# (default 24 h), sampling its resident memory every minute. After a warm-up of a tenth of
# the run (at least 2 minutes) it fails if memory grew by more than 5%.
# Use BLACKBIRD_SOAK_URL to run against a real daemon instead of the mock (e.g. the Docker
# one with 10k fixtures). Needs a display.
set -euo pipefail
secs=${1:-86400}
interval=${SOAK_INTERVAL:-60}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build --release -q -p blackbird-app -p blackbird-testkit
tmp=$(mktemp -d)
cleanup() { kill ${app:-} ${mock:-} 2>/dev/null || true; }
trap cleanup EXIT
url=${BLACKBIRD_SOAK_URL:-}
if [ -z "$url" ]; then
  target/release/blackbird-testkit mock --torrents 10000 --tcp 127.0.0.1:15995 >"$tmp/mock.log" 2>&1 &
  mock=$!
  url=scgi://127.0.0.1:15995
  sleep 1
fi
printf 'default_profile = "soak"\n\n[[profile]]\nname = "soak"\nurl = "%s"\n' "$url" >"$tmp/config.toml"
BLACKBIRD_MULTI_INSTANCE=1 BLACKBIRD_CONFIG="$tmp/config.toml" BLACKBIRD_STATE="$tmp/state.toml" \
  BLACKBIRD_CRASH_DIR="$tmp/crash" target/release/blackbird-desktop >"$tmp/app.log" 2>&1 &
app=$!
warmup=$(( secs / 10 > 120 ? secs / 10 : 120 ))
start=$(date +%s)
echo "elapsed_s,rss_kib" | tee soak.csv
while :; do
  sleep "$interval"
  now=$(( $(date +%s) - start ))
  rss=$(awk '/VmRSS/ {print $2}' /proc/$app/status 2>/dev/null) || { echo "the app exited"; exit 1; }
  echo "$now,$rss" | tee -a soak.csv
  [ "$now" -ge "$secs" ] && break
done
# RSS swings with allocator churn, so compare medians: the first and the last fifth of the
# samples after the warm-up.
python3 - "$warmup" <<'PY'
import csv, statistics, sys
warmup = int(sys.argv[1])
rows = [(int(r["elapsed_s"]), int(r["rss_kib"])) for r in csv.DictReader(open("soak.csv"))]
after = [rss for t, rss in rows if t >= warmup]
if len(after) < 10:
    sys.exit(f"only {len(after)} samples after the warm-up; run longer")
k = max(1, len(after) // 5)
first, last = statistics.median(after[:k]), statistics.median(after[-k:])
growth = (last - first) * 100 / first
print(f"median RSS after warm-up: {first:.0f} KiB, at the end: {last:.0f} KiB, growth {growth:+.1f}% (limit 5%)")
sys.exit(1 if growth > 5 else 0)
PY
