package engine

import (
	"encoding/json"
	"os"
	"testing"
	"time"
)

func TestStatusSharedGoldenCases(t *testing.T) {
	type sample struct {
		At         int64  `json:"at_secs"`
		Active     bool   `json:"active"`
		Complete   bool   `json:"complete"`
		Completed  uint64 `json:"completed_bytes"`
		DownRate   uint64 `json:"down_rate"`
		Hashing    int64  `json:"hashing"`
		Message    string `json:"message"`
		Open       bool   `json:"open"`
		PausedByUs string `json:"paused_by_us"`
		Peers      int64  `json:"peers"`
		Queued     string `json:"queued"`
		Seeds      int64  `json:"seeds"`
		State      int64  `json:"state"`
	}
	var fixture struct {
		Cases []struct {
			ID    string
			Input struct {
				Finished int64    `json:"finished_at"`
				Samples  []sample `json:"samples"`
				Size     uint64   `json:"size_bytes"`
				Tick     int64    `json:"tick_at_secs"`
				Scrape   string   `json:"tracker_scrape"`
			}
			Output struct {
				Status        string
				ExternalPause bool    `json:"external_pause"`
				ETA           *uint32 `json:"eta_secs"`
				Seeds         *uint32 `json:"swarm_seeds"`
				Peers         *uint32 `json:"swarm_peers"`
			}
		}
	}
	data, err := os.ReadFile("../../../docs/spec/status-cases.json")
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(data, &fixture); err != nil {
		t.Fatal(err)
	}
	if len(fixture.Cases) < 78 {
		t.Fatalf("expected at least 78 shared cases, got %d", len(fixture.Cases))
	}
	epoch := time.Unix(1, 0)
	for _, test := range fixture.Cases {
		t.Run(test.ID, func(t *testing.T) {
			s := NewStore(1)
			for i, sample := range test.Input.Samples {
				at := epoch.Add(time.Duration(sample.At) * time.Second)
				flags := flagIf(sample.State == 1, Started) | flagIf(sample.Active, Transferring) |
					flagIf(sample.Open, Open) | flagIf(sample.Complete, Complete) |
					flagIf(sample.Hashing != 0, Hashing) | flagIf(sample.Queued == "1", Queued) |
					flagIf(sample.PausedByUs == "1", PausedByUs)
				s.applySlimAt([]SlimRow{{
					Hash: "A", Flags: flags, DownRate: sample.DownRate, Completed: sample.Completed,
					Peers: sample.Peers, Seeds: sample.Seeds, Message: sample.Message,
				}}, Full, at)
				if i == 0 {
					s.applyStaticAt([]StaticRow{{Hash: "A", Size: test.Input.Size, FinishedAt: test.Input.Finished}}, at)
					s.applySwarmAt([]SwarmRow{{Hash: "A", Scrape: test.Input.Scrape}}, at)
				}
			}
			s.Tick(epoch.Add(time.Duration(test.Input.Tick) * time.Second))
			row, ok := s.Get(0)
			want := test.Output
			if !ok || row.Status.String() != want.Status || row.ExternalPause != want.ExternalPause ||
				row.ETA != optional(want.ETA) || row.SwarmSeeds != optional(want.Seeds) || row.SwarmPeers != optional(want.Peers) {
				t.Errorf("derived %+v, want %s external=%t eta=%+v seeds=%+v peers=%+v",
					row.Derived, want.Status, want.ExternalPause, optional(want.ETA), optional(want.Seeds), optional(want.Peers))
			}
		})
	}
}

func optional(n *uint32) OptionalUint32 {
	if n == nil {
		return OptionalUint32{}
	}
	return OptionalUint32{Value: *n, Valid: true}
}
