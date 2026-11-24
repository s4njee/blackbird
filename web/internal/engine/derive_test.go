package engine

import (
	"fmt"
	"math"
	"math/rand/v2"
	"reflect"
	"testing"
	"time"
)

func TestDeriveTrackerDomain(t *testing.T) {
	for host, want := range map[string]string{
		"Tracker.Head.Example.CO.UK.": "example.co.uk",
		"tracker.foobar.blogspot.com": "foobar.blogspot.com",
		"192.0.2.1":                   "192.0.2.1",
		"2001:db8::1":                 "2001:db8::1",
		"localhost":                   "localhost",
		"":                            "",
	} {
		if domain := trackerDomain(host); domain != want {
			t.Errorf("domain for %q: %q, want %q", host, domain, want)
		}
	}
	seeds, peers, failing := scrapeSummary("0:123:543:1|broken|1:4294967298:-4:9|-1:25:42:0|")
	if !seeds.Valid || !peers.Valid || seeds.Value != math.MaxUint32 || peers.Value != 42 || failing {
		t.Fatalf("scrape summary: %+v %+v %t", seeds, peers, failing)
	}
}

func TestAggregateMatchesRecount(t *testing.T) {
	const capacity = 120
	s := NewStore(capacity)
	rng := rand.New(rand.NewPCG(12, 47))
	hashes := make([]string, capacity)
	for i := range hashes {
		hashes[i] = fmt.Sprintf("R%03d", i)
	}
	now := time.Unix(1, 0)
	for i := range 1_000 {
		now = now.Add(time.Second)
		slim := make([]SlimRow, 0, capacity)
		static := make([]StaticRow, 0, capacity)
		swarm := make([]SwarmRow, 0, capacity)
		for _, hash := range hashes {
			if rng.IntN(4) != 0 {
				slim = append(slim, SlimRow{Hash: hash, Flags: Flags(rng.IntN(1 << 8)),
					DownRate: uint64(rng.IntN(4) * 42), UpRate: uint64(rng.IntN(250))})
			}
			if rng.IntN(5) == 0 {
				static = append(static, StaticRow{
					Hash: hash, Size: uint64(1000 * rng.IntN(5)), Label: fmt.Sprintf("L%d", rng.IntN(5)),
					TrackerHost: fmt.Sprintf("t%d.example%d.co.uk", rng.IntN(3), rng.IntN(3)),
				})
			}
			if rng.IntN(7) == 0 {
				swarm = append(swarm, SwarmRow{Hash: hash, Scrape: "1:10:5:1"})
			}
		}
		s.applySlimAt(slim, Scope(i%3), now)
		s.applyStaticAt(static, now)
		s.applySwarmAt(swarm, now)
		s.Tick(now)
		want := Aggregates{ByLabel: make(map[string]LabelTotals), ByTracker: make(map[string]uint32)}
		for row := range s.Rows() {
			want.Total++
			want.ByStatus[row.Status]++
			want.DownRate += row.DownRate
			want.UpRate += row.UpRate
			want.ByTracker[row.TrackerHost]++
			label := want.ByLabel[row.Label]
			label.Count++
			label.Size += row.Size
			want.ByLabel[row.Label] = label
		}
		if got := s.Aggregates(); !reflect.DeepEqual(want, got) {
			t.Fatalf("iteration %d\nincremental %+v\nfull recount %+v", i, got, want)
		}
	}
}
