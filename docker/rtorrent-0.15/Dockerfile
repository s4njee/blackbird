# rtorrent + libtorrent 0.15.x built from tagged upstream sources, with the tinyxml2
# XML-RPC backend (JSON-RPC is built in from 0.15.2). Used by rstorrent's integration tests.
ARG DEBIAN=trixie

FROM debian:${DEBIAN}-slim AS build
ARG RTORRENT_VERSION=0.15.7
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates git build-essential autoconf automake libtool pkg-config \
        libcurl4-openssl-dev libssl-dev zlib1g-dev libncurses-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
RUN git clone --depth 1 --branch v${RTORRENT_VERSION} https://github.com/rakshasa/libtorrent \
 && git clone --depth 1 --branch v${RTORRENT_VERSION} https://github.com/rakshasa/rtorrent
RUN cd libtorrent && autoreconf -fi && ./configure --prefix=/usr/local --disable-debug \
 && make -j"$(nproc)" && make install-strip
RUN cd rtorrent && autoreconf -fi && ./configure --prefix=/usr/local --disable-debug --with-xmlrpc-tinyxml2 \
 && make -j"$(nproc)" && make install-strip

FROM debian:${DEBIAN}-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates libcurl4t64 libssl3t64 zlib1g libncursesw6 tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/ /usr/local/
RUN ldconfig && rtorrent -h | head -1
COPY rtorrent.rc /etc/rtorrent.rc
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
# The container runs as the host user (compose `user:`) so the bind-mounted socket and
# payload files are owned by them.
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/entrypoint.sh"]
