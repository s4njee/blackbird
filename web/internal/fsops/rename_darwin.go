package fsops

import "golang.org/x/sys/unix"

// RenameNoReplace atomically moves a file or directory without overwriting.
func RenameNoReplace(from, to string) error {
	return unix.RenamexNp(from, to, unix.RENAME_EXCL)
}
