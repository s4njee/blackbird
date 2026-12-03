#!/bin/sh
# `make check`: lists the toolchains and libraries a full build needs that this machine
# lacks, with the install command for its platform (plan E34.2). Exits 1 if anything's missing.
#
#   scripts/check-deps.sh [all|server|desktop|rtorrent]
set -u
part=${1:-all}
root=$(cd "$(dirname "$0")/.." && pwd)
missing_tools=
missing_libs=
notes=

want() { [ "$part" = all ] || [ "$part" = "$1" ]; }
have() { command -v "$1" >/dev/null 2>&1; }
tool() { # command, what
  have "$1" || missing_tools="$missing_tools $1"
}
lib() { # pkg-config module
  have pkg-config || return 0
  pkg-config --exists "$1" 2>/dev/null || missing_libs="$missing_libs $1"
}
version_at_least() { # have, want: dotted versions
  [ "$(printf '%s\n%s\n' "$2" "$1" | sort -t. -k1,1n -k2,2n -k3,3n | head -1)" = "$2" ]
}

os=$(uname -s)
distro=
if [ "$os" = Linux ] && [ -r /etc/os-release ]; then
  distro=$(. /etc/os-release && echo "${ID:-} ${ID_LIKE:-}")
fi

tool make
if want rtorrent; then
  tool curl
  tool pkg-config
  have c++ || have g++ || have clang++ || missing_tools="$missing_tools c++"
  lib libcurl; lib openssl; lib zlib
  pkg-config --exists ncursesw 2>/dev/null || pkg-config --exists ncurses 2>/dev/null \
    || { have pkg-config && missing_libs="$missing_libs ncursesw"; }
fi
if want server; then
  tool go
  tool node
  tool pnpm
  if have go; then
    need=$(sed -n 's/^go \([0-9.]*\)$/\1/p' "$root/web/go.mod")
    got=$(go env GOVERSION 2>/dev/null | sed 's/^go//')
    # Go downloads the pinned toolchain itself (GOTOOLCHAIN=auto) when it is older.
    version_at_least "$got" "$need" || notes="$notes\n  go $got is older than $need; Go will download $need unless GOTOOLCHAIN=local"
  fi
  if have node; then
    got=$(node --version | sed 's/^v//')
    version_at_least "$got" "22.13.0" || notes="$notes\n  node $got: 22.13 or newer is needed"
  fi
fi
if want desktop; then
  tool cargo
  if [ "$os" = Linux ]; then
    for module in xkbcommon xkbcommon-x11 wayland-client x11-xcb fontconfig freetype2; do lib "$module"; done
  fi
  # GPUI compiles its Metal shaders while building, which needs Xcode (not only the command
  # line tools); since Xcode 26 the Metal toolchain is a separate download.
  if [ "$os" = Darwin ] && ! xcrun -sdk macosx metal --version >/dev/null 2>&1; then
    missing_tools="$missing_tools metal"
  fi
fi

if [ -z "$missing_tools$missing_libs" ]; then
  echo "Everything needed for 'make${part:+ $part}' is installed."
  [ -n "$notes" ] && printf "Notes:$notes\n"
  exit 0
fi

echo "Missing:${missing_tools}${missing_libs}"
[ -n "$notes" ] && printf "Notes:$notes\n"
echo
case "$os $distro" in
  *debian*|*ubuntu*)
    echo "Install on Debian or Ubuntu:"
    echo "  sudo apt install build-essential pkg-config curl libcurl4-openssl-dev libssl-dev zlib1g-dev libncurses-dev \\"
    echo "    golang nodejs libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libfontconfig-dev libfreetype-dev libvulkan1"
    ;;
  *fedora*|*rhel*)
    echo "Install on Fedora:"
    echo "  sudo dnf install gcc-c++ make pkgconf-pkg-config curl libcurl-devel openssl-devel zlib-devel ncurses-devel \\"
    echo "    golang nodejs libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel fontconfig-devel freetype-devel vulkan-loader"
    ;;
  *arch*)
    echo "Install on Arch:"
    echo "  sudo pacman -S --needed base-devel curl openssl zlib ncurses go nodejs libxkbcommon libxkbcommon-x11 wayland libxcb fontconfig freetype2 vulkan-icd-loader"
    ;;
  Darwin*)
    echo "Install on macOS (Xcode command line tools, then Homebrew):"
    echo "  xcode-select --install"
    echo "  brew install pkg-config curl openssl@3 ncurses go node pnpm"
    ;;
  *)
    echo "Install a C++ compiler, make, pkg-config, curl, and the libcurl, OpenSSL, zlib and ncurses"
    echo "development files; Go, Node and pnpm; Rust; and on Linux the xkbcommon, Wayland, X11-xcb,"
    echo "fontconfig and freetype development files."
    ;;
esac
case " $missing_tools " in *" cargo "*) echo "Rust: https://rustup.rs (the toolchain is pinned in rust-toolchain.toml)" ;; esac
case " $missing_tools " in *" pnpm "*) echo "pnpm: npm install -g pnpm, or https://pnpm.io/installation" ;; esac
case " $missing_tools " in *" metal "*)
  echo "Metal toolchain (for the desktop app): install Xcode from the App Store, then"
  echo "  xcodebuild -downloadComponent MetalToolchain" ;;
esac
exit 1
