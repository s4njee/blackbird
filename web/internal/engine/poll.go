package engine

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"slices"
	"strings"
	"time"

	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/rpc/wire"
)

func (s *scheduler) batch(ctx context.Context, calls []rpc.Call, sinks map[int]rpc.RowFunc) ([]rpc.Result, error) {
	defer s.addBusy(time.Now())
	results, err := s.client.Batch(ctx, calls, sinks)
	if err == nil && len(results) != len(calls) {
		err = &wire.DecodeError{Detail: fmt.Sprintf("batch returned %d results for %d calls", len(results), len(calls))}
	}
	return results, err
}

func (s *scheduler) systemBatch(ctx context.Context, calls []rpc.Call) ([]rpc.Result, error) {
	defer s.addBusy(time.Now())
	results, err := s.client.SystemBatch(ctx, calls)
	if err == nil && len(results) != len(calls) {
		err = &wire.DecodeError{Detail: fmt.Sprintf("system.multicall returned %d results for %d calls", len(results), len(calls))}
	}
	return results, err
}

func (s *scheduler) readRows(ctx context.Context, request rpc.RowRequest, yield rpc.RowFunc) error {
	defer s.addBusy(time.Now())
	_, err := s.client.ReadRows(ctx, request, yield)
	return err
}

func (s *scheduler) setupActive(ctx context.Context) error {
	calls := []rpc.Call{rpc.ViewAdd(activeView), rpc.ViewFilter(activeView, activeFilter)}
	results, err := s.batch(ctx, calls, nil)
	if err == nil && results[1].Fault != nil {
		err = results[1].Fault
	}
	// The view may exist when reconnecting to the same daemon.
	s.active = err == nil
	return s.soft("T1 setup", err)
}

var (
	fullRequest   = downloadRequest("main", slimFields...)
	activeRequest = downloadRequest(activeView, slimFields...)
	staticRequest = downloadRequest("main", staticFields...)
	swarmRequest  = downloadRequest("main", rpc.DownloadHash, rpc.DownloadTrackerScrape)
	globalCalls   = []rpc.Call{
		rpc.ThrottleDownRate(), rpc.ThrottleUpRate(), rpc.ThrottleDownLimit(), rpc.ThrottleUpLimit(),
		rpc.ThrottleDownTotal(), rpc.ThrottleUpTotal(), {Method: "network.listen.port"},
		{Method: "dht.statistics"}, {Method: "protocol.pex"}, {Method: "directory.default"},
	}
)

func downloadRequest(view string, fields ...rpc.DownloadField) rpc.RowRequest {
	request, err := rpc.DownloadMulticall(view, fields...)
	if err != nil {
		panic(err) // Requests here are built from the static field catalog.
	}
	return request
}

func (s *scheduler) pollFull(ctx context.Context) error {
	defer s.tier("T2")()
	rows, err := s.fetchFull(ctx)
	if err == nil {
		s.engine.applySlim(rows, Full)
	}
	return err
}

func (s *scheduler) fetchFull(ctx context.Context) ([]SlimRow, error) {
	rows := make([]SlimRow, 0, s.engine.count())
	err := s.readRows(ctx, fullRequest, func(cells []rpc.Cell) error {
		rows = append(rows, slimFromCells(cells))
		return nil
	})
	return rows, err
}

func (s *scheduler) pollActive(ctx context.Context) error {
	defer s.tier("T1")()
	var rows []SlimRow
	calls := []rpc.Call{rpc.ViewFilterAll(activeView), activeRequest.Call()}
	sink := activeRequest.RowSink(func(cells []rpc.Cell) error {
		rows = append(rows, slimFromCells(cells))
		return nil
	})
	results, err := s.batch(ctx, calls, map[int]rpc.RowFunc{1: sink})
	if err != nil {
		return err
	}
	for _, result := range results {
		if result.Fault != nil {
			return result.Fault
		}
	}
	s.engine.applySlim(rows, Active)
	return nil
}

func (s *scheduler) pollStatic(ctx context.Context, all bool) error {
	defer s.tier("T3")()
	var needed map[string]struct{}
	capacity := s.engine.count()
	if !all {
		s.engine.mu.RLock()
		hashes := s.engine.store.NeedsStatic()
		s.engine.mu.RUnlock()
		capacity = len(hashes)
		needed = make(map[string]struct{}, capacity)
		for _, hash := range hashes {
			needed[hash] = struct{}{}
		}
	}
	rows, err := s.fetchStatic(ctx, capacity, needed)
	if err != nil {
		return err
	}
	s.engine.mu.Lock()
	delta := s.engine.store.ApplyStatic(rows)
	s.engine.mu.Unlock()
	s.engine.publishDelta(delta)
	return nil
}

func (s *scheduler) fetchStatic(ctx context.Context, capacity int, needed map[string]struct{}) ([]StaticRow, error) {
	if !s.noFilteredStatic {
		if filter := staticFilter(needed); filter != "" {
			request, err := rpc.DownloadFilteredMulticall("main", filter, staticFields...)
			if err != nil {
				return nil, err
			}
			rows, err := s.readStatic(ctx, request, capacity, needed)
			var fault *rpc.Fault
			if !errors.As(err, &fault) {
				return rows, err
			}
			// Fall back for daemons that do not implement the filtered command.
			s.noFilteredStatic = true
		}
	}
	return s.readStatic(ctx, staticRequest, capacity, needed)
}

func (s *scheduler) readStatic(ctx context.Context, request rpc.RowRequest, capacity int, needed map[string]struct{}) ([]StaticRow, error) {
	rows := make([]StaticRow, 0, capacity)
	err := s.readRows(ctx, request, func(cells []rpc.Cell) error {
		if _, ok := needed[rowHash(textAt(cells, 0))]; needed == nil || ok {
			rows = append(rows, staticFromCells(cells))
		}
		return nil
	})
	return rows, err
}

func staticFilter(needed map[string]struct{}) string {
	// Match a small newcomer set on the daemon. For bulk additions, one wide
	// query avoids evaluating a long list of predicates for every torrent.
	const filterLimit = 8
	if len(needed) == 0 || len(needed) > filterLimit {
		return ""
	}
	terms := make([]string, 0, len(needed))
	for _, hash := range slices.Sorted(maps.Keys(needed)) {
		if len(hash) != 40 || strings.ContainsFunc(hash, func(r rune) bool {
			return !(r >= '0' && r <= '9' || r >= 'A' && r <= 'F')
		}) {
			return ""
		}
		terms = append(terms, "equal={d.hash=,cat="+hash+"}")
	}
	if len(terms) == 1 {
		return terms[0]
	}
	return "or={" + strings.Join(terms, ",") + "}"
}

func (s *scheduler) pollSwarm(ctx context.Context) error {
	defer s.tier("T4")()
	rows := make([]SwarmRow, 0, s.engine.count())
	err := s.readRows(ctx, swarmRequest, func(cells []rpc.Cell) error {
		rows = append(rows, SwarmRow{Hash: rowHash(textAt(cells, 0)), Scrape: textAt(cells, 1)})
		return nil
	})
	if err != nil {
		return err
	}
	s.engine.mu.Lock()
	delta := s.engine.store.ApplySwarm(rows)
	s.engine.mu.Unlock()
	s.engine.publishDelta(delta)
	return nil
}

func downloadCalls(hash string, fields []rpc.DownloadField) []rpc.Call {
	calls := make([]rpc.Call, 0, len(fields))
	for _, field := range fields {
		call, err := rpc.DownloadGet(hash, field)
		if err != nil {
			panic(err) // Callers pass fields from the static field catalog.
		}
		calls = append(calls, call)
	}
	return calls
}

func (s *scheduler) pollVisible(ctx context.Context, hashes []string) error {
	defer s.tier("T0")()
	if len(hashes) == 0 {
		return nil
	}
	fields := slimFields[1:]
	calls := make([]rpc.Call, 0, len(hashes)*len(fields))
	for _, hash := range hashes {
		calls = append(calls, downloadCalls(hash, fields)...)
	}
	results, err := s.batch(ctx, calls, nil)
	if err != nil {
		return err
	}
	rows := make([]SlimRow, 0, len(hashes))
	cells := make([]rpc.Cell, len(slimFields))
	i := 0
	for chunk := range slices.Chunk(results, len(fields)) {
		cells[0] = wire.Text(hashes[i])
		i++
		valid := true
		for j, result := range chunk {
			if result.Fault != nil {
				valid = false // A removed torrent will disappear at the next T2.
				break
			}
			cell, ok := resultCell(result.Value)
			if !ok || isInt(cell) != (fields[j].Field().Kind == rpc.FieldInt) {
				return &wire.DecodeError{Detail: "unexpected value for " + fields[j].Field().Method}
			}
			cells[j+1] = cell
		}
		if valid {
			rows = append(rows, slimFromCells(cells))
		}
	}
	s.engine.applySlim(rows, Subset)
	return nil
}

func isInt(cell rpc.Cell) bool {
	_, integer := cell.Int()
	return integer
}

func resultCell(value any) (rpc.Cell, bool) {
	switch value := value.(type) {
	case int64:
		return wire.Integer(value), true
	case bool:
		if value {
			return wire.Integer(1), true
		}
		return wire.Integer(0), true
	case string:
		return wire.Text(value), true
	default:
		return rpc.Cell{}, false
	}
}

func (s *scheduler) pollGlobal(ctx context.Context) error {
	defer s.tier("Global")()
	results, err := s.batch(ctx, globalCalls, nil)
	if err != nil {
		return err
	}
	integer := func(i int) int64 {
		cell, _ := resultCell(results[i].Value)
		n, _ := cell.Int()
		return n
	}
	bytes := func(i int) uint64 { return uint64(max(0, integer(i))) }
	stats := GlobalStats{
		DownRate: bytes(0), UpRate: bytes(1), DownLimit: bytes(2), UpLimit: bytes(3),
		DownTotal: bytes(4), UpTotal: bytes(5), ListenPort: integer(6),
	}
	if dht, ok := results[7].Value.(map[string]any); ok {
		if nodes, ok := dht["nodes"].(int64); ok {
			stats.DHTNodes = &nodes
		}
	}
	if cell, ok := resultCell(results[8].Value); ok {
		if n, ok := cell.Int(); ok {
			pex := n != 0
			stats.PEX = &pex
		}
	}
	stats.DefaultDirectory, _ = results[9].Value.(string)
	s.engine.mu.Lock()
	s.engine.globals = stats
	s.engine.mu.Unlock()
	copy := copyGlobal(stats)
	s.engine.emit(Update{Global: &copy})
	return nil
}

func (s *scheduler) pollDetail(ctx context.Context, focus Focus) error {
	defer s.tier("Detail")()
	detail := Detail{Focus: focus}
	if focus.Tab == General {
		announces, err := rpc.TrackerMulticall(focus.Hash, rpc.TrackerActivityTimeNext)
		if err != nil {
			return err
		}
		calls := append(downloadCalls(focus.Hash, generalFields), announces.Call())
		sink := announces.RowSink(func(cells []rpc.Cell) error {
			if next := intAt(cells, 0); next > 0 && (detail.NextAnnounce == 0 || next < detail.NextAnnounce) {
				detail.NextAnnounce = next
			}
			return nil
		})
		results, err := s.batch(ctx, calls, map[int]rpc.RowFunc{len(generalFields): sink})
		if err != nil {
			return err
		}
		detail.Fields = results[:len(generalFields)]
	} else {
		request, err := detailRequest(focus)
		if err != nil {
			return err
		}
		err = s.readRows(ctx, request, func(cells []rpc.Cell) error {
			detail.Rows = append(detail.Rows, slices.Clone(cells))
			return nil
		})
		if err != nil {
			return err
		}
	}
	s.engine.emit(Update{Detail: &detail})
	return nil
}

func detailRequest(focus Focus) (rpc.RowRequest, error) {
	switch focus.Tab {
	case PeerDetails:
		return rpc.PeerMulticall(focus.Hash, rpc.PeerFields()...)
	case FileDetails:
		return rpc.FileMulticall(focus.Hash, rpc.FilePath, rpc.FileSizeBytes, rpc.FileSizeChunks, rpc.FileCompletedChunks, rpc.FilePriority)
	case TrackerDetails:
		return rpc.TrackerMulticall(focus.Hash, rpc.TrackerFields()...)
	default:
		return rpc.RowRequest{}, fmt.Errorf("unknown detail tab %d", focus.Tab)
	}
}
