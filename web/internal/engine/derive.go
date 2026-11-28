package engine

import (
	"math"
	"net/netip"
	"strconv"
	"strings"
	"time"

	"golang.org/x/net/publicsuffix"
)

type Derived struct {
	Status          Status
	ExternalPause   bool
	ETA, SwarmSeeds OptionalUint32
	SwarmPeers      OptionalUint32
	// TrackersFailing is set when every enabled tracker's last announce failed.
	TrackersFailing bool
}

type derivedRow struct {
	Derived
	smoothed  float32
	zeroSince time.Time
}

func (s *Store) sampleDerived(id ID, rate uint64, now time.Time) Mask {
	const alpha float32 = 0.3
	d := &s.derived[id]
	var eta OptionalUint32
	if downloading(s.flags[id]) {
		d.smoothed = float32(alpha*float32(rate)) + float32((1-alpha)*d.smoothed)
		if d.smoothed >= 1 && s.sizes[id] > s.completed[id] {
			remaining := float64(s.sizes[id] - s.completed[id])
			eta = OptionalUint32{Value: uint32(min(remaining/float64(d.smoothed), math.MaxUint32)), Valid: true}
		}
	} else {
		d.smoothed = 0
	}
	if rate == 0 && downloading(s.flags[id]) {
		if d.zeroSince.IsZero() {
			d.zeroSince = now
			s.stallPending[id] = now.Add(stallAfter)
		}
	} else if !d.zeroSince.IsZero() {
		d.zeroSince = time.Time{}
		delete(s.stallPending, id)
	}
	return change(&d.ETA, eta, ETAChanged)
}

func (s *Store) deriveStatus(id ID, now time.Time) Mask {
	d := &s.derived[id]
	flags := s.flags[id]
	stalled := !d.zeroSince.IsZero() && now.Sub(d.zeroSince) >= stallAfter
	status := statusFor(flags, s.sizes[id], s.messages[id], d.TrackersFailing && s.peers[id] == 0, stalled)
	external := status == Paused && flags.Has(Started) && !flags.Has(PausedByUs)
	return change(&d.Status, status, StatusChanged) | change(&d.ExternalPause, external, FlagsChanged)
}

func (s *Store) Tick(now time.Time) Delta {
	var delta Delta
	for id, deadline := range s.stallPending {
		if now.Before(deadline) {
			continue
		}
		delete(s.stallPending, id)
		before := s.aggregateRow(id)
		prior := s.eventBefore(id)
		if mask := s.deriveStatus(id, now); mask != 0 {
			s.aggregate.update(before, s.aggregateRow(id))
			if !prior.flags.Has(Optimistic) {
				s.noteChanges(&delta, id, prior, mask, now)
			}
			delta.Changed = append(delta.Changed, IDMask{id, s.static[id].Hash, mask})
		}
	}
	return delta
}

func (s *Store) ApplySwarm(rows []SwarmRow) Delta {
	return s.applySwarmAt(rows, time.Now())
}

func (s *Store) applySwarmAt(rows []SwarmRow, now time.Time) Delta {
	var delta Delta
	for _, row := range rows {
		id, ok := s.index[row.Hash]
		if !ok {
			continue
		}
		seeds, peers, failing := scrapeSummary(row.Scrape)
		d := &s.derived[id]
		before := s.aggregateRow(id)
		prior := s.eventBefore(id)
		mask := change(&d.SwarmSeeds, seeds, SwarmChanged) |
			change(&d.SwarmPeers, peers, SwarmChanged) |
			change(&d.TrackersFailing, failing, FlagsChanged)
		if mask != 0 {
			mask |= s.deriveStatus(id, now)
			s.aggregate.update(before, s.aggregateRow(id))
			if !prior.flags.Has(Optimistic) {
				s.noteChanges(&delta, id, prior, mask, now)
			}
			delta.Changed = append(delta.Changed, IDMask{id, row.Hash, mask})
		}
	}
	return delta
}

func scrapeSummary(scrape string) (seeds, peers OptionalUint32, allFailing bool) {
	allFailing = true
	for entry := range strings.SplitSeq(scrape, "|") {
		values, valid := scrapeEntry(entry)
		if !valid || values[0] == 0 {
			continue
		}
		seeds = OptionalUint32{Value: max(seeds.Value, clampCount(values[1])), Valid: true}
		peers = OptionalUint32{Value: max(peers.Value, clampCount(values[2])), Valid: true}
		allFailing = allFailing && values[3] > 0
	}
	return seeds, peers, seeds.Valid && allFailing
}

func scrapeEntry(entry string) (values [4]int64, valid bool) {
	index := 0
	for field := range strings.SplitSeq(entry, ":") {
		value, err := strconv.ParseInt(strings.TrimSpace(field), 10, 64)
		if err != nil {
			return values, false
		}
		values[index] = value
		index++
		if index == len(values) {
			return values, true
		}
	}
	return values, false
}

func trackerDomain(host string) string {
	host = strings.TrimSuffix(strings.ToLower(host), ".")
	if _, err := netip.ParseAddr(host); err == nil {
		return host
	}
	if registrable, err := publicsuffix.EffectiveTLDPlusOne(host); err == nil {
		return registrable
	}
	return host
}
