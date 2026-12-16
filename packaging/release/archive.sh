#!/bin/sh
# Make a release archive from a build (plan E36.2):
#
#   packaging/release/archive.sh DIST OUT VERSION TARGET
#
# DIST is `make`'s dist/ or `make dist-docker`'s dist-docker/; TARGET names the platform
# (linux-x86_64, linux-aarch64, macos-arm64, macos-x86_64). Writes OUT/blackbird-VERSION-TARGET.tar.gz,
# whose blackbird-VERSION/ folder is laid out like an installed prefix, so it runs from wherever
# it's unpacked (bin/blackbird finds ../libexec/blackbird/rtorrent). If DIST has a source/
# folder (rtorrent's complete source, from build.sh --sources), it becomes
# OUT/rtorrent-source-VERSION.tar.gz instead of going into the archive.
set -eu
dist=$1 out=$2 version=$3 target=$4
root=$(cd "$(dirname "$0")/../.." && pwd)
name=blackbird-$version
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$out" "$stage/$name"

for part in bin libexec share Blackbird.app; do
  [ -d "$dist/$part" ] && cp -R "$dist/$part" "$stage/$name/"
done
[ -x "$stage/$name/bin/blackbird" ] || { echo "archive.sh: $dist has no bin/blackbird" >&2; exit 1; }
[ -x "$stage/$name/libexec/blackbird/rtorrent" ] || { echo "archive.sh: $dist has no bundled rtorrent" >&2; exit 1; }
install -m 644 "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$stage/$name/"
# Debug info is for crash reports from our own builds; without it the desktop app is 38 MB
# rather than 250 (backlog-prod U1.4). macOS binaries are signed by bundle.sh, which strips
# them first.
case $target in
  linux-*) command -v strip >/dev/null && strip --strip-debug "$stage/$name"/bin/* "$stage/$name/libexec/blackbird/rtorrent" ;;
esac
cat > "$stage/$name/README.txt" <<TEXT
Blackbird $version ($target)

  bin/blackbird init      set up: downloads folder, port and first user
  bin/blackbird serve     run the web console and Blackbird's rtorrent
  bin/blackbird service install   start it when you log in

Move this folder wherever you like (for example ~/.local/opt/blackbird) and put its bin/ on
your PATH. The user guide: https://s4njee.github.io/blackbird/

Blackbird is MIT-licensed (LICENSE). It bundles rtorrent, a separate program under the GPL
(version 2 or later), in libexec/blackbird/; THIRD_PARTY_NOTICES.md lists every component and
licence. rtorrent's complete source is published with this release as
rtorrent-source-$version.tar.gz.
TEXT
if [ -d "$stage/$name/Blackbird.app" ]; then
  cat >> "$stage/$name/README.txt" <<TEXT

The desktop app is Blackbird.app: drag it to Applications. It isn't notarized, so the first
time, open it with Open from the Finder's context menu.
TEXT
fi

# Reproducible archives: fixed order, owner and times.
mtime=${SOURCE_DATE_EPOCH:-0}
find "$stage" -exec touch -h -d "@$mtime" {} + 2>/dev/null || true
pack() { # dir-in-stage archive
  (cd "$stage" && find "$1" -print | LC_ALL=C sort | tar -cf - --no-recursion --owner=0 --group=0 --numeric-owner -T - 2>/dev/null \
    || find "$1" -print | LC_ALL=C sort | tar -cf - -n -T -) | gzip -9n > "$2"
}
pack "$name" "$out/$name-$target.tar.gz"
echo "wrote $out/$name-$target.tar.gz"

if [ -d "$dist/source" ]; then
  mkdir -p "$stage/rtorrent-source-$version"
  cp -R "$dist/source/." "$stage/rtorrent-source-$version/"
  find "$stage/rtorrent-source-$version" -exec touch -h -d "@$mtime" {} + 2>/dev/null || true
  pack "rtorrent-source-$version" "$out/rtorrent-source-$version.tar.gz"
  echo "wrote $out/rtorrent-source-$version.tar.gz"
fi
