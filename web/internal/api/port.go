package api

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/rpc"
	"blackbird/web/protocol"
)

// Port check (E32.3): sample incoming peers of active torrents now and then,
// optionally ask an external checker, and show the verdict in global frames.

const maxPortSample = 50

func (s *Server) portCheckConfig() (interval, window time.Duration) {
	interval, window = s.cfg.PortCheck.Interval.Std(), s.cfg.PortCheck.Window.Std()
	if interval <= 0 {
		interval = 5 * time.Minute
	}
	if window <= 0 {
		window = time.Hour
	}
	return interval, window
}

func (s *Server) runPortCheck(ctx context.Context) {
	interval, window := s.portCheckConfig()
	check := &engine.PortCheck{Window: window, ExternalFresh: 2 * interval}
	ticker := time.NewTicker(interval)
	defer ticker.Stop()
	for {
		s.portTick(ctx, check, time.Now())
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

// portTick samples once and publishes the verdict, which it also returns.
func (s *Server) portTick(ctx context.Context, check *engine.PortCheck, now time.Time) (protocol.PortStatus, bool) {
	snapshot := s.source.Snapshot()
	if snapshot.Connection.Phase != engine.Connected {
		return protocol.PortStatus{}, false
	}
	active, incoming, err := s.sampleIncoming(ctx, snapshot.Rows)
	if err != nil {
		s.log.Debug("port check", "error", err)
		return protocol.PortStatus{}, false
	}
	check.Observe(now, active, incoming)
	if port := snapshot.Global.ListenPort; s.cfg.PortCheck.ExternalURL != "" && port > 0 {
		if open, by, err := s.externalPortCheck(ctx, port); err == nil {
			check.External(now, open, by)
		} else {
			s.log.Warn("external port check", "error", err)
		}
	}
	status, how := check.Status(now)
	verdict := protocol.PortStatus{Status: status, How: how}
	s.hub.SetPortStatus(verdict)
	return verdict, true
}

// sampleIncoming reads p.is_incoming for the peers of up to 50 active
// torrents, the most connected first (W-S6: no per-torrent count exists).
func (s *Server) sampleIncoming(ctx context.Context, rows []engine.Torrent) (active int, incoming bool, err error) {
	var candidates []engine.Torrent
	for _, row := range rows {
		if row.Flags.Has(engine.Started) && row.Flags.Has(engine.Open) && row.Peers+row.Seeds > 0 {
			candidates = append(candidates, row)
		}
	}
	sort.Slice(candidates, func(i, j int) bool {
		return candidates[i].Peers+candidates[i].Seeds > candidates[j].Peers+candidates[j].Seeds
	})
	candidates = candidates[:min(len(candidates), maxPortSample)]
	for _, row := range candidates {
		request, err := rpc.PeerMulticall(row.Hash, rpc.PeerIsIncoming)
		if err != nil {
			return 0, false, err
		}
		peers, err := s.rows(ctx, request)
		if err != nil {
			continue // removed meanwhile, or one failed call
		}
		active++
		for _, peer := range peers {
			if n, _ := peer[0].Int(); n != 0 {
				return active, true, nil
			}
		}
	}
	return active, false, nil
}

var openWord = regexp.MustCompile(`(?i)\b(open|closed)\b`)

// externalPortCheck asks the configured checker about port.
func (s *Server) externalPortCheck(ctx context.Context, port int64) (open bool, by string, err error) {
	target := strings.ReplaceAll(s.cfg.PortCheck.ExternalURL, "{port}", strconv.FormatInt(port, 10))
	parsed, err := url.Parse(target)
	if err != nil {
		return false, "", err
	}
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, target, nil)
	if err != nil {
		return false, "", err
	}
	response, err := http.DefaultClient.Do(request)
	if err != nil {
		return false, "", err
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return false, "", fmt.Errorf("%s answered %s", parsed.Host, response.Status)
	}
	body, err := io.ReadAll(io.LimitReader(response.Body, 64<<10))
	if err != nil {
		return false, "", err
	}
	var answer struct {
		Open *bool `json:"open"`
	}
	if json.Unmarshal(body, &answer) == nil && answer.Open != nil {
		return *answer.Open, parsed.Host, nil
	}
	if m := openWord.FindStringSubmatch(string(body)); m != nil {
		return strings.EqualFold(m[1], "open"), parsed.Host, nil
	}
	return false, "", fmt.Errorf("%s gave no answer about the port", parsed.Host)
}
