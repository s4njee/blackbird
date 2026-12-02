package api

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"net/url"
	"slices"
	"strings"

	"rstorrent/web/internal/detail"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/internal/meta"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/protocol"
)

// detailTorrent finds the {hash} path value's torrent or writes 404.
func (s *Server) detailTorrent(w http.ResponseWriter, r *http.Request) (engine.Torrent, bool) {
	hash := strings.ToUpper(r.PathValue("hash"))
	if !validHash(hash) {
		httpx.Error(w, http.StatusBadRequest, "%q is not a 40-digit info hash", r.PathValue("hash"))
		return engine.Torrent{}, false
	}
	torrent, ok := s.source.Torrent(hash)
	if !ok {
		httpx.Error(w, http.StatusNotFound, "torrent is not in rtorrent's session")
		return engine.Torrent{}, false
	}
	return torrent, true
}

// rows reads a per-torrent multicall, copying each row.
func (s *Server) rows(ctx context.Context, request rpc.RowRequest) ([][]rpc.Cell, error) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return nil, s.daemon.check(err)
	}
	var rows [][]rpc.Cell
	_, err = client.ReadRows(ctx, request, func(cells []rpc.Cell) error {
		rows = append(rows, slices.Clone(cells))
		return nil
	})
	return rows, s.daemon.check(err)
}

func (s *Server) daemonError(w http.ResponseWriter, err error) {
	var fault *rpc.Fault
	if errors.As(err, &fault) {
		httpx.Error(w, http.StatusBadGateway, "rtorrent refused: %s", fault.Message)
		return
	}
	httpx.Error(w, http.StatusServiceUnavailable, "%v", err)
}

func (s *Server) detailHandler(tab detail.Tab) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		torrent, ok := s.detailTorrent(w, r)
		if !ok {
			return
		}
		var payload any
		var err error
		switch tab {
		case detail.GeneralTab:
			var fields []rpc.Result
			if fields, err = s.general(r.Context(), torrent.Hash); err == nil {
				general := detail.General(torrent, fields, s.nextAnnounce(r.Context(), torrent.Hash), metadataOf(s.meta.Load(r.Context(), torrent.Hash)))
				general.ShareLimits = s.effectiveLimits(torrent)
				payload = general
			}
		case detail.TransferTab:
			var fields []rpc.Result
			if fields, err = s.general(r.Context(), torrent.Hash); err == nil {
				payload = detail.Transfer(torrent, fields, s.source.RateHistory(torrent.Hash))
			}
		case detail.FilesTab:
			var request rpc.RowRequest
			if request, err = rpc.FileMulticall(torrent.Hash, detail.FileColumns...); err == nil {
				var rows [][]rpc.Cell
				if rows, err = s.rows(r.Context(), request); err == nil {
					payload = detail.Files(rows, torrent.ChunkSize)
				}
			}
		case detail.PeersTab:
			var request rpc.RowRequest
			if request, err = rpc.PeerMulticall(torrent.Hash, detail.PeerColumns...); err == nil {
				var rows [][]rpc.Cell
				if rows, err = s.rows(r.Context(), request); err == nil {
					payload = detail.Peers(rows)
				}
			}
		case detail.TrackersTab:
			var request rpc.RowRequest
			if request, err = rpc.TrackerMulticall(torrent.Hash, detail.TrackerColumns...); err == nil {
				var rows [][]rpc.Cell
				if rows, err = s.rows(r.Context(), request); err == nil {
					payload = detail.Trackers(rows, s.source.Snapshot().Global, torrent.Flags.Has(engine.Private))
				}
			}
		case detail.PiecesTab:
			var fields []rpc.Result
			if fields, err = s.general(r.Context(), torrent.Hash); err == nil {
				payload, err = detail.Pieces(fields, torrent.ChunkSize)
			}
		}
		if err != nil {
			s.daemonError(w, err)
			return
		}
		httpx.WriteJSON(w, http.StatusOK, payload)
	}
}

// general reads the General poll's fields for one torrent.
func (s *Server) general(ctx context.Context, hash string) ([]rpc.Result, error) {
	fields := engine.GeneralFields()
	calls := make([]rpc.Call, len(fields))
	for i, field := range fields {
		call, err := rpc.DownloadGet(hash, field)
		if err != nil {
			return nil, err
		}
		calls[i] = call
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return nil, s.daemon.check(err)
	}
	results, err := client.Batch(ctx, calls, nil)
	return results, s.daemon.check(err)
}

func (s *Server) magnet(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	var trackers []string
	for _, tracker := range strings.Split(torrent.TrackerURLs, "|") {
		if tracker != "" {
			trackers = append(trackers, tracker)
		}
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.Magnet{URI: detail.Magnet(torrent.Hash, torrent.Name, trackers)})
}

// bulk sends calls and fails on the first fault or transport error.
func (s *Server) bulk(ctx context.Context, calls []rpc.Call) error {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return s.daemon.check(err)
	}
	replies, err := client.Bulk(ctx, calls)
	if err != nil {
		return s.daemon.check(err)
	}
	for _, reply := range replies {
		if reply.Fault != nil {
			return reply.Fault
		}
	}
	return nil
}

func (s *Server) filePriority(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	var request protocol.FilePriority
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	priority, ok := detail.PriorityValue(request.Priority)
	if !ok {
		httpx.Error(w, http.StatusBadRequest, "priority is skip, normal or high")
		return
	}
	if len(request.Indexes) == 0 {
		httpx.Error(w, http.StatusBadRequest, "indexes is empty")
		return
	}
	calls := make([]rpc.Call, 0, len(request.Indexes)+1)
	seen := map[uint32]bool{}
	for _, index := range request.Indexes {
		if torrent.Files > 0 && index >= torrent.Files {
			httpx.Error(w, http.StatusBadRequest, "file %d doesn't exist; the torrent has %d", index, torrent.Files)
			return
		}
		if seen[index] {
			httpx.Error(w, http.StatusBadRequest, "file %d is listed twice", index)
			return
		}
		seen[index] = true
		calls = append(calls, rpc.Call{Method: "f.priority.set", Params: []any{fmt.Sprintf("%s:f%d", torrent.Hash, index), priority}})
	}
	calls = append(calls, rpc.Call{Method: "d.update_priorities", Params: []any{torrent.Hash}})
	s.audit(r, "file-priority", []string{torrent.Hash}, "files", len(request.Indexes), "priority", request.Priority)
	if err := s.bulk(r.Context(), calls); err != nil {
		s.daemonError(w, err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.OK{OK: true})
}

func (s *Server) trackerMutation(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	var request protocol.TrackerMutation
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	var call rpc.Call
	switch request.Action {
	case "add":
		parsed, err := url.Parse(request.URL)
		if err != nil || request.Index != nil || request.Group == nil || parsed.Host == "" ||
			(parsed.Scheme != "http" && parsed.Scheme != "https" && parsed.Scheme != "udp") {
			httpx.Error(w, http.StatusBadRequest, "add needs an http, https or udp announce url and a group")
			return
		}
		call = rpc.Call{Method: "d.tracker.insert", Params: []any{torrent.Hash, int64(*request.Group), request.URL}}
	case "enable", "disable":
		count := uint32(0)
		for _, tracker := range strings.Split(torrent.TrackerURLs, "|") {
			if tracker != "" {
				count++
			}
		}
		if request.Index == nil || request.URL != "" || request.Group != nil {
			httpx.Error(w, http.StatusBadRequest, "%s needs index only", request.Action)
			return
		}
		if *request.Index >= count {
			httpx.Error(w, http.StatusBadRequest, "tracker %d doesn't exist; DHT and peer exchange are global settings", *request.Index)
			return
		}
		enabled := int64(0)
		if request.Action == "enable" {
			enabled = 1
		}
		call = rpc.Call{Method: "t.is_enabled.set", Params: []any{fmt.Sprintf("%s:t%d", torrent.Hash, *request.Index), enabled}}
	default:
		httpx.Error(w, http.StatusBadRequest, "action is add, enable or disable")
		return
	}
	s.audit(r, "tracker-"+request.Action, []string{torrent.Hash}, "url", request.URL)
	if err := s.bulk(r.Context(), []rpc.Call{call}); err != nil {
		s.daemonError(w, err)
		return
	}
	s.daemon.engine.Refresh()
	httpx.WriteJSON(w, http.StatusOK, protocol.OK{OK: true})
}

// peerAction disconnects or bans peers. rtorrent addresses a peer as
// HASH:p<id>; a ban also disconnects.
func (s *Server) peerAction(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	var request protocol.PeerAction
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if request.Action != "disconnect" && request.Action != "ban" {
		httpx.Error(w, http.StatusBadRequest, "action is disconnect or ban")
		return
	}
	if len(request.IDs) == 0 || len(request.IDs) > 1000 {
		httpx.Error(w, http.StatusBadRequest, "send 1 to 1000 peer ids")
		return
	}
	calls := make([]rpc.Call, 0, len(request.IDs)*2)
	for _, id := range request.IDs {
		if id == "" || strings.ContainsAny(id, "\x00\n\r") {
			httpx.Error(w, http.StatusBadRequest, "peer id %q is not valid", id)
			return
		}
		target := torrent.Hash + ":p" + id
		if request.Action == "ban" {
			calls = append(calls, rpc.Call{Method: "p.banned.set", Params: []any{target, int64(1)}})
		}
		calls = append(calls, rpc.Call{Method: "p.disconnect", Params: []any{target}})
	}
	s.audit(r, "peer-"+request.Action, []string{torrent.Hash}, "peers", len(request.IDs))
	if err := s.bulk(r.Context(), calls); err != nil {
		s.daemonError(w, err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.OK{OK: true})
}

// nextAnnounce is the earliest positive tracker announce time, or 0.
func (s *Server) nextAnnounce(ctx context.Context, hash string) int64 {
	request, err := rpc.TrackerMulticall(hash, rpc.TrackerActivityTimeNext)
	if err != nil {
		return 0
	}
	rows, err := s.rows(ctx, request)
	if err != nil {
		return 0
	}
	var next int64
	for _, row := range rows {
		if at, _ := row[0].Int(); at > 0 && (next == 0 || at < next) {
			next = at
		}
	}
	return next
}

// sessionPath asks rtorrent where it keeps its session files.
func (s *Server) sessionPath(ctx context.Context) (string, error) {
	if s.daemon == nil {
		return "", errNoDaemon
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return "", s.daemon.check(err)
	}
	value, err := client.Call(ctx, "session.path")
	if err != nil {
		return "", s.daemon.check(err)
	}
	path, _ := value.(string)
	return path, nil
}

func metadataOf(info meta.Info) detail.Metadata {
	return detail.Metadata{Found: info.Found, Comment: info.Comment, CreatedBy: info.CreatedBy, CreationDate: info.CreationDate}
}
