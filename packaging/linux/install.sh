#!/bin/sh
# Install Blackbird's desktop app into a prefix: install.sh PREFIX BINDIR
# (used by the PKGBUILDs and the AppImage recipe).
set -eu
prefix=$1
bin=$2
here=$(cd "$(dirname "$0")" && pwd)
install -Dm755 "$bin/blackbird-desktop" "$prefix/bin/blackbird-desktop"
[ -f "$bin/blackbird-cli" ] && install -Dm755 "$bin/blackbird-cli" "$prefix/bin/blackbird-cli"
install -Dm644 "$here/blackbird.desktop" "$prefix/share/applications/blackbird.desktop"
install -Dm644 "$here/blackbird.svg" "$prefix/share/icons/hicolor/scalable/apps/blackbird.svg"
for png in "$here"/icons/blackbird-*.png; do
  size=$(basename "$png" .png | sed 's/blackbird-//')
  install -Dm644 "$png" "$prefix/share/icons/hicolor/${size}x${size}/apps/blackbird.png"
done
