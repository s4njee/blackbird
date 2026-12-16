#!/bin/bash
# Build an AppImage of the desktop app: packaging/appimage/build.sh [OUT_DIR]
# Needs appimagetool (https://github.com/AppImage/appimagetool) on PATH. GPUI loads Vulkan,
# Wayland/X11 and fontconfig from the host, so those aren't bundled. With BLACKBIRD_BIN_DIR
# set, it packages the binaries there (release builds use `make dist-docker`'s) instead of
# building them; VERSION overrides the version in the file name.
#
# The AppImage is the one file a Linux desktop user downloads (backlog-prod U1.1), so it
# carries Blackbird's static rtorrent as a separate program, at usr/libexec/blackbird/rtorrent,
# where the desktop app looks for it (../libexec/blackbird/rtorrent from its own folder), with
# the licences. It comes from BLACKBIRD_RTORRENT, else ../libexec/blackbird/rtorrent next to
# BLACKBIRD_BIN_DIR, else `make rtorrent`'s dist/. The CLI stays in the archives.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/appimage}
cd "$root"
bin=${BLACKBIRD_BIN_DIR:-}
if [ -z "$bin" ]; then
  cargo build --release --locked -p blackbird-app -p blackbird-cli
  bin=target/release
fi
rtorrent=${BLACKBIRD_RTORRENT:-}
for candidate in "$bin/../libexec/blackbird/rtorrent" dist/libexec/blackbird/rtorrent; do
  [ -z "$rtorrent" ] && [ -x "$candidate" ] && rtorrent=$candidate
done
if [ -z "$rtorrent" ]; then
  echo "build.sh: no rtorrent to bundle; run \`make rtorrent\` or set BLACKBIRD_RTORRENT" >&2
  exit 1
fi
app="$out/Blackbird.AppDir"
rm -rf "$app"
packaging/linux/install.sh "$app/usr" "$bin"
rm -f "$app/usr/bin/blackbird-cli"
install -Dm755 "$rtorrent" "$app/usr/libexec/blackbird/rtorrent"
install -Dm644 LICENSE THIRD_PARTY_NOTICES.md -t "$app/usr/share/licenses/blackbird/"
licences=$(dirname "$rtorrent")/../../share/licenses
[ -d "$licences" ] && cp -R "$licences/." "$app/usr/share/licenses/"
# Line tables are for crash reports from builds of our own; the download stays small (U1.4).
command -v strip >/dev/null && strip --strip-debug "$app/usr/bin/blackbird-desktop" "$app/usr/libexec/blackbird/rtorrent"
cp packaging/linux/blackbird.desktop "$app/blackbird.desktop"
cp packaging/linux/icons/blackbird-256.png "$app/blackbird.png"
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/blackbird-desktop" "$@"
RUN
chmod +x "$app/AppRun"
version=${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
ARCH=$(uname -m) appimagetool "$app" "$out/Blackbird-$version-$(uname -m).AppImage"
rm -rf "$app"
