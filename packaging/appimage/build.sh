#!/bin/bash
# Build an AppImage of the desktop app: packaging/appimage/build.sh [OUT_DIR]
# Needs appimagetool (https://github.com/AppImage/appimagetool) on PATH. GPUI loads Vulkan,
# Wayland/X11 and fontconfig from the host, so those aren't bundled. With BLACKBIRD_BIN_DIR
# set, it packages the binaries there (release builds use `make dist-docker`'s) instead of
# building them; VERSION overrides the version in the file name.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/appimage}
cd "$root"
bin=${BLACKBIRD_BIN_DIR:-}
if [ -z "$bin" ]; then
  cargo build --release --locked -p blackbird-app -p blackbird-cli
  bin=target/release
fi
app="$out/Blackbird.AppDir"
rm -rf "$app"
packaging/linux/install.sh "$app/usr" "$bin"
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
