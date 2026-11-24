package engine

import (
	"fmt"
	"testing"
	"time"
)

func TestHistoryRetentionAndOrder(t *testing.T) {
	e := newEngine(nil, Config{})
	begin := time.Unix(1000, 0)
	e.applySlim([]SlimRow{{Hash: "A", DownRate: 5}, {Hash: "B"}}, Full)
	for second := range GlobalHistorySamples + 12 {
		e.globals.DownRate = uint64(second)
		e.tick(begin.Add(time.Duration(second) * time.Second))
	}
	samples := e.RateHistory("")
	if len(samples) != GlobalHistorySamples || samples[0] != (RateSample{AtUnixSeconds: 1012, DownRate: 12}) ||
		samples[len(samples)-1].DownRate != GlobalHistorySamples+11 {
		t.Fatalf("wrong global history boundaries: %d %v %v", len(samples), samples[0], samples[len(samples)-1])
	}
	samples[0].DownRate = 0
	if next := e.RateHistory(""); next[0].DownRate != 12 {
		t.Fatal("returned samples alias the store")
	}
	torrent := e.RateHistory("a")
	if len(torrent) != TorrentHistorySamples || torrent[0].DownRate != 5 || len(e.RateHistory("B")) != 0 {
		t.Fatalf("torrent history lengths: active %d idle %d", len(torrent), len(e.RateHistory("B")))
	}
	lastActive := begin.Add(time.Duration(GlobalHistorySamples+11) * time.Second)
	e.applySlim([]SlimRow{{Hash: "A"}, {Hash: "B"}}, Full)
	for second := 1; second < TorrentHistorySamples; second++ {
		e.tick(lastActive.Add(time.Duration(second) * time.Second))
	}
	torrent = e.RateHistory("A")
	if len(torrent) != TorrentHistorySamples || torrent[0].DownRate != 5 || torrent[len(torrent)-1].DownRate != 0 {
		t.Fatalf("last nonzero sample should remain for five minutes: %d", len(torrent))
	}
	e.tick(lastActive.Add(TorrentHistorySamples * time.Second))
	if e.RateHistory("A") != nil || len(e.history.torrents) != 0 {
		t.Fatal("inactive history was retained")
	}
}

func BenchmarkHistory10K(b *testing.B) {
	store := NewStore(10_000)
	rows := make([]SlimRow, 10_000)
	for i := range rows {
		rows[i].Hash = fmt.Sprintf("%040X", i)
		if i < 500 {
			rows[i].DownRate = 123_456
		}
	}
	store.ApplySlim(rows, Full)
	global := GlobalStats{DownRate: 123_456 * 500}
	now := time.Unix(1000, 0)
	b.Run("allocate-500-series", func(b *testing.B) {
		b.ReportAllocs()
		for b.Loop() {
			history := newRateHistory()
			history.record(now, global, store)
			if len(history.torrents) != 500 {
				b.Fatal("expected 500 active series")
			}
		}
	})
	b.Run("steady-sample", func(b *testing.B) {
		b.ReportAllocs()
		history := newRateHistory()
		history.record(now, global, store)
		for b.Loop() {
			now = now.Add(time.Second)
			history.record(now, global, store)
		}
	})
}
