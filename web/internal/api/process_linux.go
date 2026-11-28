package api

import (
	"os"
	"strconv"
	"strings"
)

// processStats reads CPU seconds and resident bytes from /proc.
func processStats() (float64, uint64, bool) {
	stat, err := os.ReadFile("/proc/self/stat")
	if err != nil {
		return 0, 0, false
	}
	fields := strings.Fields(string(stat[strings.LastIndexByte(string(stat), ')')+2:]))
	if len(fields) < 22 {
		return 0, 0, false
	}
	utime, _ := strconv.ParseFloat(fields[11], 64)
	stime, _ := strconv.ParseFloat(fields[12], 64)
	rssPages, _ := strconv.ParseUint(fields[21], 10, 64)
	return (utime + stime) / 100, rssPages * uint64(os.Getpagesize()), true
}
