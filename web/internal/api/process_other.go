//go:build !linux

package api

func processStats() (float64, uint64, bool) { return 0, 0, false }
