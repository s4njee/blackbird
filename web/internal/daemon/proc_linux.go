package daemon

import "syscall"

// rtorrent gets its own process group, so a terminal's Ctrl-C reaches only
// Blackbird (which then stops rtorrent cleanly), and SIGTERM if Blackbird dies.
func sysProcAttr() *syscall.SysProcAttr {
	return &syscall.SysProcAttr{Setpgid: true, Pdeathsig: syscall.SIGTERM}
}
