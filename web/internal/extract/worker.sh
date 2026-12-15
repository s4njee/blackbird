# Shared by the web server and desktop app. Arguments are a validated input
# archive and a newly created, private staging directory, never shell code.
set -eu
umask 077
archive=$1
stage=$2
format=$3
cd "$stage"

case $format in
	zip)
		if command -v bsdtar >/dev/null 2>&1; then
			tar=bsdtar
		elif [ "$(uname -s)" = Darwin ]; then
			tar=/usr/bin/tar
		else
			echo 'ZIP extraction needs bsdtar (libarchive-tools).' >&2
			exit 1
		fi
		# Keep libarchive's default path and symlink checks enabled. Never
		# use -P, restore archived ownership, or overwrite archive entries.
		"$tar" -xkf "$archive" --no-same-owner --no-same-permissions --no-xattrs --no-acls --no-fflags
		;;
	rar)
		if ! command -v unrar >/dev/null 2>&1; then
			echo 'RAR extraction needs the RARLAB unrar utility.' >&2
			exit 1
		fi
		# Disable configuration, interactive passwords, overwrites and
		# symbolic links. Discover split volumes alongside the first part.
		unrar x -cfg- -p- -o- -ai -ol- -idq -ierr -c- -- "$archive" "$stage/"
		;;
	*) exit 2 ;;
esac

if [ -n "$(find . ! -type d ! -type f -print -quit)" ] ||
	[ -n "$(find . -type f -links +1 -print -quit)" ]; then
	echo 'The archive contains a link or a special file.' >&2
	exit 1
fi
if [ -z "$(find . -type f -print -quit)" ]; then
	echo 'The archive did not produce any regular files.' >&2
	exit 1
fi
find . -type d -exec chmod 700 {} +
find . -type f -exec chmod 600 {} +
