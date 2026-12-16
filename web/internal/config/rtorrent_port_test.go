package config

import (
	"os"
	"testing"
)

// The port Blackbird chose when the default was taken is kept for the next start,
// and only a port written in the config file counts as asked for.
func TestSavedPort(t *testing.T) {
	dir := t.TempDir()
	if got := SavedPort(dir); got != 51413 {
		t.Errorf("no file: %d", got)
	}
	if err := os.WriteFile(PortFile(dir), []byte("50123\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := SavedPort(dir); got != 50123 {
		t.Errorf("saved: %d", got)
	}
	_ = os.WriteFile(PortFile(dir), []byte("80\n"), 0o600)
	if got := SavedPort(dir); got != 51413 {
		t.Errorf("below 1024 is ignored: %d", got)
	}
}
