package api

import (
	"context"
	"net/http"

	"rstorrent/web/internal/detail"
	"rstorrent/web/internal/diagnose"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/protocol"
)

// lowDiskBytes is the free space below which a closed torrent is probably
// out of disk (docs/spec/why.md).
const lowDiskBytes = 100 << 20

// why answers "why isn't this downloading?" for one torrent (E30.3). It
// reads what the live row lacks (free space, file priorities) only when a
// rule could use it; failures leave those inputs unknown.
func (s *Server) why(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	in := s.whyInput(r.Context(), torrent)
	answers := diagnose.Diagnose(in)
	out := protocol.Why{Hash: torrent.Hash, Answers: make([]protocol.WhyAnswer, 0, len(answers))}
	for _, a := range answers {
		out.Answers = append(out.Answers, protocol.WhyAnswer{Code: a.Code, Severity: string(a.Severity), Message: a.Message, Action: string(a.Action)})
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func (s *Server) whyInput(ctx context.Context, t engine.Torrent) diagnose.Input {
	snapshot := s.source.Snapshot()
	optional := func(v engine.OptionalUint32) *uint32 {
		if !v.Valid {
			return nil
		}
		n := v.Value
		return &n
	}
	in := diagnose.Input{
		Status: t.Status.String(), Started: t.Flags.Has(engine.Started), Open: t.Flags.Has(engine.Open),
		PausedByUs: t.Flags.Has(engine.PausedByUs), ExternalPause: t.ExternalPause, Queued: t.Flags.Has(engine.Queued),
		QueuePosition: optional(t.QueuePosition), Message: t.Message, Size: t.Size, Completed: t.Completed,
		DownRate: t.DownRate, UpRate: t.UpRate, ETA: detail.ETA(t), Seeds: t.Seeds, Peers: t.Peers,
		SwarmSeeds: optional(t.SwarmSeeds), SwarmPeers: optional(t.SwarmPeers), AllTrackersFailing: t.TrackersFailing,
		QueueEnabled: snapshot.Queue.Config.Enabled, MaxDownloads: snapshot.Queue.Config.MaxDownloads,
		GlobalDownRate: snapshot.Global.DownRate, DownLimit: snapshot.Global.DownLimit, LowDisk: lowDiskBytes,
	}
	s.state.mu.Lock()
	in.AltLimitsOn, in.ScheduleActive = s.state.data.Normal != nil, s.state.data.ScheduleActive
	s.state.mu.Unlock()
	if s.daemon == nil {
		return in
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return in
	}
	// Free space only matters for a started torrent that rtorrent closed.
	if in.Started && !in.Open {
		if value, err := client.Call(ctx, "d.free_diskspace", t.Hash); err == nil {
			if n, ok := value.(int64); ok && n >= 0 {
				free := uint64(n)
				in.FreeDisk = &free
			}
		}
	}
	// File priorities only matter while it should be downloading.
	if in.Started && !(in.Size > 0 && in.Completed >= in.Size) {
		if request, err := rpc.FileMulticall(t.Hash, rpc.FilePriority); err == nil {
			if rows, err := s.rows(ctx, request); err == nil {
				total, skipped := uint32(len(rows)), uint32(0)
				for _, row := range rows {
					if priority, _ := row[0].Int(); priority == 0 {
						skipped++
					}
				}
				in.Files, in.SkippedFiles = &total, &skipped
			}
		}
	}
	return in
}
