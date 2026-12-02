//go:build !linux

package daemon

import "syscall"

// rtorrent gets its own process group, so a terminal's Ctrl-C reaches only
// Blackbird, which then stops rtorrent cleanly. macOS has no Pdeathsig: an
// rtorrent left behind by a killed Blackbird is stopped at the next start.
func sysProcAttr() *syscall.SysProcAttr {
	return &syscall.SysProcAttr{Setpgid: true}
}
