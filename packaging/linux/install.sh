#!/bin/sh
# Install rstorrent into a prefix: install.sh PREFIX BINDIR
# (used by the PKGBUILDs and the AppImage recipe).
set -eu
prefix=$1
bin=$2
here=$(cd "$(dirname "$0")" && pwd)
install -Dm755 "$bin/rstorrent" "$prefix/bin/rstorrent"
[ -f "$bin/rstorrent-cli" ] && install -Dm755 "$bin/rstorrent-cli" "$prefix/bin/rstorrent-cli"
install -Dm644 "$here/rstorrent.desktop" "$prefix/share/applications/rstorrent.desktop"
install -Dm644 "$here/rstorrent.svg" "$prefix/share/icons/hicolor/scalable/apps/rstorrent.svg"
for png in "$here"/icons/rstorrent-*.png; do
  size=$(basename "$png" .png | sed 's/rstorrent-//')
  install -Dm644 "$png" "$prefix/share/icons/hicolor/${size}x${size}/apps/rstorrent.png"
done
