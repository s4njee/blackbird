# An sshd beside rtorrent for the SCGI-over-SSH tests (plan E25.2): the login user shares
# rtorrent's uid so it can open /run/rtorrent/rpc.socket; keys come from ./run/ssh.
FROM alpine:3.22
ARG UID=1000
RUN apk add --no-cache openssh-server \
 && ssh-keygen -A \
 && adduser -D -u "${UID}" -s /bin/sh blackbird \
 && passwd -u blackbird
COPY sshd_config /etc/ssh/sshd_config
EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
