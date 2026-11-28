package settings

import (
	"slices"
	"strings"
	"testing"
	"time"
)

func key(t *testing.T, id string) Key {
	t.Helper()
	k, ok := Lookup(id)
	if !ok {
		t.Fatalf("no key %s", id)
	}
	return k
}

func TestValidateAndConvert(t *testing.T) {
	for _, tc := range []struct {
		id    string
		in    any
		want  any
		args  []any
		error string
	}{
		{"throttle.global_down.max_rate", float64(20480), int64(20480), []any{int64(20480 * 1024)}, ""},
		{"throttle.global_down.max_rate", float64(-1), nil, nil, "0 to"},
		{"throttle.global_down.max_rate", 1.5, nil, nil, "whole number"},
		{"protocol.pex", true, true, []any{int64(1)}, ""},
		{"protocol.pex", "yes", nil, nil, "true or false"},
		{"protocol.encryption", "require", "require", []any{"allow_incoming", "try_outgoing", "enable_retry", "require", "require_RC4"}, ""},
		{"protocol.encryption", "maybe", nil, nil, "off, allow, prefer_plaintext, require"},
		{"network.port_range", "51413", "51413", []any{"51413-51413"}, ""},
		{"network.port_range", "6881-6889", "6881-6889", []any{"6881-6889"}, ""},
		{"network.port_range", "70000", nil, nil, "1 to 65535"},
		{"directory.default", "/mnt/data/downloads", "/mnt/data/downloads", []any{"/mnt/data/downloads"}, ""},
		{"directory.default", "downloads", nil, nil, "absolute path"},
		{"directory.default", "/a/../b", nil, nil, "absolute path"},
		{AltSchedule, "mon-fri 09:00-18:00", "mon-fri 09:00-18:00", nil, ""},
		{AltSchedule, "someday", nil, nil, "days and hours"},
		{"throttle.max_peers.seed", float64(-1), int64(-1), []any{int64(-1)}, ""},
	} {
		k := key(t, tc.id)
		got, err := k.Validate(tc.in)
		if tc.error != "" {
			if err == nil || !strings.Contains(err.Error(), tc.error) {
				t.Errorf("%s %v: %v, want %q", tc.id, tc.in, err, tc.error)
			}
			continue
		}
		if err != nil || got != tc.want {
			t.Errorf("%s %v: %v %v", tc.id, tc.in, got, err)
		}
		if tc.args != nil && !slices.Equal(k.Args(got), tc.args) {
			t.Errorf("%s args %v, want %v", tc.id, k.Args(got), tc.args)
		}
	}
	if v, ok := key(t, "throttle.global_up.max_rate").FromDaemon(int64(2 << 20)); !ok || v != int64(2048) {
		t.Errorf("bytes/s to KiB/s: %v", v)
	}
	if v, ok := key(t, "protocol.pex").FromDaemon(int64(0)); !ok || v != false {
		t.Errorf("flag: %v", v)
	}
	if _, ok := key(t, "network.port_range").FromDaemon(int64(1)); ok {
		t.Error("a wrong type must not convert")
	}
}

func TestSnippet(t *testing.T) {
	text := Snippet(map[string]any{
		"network.port_range": "51413-51413", "protocol.pex": true, "protocol.encryption": "allow",
		"throttle.global_down.max_rate": int64(0), "throttle.global_up.max_rate": int64(20480),
		"directory.default": "/mnt/my data", AltEnabled: true,
	})
	for _, want := range []string{
		"network.port_range.set = 51413-51413\n",
		"protocol.pex.set = yes\n",
		"protocol.encryption.set = allow_incoming,try_outgoing,enable_retry\n",
		"throttle.global_up.max_rate.set_kb = 20480\n",
		`directory.default.set = "/mnt/my data"` + "\n",
		"# dht.mode.set: rtorrent can't report it",
	} {
		if !strings.Contains(text, want) {
			t.Errorf("snippet lacks %q:\n%s", want, text)
		}
	}
	if strings.Contains(text, "rstorrent.alt") {
		t.Error("server settings are not rc lines")
	}
}

func TestSchedule(t *testing.T) {
	at := func(day time.Weekday, clock string) time.Time {
		base := time.Date(2026, 11, 22, 0, 0, 0, 0, time.UTC) // a Sunday
		hm, _ := time.Parse("15:04", clock)
		return base.AddDate(0, 0, int(day)).Add(time.Duration(hm.Hour())*time.Hour + time.Duration(hm.Minute())*time.Minute)
	}
	work, err := ParseSchedule("mon-fri 09:00-18:00")
	if err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		day   time.Weekday
		clock string
		want  bool
	}{
		{time.Monday, "09:00", true}, {time.Friday, "17:59", true}, {time.Friday, "18:00", false},
		{time.Saturday, "12:00", false}, {time.Wednesday, "08:59", false},
	} {
		if got := work.Active(at(tc.day, tc.clock)); got != tc.want {
			t.Errorf("work hours %v %s = %v", tc.day, tc.clock, got)
		}
	}
	night, _ := ParseSchedule("fri,sat 22:00-02:00")
	for _, tc := range []struct {
		day   time.Weekday
		clock string
		want  bool
	}{
		{time.Friday, "23:00", true}, {time.Saturday, "01:30", true}, {time.Sunday, "01:30", true},
		{time.Sunday, "23:00", false}, {time.Friday, "01:30", false},
	} {
		if got := night.Active(at(tc.day, tc.clock)); got != tc.want {
			t.Errorf("overnight %v %s = %v", tc.day, tc.clock, got)
		}
	}
	if s, err := ParseSchedule("sat-mon 10:00-11:00"); err != nil || !s.Days[time.Sunday] || s.Days[time.Tuesday] {
		t.Errorf("wrapping day range: %+v %v", s, err)
	}
	for _, bad := range []string{"", "mon", "funday 09:00-10:00", "mon 09:00-09:00", "mon 25:00-26:00"} {
		if _, err := ParseSchedule(bad); err == nil {
			t.Errorf("%q parsed", bad)
		}
	}
}
