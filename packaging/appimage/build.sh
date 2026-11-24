#!/bin/bash
# Build an AppImage: packaging/appimage/build.sh [OUT_DIR]
# Needs appimagetool (https://github.com/AppImage/appimagetool) on PATH. GPUI loads Vulkan,
# Wayland/X11 and fontconfig from the host, so those aren't bundled.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/appimage}
cd "$root"
cargo build --release --locked -p rstorrent-app -p rstorrent-cli
app="$out/rstorrent.AppDir"
rm -rf "$app"
packaging/linux/install.sh "$app/usr" target/release
cp packaging/linux/rstorrent.desktop "$app/rstorrent.desktop"
cp packaging/linux/rstorrent.svg "$app/rstorrent.svg"
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/rstorrent" "$@"
RUN
chmod +x "$app/AppRun"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ARCH=$(uname -m) appimagetool "$app" "$out/rstorrent-$version-$(uname -m).AppImage"
