# rtorrent + libtorrent from the pinned release tarballs, built by the same script as
# Blackbird's bundled rtorrent (third_party/rtorrent/build.sh, plan E34.1), with the tinyxml2
# XML-RPC backend (JSON-RPC is built in). Used by Blackbird's integration tests.
# The build context is the repository root (see compose.yaml and Dockerfile.dockerignore).
ARG DEBIAN=trixie

FROM debian:${DEBIAN}-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl build-essential pkg-config \
        libcurl4-openssl-dev libssl-dev zlib1g-dev libncurses-dev \
    && rm -rf /var/lib/apt/lists/*
COPY third_party/rtorrent/ /src/third_party/rtorrent/
RUN BLACKBIRD_RTORRENT_CACHE=/src/third_party/rtorrent/.cache \
    /src/third_party/rtorrent/build.sh --dist /opt/blackbird

FROM debian:${DEBIAN}-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates libcurl4t64 libssl3t64 zlib1g libncursesw6 tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /opt/blackbird/libexec/blackbird/rtorrent /usr/local/bin/rtorrent
COPY --from=build /opt/blackbird/share/doc/blackbird/rtorrent/ /usr/local/share/doc/rtorrent/
RUN rtorrent -h | head -1
COPY docker/rtorrent-0.15/rtorrent.rc /etc/rtorrent.rc
COPY docker/rtorrent-0.15/entrypoint.sh /usr/local/bin/entrypoint.sh
# The container runs as the host user (compose `user:`) so the bind-mounted socket and
# payload files are owned by them.
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/entrypoint.sh"]
