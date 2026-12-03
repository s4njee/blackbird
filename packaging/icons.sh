#!/bin/sh
# Make the app icons from the artwork, docs/design/blackbird-icon.jpg (600×600):
#
#   packaging/icons.sh [--iconset DIR]
#
# Linux: packaging/linux/icons/blackbird-SIZE.png, the full square with rounded corners.
# macOS: packaging/macos/blackbird.icns, on Apple's icon grid (an 824 px rounded square
# centred on a 1024 px canvas) so it sits with the other icons in the Dock. Needs ImageMagick;
# the .icns also needs iconutil, which only macOS has: elsewhere, --iconset DIR writes the
# images instead, for `iconutil -c icns -o packaging/macos/blackbird.icns DIR` on a Mac.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
art=$root/docs/design/blackbird-icon.jpg
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

rounded() { # size radius out
  magick "$art" -filter Lanczos -resize "$1x$1" -alpha set \
    \( -size "$1x$1" xc:none -fill white -draw "roundrectangle 0,0,$(($1 - 1)),$(($1 - 1)),$2,$2" \) \
    -compose DstIn -composite "$3"
}
png() { # in size out
  magick "$1" -filter Lanczos -resize "$2x$2" -strip -define png:exclude-chunks=date,time "PNG32:$3"
}

rounded 600 108 "$tmp/linux.png"
for size in 16 32 48 64 128 256 512; do
  png "$tmp/linux.png" "$size" "$root/packaging/linux/icons/blackbird-$size.png"
done

iconset=
[ "${1:-}" = --iconset ] && iconset=$2
if [ -n "$iconset" ] || command -v iconutil >/dev/null; then
  rounded 824 185 "$tmp/shape.png"
  magick -size 1024x1024 xc:none "$tmp/shape.png" -gravity center -composite "$tmp/mac.png"
  set=${iconset:-$tmp/blackbird.iconset}
  mkdir -p "$set"
  for size in 16 32 128 256 512; do
    png "$tmp/mac.png" "$size" "$set/icon_${size}x${size}.png"
    png "$tmp/mac.png" "$((size * 2))" "$set/icon_${size}x${size}@2x.png"
  done
  [ -n "$iconset" ] || iconutil -c icns -o "$root/packaging/macos/blackbird.icns" "$set"
else
  echo "icons.sh: no iconutil, so packaging/macos/blackbird.icns is unchanged (see --iconset)" >&2
fi
