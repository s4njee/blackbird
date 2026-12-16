#!/bin/sh
# Make the macOS app bundle of the desktop app:
#
#   packaging/macos/bundle.sh APP DESKTOP_BINARY [RTORRENT]
#
# Writes APP (for example dist/Blackbird.app): the desktop app in Contents/MacOS, the icon,
# and Blackbird's rtorrent in Contents/Helpers when RTORRENT is given (the app looks for it
# there). It registers for magnet: links and .torrent files, and is signed ad hoc so macOS
# runs it; it isn't notarized, so a downloaded copy needs "Open" from the Finder's context
# menu the first time.
set -eu
app=$1 desktop=$2 rtorrent=${3:-}
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$desktop" "$app/Contents/MacOS/blackbird-desktop"
install -m 644 "$root/packaging/macos/blackbird.icns" "$app/Contents/Resources/blackbird.icns"
if [ -n "$rtorrent" ]; then
  mkdir -p "$app/Contents/Helpers"
  install -m 755 "$rtorrent" "$app/Contents/Helpers/rtorrent"
fi
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
# Debug info off before signing: it is most of the binary's size (backlog-prod U1.4).
strip -S "$app/Contents/MacOS/"* 2>/dev/null || true
[ -z "$rtorrent" ] || codesign --force --sign - --timestamp=none "$app/Contents/Helpers/rtorrent"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
echo "bundle.sh: wrote $app"
