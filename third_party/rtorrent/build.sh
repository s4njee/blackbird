#!/bin/sh
# Build the rtorrent Blackbird bundles, from the pinned release tarballs (plan E34.1).
#
#   third_party/rtorrent/build.sh [--dist DIR] [--jobs N] [--static] [--sources DIR]
#   third_party/rtorrent/build.sh --fetch [--static]   (download and check the sources only)
#
# Downloads libtorrent and rtorrent (versions.env), checks their SHA-256 sums, builds
# libtorrent as a static library and links it into rtorrent, with the tinyxml2 XML-RPC
# backend (JSON-RPC is built in). The result is DIR/libexec/blackbird/rtorrent (DIR is
# dist/ by default), with the licences and notices of everything in it in
# DIR/share/doc/blackbird/rtorrent. --sources DIR also copies every source tarball, this script
# and versions.env there: the complete source the GPL asks anyone redistributing the binary to
# offer (release builds attach it to the release, E36.2).
#
# Needs a C++17 compiler, make, pkg-config, curl, and the libcurl, OpenSSL, zlib and ncurses
# development files (`make check` lists each platform's packages). On macOS, install them with
# Homebrew (`brew install pkg-config curl openssl@3 ncurses`); the script finds them.
# --static links everything statically (the musl builder image, E34.3). It then also builds
# zlib, OpenSSL, a minimal libcurl (HTTP and HTTPS only) and ncurses from the pinned sources in
# versions.env and ships them with rtorrent's, so a release offers the complete source of the
# binary (E36.1); the C library and the compiler's runtime come from the toolchain.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
. "$here/versions.env"

dist=$root/dist
jobs=
static=no
fetch_only=no
sources=
while [ $# -gt 0 ]; do
  case $1 in
    --fetch) fetch_only=yes; shift ;;
    --sources) sources=$2; shift 2 ;;
    --dist) dist=$2; shift 2 ;;
    --jobs) jobs=$2; shift 2 ;;
    --static) static=yes; shift ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) echo "build.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
case $dist in /*) ;; *) dist=$(pwd)/$dist ;; esac
case $sources in ""|/*) ;; *) sources=$(pwd)/$sources ;; esac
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
fetch() { # file url sum
  file=$cache/$1
  sum=$3
  if [ ! -f "$file" ] || [ "$(sha256 "$file")" != "$sum" ]; then
    say "downloading $1"
    fetched=no
    try_url() {
      rm -f "$file.part"
      if curl -fsSL --connect-timeout 15 --speed-limit 1024 --speed-time 20 --max-time 600 \
          --retry 2 --retry-delay 2 -o "$file.part" "$1"; then
        actual=$(sha256 "$file.part")
        if [ "$actual" = "$sum" ]; then
          mv "$file.part" "$file"
          fetched=yes
          return 0
        fi
        say "ignoring $1: SHA-256 is $actual, expected $sum"
      fi
      rm -f "$file.part"
      return 1
    }
    if ! try_url "$2"; then
      # ftp.gnu.org can be unreachable from CI; try mirrors, trusting only the pinned sum.
      case "$2" in
        https://ftp.gnu.org/gnu/ncurses/*)
          for base in https://mirrors.kernel.org/gnu https://gnu.mirror.constant.com \
              https://mirror.csclub.uwaterloo.ca/gnu https://mirrors.ocf.berkeley.edu/gnu \
              https://ftp.nluug.nl/pub/gnu https://mirrors.tuna.tsinghua.edu.cn/gnu \
              https://invisible-mirror.net/archives; do
            try_url "$base/ncurses/${2##*/}" && break
          done
          ;;
      esac
    fi
    [ "$fetched" = yes ] || fail "couldn't download $2 (no mirror had the pinned SHA-256)"
  fi
  actual=$(sha256 "$file")
  [ "$actual" = "$sum" ] || fail "$file: SHA-256 is $actual, expected $sum (versions.env)"
}
fetch "libtorrent-$RTORRENT_VERSION.tar.gz" "$RTORRENT_URL/libtorrent-$RTORRENT_VERSION.tar.gz" "$LIBTORRENT_SHA256"
fetch "rtorrent-$RTORRENT_VERSION.tar.gz" "$RTORRENT_URL/rtorrent-$RTORRENT_VERSION.tar.gz" "$RTORRENT_SHA256"
# The static build's libraries: name, version, URL, sum.
deps="zlib $ZLIB_VERSION $ZLIB_URL $ZLIB_SHA256
openssl $OPENSSL_VERSION $OPENSSL_URL $OPENSSL_SHA256
curl $CURL_VERSION $CURL_URL $CURL_SHA256
ncurses $NCURSES_VERSION $NCURSES_URL $NCURSES_SHA256"
if [ "$static" = yes ]; then
  echo "$deps" | while read -r name version url sum; do
    fetch "$name-$version.tar.gz" "$url" "$sum"
  done
fi
[ "$fetch_only" = yes ] && exit 0

# Homebrew keeps curl, OpenSSL and ncurses out of the default search paths (a --static
# build makes its own instead).
if [ "$static" = no ] && [ "$(uname -s)" = Darwin ] && command -v brew >/dev/null 2>&1; then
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

# step NAME LOG COMMAND...: run a build step, showing the end of its log if it fails.
step() {
  name=$1 log=$work/$2; shift 2
  "$@" >>"$log" 2>&1 || { tail -30 "$log" >&2; fail "$name failed to build"; }
}

link_flags=
if [ "$static" = yes ]; then
  for name in zlib openssl curl ncurses; do
    version=$(echo "$deps" | awk -v n="$name" '$1 == n { print $2 }')
    tar -xzf "$cache/$name-$version.tar.gz" -C "$work"
  done
  export PKG_CONFIG_PATH="$stage/lib/pkgconfig"
  export CPPFLAGS="-I$stage/include" LDFLAGS="-L$stage/lib"

  say "building zlib $ZLIB_VERSION"
  (cd "$work/zlib-$ZLIB_VERSION" && step zlib zlib.log ./configure --static --prefix="$stage" \
    && step zlib zlib.log make -j"$jobs" && step zlib zlib.log make install)

  say "building OpenSSL $OPENSSL_VERSION"
  (cd "$work/openssl-$OPENSSL_VERSION" && step OpenSSL openssl.log ./config --prefix="$stage" --libdir=lib \
      --openssldir=/etc/ssl no-shared no-tests no-docs no-apps zlib \
    && step OpenSSL openssl.log make -j"$jobs" && step OpenSSL openssl.log make install_sw)

  say "building curl $CURL_VERSION"
  (cd "$work/curl-$CURL_VERSION" && step curl curl.log ./configure --prefix="$stage" --disable-shared --enable-static \
      --with-openssl="$stage" --with-zlib="$stage" --with-ca-path=/etc/ssl/certs --with-ca-fallback \
      --disable-ldap --disable-ldaps --disable-rtsp --disable-dict --disable-telnet --disable-tftp \
      --disable-pop3 --disable-imap --disable-smtp --disable-gopher --disable-mqtt --disable-smb \
      --disable-manual --disable-docs --without-libpsl --without-libidn2 --without-nghttp2 \
      --without-nghttp3 --without-ngtcp2 --without-brotli --without-zstd --without-libssh2 --without-librtmp \
    && step curl curl.log make -j"$jobs" && step curl curl.log make install)

  say "building ncurses $NCURSES_VERSION"
  (cd "$work/ncurses-$NCURSES_VERSION" && step ncurses ncurses.log ./configure --prefix="$stage" \
      --without-shared --without-debug --without-cxx-binding --without-ada --without-manpages \
      --without-progs --without-tests --disable-db-install --enable-widec --enable-pc-files --with-pkg-config-libdir="$stage/lib/pkgconfig" \
      --with-terminfo-dirs=/etc/terminfo:/usr/share/terminfo:/lib/terminfo:/usr/lib/terminfo \
      --with-default-terminfo-dir=/usr/share/terminfo \
    && step ncurses ncurses.log make -j"$jobs" && step ncurses ncurses.log make install)

  # libcurl's own dependencies go on the link line through pkg-config.
  PKG_CONFIG="pkg-config --static"
  export PKG_CONFIG
  if [ "$(uname -s)" != Darwin ]; then
    # configure's test programs link with -static; libtool only links a fully static
    # program with -all-static (it takes -static to mean "prefer static libtool libraries").
    link_flags="-all-static $LDFLAGS"
    LDFLAGS="-static $LDFLAGS"
    export LDFLAGS
  fi
  # macOS has no static libSystem: the libraries above are static archives only, so
  # rtorrent links them in and depends on nothing but the system.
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

mkdir -p "$dist/libexec/blackbird" "$dist/share/doc/blackbird/rtorrent"
install -m 755 "$stage/bin/rtorrent" "$dist/libexec/blackbird/rtorrent"
# Licences and sources, for everything in the binary.
ship() { # project version
  for file in COPYING COPYRIGHT LICENSE LICENSE.txt AUTHORS README.md README; do
    src=$work/$1-$2/$file
    if [ -f "$src" ]; then install -m 644 "$src" "$dist/share/doc/blackbird/rtorrent/$1-$file"; fi
  done
  if [ -n "$sources" ]; then install -m 644 "$cache/$1-$2.tar.gz" "$sources/"; fi
}
[ -n "$sources" ] && mkdir -p "$sources"
ship libtorrent "$RTORRENT_VERSION"
ship rtorrent "$RTORRENT_VERSION"
if [ "$static" = yes ]; then
  echo "$deps" | while read -r name version url sum; do ship "$name" "$version"; done
fi
if [ -n "$sources" ]; then
  install -m 755 "$here/build.sh" "$sources/build-rtorrent.sh"
  install -m 644 "$here/versions.env" "$sources/versions.env"
fi

version=$("$dist/libexec/blackbird/rtorrent" -h 2>/dev/null | head -1 || true)
say "built $dist/libexec/blackbird/rtorrent (${version:-version unknown})"
