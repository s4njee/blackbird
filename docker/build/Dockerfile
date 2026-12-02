# syntax=docker/dockerfile:1
# Blackbird's Linux build in pinned images (plan E34.3): `make dist-docker` runs it and
# copies the result to dist-docker/, laid out like `make`'s dist/. Release builds use it.
# The build context is the repository root (see Dockerfile.dockerignore).
#
# Every image is pinned to an exact tag; bump them together with rust-toolchain.toml,
# web/go.mod's toolchain and the Node version CI uses.

# rtorrent, fully static against musl, so it runs on any Linux.
FROM alpine:3.22.2 AS rtorrent
RUN apk add --no-cache build-base pkgconf curl linux-headers \
        curl-dev curl-static openssl-dev openssl-libs-static zlib-dev zlib-static \
        ncurses-dev ncurses-static nghttp2-static nghttp3-static brotli-static zstd-static \
        libpsl-static libidn2-static libunistring-static c-ares-dev
COPY third_party/rtorrent/ /src/third_party/rtorrent/
RUN BLACKBIRD_RTORRENT_CACHE=/src/third_party/rtorrent/.cache \
    BLACKBIRD_RTORRENT_WORK=/build/rtorrent \
    /src/third_party/rtorrent/build.sh --static --dist /dist

FROM golang:1.27.4-trixie AS go
FROM node:26.13.1-trixie-slim AS node

# The server, the desktop app and the CLI. The desktop app links the system's graphics
# libraries at run time, so it is built against Debian trixie's glibc.
FROM rust:1.98.0-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
        clang pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
        libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
COPY --from=go /usr/local/go /usr/local/go
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
# Reproducible builds (E34.3): with several codegen units, LLVM names promoted local symbols
# differently from build to build; and ahash (in GPUI's tree, via zed-xim) bakes a random seed
# into the binary unless const-random is given one.
ENV PATH=/usr/local/go/bin:$PATH GOTOOLCHAIN=local GOFLAGS=-buildvcs=false SOURCE_DATE_EPOCH=0 \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CONST_RANDOM_SEED=blackbird
# Node 26 has no corepack: install the pnpm web/ui/package.json pins.
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && npm install -g --no-fund --no-audit pnpm@12.21.0
WORKDIR /src
COPY . .
ARG VERSION=dev
RUN make server desktop licences DIST=/dist VERSION=${VERSION}
COPY --from=rtorrent /dist/ /dist/

FROM scratch AS dist
COPY --from=build /dist/ /
