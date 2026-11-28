//go:build !unix

package fsops

import "errors"

// Usage is unavailable on this platform.
func Usage(string) (uint64, uint64, error) {
	return 0, 0, errors.New("filesystem usage is not supported here")
}
