#!/bin/sh
# Build the rtorrent Blackbird bundles, from the pinned release tarballs (plan E34.1).
#
#   third_party/rtorrent/build.sh [--dist DIR] [--jobs N] [--static]
#
# Downloads libtorrent and rtorrent (versions.env), checks their SHA-256 sums, builds
# libtorrent as a static library and links it into rtorrent, with the tinyxml2 XML-RPC
# backend (JSON-RPC is built in). The result is DIR/libexec/blackbird/rtorrent (DIR is
# dist/ by default), with rtorrent's licence and notices in DIR/share/doc/blackbird/rtorrent
# and the source tarballs in DIR/share/blackbird/source, as the GPL asks of anyone who
# redistributes the binary.
#
# Needs a C++17 compiler, make, pkg-config, curl, and the libcurl, OpenSSL, zlib and ncurses
# development files (`make check` lists each platform's packages). On macOS, install them with
# Homebrew (`brew install pkg-config curl openssl@3 ncurses`); the script finds them.
# --static links everything statically (used by the musl builder image, E34.3).
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
. "$here/versions.env"

dist=$root/dist
jobs=
static=no
while [ $# -gt 0 ]; do
  case $1 in
    --dist) dist=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    --static) static=yes; shift ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "build.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
case $dist in /*) ;; *) dist=$(pwd)/$dist ;; esac
if [ -z "$jobs" ]; then
  jobs=$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)
fi

say() { printf 'rtorrent: %s\n' "$*" >&2; }
fail() { say "$*"; exit 1; }

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

cache=${BLACKBIRD_RTORRENT_CACHE:-$here/.cache}
mkdir -p "$cache"
fetch() { # name sum
  file=$cache/$1-$RTORRENT_VERSION.tar.gz
  if [ ! -f "$file" ] || [ "$(sha256 "$file")" != "$2" ]; then
    say "downloading $1 $RTORRENT_VERSION"
    curl -fsSL --retry 3 -o "$file.part" "$RTORRENT_URL/$1-$RTORRENT_VERSION.tar.gz" \
      || fail "couldn't download $RTORRENT_URL/$1-$RTORRENT_VERSION.tar.gz"
    mv "$file.part" "$file"
  fi
  actual=$(sha256 "$file")
  [ "$actual" = "$2" ] || fail "$file: SHA-256 is $actual, expected $2 (versions.env)"
}
fetch libtorrent "$LIBTORRENT_SHA256"
fetch rtorrent "$RTORRENT_SHA256"

# Homebrew keeps curl, OpenSSL and ncurses out of the default search paths.
if [ "$(uname -s)" = Darwin ] && command -v brew >/dev/null 2>&1; then
  for formula in curl openssl@3 ncurses; do
    prefix=$(brew --prefix "$formula" 2>/dev/null) || continue
    PKG_CONFIG_PATH=$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}
    CPPFLAGS="-I$prefix/include ${CPPFLAGS:-}"
    LDFLAGS="-L$prefix/lib ${LDFLAGS:-}"
  done
  export PKG_CONFIG_PATH CPPFLAGS LDFLAGS
fi

# BLACKBIRD_RTORRENT_WORK fixes the build folder, so reproducible builds (E34.3) see the
# same paths every time; by default it's a fresh temporary folder.
if [ -n "${BLACKBIRD_RTORRENT_WORK:-}" ]; then
  work=$BLACKBIRD_RTORRENT_WORK
  rm -rf "$work" && mkdir -p "$work"
else
  work=$(mktemp -d "${TMPDIR:-/tmp}/blackbird-rtorrent.XXXXXX")
fi
trap 'rm -rf "$work"' EXIT
stage=$work/stage
tar -xzf "$cache/libtorrent-$RTORRENT_VERSION.tar.gz" -C "$work"
tar -xzf "$cache/rtorrent-$RTORRENT_VERSION.tar.gz" -C "$work"

link_flags=
if [ "$static" = yes ]; then
  # Static libcurl needs its own dependencies on the link line: ask pkg-config for them.
  # configure's test programs link with -static; libtool only links a fully static
  # program with -all-static (it takes -static to mean "prefer static libtool libraries").
  PKG_CONFIG="pkg-config --static"
  link_flags="-all-static${LDFLAGS:+ $LDFLAGS}"
  LDFLAGS="-static${LDFLAGS:+ $LDFLAGS}"
  export PKG_CONFIG LDFLAGS
fi

say "building libtorrent $RTORRENT_VERSION"
(
  cd "$work/libtorrent-$RTORRENT_VERSION"
  ./configure --prefix="$stage" --disable-debug --disable-shared --enable-static >"$work/libtorrent.log" 2>&1 \
    || { tail -30 "$work/libtorrent.log" >&2; exit 1; }
  make -j"$jobs" >>"$work/libtorrent.log" 2>&1 && make install >>"$work/libtorrent.log" 2>&1 \
    || { tail -30 "$work/libtorrent.log" >&2; exit 1; }
) || fail "libtorrent failed to build"

say "building rtorrent $RTORRENT_VERSION"
(
  cd "$work/rtorrent-$RTORRENT_VERSION"
  env PKG_CONFIG_PATH="$stage/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}" \
    ./configure --prefix="$stage" --disable-debug --with-xmlrpc-tinyxml2 >"$work/rtorrent.log" 2>&1 \
    || { tail -30 "$work/rtorrent.log" >&2; exit 1; }
  if [ -n "$link_flags" ]; then set -- LDFLAGS="$link_flags"; else set --; fi
  make -j"$jobs" "$@" >>"$work/rtorrent.log" 2>&1 && make install-strip "$@" >>"$work/rtorrent.log" 2>&1 \
    || { tail -30 "$work/rtorrent.log" >&2; exit 1; }
) || fail "rtorrent failed to build"

mkdir -p "$dist/libexec/blackbird" "$dist/share/doc/blackbird/rtorrent" "$dist/share/blackbird/source"
install -m 755 "$stage/bin/rtorrent" "$dist/libexec/blackbird/rtorrent"
for project in libtorrent rtorrent; do
  for file in COPYING AUTHORS README.md README; do
    src=$work/$project-$RTORRENT_VERSION/$file
    [ -f "$src" ] && install -m 644 "$src" "$dist/share/doc/blackbird/rtorrent/$project-$file"
  done
  install -m 644 "$cache/$project-$RTORRENT_VERSION.tar.gz" "$dist/share/blackbird/source/"
done
install -m 755 "$here/build.sh" "$dist/share/blackbird/source/build-rtorrent.sh"
install -m 644 "$here/versions.env" "$dist/share/blackbird/source/versions.env"

version=$("$dist/libexec/blackbird/rtorrent" -h 2>/dev/null | head -1 || true)
say "built $dist/libexec/blackbird/rtorrent (${version:-version unknown})"
