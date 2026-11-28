package api

import (
	"errors"
	"fmt"
	"slices"
	"strings"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

func validHash(s string) bool {
	if len(s) != 40 {
		return false
	}
	for _, r := range s {
		if !(r >= '0' && r <= '9' || r >= 'A' && r <= 'F') {
			return false
		}
	}
	return true
}

// resolve turns explicit hashes or a selector into a sorted list of hashes.
// Selectors match the rows the browser would show for the same filter, so
// "select all 10,000" doesn't have to send 10,000 hashes.
func resolve(targets protocol.Targets, rows []engine.Torrent) ([]string, error) {
	switch {
	case len(targets.Hashes) > 0 && targets.Selector != nil:
		return nil, errors.New("send either hashes or a selector, not both")
	case len(targets.Hashes) > 0:
		seen := make(map[string]bool, len(targets.Hashes))
		out := make([]string, 0, len(targets.Hashes))
		for _, hash := range targets.Hashes {
			hash = strings.ToUpper(hash)
			if !validHash(hash) {
				return nil, fmt.Errorf("%q is not a 40-digit info hash", hash)
			}
			if seen[hash] {
				return nil, fmt.Errorf("hash %s is listed twice", hash)
			}
			seen[hash] = true
			out = append(out, hash)
		}
		return out, nil
	case targets.Selector != nil:
		matches, err := compileFilter(targets.Selector.Filter)
		if err != nil {
			return nil, err
		}
		except := make(map[string]bool, len(targets.Selector.Except))
		for _, hash := range targets.Selector.Except {
			except[strings.ToUpper(hash)] = true
		}
		var out []string
		for _, row := range rows {
			if matches(row) && !except[row.Hash] {
				out = append(out, row.Hash)
			}
		}
		slices.Sort(out)
		return out, nil
	}
	return nil, errors.New("send hashes or a selector")
}

// statusGroups are the web sidebar's status filters (plan §4.5).
var statusGroups = map[string][]engine.Status{
	"downloading": {engine.Downloading, engine.Stalled, engine.FetchingMetadata},
	"seeding":     {engine.Seeding},
	"stopped":     {engine.Paused, engine.CompletedStatus, engine.QueuedStatus},
	"checking":    {engine.Checking},
	"errored":     {engine.Errored},
}

// compileFilter builds the server side of the console's filter: a status
// group, an exact label and tracker host, and search terms that must all
// match. A term is a case-insensitive substring of the name, or one of
// label:, tracker:, path:, hash: and status: with its value.
func compileFilter(filter protocol.Filter) (func(engine.Torrent) bool, error) {
	var tests []func(engine.Torrent) bool
	if filter.Status != "" && filter.Status != "all" {
		group, ok := statusGroups[filter.Status]
		if !ok {
			return nil, fmt.Errorf("unknown status filter %q", filter.Status)
		}
		tests = append(tests, func(t engine.Torrent) bool { return slices.Contains(group, t.Status) })
	}
	if filter.Label != nil {
		label := *filter.Label
		tests = append(tests, func(t engine.Torrent) bool { return t.Label == label })
	}
	if filter.Failing {
		tests = append(tests, func(t engine.Torrent) bool { return t.TrackersFailing })
	}
	if filter.Tracker != nil {
		tracker := *filter.Tracker
		tests = append(tests, func(t engine.Torrent) bool { return t.TrackerHost == tracker })
	}
	for term := range strings.FieldsSeq(strings.ToLower(filter.Search)) {
		prefix, value, scoped := strings.Cut(term, ":")
		if !scoped || value == "" {
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.Name), term) })
			continue
		}
		switch prefix {
		case "label":
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.Label), value) })
		case "tracker":
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.TrackerHost), value) })
		case "path":
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.Directory), value) })
		case "hash":
			tests = append(tests, func(t engine.Torrent) bool { return strings.HasPrefix(strings.ToLower(t.Hash), value) })
		case "status":
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.Status.String()), value) })
		default:
			tests = append(tests, func(t engine.Torrent) bool { return strings.Contains(strings.ToLower(t.Name), term) })
		}
	}
	return func(t engine.Torrent) bool {
		for _, test := range tests {
			if !test(t) {
				return false
			}
		}
		return true
	}, nil
}
