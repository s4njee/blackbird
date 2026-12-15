package engine

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
	_ "time/tzdata"
	"unicode"
	"unicode/utf8"

	"blackbird/web/internal/rpc"
	"blackbird/web/protocol"
)

const ScheduleHoldKey = "rstorrent.schedule_held"

type ScheduleMode string

const (
	ScheduleLegacy ScheduleMode = "legacy"
	ScheduleNormal ScheduleMode = "normal"
	ScheduleAlt    ScheduleMode = "alternative"
	ScheduleSeed   ScheduleMode = "seed"
	SchedulePause  ScheduleMode = "pause"
	ScheduleLimit1 ScheduleMode = "limit1"
	ScheduleLimit2 ScheduleMode = "limit2"
	ScheduleLimit3 ScheduleMode = "limit3"
)

func (mode ScheduleMode) ProfileIndex() int {
	switch mode {
	case ScheduleLimit1:
		return 0
	case ScheduleLimit2:
		return 1
	case ScheduleLimit3:
		return 2
	default:
		return -1
	}
}

func DefaultRateProfiles() []protocol.TransferRateProfile {
	return []protocol.TransferRateProfile{{Name: "Limited 1"}, {Name: "Limited 2"}, {Name: "Limited 3"}}
}

func (mode ScheduleMode) Blocks(complete bool) bool {
	return mode == SchedulePause || mode == ScheduleSeed && !complete
}

type TransferSchedule struct {
	settings protocol.TransferSchedule
	location *time.Location
}

func NewTransferSchedule(settings protocol.TransferSchedule) (*TransferSchedule, error) {
	location, err := time.LoadLocation(settings.Timezone)
	if err != nil || settings.Timezone == "" || settings.Timezone == "Local" {
		return nil, errors.New("enter an IANA time zone, such as America/Chicago or UTC")
	}
	if len(settings.Hours) != 7*24 {
		return nil, errors.New("the transfer schedule must contain 168 hours")
	}
	if len(settings.Profiles) > 3 {
		return nil, errors.New("the schedule supports up to three named rate profiles")
	}
	rates := DefaultRateProfiles()
	for i, profile := range settings.Profiles {
		profile.Name = strings.TrimSpace(profile.Name)
		if profile.Name == "" || utf8.RuneCountInString(profile.Name) > 40 || strings.IndexFunc(profile.Name, unicode.IsControl) >= 0 {
			return nil, fmt.Errorf("rate profile %d needs a name of up to 40 characters", i+1)
		}
		if profile.DownKiB < 0 || profile.DownKiB > 1_000_000_000 || profile.UpKiB < 0 || profile.UpKiB > 1_000_000_000 {
			return nil, fmt.Errorf("rate profile %d has an invalid rate (use 0 for unlimited)", i+1)
		}
		rates[i] = profile
	}
	settings.Profiles = rates
	for _, state := range settings.Hours {
		switch ScheduleMode(state) {
		case ScheduleLegacy, ScheduleNormal, ScheduleAlt, ScheduleSeed, SchedulePause, ScheduleLimit1, ScheduleLimit2, ScheduleLimit3:
		default:
			return nil, fmt.Errorf("unknown transfer mode %q", state)
		}
	}
	settings.Hours = slices.Clone(settings.Hours)
	return &TransferSchedule{settings, location}, nil
}

func (s *TransferSchedule) Settings() protocol.TransferSchedule {
	settings := s.settings
	settings.Hours = slices.Clone(settings.Hours)
	settings.Profiles = slices.Clone(settings.Profiles)
	return settings
}

func (s *TransferSchedule) Mode(now time.Time) ScheduleMode {
	if s == nil || !s.settings.Enabled {
		return ScheduleLegacy
	}
	local := now.In(s.location)
	day := (int(local.Weekday()) + 6) % 7
	return ScheduleMode(s.settings.Hours[day*24+local.Hour()])
}

// Next finds the next actual change on the clock. Scanning real minutes
// handles skipped and repeated hours even across non-hour DST changes.
func (s *TransferSchedule) Next(now time.Time) (time.Time, ScheduleMode) {
	if s == nil || !s.settings.Enabled {
		return time.Time{}, ""
	}
	active := s.Mode(now)
	if !slices.ContainsFunc(s.settings.Hours, func(hour string) bool { return ScheduleMode(hour) != active }) {
		return time.Time{}, ""
	}
	limit := now.Add(8 * 24 * time.Hour)
	for at := now.Truncate(time.Minute).Add(time.Minute); at.Before(limit); at = at.Add(time.Minute) {
		if mode := s.Mode(at); mode != active {
			return at.In(s.location), mode
		}
	}
	return time.Time{}, ""
}

func (e *Engine) SetTransferSchedule(schedule *TransferSchedule) {
	e.mu.Lock()
	e.transferSchedule = schedule
	e.mu.Unlock()
	e.signal()
}

func (e *Engine) TransferMode(now time.Time) ScheduleMode {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.transferSchedule.Mode(now)
}

var scheduleRows = rpc.DownloadScheduleRows()

type scheduledTorrent struct {
	hash                                     string
	complete, started, running, held, paused bool
}

func (s *scheduler) runTransferSchedule(ctx context.Context, now time.Time) error {
	s.engine.mu.RLock()
	config := s.engine.transferSchedule
	s.engine.mu.RUnlock()
	if config == nil {
		return nil
	}
	mode := config.Mode(now)
	if config == s.transferConfig && mode == s.transferMode && now.Before(s.transferNext) {
		return nil
	}
	s.transferConfig, s.transferMode, s.transferNext = config, mode, now.Add(5*time.Second)
	var changes []scheduledTorrent
	err := s.readRows(ctx, scheduleRows, func(row []rpc.Cell) error {
		hash, _ := row[0].String()
		number := func(i int) bool { v, _ := row[i].Int(); return v != 0 }
		marker := func(i int) bool { v, _ := row[i].String(); return v == "1" }
		item := scheduledTorrent{rowHash(hash), number(1), number(2), number(3) || number(4), marker(6), marker(5)}
		blocked := mode.Blocks(item.complete)
		if item.hash != "" && (item.held && (item.paused || !blocked || item.started) || blocked && item.started && item.running && !item.paused) {
			if len(changes) < 100 {
				changes = append(changes, item)
			}
		}
		return nil
	})
	if err != nil {
		return err
	}
	queued := s.engine.QueueStarts()
	type change struct{ first, second *rpc.Call }
	var writes []change
	var touched []string
	for _, item := range changes {
		marker := rpc.DownloadCustomSet(item.hash, ScheduleHoldKey, "")
		start := rpc.Call{Method: "d.start", Params: []any{item.hash}}
		stop := rpc.Call{Method: "d.stop", Params: []any{item.hash}}
		switch {
		case item.paused:
			writes = append(writes, change{&marker, nil})
		case mode.Blocks(item.complete):
			if item.held {
				writes = append(writes, change{&stop, nil})
			} else {
				mark := rpc.DownloadCustomSet(item.hash, ScheduleHoldKey, "1")
				writes = append(writes, change{&mark, &stop})
			}
		case item.started && item.running:
			writes = append(writes, change{&marker, nil})
		case queued:
			wait := rpc.DownloadCustomSet(item.hash, QueueWaitingKey, "1")
			writes = append(writes, change{&wait, &marker})
		default:
			writes = append(writes, change{&start, &marker})
		}
		touched = append(touched, item.hash)
	}
	if len(writes) == 0 {
		return nil
	}
	s.markReconcile(touched)
	if queued {
		s.queue.needsFresh = true
	}
	var fault error
	for chunk := range slices.Chunk(writes, rpc.MaxBulkBatch) {
		first := make([]rpc.Call, 0, len(chunk))
		for _, write := range chunk {
			first = append(first, *write.first)
		}
		replies, err := s.systemBatch(ctx, first)
		if err != nil {
			return err
		}
		fault = errors.Join(fault, queueResultError(replies, nil))
		var second []rpc.Call
		for i, reply := range replies {
			if reply.Fault == nil && chunk[i].second != nil {
				second = append(second, *chunk[i].second)
			}
		}
		if len(second) > 0 {
			replies, err := s.systemBatch(ctx, second)
			if err != nil {
				return err
			}
			fault = errors.Join(fault, queueResultError(replies, nil))
		}
	}
	return fault
}
