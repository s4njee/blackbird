package api

import (
	"context"
	"path/filepath"
	"strings"
	"time"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/automation"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/settings"
	"blackbird/web/protocol"
)

// Incomplete folder (E31.3): torrents added without a folder of the user's
// choosing download into the incomplete folder and rtorrent moves them to
// their final folder when they finish (the move rule, E26.1).

// placement is where one add request's torrents go.
type placement struct {
	explicit   string // the folder the user chose; wins over everything
	final      string // the label's folder, or "" for rtorrent's default
	finalDir   string // final, or rtorrent's default directory when known
	incomplete string // "" when off
	skipCheck  bool
}

func (s *Server) placementFor(ctx context.Context, options protocol.AddOptions) placement {
	p := placement{explicit: options.Directory, skipCheck: options.SkipHashCheck != nil && *options.SkipHashCheck}
	if p.explicit != "" {
		return p
	}
	var prefs protocol.Preferences
	if principal, ok := auth.PrincipalFrom(ctx); ok {
		if all, err := s.prefs.load(); err == nil {
			prefs = all[principal.Name]
		}
	}
	if options.Label != "" {
		if prefs.LabelPaths != nil {
			p.final = (*prefs.LabelPaths)[options.Label]
		}
		if prefs.LabelIncomplete != nil {
			p.incomplete = (*prefs.LabelIncomplete)[options.Label]
		}
	}
	if p.incomplete == "" {
		if value, ok := s.state.value(settings.IncompleteDir); ok {
			p.incomplete, _ = value.(string)
		}
	}
	p.finalDir = p.final
	if p.finalDir == "" {
		p.finalDir = s.source.Snapshot().Global.DefaultDirectory
	}
	if p.finalDir == "" || filepath.Clean(p.finalDir) == filepath.Clean(p.incomplete) {
		p.incomplete = "" // nowhere known to move to
	}
	return p
}

// resumeDir is where existing data is looked for (skip hash check).
func (p placement) resumeDir() string {
	if p.explicit != "" {
		return p.explicit
	}
	return p.finalDir
}

// forItem returns the folder to load a torrent into and, when it goes to
// the incomplete folder, the folder it moves to when it finishes.
func (s *Server) forItem(p placement, item *addItem) (directory, moveTo string) {
	switch {
	case p.explicit != "":
		return p.explicit, ""
	case p.incomplete == "" || p.skipCheck:
		return p.final, ""
	case item.info != nil && s.dataExists(p.finalDir, item.info.Name):
		// Already complete where it belongs: no detour.
		return p.finalDir, ""
	}
	return p.incomplete, p.finalDir
}

// dataExists reports whether the server can see name in dir.
func (s *Server) dataExists(dir, name string) bool {
	if s.roots.Empty() || name == "" || strings.ContainsAny(name, "/\x00") {
		return false
	}
	path, _, err := s.roots.Resolve(filepath.Join(dir, name))
	return err == nil && fsops.Exists(path)
}

// rememberIncomplete hands a torrent loaded into the incomplete folder to
// the rule that reports its move.
func (s *Server) rememberIncomplete(ctx context.Context, hash, incomplete, final string) {
	if s.automation == nil {
		return
	}
	pending := automation.PendingMove{Incomplete: incomplete, Final: final, Added: time.Now().Unix()}
	if err := s.automation.RememberContext(ctx, automation.IncompleteRule, automation.PendingKey(hash), pending); err != nil {
		s.log.Warn("remember incomplete download", "hash", hash, "error", err)
	}
}

// moveError reads rstorrent.move_error for the incomplete rule.
func (s *Server) moveError(ctx context.Context, hash string) (string, error) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return "", err
	}
	value, err := client.Call(ctx, "d.custom", hash, "rstorrent.move_error")
	if err != nil {
		return "", err
	}
	text, _ := value.(string)
	return text, nil
}
