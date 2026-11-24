#!/bin/sh
set -eu
mkdir -p /run/rtorrent /session /downloads
rm -f /run/rtorrent/rpc.socket /session/rtorrent.lock
export HOME=/session
exec rtorrent -n -o import=/etc/rtorrent.rc
