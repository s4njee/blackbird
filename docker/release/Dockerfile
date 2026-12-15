# Blackbird's container image (plan E36.2): the web server and its rtorrent, both static,
# from `make dist-docker` (build it first; the context is the repository root).
#
#   docker run -d -p 8080:8080 -p 51413:51413 -v blackbird:/data -v ~/Downloads:/downloads IMAGE
#
# /data holds the config, users, sessions and rtorrent's session; /downloads the downloads.
# Create the first user with `docker exec -it CONTAINER blackbird user add NAME`, or open the
# setup link the log prints.
FROM alpine:3.22.2
RUN apk add --no-cache ca-certificates tini ffmpeg \
 && adduser -D -u 1000 -h /data blackbird \
 && mkdir -p /downloads && chown blackbird:blackbird /downloads
COPY dist-docker/bin/blackbird /opt/blackbird/bin/blackbird
COPY dist-docker/libexec/ /opt/blackbird/libexec/
COPY dist-docker/share/licenses/ /opt/blackbird/share/licenses/
COPY dist-docker/share/doc/blackbird/ /opt/blackbird/share/doc/blackbird/
COPY docker/release/config.toml /etc/blackbird/config.toml
ENV PATH=/opt/blackbird/bin:$PATH HOME=/data \
    XDG_CONFIG_HOME=/data/config XDG_DATA_HOME=/data/share XDG_STATE_HOME=/data/state
USER blackbird
VOLUME ["/data", "/downloads"]
EXPOSE 8080 51413 51413/udp
ENTRYPOINT ["/sbin/tini", "--", "blackbird"]
CMD ["serve", "--config", "/etc/blackbird/config.toml"]
