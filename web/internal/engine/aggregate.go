package engine

import "maps"

type LabelTotals struct {
	Count uint32
	Size  uint64
}

type Aggregates struct {
	Total            uint32
	ByStatus         [statusCount]uint32
	ByLabel          map[string]LabelTotals
	ByTracker        map[string]uint32
	DownRate, UpRate uint64
}

type aggregateRow struct {
	status         Status
	label, tracker string
	size, down, up uint64
	live           bool
}

func (s *Store) aggregateRow(id ID) aggregateRow {
	return aggregateRow{
		status: s.derived[id].Status, label: s.static[id].Label, tracker: s.static[id].TrackerHost,
		size: s.sizes[id], down: s.downRates[id], up: s.upRates[id], live: true,
	}
}

func (s *Store) Aggregates() Aggregates {
	aggregate := s.aggregate
	aggregate.ByLabel = maps.Clone(aggregate.ByLabel)
	aggregate.ByTracker = maps.Clone(aggregate.ByTracker)
	return aggregate
}

func (a *Aggregates) update(before, after aggregateRow) {
	a.DownRate = a.DownRate - before.down + after.down
	a.UpRate = a.UpRate - before.up + after.up
	if before.live != after.live || before.status != after.status {
		if before.live {
			a.Total--
			a.ByStatus[before.status]--
		}
		if after.live {
			a.Total++
			a.ByStatus[after.status]++
		}
	}
	if before.live == after.live && before.label == after.label {
		if before.size != after.size {
			label := a.ByLabel[after.label]
			label.Size = label.Size - before.size + after.size
			a.ByLabel[after.label] = label
		}
	} else {
		if before.live {
			label := a.ByLabel[before.label]
			label.Count--
			label.Size -= before.size
			if label.Count == 0 {
				delete(a.ByLabel, before.label)
			} else {
				a.ByLabel[before.label] = label
			}
		}
		if after.live {
			label := a.ByLabel[after.label]
			label.Count++
			label.Size += after.size
			a.ByLabel[after.label] = label
		}
	}
	if before.live != after.live || before.tracker != after.tracker {
		if before.live {
			if count := a.ByTracker[before.tracker]; count == 1 {
				delete(a.ByTracker, before.tracker)
			} else {
				a.ByTracker[before.tracker] = count - 1
			}
		}
		if after.live {
			a.ByTracker[after.tracker]++
		}
	}
}
