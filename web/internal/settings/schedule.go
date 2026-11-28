package settings

import (
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
)

// Schedule is a weekly window, e.g. "mon-fri 09:00-18:00". The window may
// cross midnight ("fri,sat 22:00-02:00" runs into Saturday and Sunday).
type Schedule struct {
	Days       [7]bool // indexed by time.Weekday
	Start, End int     // minutes after midnight
}

var dayNames = []string{"sun", "mon", "tue", "wed", "thu", "fri", "sat"}

func ParseSchedule(s string) (Schedule, error) {
	fields := strings.Fields(strings.ToLower(s))
	if len(fields) != 2 {
		return Schedule{}, errors.New(`expected days and hours, e.g. "mon-fri 09:00-18:00"`)
	}
	var schedule Schedule
	for part := range strings.SplitSeq(fields[0], ",") {
		if part == "daily" || part == "every" {
			schedule.Days = [7]bool{true, true, true, true, true, true, true}
			continue
		}
		from, to, isRange := strings.Cut(part, "-")
		a, b := slices.Index(dayNames, from), slices.Index(dayNames, to)
		if !isRange {
			b = a
		}
		if a < 0 || b < 0 {
			return Schedule{}, fmt.Errorf("unknown day %q; use mon, tue, … or daily", part)
		}
		for d := a; ; d = (d + 1) % 7 {
			schedule.Days[d] = true
			if d == b {
				break
			}
		}
	}
	from, to, ok := strings.Cut(fields[1], "-")
	start, errStart := clock(from)
	end, errEnd := clock(to)
	if !ok || errStart != nil || errEnd != nil || start == end {
		return Schedule{}, errors.New(`expected hours such as 09:00-18:00`)
	}
	schedule.Start, schedule.End = start, end
	return schedule, nil
}

func clock(s string) (int, error) {
	t, err := time.Parse("15:04", s)
	if err != nil {
		return 0, err
	}
	return t.Hour()*60 + t.Minute(), nil
}

// Active reports whether t (in its own location) falls inside the window.
func (s Schedule) Active(t time.Time) bool {
	minute := t.Hour()*60 + t.Minute()
	today := t.Weekday()
	if s.Start < s.End {
		return s.Days[today] && minute >= s.Start && minute < s.End
	}
	// Crossing midnight: the evening part belongs to today, the morning
	// part to the day before.
	yesterday := (today + 6) % 7
	return s.Days[today] && minute >= s.Start || s.Days[yesterday] && minute < s.End
}
