//go:build integration

package engine

import (
	"context"
	"os"
	"slices"
	"strconv"
	"testing"
	"time"

	"rstorrent/web/internal/rpc"
)

func TestQueueDockerRepairAndForce(t *testing.T) {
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
	var hashes []string
	request := downloadRequest("main", rpc.DownloadHash, rpc.DownloadComplete)
	count, err := client.ReadRows(t.Context(), request, func(row []rpc.Cell) error {
		if intAt(row, 1) != 0 {
			hashes = append(hashes, textAt(row, 0))
		}
		return nil
	})
	if err != nil || count != 2 || len(hashes) != 2 {
		t.Fatalf("expected a disposable daemon with two complete fixtures, got %d rows, %d complete, %v", count, len(hashes), err)
	}
	slices.Sort(hashes)
	var preparation []rpc.Call
	for i, hash := range hashes {
		preparation = append(preparation,
			rpc.Call{Method: "d.stop", Params: []any{hash}},
			rpc.DownloadCustomSet(hash, forcedKey, ""),
			rpc.DownloadCustomSet(hash, queuedKey, "1"),
			rpc.DownloadCustomSet(hash, queuePositionKey, strconv.Itoa(7+i*5)))
	}
	results, err := client.SystemBatch(t.Context(), preparation)
	if err != nil {
		t.Fatal(err)
	}
	for _, result := range results {
		if result.Fault != nil {
			t.Fatal(result.Fault)
		}
	}

	e := New(transport, rpc.Auto, Config{
		QueueOwner: "web:queue-test",
		Intervals:  PollIntervals{IdleActive: 200 * time.Millisecond, IdleFull: time.Second},
	})
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() { done <- e.Run(ctx) }()
	defer func() {
		cancel()
		if err := <-done; err != context.Canceled {
			t.Errorf("engine stopped: %v", err)
		}
	}()
	wait := func(check func(rows []Torrent) bool) {
		t.Helper()
		deadline := time.Now().Add(10 * time.Second)
		for {
			rows := e.Snapshot().Rows
			slices.SortFunc(rows, func(a, b Torrent) int {
				if a.Hash < b.Hash {
					return -1
				}
				if a.Hash > b.Hash {
					return 1
				}
				return 0
			})
			if len(rows) == 2 && check(rows) {
				return
			}
			if time.Now().After(deadline) {
				t.Fatalf("queue did not reach expected state: %+v", rows)
			}
			time.Sleep(25 * time.Millisecond)
		}
	}
	wait(func(rows []Torrent) bool {
		return rows[0].QueuePosition == queueAt(7) && rows[1].QueuePosition == queueAt(12)
	})
	e.SetQueue(QueueConfig{Enabled: true, MaxSeeds: 1})
	e.SetQueueLease(QueueLease{Owner: "desktop:other", ExpiresAt: time.Now().Add(time.Minute)})
	if state := e.QueueState(); state.Owner != "desktop:other" || state.Enforcing {
		t.Fatalf("foreign lease: %+v", state)
	}
	e.SetQueueLease(QueueLease{Owner: "web:queue-test", ExpiresAt: time.Now().Add(time.Minute)})
	wait(func(rows []Torrent) bool {
		return rows[0].QueuePosition == queueAt(1) && rows[1].QueuePosition == queueAt(2) &&
			rows[0].Flags.Has(Started|Transferring) && rows[1].Flags.Has(Queued) && !rows[1].Flags.Has(Started)
	})

	command := func(action Action) {
		t.Helper()
		reply, err := e.QueueCommand(Command{UserID: "integration", Action: action, Hashes: hashes[1:]})
		if err != nil {
			t.Fatal(err)
		}
		select {
		case report := <-reply:
			if report.Results[0].Error != "" {
				t.Fatal(report.Results[0].Error)
			}
		case <-time.After(10 * time.Second):
			t.Fatal("queue command timed out")
		}
	}
	command(ForceStart)
	wait(func(rows []Torrent) bool {
		return rows[0].Flags.Has(Started|Transferring) &&
			rows[1].Flags.Has(Forced|Started|Transferring) && !rows[1].Flags.Has(Optimistic)
	})
	command(ReturnToQueue)
	wait(func(rows []Torrent) bool {
		return rows[0].Flags.Has(Started|Transferring) && rows[1].Flags.Has(Queued) && rows[1].Flags&(Started|Forced) == 0
	})
}
