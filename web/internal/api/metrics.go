package api

import (
	"fmt"
	"io"
	"maps"
	"net"
	"net/http"
	"net/netip"
	"runtime"
	"slices"
	"strings"
	"sync"
	"sync/atomic"

	"rstorrent/web/internal/engine"
)

// observer counts engine events that /metrics reports.
type observer struct {
	mu         sync.Mutex
	phase      engine.ConnectionPhase
	reconnects atomic.Uint64
}

func (o *observer) observe(update engine.Update) {
	if update.Connection == nil {
		return
	}
	o.mu.Lock()
	defer o.mu.Unlock()
	if update.Connection.Phase == engine.Reconnecting && o.phase != engine.Reconnecting {
		o.reconnects.Add(1)
	}
	o.phase = update.Connection.Phase
}

type metricWriter struct {
	w    io.Writer
	seen map[string]bool
}

func (m *metricWriter) metric(name, kind, help string, value float64, labels ...string) {
	if !m.seen[name] {
		m.seen[name] = true
		fmt.Fprintf(m.w, "# HELP %s %s\n# TYPE %s %s\n", name, help, name, kind)
	}
	label := ""
	if len(labels) > 0 {
		pairs := make([]string, 0, len(labels)/2)
		for i := 0; i+1 < len(labels); i += 2 {
			pairs = append(pairs, fmt.Sprintf("%s=%q", labels[i], labels[i+1]))
		}
		label = "{" + strings.Join(pairs, ",") + "}"
	}
	fmt.Fprintf(m.w, "%s%s %g\n", name, label, value)
}

// metricsAllowed lets local scrapers in without signing in. A request
// relayed by a proxy, even a local one, must be signed in.
func (s *Server) metricsAllowed(r *http.Request) bool {
	if _, ok := s.auth.Authenticate(r); ok {
		return true
	}
	host := r.RemoteAddr
	if h, _, err := net.SplitHostPort(host); err == nil {
		host = h
	}
	addr, err := netip.ParseAddr(host)
	return err == nil && addr.Unmap().IsLoopback() && r.Header.Get("X-Forwarded-For") == "" && r.Header.Get("Forwarded") == ""
}

func (s *Server) metrics(w http.ResponseWriter, r *http.Request) {
	if !s.metricsAllowed(r) {
		http.Error(w, "sign in, or scrape from this machine", http.StatusUnauthorized)
		return
	}
	w.Header().Set("Content-Type", "text/plain; version=0.0.4; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	m := &metricWriter{w: w, seen: map[string]bool{}}

	connected := 0.0
	if s.daemon != nil {
		e := s.daemon.engine
		if e.Connection().Phase == engine.Connected {
			connected = 1
		}
		stats := e.PollStats()
		m.metric("rstorrent_torrents", "gauge", "Torrents in rtorrent's session.", float64(stats.Torrents))
		m.metric("rstorrent_rpc_busy_seconds_total", "counter", "Time spent waiting for rtorrent in this connection.", stats.RPCBusy.Seconds())
		if span := stats.MeasuredAt.Sub(stats.Since); span > 0 {
			m.metric("rstorrent_rpc_busy_ratio", "gauge", "Share of wall time spent waiting for rtorrent in this connection.", stats.RPCBusy.Seconds()/span.Seconds())
		}
		m.metric("rstorrent_poll_interval_seconds", "gauge", "Current polling interval by tier.", stats.ActiveInterval.Seconds(), "tier", "T1")
		m.metric("rstorrent_poll_interval_seconds", "gauge", "Current polling interval by tier.", stats.FullInterval.Seconds(), "tier", "T2")
		m.metric("rstorrent_poll_backoff_level", "gauge", "Adaptive back-off level; each step doubles T2 and T4.", float64(stats.BackoffLevel))
		tiers := e.TierStats()
		names := slices.Sorted(maps.Keys(tiers))
		// Each metric family's samples must be contiguous.
		for _, tier := range names {
			m.metric("rstorrent_rpc_tier_seconds_total", "counter", "RPC time by polling tier.", tiers[tier].RPC.Seconds(), "tier", tier)
		}
		for _, tier := range names {
			m.metric("rstorrent_rpc_tier_polls_total", "counter", "Polls by tier.", float64(tiers[tier].Polls), "tier", tier)
		}
	}
	m.metric("rstorrent_daemon_connected", "gauge", "1 while rtorrent is connected.", connected)
	m.metric("rstorrent_reconnects_total", "counter", "Times the connection to rtorrent was lost.", float64(s.observer.reconnects.Load()))

	live := s.hub.Stats()
	m.metric("rstorrent_live_browsers", "gauge", "Open /api/live connections.", float64(live.Browsers))
	for _, kind := range slices.Sorted(maps.Keys(live.Frames)) {
		m.metric("rstorrent_live_frames_total", "counter", "Live frames sent, by type.", float64(live.Frames[kind]), "type", kind)
	}
	m.metric("rstorrent_live_bytes_total", "counter", "Live frame bytes sent, before compression.", float64(live.Bytes))
	m.metric("rstorrent_live_dropped_deltas_total", "counter", "Deltas dropped for browsers that fell behind.", float64(live.DroppedDeltas))
	m.metric("rstorrent_live_snapshots_total", "counter", "Snapshots built.", float64(live.Snapshots))

	var memory runtime.MemStats
	runtime.ReadMemStats(&memory)
	m.metric("go_goroutines", "gauge", "Goroutines.", float64(runtime.NumGoroutine()))
	m.metric("go_memstats_heap_inuse_bytes", "gauge", "Heap bytes in use.", float64(memory.HeapInuse))
	if cpu, rss, ok := processStats(); ok {
		m.metric("process_cpu_seconds_total", "counter", "User and system CPU time.", cpu)
		m.metric("process_resident_memory_bytes", "gauge", "Resident memory.", float64(rss))
	}
}

func (s *Server) ready(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	if s.daemon == nil {
		w.WriteHeader(http.StatusServiceUnavailable)
		io.WriteString(w, errNoDaemon.Error()+"\n")
		return
	}
	state := s.daemon.engine.Connection()
	if state.Phase != engine.Connected {
		w.WriteHeader(http.StatusServiceUnavailable)
		fmt.Fprintf(w, "rtorrent is %s", state.Phase)
		if state.Error != "" {
			fmt.Fprintf(w, ": %s", state.Error)
		}
		io.WriteString(w, "\n")
		return
	}
	io.WriteString(w, "ready\n")
}
