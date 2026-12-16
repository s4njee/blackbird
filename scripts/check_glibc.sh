#!/bin/sh
# Fail when a Linux binary needs a newer glibc than Blackbird promises (backlog-prod U1.3):
#
#   scripts/check_glibc.sh MAX BINARY...      for example: scripts/check_glibc.sh 2.36 dist/bin/*
#
# The desktop app and the CLI are built on Debian bookworm so they run on any distribution
# with glibc MAX or newer (Debian 12, Ubuntu 23.04, Fedora 37, RHEL 10 and later). A static
# binary (the server, rtorrent) needs none and passes.
set -eu
max=$1
shift
status=0
for binary in "$@"; do
  need=$(objdump -T "$binary" 2>/dev/null | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
  if [ -n "$need" ] && [ "$(printf '%s\n%s\n' "$need" "$max" | sort -V | tail -1)" != "$max" ]; then
    echo "check_glibc: $binary needs glibc $need, newer than $max:" >&2
    objdump -T "$binary" | grep -E "GLIBC_$(echo "$need" | sed 's/\./\\./g')\b" | sed 's/^/  /' >&2
    status=1
  else
    echo "check_glibc: $binary: glibc ${need:-none} (at most $max)"
  fi
done
exit $status
