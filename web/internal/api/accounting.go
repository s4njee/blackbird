package api

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/csv"
	"encoding/hex"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"

	"blackbird/web/internal/accounting"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
)

const accountingEvery = 30 * time.Second
const accountingInstance = "rstorrent.activity.instance"

var accountingRows = func() rpc.RowRequest {
	req, err := rpc.DownloadMulticall("main", rpc.DownloadHash, rpc.DownloadName, rpc.DownloadCustom1,
		rpc.DownloadTrackerURLs, rpc.DownloadLoadDate, rpc.DownloadComplete, rpc.DownloadDownTotal, rpc.DownloadUpTotal)
	if err != nil {
		panic(err)
	}
	return req
}()

func (s *Server) nudgeAccounting() {
	select {
	case s.accountWake <- struct{}{}:
	default:
	}
}

func (s *Server) connectAccounting() {
	key := fmt.Sprintf("%x", sha256.Sum256([]byte(s.cfg.Daemon.URL+"\n"+s.cfg.Daemon.Username)))
	// Each endpoint gets its own history. Changing the configured daemon doesn't
	// relabel its predecessor's activity, or overwrite that file.
	s.accounting = accounting.Open(s.cfg.StateFile+".activity-"+key[:16]+".json", key)
}

func (s *Server) runAccounting(ctx context.Context) {
	var last time.Time
	timer := time.NewTimer(0)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-s.accountWake:
			// Capture shortly after a lifecycle edge, allowing rtorrent to finish
			// loading metadata. Bursts of edges share one sample.
			if !timer.Stop() {
				select {
				case <-timer.C:
				default:
				}
			}
			timer.Reset(max(500*time.Millisecond, time.Until(last.Add(2*time.Second))))
			// Coalesce without extending the deadline indefinitely.
			select {
			case <-ctx.Done():
				return
			case <-timer.C:
			}
		case <-timer.C:
		}
		if s.daemon != nil && s.daemon.engine.Connection().Phase == engine.Connected {
			last = time.Now()
			sampleCtx, cancel := context.WithTimeout(ctx, 15*time.Second)
			err := s.captureActivity(sampleCtx, time.Now())
			cancel()
			if err != nil && ctx.Err() == nil {
				s.log.Debug("activity collection", "error", err)
			}
		}
		timer.Reset(accountingEvery)
	}
}

func (s *Server) captureActivity(ctx context.Context, at time.Time) error {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return err
	}
	sample := accounting.Sample{At: at}
	rows := []accounting.Torrent{}
	calls := []rpc.Call{{Method: accountingInstance}, {Method: "system.pid"}, rpc.ThrottleDownTotal(), rpc.ThrottleUpTotal(), accountingRows.Call()}
	read := func() ([]rpc.Result, error) {
		rows = rows[:0]
		results, err := client.Batch(ctx, calls, map[int]rpc.RowFunc{4: accountingRows.RowSink(func(row []rpc.Cell) error {
			str := func(i int) string { v, _ := row[i].String(); return v }
			n := func(i int) int64 { v, _ := row[i].Int(); return v }
			hash := strings.ToUpper(str(0))
			if decoded, err := hex.DecodeString(hash); err != nil || len(decoded) != 20 || n(6) < 0 || n(7) < 0 {
				return errors.New("invalid torrent activity row")
			}
			rows = append(rows, accounting.Torrent{Hash: hash, Name: str(1), Label: str(2), Tracker: accounting.TrackerHost(str(3)),
				Loaded: n(4), Complete: n(5) != 0, Counters: accounting.Bytes{Down: uint64(n(6)), Up: uint64(n(7))}})
			return nil
		})})
		if err != nil {
			return nil, s.daemon.check(err)
		}
		if len(results) != len(calls) {
			return nil, errors.New("incomplete activity sample")
		}
		return results, nil
	}
	results, err := read()
	if err != nil {
		return err
	}
	generation := s.accountConnection.Load()
	marker, known := sampleMarker(results[0])
	if !known && (!s.accountTried || s.accountTriedGeneration != generation || s.accountHadMarker) {
		s.accountTried, s.accountTriedGeneration = true, generation
		// method.insert is insert-only and the value lives in rTorrent's memory.
		// A restart changes it even if the daemon has the same PID (e.g. PID 1).
		// Concurrent collectors can race; both read whichever value won the insert.
		_, _ = client.Call(ctx, "method.insert", "", accountingInstance, "string", rand.Text())
		results, err = read()
		if err != nil {
			return err
		}
		marker, known = sampleMarker(results[0])
	}
	s.accountHadMarker = known
	if known {
		sample.Process = "instance:" + marker
	} else {
		pid, _ := results[1].Value.(int64)
		sample.Process = fmt.Sprintf("connection:%s:%d:%d", s.accountSession, generation, pid)
	}
	down, dok := results[2].Value.(int64)
	up, uok := results[3].Value.(int64)
	if results[2].Fault == nil && results[3].Fault == nil && dok && uok && down >= 0 && up >= 0 {
		sample.Global = &accounting.Bytes{Down: uint64(down), Up: uint64(up)}
	}
	if results[4].Fault == nil {
		sample.Torrents = rows
	}
	return s.accounting.Record(sample)
}

func sampleMarker(result rpc.Result) (string, bool) {
	marker, ok := result.Value.(string)
	return marker, ok && result.Fault == nil && len(marker) >= 16 && len(marker) <= 64 && strings.IndexFunc(marker, func(r rune) bool {
		return !(r >= '0' && r <= '9' || r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z')
	}) < 0
}

func (s *Server) getTraffic(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	query := accounting.TrafficQuery{Period: q.Get("period"), Group: q.Get("group"), From: q.Get("from"), To: q.Get("to")}
	if q.Has("key") {
		var err error
		query.Key, err = accounting.DecodeKey(q.Get("key"))
		if err != nil {
			httpx.Error(w, 400, "invalid traffic group key")
			return
		}
	}
	if query.Period == "" {
		query.Period = "day"
	}
	if query.Group == "" {
		query.Group = "total"
	}
	if query.Group != "total" && query.Group != "tracker" && query.Group != "label" {
		httpx.Error(w, 400, "group must be total, tracker, or label")
		return
	}
	if err := errors.Join(accounting.ValidatePeriod(query.Period, query.From), accounting.ValidatePeriod(query.Period, query.To)); err != nil {
		httpx.Error(w, 400, "%v", err)
		return
	}
	if query.From != "" && query.To != "" && query.From > query.To {
		httpx.Error(w, 400, "the start period must come before the end period")
		return
	}
	if q.Get("export") == "csv" {
		c := startActivityCSV(w, "blackbird-traffic.csv")
		_ = c.Write([]string{"period_utc", "scope", "group", "downloaded_bytes", "uploaded_bytes"})
		for _, record := range s.accounting.TrafficRecords(query) {
			_ = c.Write([]string{record.Period, query.Group, accounting.SafeCSV(record.Name), strconv.FormatUint(record.Bytes.Down, 10), strconv.FormatUint(record.Bytes.Up, 10)})
		}
		c.Flush()
		return
	}
	httpx.WriteJSON(w, 200, s.accounting.Traffic(query))
}

func (s *Server) getTorrentHistory(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	query := accounting.HistoryQuery{Kind: q.Get("kind"), Search: strings.ToLower(strings.TrimSpace(q.Get("q"))), Limit: 100}
	if q.Has("label") {
		value := q.Get("label")
		query.Label = &value
	}
	if q.Has("tracker") {
		value := q.Get("tracker")
		query.Tracker = &value
	}
	if query.Kind != "" && query.Kind != "added" && query.Kind != "completed" && query.Kind != "removed" {
		httpx.Error(w, 400, "kind must be added, completed, or removed")
		return
	}
	if n, err := strconv.Atoi(q.Get("offset")); err == nil {
		query.Offset = max(0, n)
	}
	if n, err := strconv.Atoi(q.Get("limit")); err == nil && n > 0 {
		query.Limit = min(500, n)
	}
	export := q.Get("export") == "csv"
	if export {
		query.Offset, query.Limit = 0, accounting.HistoryLimit
	}
	out := s.accounting.History(query)
	if export {
		c := startActivityCSV(w, "blackbird-torrent-history.csv")
		_ = c.Write([]string{"observed_at_utc", "event", "hash", "name", "label", "tracker"})
		for _, entry := range out.Entries {
			_ = c.Write([]string{entry.At.Format(time.RFC3339), entry.Kind, entry.Hash, accounting.SafeCSV(entry.Name), accounting.SafeCSV(entry.Label), accounting.SafeCSV(entry.Tracker)})
		}
		c.Flush()
		return
	}
	for i := range out.Entries {
		_, out.Entries[i].Live = s.source.Torrent(out.Entries[i].Hash)
	}
	httpx.WriteJSON(w, 200, out)
}

func startActivityCSV(w http.ResponseWriter, name string) *csv.Writer {
	w.Header().Set("Content-Type", "text/csv; charset=utf-8")
	w.Header().Set("Content-Disposition", fmt.Sprintf(`attachment; filename="%s"`, name))
	w.Header().Set("Cache-Control", "no-store")
	return csv.NewWriter(w)
}
