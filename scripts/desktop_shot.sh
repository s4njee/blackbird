#!/bin/sh
# Screenshot the desktop app against the mock, in a headless KWin so nothing shows on your
# screen (plan M19: compare with design frame 2a in docs/design/desktop.dc.html):
#
#   scripts/desktop_shot.sh OUT.png [DEMO_COMMAND]
#
# The window is 1440×880 like frame 2a, with 412 torrents on a frozen clock. DEMO_COMMAND is
# passed as BLACKBIRD_DEMO_COMMAND (a row command run on the first row once loaded, or
# app:<command>). BLACKBIRD_SHOT_SERVERS=2 adds a second server ("mars.local", 38 torrents,
# connected at launch); BLACKBIRD_SHOT_FULL=1 captures the whole screen (for the tray popover,
# a layer-shell surface). Needs kwin_wayland and spectacle (KDE); builds the release binaries.
set -eu
out=$(realpath -m "$1")
demo=${2:-select}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build --release -q -p blackbird-app -p blackbird-testkit
tmp=$(mktemp -d)
port=$((20000 + $$ % 10000))
target/release/blackbird-testkit mock --torrents 412 --tcp "127.0.0.1:$port" --frozen 1764000000 \
  >"$tmp/mock.log" 2>&1 &
mock=$!
trap 'kill $mock 2>/dev/null || true; rm -rf "$tmp"' EXIT
# BLACKBIRD_SHOT_URL replaces the first server's address (for example an ssh:// one).
printf 'default_profile = "seedbox.local"\n\n[[profile]]\nname = "seedbox.local"\nurl = "%s"\n' \
  "${BLACKBIRD_SHOT_URL:-scgi://127.0.0.1:$port}" >"$tmp/config.toml"
# BLACKBIRD_SHOT_SERVERS=2: a second server, connected at launch (E25.1).
if [ "${BLACKBIRD_SHOT_SERVERS:-1}" -ge 2 ]; then
  target/release/blackbird-testkit mock --torrents 38 --tcp "127.0.0.1:$((port + 1))" --frozen 1764000000 \
    >"$tmp/mock2.log" 2>&1 &
  mock2=$!
  trap 'kill $mock $mock2 2>/dev/null || true; rm -rf "$tmp"' EXIT
  printf '\n[[profile]]\nname = "mars.local"\nurl = "scgi://127.0.0.1:%s"\nconnect_at_launch = true\n' \
    "$((port + 1))" >>"$tmp/config.toml"
fi
# A saved window: 1440×880 at the top left of the virtual screen. BLACKBIRD_SHOT_TINT picks a
# background tint for the dark themes (blue, violet, green, teal, red, brown).
: >"$tmp/state.toml"
[ -n "${BLACKBIRD_SHOT_TINT:-}" ] && printf 'tint = "%s"\n\n' "$BLACKBIRD_SHOT_TINT" >>"$tmp/state.toml"
printf '[window]\nx = 0.0\ny = 0.0\nwidth = 1440.0\nheight = 880.0\nmaximized = false\n' >>"$tmp/state.toml"
shot=a
[ -n "${BLACKBIRD_SHOT_FULL:-}" ] && shot=f
cat >"$tmp/session.sh" <<EOF
#!/bin/sh
BLACKBIRD_MULTI_INSTANCE=1 BLACKBIRD_CONFIG="$tmp/config.toml" BLACKBIRD_STATE="$tmp/state.toml" \
  BLACKBIRD_CRASH_DIR="$tmp/crash" BLACKBIRD_DEMO_COMMAND="$demo" XDG_DATA_HOME="$tmp/data" \
  "$root/target/release/blackbird-desktop" >"$tmp/app.log" 2>&1 &
app=\$!
sleep "${BLACKBIRD_SHOT_WAIT:-6}"
spectacle -b -n -$shot -o "$out" >"$tmp/spectacle.log" 2>&1
kill \$app
EOF
chmod +x "$tmp/session.sh"
dbus-run-session -- kwin_wayland --virtual --width 1600 --height 1000 --scale 1 \
  --socket "wayland-bbshot-$$" --exit-with-session "$tmp/session.sh" >"$tmp/kwin.log" 2>&1
[ -s "$out" ] || { echo "desktop_shot.sh: no screenshot; app log:" >&2; cat "$tmp/app.log" >&2; exit 1; }
echo "wrote $out"
