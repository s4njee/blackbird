#!/bin/sh
# W-S6: probe rtorrent for the Wave 1 stories (plan E28.1) and record the
# responses. Run against the Docker harness (docker/rtorrent-0.15), never a
# daemon you care about: it sets custom fields and loads probe torrents,
# then removes what it loaded.
#
#   sh docs/spikes/ws6-probe.sh [scgi://127.0.0.1:15000] > docs/spikes/ws6-responses.jsonl
#
# Needs: go (builds rstorrent-web's rpc command), python3, and the harness's
# downloads folder at docker/rtorrent-0.15/run/downloads (seen as /downloads).
set -eu

url=${1:-scgi://127.0.0.1:15000}
root=$(cd "$(dirname "$0")/../.." && pwd)
downloads=$root/docker/rtorrent-0.15/run/downloads
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$root/web" && go build -o "$work/rsw" ./cmd/rstorrent-web)

# call METHOD ARGS... : prints one JSON line {"call": [...], "response": ...}
call() {
	out=$("$work/rsw" rpc call -url "$url" "$@" 2>/dev/null || true)
	python3 -c 'import json,sys; print(json.dumps({"call": sys.argv[1:-1], "response": json.loads(sys.argv[-1]) if sys.argv[-1] else None}))' "$@" "$out"
}

first=$("$work/rsw" rpc call -url "$url" download_list 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)[0])')

# Methods the Wave 1 stories rely on (and ones the backlog asked about).
"$work/rsw" rpc call -url "$url" system.listMethods 2>/dev/null | python3 -c '
import json, sys
want = ["d.custom", "d.custom.set", "d.custom.keys", "d.custom.items", "d.loaded_file", "d.tied_to_file",
        "session.path", "d.timestamp.finished", "d.timestamp.started", "d.timestamp.last_active",
        "d.load_date", "d.creation_date", "p.is_incoming", "network.listen.port", "d.free_diskspace",
        "add_peer", "d.add_peer", "ipv4_filter.load", "ipv4_filter.add_address", "network.bind_address.set",
        "network.proxy_address.set", "network.http.proxy_address.set", "f.prioritize_first.enable",
        "f.prioritize_last.enable", "d.session_file"]
have = set(json.load(sys.stdin))
print(json.dumps({"call": ["system.listMethods"], "response": {m: m in have for m in want}}))'

# Custom fields: namespaced keys round-trip; unknown keys read as "".
call d.custom.set "$first" rstorrent.ws6 "linux,iso"
call d.custom "$first" rstorrent.ws6
call d.custom "$first" rstorrent.ws6-unset
call d.custom.keys "$first"
call d.custom.set "$first" rstorrent.ws6 ""

# Session copy and timestamps.
call session.path
call d.loaded_file "$first"
call d.timestamp.finished "$first"
call d.creation_date "$first"
call network.listen.port

# Load-time directories, single- and multi-file.
mkdir -p "$downloads/ws6"
python3 - "$downloads/ws6" > "$work/hashes" <<'EOF'
import hashlib, sys
def b(v):
    if isinstance(v, int): return b"i%de" % v
    if isinstance(v, str): v = v.encode()
    if isinstance(v, bytes): return b"%d:" % len(v) + v
    if isinstance(v, list): return b"l" + b"".join(b(x) for x in v) + b"e"
    return b"d" + b"".join(b(k) + b(v[k]) for k in sorted(v)) + b"e"
for name, multi in [("ws6-multi-dir", 1), ("ws6-multi-base", 1), ("ws6-single-dir", 0), ("ws6-single-base", 0)]:
    info = ({"name": name, "piece length": 16384, "pieces": b"\0" * 20,
             "files": [{"length": 10, "path": ["a.bin"]}, {"length": 20, "path": ["sub", "b.bin"]}]}
            if multi else {"name": name + ".bin", "piece length": 16384, "pieces": b"\0" * 20, "length": 30})
    meta = {"announce": "http://tracker.ws6.invalid/announce", "comment": "W-S6 probe", "created by": "ws6",
            "creation date": 1796000000, "info": info}
    open(f"{sys.argv[1]}/{name}.torrent", "wb").write(b(meta))
    print(name, hashlib.sha1(b(info)).hexdigest().upper())
EOF
while read -r name hash; do
	case $name in
	*-dir) cmd="d.directory.set=/downloads/ws6/incomplete" ;;
	*) cmd="d.directory_base.set=/downloads/ws6/incomplete" ;;
	esac
	call load.normal "" "/downloads/ws6/$name.torrent" "$cmd" > /dev/null
	sleep 1
	call d.directory "$hash"
	call d.loaded_file "$hash"
	call d.erase "$hash" > /dev/null
done < "$work/hashes"
rm -rf "$downloads/ws6"
