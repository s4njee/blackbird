//go:build integration && linux

package engine

import (
	"bufio"
	"context"
	"fmt"
	"os"
	"runtime"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"testing"
	"time"

	"rstorrent/web/internal/rpc"
)

func TestSchedulerDockerBudget(t *testing.T) {
	address := os.Getenv("RSTORRENT_ENGINE_TEST_URL")
	if address == "" {
		t.Skip("set RSTORRENT_ENGINE_TEST_URL to an rtorrent daemon with 10,000 torrents")
	}
	window := 120 * time.Second
	if value := os.Getenv("RSTORRENT_ENGINE_TEST_WINDOW"); value != "" {
		var err error
		window, err = time.ParseDuration(value)
		if err != nil || window < 5*time.Second {
			t.Fatalf("invalid RSTORRENT_ENGINE_TEST_WINDOW %q", value)
		}
	}
	endpoint, err := rpc.ParseEndpoint(address)
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(transport.CloseIdleConnections)
	busy := make(map[int]float64)
	for _, count := range []int{1, 20} {
		t.Run(fmt.Sprintf("%d-browsers", count), func(t *testing.T) {
			busy[count] = measureScheduler(t, transport, count, window)
		})
	}
	if one, twenty := busy[1], busy[20]; one > 0 && (twenty < 0.9*one || twenty > 1.1*one) {
		t.Errorf("daemon RPC busy changed by %+.2f%% with 20 browsers (one %.3f%%, twenty %.3f%%)", (twenty/one-1)*100, one*100, twenty*100)
	}
}

func measureScheduler(t *testing.T, transport *rpc.Transport, browsers int, window time.Duration) float64 {
	var details atomic.Int64
	var globals atomic.Int64
	e := New(transport, rpc.Auto, Config{OnUpdate: func(update Update) {
		if update.Detail != nil {
			details.Add(1)
		}
		if update.Global != nil {
			globals.Add(1)
		}
	}})
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() { done <- e.Run(ctx) }()
	defer func() {
		cancel()
		if err := <-done; err != context.Canceled {
			t.Errorf("engine stopped: %v", err)
		}
	}()
	e.SetInterest("0", Interest{})
	wait := func(condition func() bool) {
		t.Helper()
		deadline := time.Now().Add(15 * time.Second)
		for !condition() {
			if time.Now().After(deadline) {
				t.Fatal("scheduler did not reach the expected state")
			}
			time.Sleep(25 * time.Millisecond)
		}
	}
	wait(func() bool { return e.PollStats().Torrents == 10_000 })
	rows := e.Snapshot().Rows
	if len(rows) != 10_000 || !rows[0].Flags.Has(HasStatic) {
		t.Fatal("scheduler failed to load torrent metadata")
	}
	visible := make([]ID, 200)
	for i := range visible {
		visible[i] = rows[i].ID
	}
	for i := range browsers {
		e.SetInterest(strconv.Itoa(i), Interest{Visible: visible, Focus: Focus{Hash: rows[0].Hash, Tab: General}})
	}
	wait(func() bool { return details.Load() >= 2 })
	rows = nil
	runtime.GC()
	rssMax := residentBytes(t)
	begin := e.PollStats()
	cpuBegin := cpuUsage(t)
	smokeDeadline := time.Now().Add(window + 5*time.Second)
	firstDetails, firstGlobals := details.Load(), globals.Load()
	end := begin
	for end.MeasuredAt.Sub(begin.MeasuredAt) < window-500*time.Millisecond {
		if time.Now().After(smokeDeadline) {
			t.Fatal("scheduler stopped producing poll measurements")
		}
		time.Sleep(250 * time.Millisecond)
		rssMax = max(rssMax, residentBytes(t))
		end = e.PollStats()
	}
	elapsed := end.MeasuredAt.Sub(begin.MeasuredAt)
	cpu := float64(cpuUsage(t)-cpuBegin) / float64(elapsed)
	fraction := float64(end.RPCBusy-begin.RPCBusy) / float64(elapsed)
	detailCount := details.Load() - firstDetails
	globalCount := globals.Load() - firstGlobals
	t.Logf("%d torrents, %d browsers, %.2fs, RPC busy %.3f%%, CPU %.3f%% of one core, peak RSS %.2f MB, %d detail and %d global updates",
		end.Torrents, browsers, elapsed.Seconds(), fraction*100, cpu*100, float64(rssMax)/1e6, detailCount, globalCount)
	if end.Torrents != 10_000 || end.BackoffLevel != 0 || end.ActiveInterval != 2*time.Second || end.FullInterval != 10*time.Second {
		t.Errorf("poll stats: %+v", end)
	}
	if fraction > .10 || rssMax > 150_000_000 || cpu > .05+.005*float64(browsers) {
		t.Error("scheduler exceeded WNFR-7 or WNFR-8")
	}
	if detailCount < int64(elapsed.Seconds())-2 || detailCount > int64(elapsed.Seconds())+2 ||
		globalCount < int64(elapsed.Seconds())-2 || globalCount > int64(elapsed.Seconds())+2 {
		t.Error("expected one focused detail poll and one global poll per second")
	}
	return fraction
}

func cpuUsage(t *testing.T) time.Duration {
	t.Helper()
	var usage syscall.Rusage
	if err := syscall.Getrusage(syscall.RUSAGE_SELF, &usage); err != nil {
		t.Fatal(err)
	}
	return time.Duration(usage.Utime.Nano() + usage.Stime.Nano())
}

func residentBytes(t *testing.T) uint64 {
	t.Helper()
	file, err := os.Open("/proc/self/status")
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	lines := bufio.NewScanner(file)
	for lines.Scan() {
		if strings.HasPrefix(lines.Text(), "VmRSS:") {
			fields := strings.Fields(lines.Text())
			bytes, err := strconv.ParseUint(fields[1], 10, 64)
			if err != nil {
				t.Fatal(err)
			}
			return bytes * 1024
		}
	}
	t.Fatalf("could not read VmRSS: %v", lines.Err())
	return 0
}

func TestCommandDockerSystemMulticall(t *testing.T) {
	address := os.Getenv("RSTORRENT_ENGINE_TEST_URL")
	if address == "" {
		t.Skip("set RSTORRENT_ENGINE_TEST_URL to the Docker fixture daemon")
	}
	endpoint, err := rpc.ParseEndpoint(address)
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(transport.CloseIdleConnections)
	ready := make(chan struct{}, 1)
	e := New(transport, rpc.Auto, Config{OnUpdate: func(update Update) {
		if update.Global != nil {
			select {
			case ready <- struct{}{}:
			default:
			}
		}
	}})
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() { done <- e.Run(ctx) }()
	defer func() {
		cancel()
		if err := <-done; err != context.Canceled {
			t.Errorf("engine stopped: %v", err)
		}
	}()
	select {
	case <-ready:
	case <-time.After(15 * time.Second):
		t.Fatal("fixture daemon did not finish its initial poll")
	}
	rows := e.Snapshot().Rows
	if len(rows) != 10_000 || !rows[0].Flags.Has(HasStatic) {
		t.Fatal("expected 10,000 fixture torrents with static fields")
	}
	row := rows[0]
	absent := strings.Repeat("F", 40)
	for _, row := range rows {
		if row.Hash == absent {
			t.Fatal("fixture includes the synthetic missing hash")
		}
	}
	reply, err := e.QueueCommand(Command{UserID: "integration", Action: SetLabel, Label: row.Label, Hashes: []string{row.Hash, absent}})
	if err != nil {
		t.Fatal(err)
	}
	select {
	case result := <-reply:
		if len(result.Results) != 2 || result.Results[0].Hash != row.Hash || result.Results[0].Error != "" ||
			result.Results[1].Hash != absent || result.Results[1].Error == "" {
			t.Fatalf("result: %+v", result)
		}
		t.Logf("successful fixture command and missing-target fault in one system.multicall: %s", result.Results[1].Error)
	case <-time.After(15 * time.Second):
		t.Fatal("command did not return a report")
	}
}

func TestSchedulerDockerStaticAndFocusedTabs(t *testing.T) {
	address := os.Getenv("RSTORRENT_QUEUE_TEST_URL")
	if address == "" {
		t.Skip("set RSTORRENT_QUEUE_TEST_URL to the disposable two-seed Docker fixture daemon")
	}
	endpoint, err := rpc.ParseEndpoint(address)
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(transport.CloseIdleConnections)
	client, err := rpc.Connect(t.Context(), transport, rpc.Auto, nil)
	if err != nil {
		t.Fatal(err)
	}
	var details []DetailTab
	e := New(transport, rpc.Auto, Config{OnUpdate: func(update Update) {
		if update.Detail != nil {
			details = append(details, update.Detail.Tab)
		}
	}})
	s := scheduler{engine: e, client: client}
	initial, err := s.fetchFull(t.Context())
	if err != nil || len(initial) != 2 {
		t.Fatalf("expected two fixture rows: %d, %v", len(initial), err)
	}
	e.applySlim(initial[:1], Full)
	if err := s.pollStatic(t.Context(), false); err != nil {
		t.Fatal(err)
	}
	if rows := e.Snapshot().Rows; s.noFilteredStatic || len(rows) != 1 || !rows[0].Flags.Has(HasStatic) {
		t.Fatalf("filtered T3 did not load the newcomer: %+v", rows)
	}
	for _, tab := range []DetailTab{General, PeerDetails, FileDetails, TrackerDetails} {
		if err := s.pollDetail(t.Context(), Focus{Hash: initial[0].Hash, Tab: tab}); err != nil {
			t.Fatalf("detail tab %d: %v", tab, err)
		}
	}
	if len(details) != 4 {
		t.Fatalf("details published for %v", details)
	}
}
