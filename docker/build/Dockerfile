# syntax=docker/dockerfile:1
# Blackbird's Linux build in pinned images (plan E34.3): `make dist-docker` runs it and
# copies the result to dist-docker/, laid out like `make`'s dist/. Release builds use it.
# The build context is the repository root (see Dockerfile.dockerignore).
#
# Every image is pinned to an exact tag; bump them together with rust-toolchain.toml,
# web/go.mod's toolchain and the Node version CI uses.

# rtorrent, fully static against musl, so it runs on any Linux. build.sh --static builds the
# libraries it links (zlib, OpenSSL, libcurl, ncurses) from pinned sources, and --sources
# collects every source tarball for the release (E36.1); only a toolchain comes from Alpine.
FROM alpine:3.22.2 AS rtorrent
RUN apk add --no-cache build-base perl linux-headers pkgconf curl
# OpenSSL records its build date unless given one (reproducible builds, E34.3).
ENV SOURCE_DATE_EPOCH=0
COPY third_party/rtorrent/ /src/third_party/rtorrent/
RUN BLACKBIRD_RTORRENT_CACHE=/src/third_party/rtorrent/.cache \
    BLACKBIRD_RTORRENT_WORK=/build/rtorrent \
    /src/third_party/rtorrent/build.sh --static --dist /dist --sources /source

FROM node:26.13.1-trixie-slim AS node

# The desktop app and the CLI link the system's glibc and graphics libraries at run time, so
# they are built on Debian bookworm: they then run wherever glibc is 2.36 or newer (Debian 12,
# Ubuntu 23.04, Fedora 37, RHEL 10 and later), not only 2.39 and newer (backlog-prod U1.3).
FROM rust:1.98.0-bookworm AS desktop
RUN apt-get update && apt-get install -y --no-install-recommends \
        clang pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev \
        libx11-xcb-dev libxcb1-dev libfontconfig-dev libfreetype-dev libssl-dev \
    && rm -rf /var/lib/apt/lists/*
# Reproducible builds (E34.3): with several codegen units, LLVM names promoted local symbols
# differently from build to build; and ahash (in GPUI's tree, via zed-xim) bakes a random seed
# into the binary unless const-random is given one.
ENV SOURCE_DATE_EPOCH=0 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CONST_RANDOM_SEED=blackbird
WORKDIR /src
COPY . .
ARG VERSION=dev
RUN make desktop DIST=/dist VERSION=${VERSION} \
    && scripts/check_glibc.sh 2.36 /dist/bin/blackbird-desktop /dist/bin/blackbird-cli

# The server, with its console. It is static (CGO_ENABLED=0).
FROM golang:1.27.5-trixie AS build
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
ENV GOTOOLCHAIN=local GOFLAGS=-buildvcs=false SOURCE_DATE_EPOCH=0
# Node 26 has no corepack: install the pnpm web/ui/package.json pins.
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && npm install -g --no-fund --no-audit pnpm@12.21.0
WORKDIR /src
COPY . .
ARG VERSION=dev
RUN make server licences DIST=/dist VERSION=${VERSION}
COPY --from=desktop /dist/ /dist/
COPY --from=rtorrent /dist/ /dist/

# dist-docker/: the programs as dist/ lays them out, and source/ with rtorrent's complete
# source, which a release attaches separately.
FROM scratch AS dist
COPY --from=build /dist/ /
COPY --from=rtorrent /source/ /source/
