package engine

import (
	"fmt"
	"slices"
	"testing"
)

func TestStoreIDsAndDeltas(t *testing.T) {
	s := NewStore(2)
	other := NewStore(0)
	if s.Epoch() == "" || s.Epoch() == other.Epoch() {
		t.Fatal("stores must have unique epochs")
	}
	a := SlimRow{Hash: "a", Flags: Started | Open, DownRate: 20, Completed: 5}
	b := SlimRow{Hash: "b", Message: "offline"}
	initial := s.ApplySlim([]SlimRow{a, b, a, {}}, Full)
	if want := []IDMask{{0, "a", AllFields}, {1, "b", AllFields}}; !slices.Equal(initial.Added, want) || s.Len() != 2 {
		t.Fatalf("initial delta: %+v", initial)
	}
	if d := s.ApplySlim([]SlimRow{b, a}, Full); !d.Empty() {
		t.Fatalf("reorder changed rows: %+v", d)
	}
	a.DownRate, a.Peers = 30, 3
	d := s.ApplySlim([]SlimRow{a}, Full)
	if !slices.Equal(d.Changed, []IDMask{{0, "a", Rates | Peers}}) || !slices.Equal(d.Removed, []IDMask{{1, "b", AllFields}}) {
		t.Fatalf("replacement delta: %+v", d)
	}
	if _, ok := s.ID("b"); ok {
		t.Fatal("removed hash is still indexed")
	}
	if _, ok := s.Get(1); ok {
		t.Fatal("removed ID is still readable")
	}
	c := SlimRow{Hash: "c"}
	if d = s.ApplySlim([]SlimRow{a, c}, Full); !slices.Equal(d.Added, []IDMask{{1, "c", AllFields}}) {
		t.Fatalf("freed ID was not reused: %+v", d)
	}
	if row, ok := s.Get(1); !ok || row.Hash != "c" || row.Message != "" {
		t.Fatalf("reused slot: %+v", row)
	}
	if got := slices.Collect(s.Rows()); len(got) != 2 || got[0].ID != 0 || got[1].ID != 1 {
		t.Fatalf("rows: %+v", got)
	}
}

func TestStoreScopesAndStatic(t *testing.T) {
	s := NewStore(2)
	a := SlimRow{Hash: "a", Flags: Open | Complete | Hashing, UpRate: 9, Completed: 100, Message: "shared", Peers: -1}
	b := SlimRow{Hash: "b", Message: "shared"}
	s.ApplySlim([]SlimRow{a, b}, Full)
	if got := s.NeedsStatic(); !slices.Equal(got, []string{"a", "b"}) {
		t.Fatalf("needs static: %v", got)
	}
	x := StaticRow{Hash: "a", Name: "alpha", Label: "shared", Directory: "/data", TrackerHost: "example.com", Size: 100, Flags: Private}
	y := StaticRow{Hash: "b", Name: "beta", Label: "shared", Directory: "/data", TrackerHost: "example.com", Size: 100, FinishedAt: 1}
	s.ApplyStatic([]StaticRow{x, y})
	if got := s.strings["shared"].refs; got != 4 {
		t.Fatalf("shared text reference count: %d", got)
	}
	if d := s.ApplyStatic([]StaticRow{x, y}); !d.Empty() || len(s.NeedsStatic()) != 0 {
		t.Fatalf("unchanged metadata emitted a delta: %+v", d)
	}
	s.ApplySlim([]SlimRow{a}, Active)
	if d := s.ApplySlim([]SlimRow{{Hash: "unknown"}}, Subset); !d.Empty() || s.Len() != 2 {
		t.Fatalf("subset changed omitted rows or added a row: %+v", d)
	}
	if d := s.ApplySlim(nil, Active); !slices.Equal(d.Changed, []IDMask{{0, "a", Rates | FlagsChanged | StatusChanged}}) {
		t.Fatalf("active expiry delta: %+v", d)
	}
	a.Flags, a.Completed, a.UpRate = 0, 0, 0
	s.ApplySlim([]SlimRow{a}, Subset)
	for row := range s.Rows() {
		if !row.Flags.Has(Complete|HasStatic) || row.Completed != 100 || row.UpRate != 0 || row.Peers != 0 {
			t.Fatalf("stored completed row: %+v", row)
		}
	}
	s.ApplySlim(nil, Full)
	if len(s.strings) != 0 || s.Len() != 0 {
		t.Fatalf("rows or strings retained after removal: %v", s.strings)
	}
}

func BenchmarkStoreT2(b *testing.B) {
	const count = 10_000
	rows := make([]SlimRow, count)
	changed := make([]SlimRow, count)
	for i := range rows {
		rows[i] = SlimRow{Hash: fmt.Sprintf("%040x", i), Flags: Open | Started, Completed: uint64(i), Peers: 3}
		changed[i] = rows[i]
		changed[i].DownRate = 12345
	}
	for _, unchanged := range []bool{true, false} {
		name := "all-changed"
		if unchanged {
			name = "unchanged"
		}
		b.Run(name, func(b *testing.B) {
			s := NewStore(count)
			s.ApplySlim(rows, Full)
			for i := 0; b.Loop(); i++ {
				input := rows
				if !unchanged && i%2 == 0 {
					input = changed
				}
				s.ApplySlim(input, Full)
			}
		})
	}
}

// BenchmarkSnapshot50k is what each automation tick (E28.2) pays to read
// every torrent: a copy of all rows under the read lock.
func BenchmarkSnapshot50k(b *testing.B) {
	const count = 50_000
	rows := make([]SlimRow, count)
	for i := range rows {
		rows[i] = SlimRow{Hash: fmt.Sprintf("%040x", i), Flags: Open | Started, Completed: uint64(i), Peers: 3}
	}
	e := &Engine{store: NewStore(count)}
	e.store.ApplySlim(rows, Full)
	for b.Loop() {
		if len(e.Snapshot().Rows) != count {
			b.Fatal("rows missing")
		}
	}
}
