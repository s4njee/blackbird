#!/bin/sh
# Install smoke test (plan E36.3): from an installed or unpacked Blackbird to a finished
# download, the way a new user gets there.
#
#   scripts/smoke-test.sh PREFIX [NEW_PREFIX]
#
# PREFIX holds bin/blackbird and libexec/blackbird/rtorrent (`make install PREFIX=…`, or an
# unpacked release archive). In a throwaway home folder it runs `blackbird init`, then
# `blackbird serve` (which starts the bundled rtorrent), signs in, adds a .torrent over the
# API, and waits until the file arrives from a second rtorrent seeding it through a local
# tracker. Needs python3 and curl. Exits 0 when the download is complete and intact.
#
# With NEW_PREFIX, it then upgrades (E36.4): stops Blackbird, starts NEW_PREFIX's on the same
# home folder, and checks that the browser stays signed in, rtorrent still has the torrent
# (complete, from its session) and the download is untouched.
set -eu
prefix=$(cd "$1" && pwd)
new_prefix=${2:+$(cd "$2" && pwd)}
here=$(cd "$(dirname "$0")" && pwd)
blackbird=$prefix/bin/blackbird
rtorrent=$prefix/libexec/blackbird/rtorrent
[ -x "$blackbird" ] && [ -x "$rtorrent" ] || { echo "smoke: no bin/blackbird and libexec/blackbird/rtorrent in $prefix" >&2; exit 2; }

home=$(mktemp -d /tmp/bbsmoke.XXXXXX)
pids=
cleanup() {
  for pid in $pids; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  [ -n "${KEEP:-}" ] || rm -rf "$home"
}
trap cleanup EXIT INT TERM
say() { printf 'smoke: %s\n' "$*"; }
sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
export HOME=$home XDG_CONFIG_HOME=$home/.config XDG_DATA_HOME=$home/.local/share XDG_STATE_HOME=$home/.local/state
unset BLACKBIRD_LISTEN BLACKBIRD_DAEMON_URL BLACKBIRD_BASE_PATH 2>/dev/null || true

console=$(free_port); leech_port=$(free_port); seed_port=$(free_port); tracker=$(free_port)
"$blackbird" version

say "a tracker on $tracker and a seeding rtorrent on $seed_port"
python3 "$here/smoke/swarm.py" tracker "$tracker" 2> "$home/tracker.log" & pids="$pids $!"
mkdir -p "$home/seed/data" "$home/seed/session"
head -c 6000000 /dev/urandom > "$home/seed/data/smoke-payload.bin"
python3 "$here/smoke/swarm.py" torrent "$home/seed/data/smoke-payload.bin" "$home/smoke.torrent" "http://127.0.0.1:$tracker/announce"
cat > "$home/seed/rtorrent.rc" <<RC
system.daemon.set = true
session.path.set = $home/seed/session
directory.default.set = $home/seed/data
network.port_range.set = $seed_port-$seed_port
network.port_random.set = no
# Listen on IPv4: on macOS a socket on [::] accepts only IPv6, and the test's peers use 127.0.0.1.
# (Blackbird's own rtorrent does this itself on macOS, ADR-0014.)
network.bind_address.set = 0.0.0.0
dht.mode.set = disable
protocol.pex.set = no
trackers.use_udp.set = no
log.open_file = debug, $home/seed/debug.log
log.add_output = debug, debug
log.add_output = peer_debug, debug
log.add_output = tracker_debug, debug
log.add_output = socket_debug, debug
load.start_verbose = $home/smoke.torrent
RC
HOME=$home/seed "$rtorrent" -n -o "import=$home/seed/rtorrent.rc" > "$home/seed/log" 2>&1 & pids="$pids $!"

say "blackbird init"
printf 'smoke-test-password\n' | "$blackbird" init --downloads "$home/Downloads" --port "$leech_port" \
  --listen "127.0.0.1:$console" --user smoke --password-stdin

# rtorrent's own debug log for Blackbird's rtorrent too, read only if the download fails.
mkdir -p "$XDG_STATE_HOME/blackbird/rtorrent"
printf 'log.open_file = debug, %s\nlog.add_output = debug, debug\nlog.add_output = peer_debug, debug\nlog.add_output = tracker_debug, debug\nlog.add_output = socket_debug, debug\n' "$home/managed-debug.log" \
  > "$XDG_STATE_HOME/blackbird/rtorrent/custom.rc"

say "blackbird serve"
base=http://127.0.0.1:$console
serve() { # binary log
  "$1" serve > "$2" 2>&1 & serve_pid=$!; pids="$pids $serve_pid"
  i=0
  until [ "$(curl -s -o /dev/null -w '%{http_code}' "$base/readyz")" = 200 ]; do
    i=$((i + 1)); [ $i -lt 60 ] || { cat "$2"; say "the console never saw rtorrent connected"; exit 1; }
    sleep 1
  done
}
serve "$blackbird" "$home/serve.log"

say "signing in and adding the torrent"
jar=$home/cookies
csrf=$(curl -sf -c "$jar" -H "Origin: $base" -H 'Content-Type: application/json' \
  -d '{"username":"smoke","password":"smoke-test-password"}' "$base/api/v1/session" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["csrfToken"])')
curl -sf -b "$jar" -H "Origin: $base" -H "X-CSRF-Token: $csrf" \
  -F "files=@$home/smoke.torrent;type=application/x-bittorrent" -F 'options={"start":true};type=application/json' \
  "$base/api/v1/torrents"
echo

say "waiting for the download"
want=$(sha "$home/seed/data/smoke-payload.bin")
i=0
while :; do
  got=$(sha "$home/Downloads/smoke-payload.bin" 2>/dev/null || true)
  [ "$got" = "$want" ] && break
  i=$((i + 1))
  if [ $i -ge 120 ]; then
    say "the download didn't finish in 2 minutes"
    hash=$(python3 -c 'import hashlib,sys; d=open(sys.argv[1],"rb").read(); i=d.index(b"4:info")+6; print(hashlib.sha1(d[i:-1]).hexdigest().upper())' "$home/smoke.torrent")
    for tab in general trackers peers; do
      say "the torrent's $tab:"; curl -s -b "$jar" "$base/api/v1/torrents/$hash/$tab" | head -c 1500; echo
    done
    say "the tracker:"; tail -20 "$home/tracker.log"
    say "the server:"; tail -20 "$home/serve.log"
    say "Blackbird's rtorrent:"; tail -20 "$home/.local/state/blackbird/rtorrent/rtorrent.log" 2>/dev/null
    say "the seeding rtorrent:"; tail -20 "$home/seed/log"
    for log in "$home/managed-debug.log" "$home/seed/debug.log"; do
      say "$log (connections):"
      grep -viE "resource_manager|file_list|chunk_list|hash_torrent" "$log" 2>/dev/null | tail -60
    done
    exit 1
  fi
  sleep 1
done
say "downloaded and verified ($(wc -c < "$home/Downloads/smoke-payload.bin") bytes) in about ${i}s"

[ -n "$new_prefix" ] || exit 0

say "upgrading to $new_prefix"
hash=$(python3 -c 'import hashlib,sys; d=open(sys.argv[1],"rb").read(); i=d.index(b"4:info")+6; print(hashlib.sha1(d[i:-1]).hexdigest().upper())' "$home/smoke.torrent")
kill "$serve_pid"; wait "$serve_pid" 2>/dev/null || true
"$new_prefix/bin/blackbird" version
serve "$new_prefix/bin/blackbird" "$home/serve-upgraded.log"
code=$(curl -s -o /dev/null -w '%{http_code}' -b "$jar" "$base/api/v1/session")
[ "$code" = 200 ] || { say "the browser was signed out by the upgrade ($code)"; exit 1; }
i=0
until curl -sf -b "$jar" "$base/api/v1/torrents/$hash/general" | grep -q '"completed":6000000'; do
  i=$((i + 1)); [ $i -lt 30 ] || { tail -20 "$home/serve-upgraded.log"; say "rtorrent lost the torrent in the upgrade"; exit 1; }
  sleep 1
done
[ "$(sha "$home/Downloads/smoke-payload.bin")" = "$want" ] || { say "the download changed"; exit 1; }
say "upgraded: still signed in, the torrent complete in rtorrent's session, the download intact"
