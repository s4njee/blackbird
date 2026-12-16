package api

import (
	"context"
	"fmt"
	"os"
	"runtime"
	"strconv"
	"time"

	"blackbird/web/internal/config"
	managed "blackbird/web/internal/daemon"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/settings"
)

// settingsSaveInterval is how often the managed rtorrent's settings are saved
// for its next start (ADR-0014).
var settingsSaveInterval = 5 * time.Minute

// manageRtorrent prepares the rtorrent Blackbird runs itself and points the
// daemon connection at its socket.
func (s *Server) manageRtorrent() error {
	binary, err := managed.FindBinary(s.cfg.Rtorrent.Binary)
	if err != nil {
		return err
	}
	if version := managed.Version(binary); version == "" || version[:min(len(version), 5)] != "0.15." {
		s.log.Warn("Blackbird is built and tested against rtorrent 0.15; this one may not work fully",
			"binary", binary, "version", version)
	}
	// Another client on the peer port would make rtorrent exit at once, again and
	// again: unless the config file asks for that port, move to a free one and keep
	// it for the next start (backlog-prod U2.4).
	if !s.cfg.Rtorrent.PortSet && !managed.PortFree(s.cfg.Rtorrent.Port) {
		port, err := managed.FreePort()
		if err != nil {
			return fmt.Errorf("rtorrent: %w", err)
		}
		if err := os.MkdirAll(s.cfg.Rtorrent.Dir, 0o700); err != nil {
			return fmt.Errorf("rtorrent: %w", err)
		}
		if err := os.WriteFile(config.PortFile(s.cfg.Rtorrent.Dir), []byte(strconv.Itoa(port)+"\n"), 0o600); err != nil {
			return fmt.Errorf("rtorrent: %w", err)
		}
		s.log.Warn("the peer port is used by another program; rtorrent listens on another one",
			"taken", s.cfg.Rtorrent.Port, "port", port)
		s.cfg.Rtorrent.Port = port
	}
	s.rtorrentCfg = managed.Config{
		Binary: binary, Dir: s.cfg.Rtorrent.Dir, Downloads: s.cfg.Rtorrent.Downloads,
		Port: s.cfg.Rtorrent.Port, DHT: config.On(s.cfg.Rtorrent.DHT), PEX: config.On(s.cfg.Rtorrent.PEX),
		IPv4Only: runtime.GOOS == "darwin",
	}
	if err := s.rtorrentCfg.Prepare(); err != nil {
		return fmt.Errorf("rtorrent: %w", err)
	}
	// Prepare created the downloads folder: resolve the roots again.
	s.roots = fsops.NewRoots(s.cfg.DownloadRoots)
	s.rtorrent = managed.New(s.rtorrentCfg, s.log)
	s.cfg.Daemon.URL = s.rtorrentCfg.URL()
	return nil
}

// runRtorrentSettings saves the managed rtorrent's settings every few minutes
// while it is connected, so a restart after a crash keeps them.
func (s *Server) runRtorrentSettings(ctx context.Context) {
	ticker := time.NewTicker(settingsSaveInterval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			s.saveRtorrentSettings(ctx)
		}
	}
}

// saveRtorrentSettings writes the console's generated configuration to
// settings.rc, which the managed rtorrent imports at its next start.
func (s *Server) saveRtorrentSettings(ctx context.Context) {
	if s.rtorrent == nil || s.daemon == nil || s.daemon.engine.Connection().Phase != engine.Connected {
		return
	}
	values, err := s.readSettings(ctx)
	if err != nil {
		s.log.Warn("couldn't read rtorrent's settings to save them", "error", err)
		return
	}
	if err := s.rtorrentCfg.SaveSettings(settings.Snippet(values)); err != nil {
		s.log.Warn("couldn't save rtorrent's settings", "file", s.rtorrentCfg.SettingsFile(), "error", err)
	}
}
