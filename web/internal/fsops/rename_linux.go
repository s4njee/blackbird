package fsops

import "golang.org/x/sys/unix"

// RenameNoReplace atomically moves a file or directory without overwriting.
func RenameNoReplace(from, to string) error {
	return unix.Renameat2(unix.AT_FDCWD, from, unix.AT_FDCWD, to, unix.RENAME_NOREPLACE)
}
