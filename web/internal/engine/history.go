package engine

import "time"

const (
	GlobalHistorySamples  = 3600
	TorrentHistorySamples = 300
)

type RateSample struct {
	AtUnixSeconds    int64
	DownRate, UpRate uint64
}

type rateSeries struct {
	samples []RateSample
	next    int
	length  int
}

func newRateSeries(capacity int) rateSeries {
	return rateSeries{samples: make([]RateSample, capacity)}
}

func (s *rateSeries) push(sample RateSample) {
	s.samples[s.next] = sample
	s.next++
	if s.next == len(s.samples) {
		s.next = 0
	}
	s.length = min(s.length+1, len(s.samples))
}

func (s *rateSeries) copy() []RateSample {
	samples := make([]RateSample, s.length)
	start := (s.next + len(s.samples) - s.length) % len(s.samples)
	copied := copy(samples, s.samples[start:])
	copy(samples[copied:], s.samples[:s.next])
	return samples
}

type torrentHistory struct {
	rateSeries
	lastActive time.Time
}

type rateHistory struct {
	global   rateSeries
	torrents map[string]*torrentHistory
	last     time.Time
}

func newRateHistory() rateHistory {
	return rateHistory{global: newRateSeries(GlobalHistorySamples), torrents: make(map[string]*torrentHistory)}
}

func (h *rateHistory) record(now time.Time, global GlobalStats, store *Store) {
	if !h.last.IsZero() && h.last.Unix() == now.Unix() {
		return
	}
	h.last = now
	h.global.push(RateSample{now.Unix(), global.DownRate, global.UpRate})
	for slot, down := range store.downRates {
		up := store.upRates[slot]
		if down == 0 && up == 0 {
			continue
		}
		hash := store.static[slot].Hash
		history := h.torrents[hash]
		if history == nil {
			history = &torrentHistory{rateSeries: newRateSeries(TorrentHistorySamples)}
			h.torrents[hash] = history
		}
		history.lastActive = now
		history.push(RateSample{now.Unix(), down, up})
	}
	for hash, history := range h.torrents {
		switch elapsed := now.Sub(history.lastActive); {
		case elapsed >= TorrentHistorySamples*time.Second:
			delete(h.torrents, hash)
		case elapsed > 0:
			history.push(RateSample{AtUnixSeconds: now.Unix()})
		}
	}
}

// RateHistory copies the requested series in chronological order. An empty
// hash selects the global series. A torrent without recent traffic has no series.
func (e *Engine) RateHistory(hash string) []RateSample {
	e.mu.RLock()
	defer e.mu.RUnlock()
	if hash == "" {
		return e.history.global.copy()
	}
	if history := e.history.torrents[rowHash(hash)]; history != nil {
		return history.copy()
	}
	return nil
}
