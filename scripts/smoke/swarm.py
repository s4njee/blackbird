#!/usr/bin/env python3
"""Helpers for the install smoke test (plan E36.3), standard library only.

    swarm.py torrent DATA OUT.torrent ANNOUNCE   write a single-file .torrent for DATA
    swarm.py tracker PORT                        run a minimal HTTP tracker until killed
"""

import hashlib
import http.server
import os
import sys
import urllib.parse


def bencode(value) -> bytes:
    if isinstance(value, int):
        return b"i%de" % value
    if isinstance(value, str):
        value = value.encode()
    if isinstance(value, bytes):
        return b"%d:%s" % (len(value), value)
    if isinstance(value, list):
        return b"l" + b"".join(bencode(v) for v in value) + b"e"
    if isinstance(value, dict):
        return b"d" + b"".join(bencode(k) + bencode(value[k]) for k in sorted(value)) + b"e"
    raise TypeError(type(value))


def make_torrent(data_path: str, out: str, announce: str) -> None:
    piece = 1 << 16
    pieces = b""
    with open(data_path, "rb") as f:
        while chunk := f.read(piece):
            pieces += hashlib.sha1(chunk).digest()
    info = {"length": os.path.getsize(data_path), "name": os.path.basename(data_path),
            "piece length": piece, "pieces": pieces}
    with open(out, "wb") as f:
        f.write(bencode({"announce": announce, "info": info}))


def run_tracker(port: int) -> None:
    peers: dict[bytes, dict[tuple[str, int], None]] = {}

    class Tracker(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            url = urllib.parse.urlsplit(self.path)
            if not url.path.endswith("/announce"):
                # A scrape (or anything else): answer, but don't count it as a peer.
                body = bencode({"files": {}})
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return
            query = urllib.parse.parse_qs(url.query.encode("latin-1"))
            info_hash = query.get(b"info_hash", [b""])[0]
            peer = (self.client_address[0], int(query.get(b"port", [b"0"])[0]))
            swarm = peers.setdefault(info_hash, {})
            if query.get(b"event", [b""])[0] != b"stopped":
                swarm[peer] = None
            compact = b"".join(bytes(map(int, ip.split("."))) + p.to_bytes(2, "big")
                               for ip, p in swarm if (ip, p) != peer)
            body = bencode({"interval": 5, "min interval": 2, "peers": compact})
            # One line per announce, for the smoke test's diagnostics.
            print(f"announce from {peer[0]}:{peer[1]} event={query.get(b'event', [b''])[0].decode()} "
                  f"left={query.get(b'left', [b'?'])[0].decode()} -> {len(swarm) - (peer in swarm)} peer(s)",
                  file=sys.stderr, flush=True)
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *args):
            pass

    http.server.ThreadingHTTPServer(("127.0.0.1", port), Tracker).serve_forever()


if __name__ == "__main__":
    if sys.argv[1:2] == ["torrent"]:
        make_torrent(sys.argv[2], sys.argv[3], sys.argv[4])
    elif sys.argv[1:2] == ["tracker"]:
        run_tracker(int(sys.argv[2]))
    else:
        sys.exit(__doc__)
