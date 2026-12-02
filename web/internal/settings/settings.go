// Package settings is the catalogue of settings the web console edits:
// rtorrent's own keys, written with their *.set methods, and the server's
// alternative limits, schedule and queue. It validates values, converts
// them to and from rtorrent's units, and renders an .rtorrent.rc snippet.
package settings

import (
	"errors"
	"fmt"
	"math"
	"path/filepath"
	"slices"
	"strconv"
	"strings"

	"rstorrent/web/protocol"
)

type Kind string

const (
	Integer Kind = "integer"
	Boolean Kind = "boolean"
	Text    Kind = "text"
	Choice  Kind = "choice"
)

// Option is one value of a Choice setting and the arguments rtorrent takes for it.
type Option struct {
	Value string
	Label string
	Args  []string
}

// Key describes one setting. IDs are the rtorrent key names, or
// "rstorrent.*" for settings the server keeps.
type Key struct {
	ID      string
	Label   string
	Section string // connection, bandwidth, queue, directories
	Getter  string // empty: rtorrent can't report it; the server remembers the last value
	Setter  string
	Kind    Kind
	Unit    string
	Min     int64
	Max     int64
	Scale   int64 // rtorrent value = API value × Scale (KiB/s → bytes/s)
	Options []Option
	Path    bool // Text that must be an absolute path
	Server  bool // kept by rstorrent-web, not rtorrent
	Hint    string
}

// Encryption presets, the same as the desktop's (rtorrent 0.15 can't read them back).
var encryption = []Option{
	{"off", "Off", []string{"none"}},
	{"allow", "Allow", []string{"allow_incoming", "try_outgoing", "enable_retry"}},
	{"prefer_plaintext", "Prefer plaintext", []string{"allow_incoming", "try_outgoing", "enable_retry", "prefer_plaintext"}},
	{"require", "Require", []string{"allow_incoming", "try_outgoing", "enable_retry", "require", "require_RC4"}},
}

var dhtModes = []Option{
	{"auto", "Auto — off for private torrents", []string{"auto"}},
	{"on", "On", []string{"on"}},
	{"off", "Off", []string{"off"}},
	{"disable", "Disabled", []string{"disable"}},
}

const (
	maxRateKiB = 1 << 31 // 2 TiB/s; far above any real link
	kib        = 1024
	mib        = 1 << 20
)

// Server-side keys.
const (
	MoveCompleted = "rstorrent.move_completed"
	IncompleteDir = "rstorrent.incomplete_dir"
	AltEnabled    = "rstorrent.alt.enabled"
	AltDown       = "rstorrent.alt.down"
	AltUp         = "rstorrent.alt.up"
	AltSchedule   = "rstorrent.alt.schedule"
	QueueOn       = "rstorrent.queue.enabled"
	QueueDown     = "rstorrent.queue.max_downloads"
	QueueSeeds    = "rstorrent.queue.max_seeds"
	QueueSlow     = "rstorrent.queue.slow_kib"
	QueueSlowM    = "rstorrent.queue.slow_minutes"
	RatioEnabled  = "rstorrent.ratio.enabled"
	RatioMin      = "group2.seeding.ratio.min"
	RatioUpload   = "group2.seeding.ratio.upload"
	RatioMax      = "group2.seeding.ratio.max"
	DownLimit     = "throttle.global_down.max_rate"
	UpLimit       = "throttle.global_up.max_rate"
)

// Catalogue lists the settings in the order PATCH applies them.
var Catalogue = []Key{
	{ID: "network.port_range", Label: "Listening port", Section: "connection", Getter: "network.port_range", Setter: "network.port_range.set", Kind: Text, Hint: "A port or a range such as 51413-51413; TCP and uTP"},
	{ID: "network.port_random", Label: "Random port from the range", Section: "connection", Getter: "network.port_random", Setter: "network.port_random.set", Kind: Boolean},
	{ID: "protocol.encryption", Label: "Encryption", Section: "connection", Setter: "protocol.encryption.set", Kind: Choice, Options: encryption, Hint: "rtorrent can't report this; the console shows the last value it set"},
	{ID: "dht.mode", Label: "DHT", Section: "connection", Setter: "dht.mode.set", Kind: Choice, Options: dhtModes, Hint: "rtorrent can't report this; the console shows the last value it set"},
	{ID: "protocol.pex", Label: "Peer exchange", Section: "connection", Getter: "protocol.pex", Setter: "protocol.pex.set", Kind: Boolean},
	{ID: "throttle.max_peers.normal", Label: "Max peers per torrent", Section: "connection", Getter: "throttle.max_peers.normal", Setter: "throttle.max_peers.normal.set", Kind: Integer, Min: 1, Max: 65535},
	{ID: "throttle.max_peers.seed", Label: "Max peers while seeding", Section: "connection", Getter: "throttle.max_peers.seed", Setter: "throttle.max_peers.seed.set", Kind: Integer, Min: -1, Max: 65535, Hint: "-1 uses the downloading limit"},
	{ID: "throttle.max_uploads", Label: "Max uploads per torrent", Section: "connection", Getter: "throttle.max_uploads", Setter: "throttle.max_uploads.set", Kind: Integer, Min: 1, Max: 65535},
	{ID: DownLimit, Label: "Global download limit", Section: "bandwidth", Getter: DownLimit, Setter: DownLimit + ".set", Kind: Integer, Unit: "KiB/s", Min: 0, Max: maxRateKiB, Scale: kib, Hint: "0 = unlimited"},
	{ID: UpLimit, Label: "Global upload limit", Section: "bandwidth", Getter: UpLimit, Setter: UpLimit + ".set", Kind: Integer, Unit: "KiB/s", Min: 0, Max: maxRateKiB, Scale: kib, Hint: "0 = unlimited"},
	{ID: "throttle.max_uploads.global", Label: "Upload slots overall", Section: "bandwidth", Getter: "throttle.max_uploads.global", Setter: "throttle.max_uploads.global.set", Kind: Integer, Min: 0, Max: 65535, Hint: "0 = no limit"},
	{ID: "throttle.max_downloads.global", Label: "Download slots overall", Section: "bandwidth", Getter: "throttle.max_downloads.global", Setter: "throttle.max_downloads.global.set", Kind: Integer, Min: 0, Max: 65535, Hint: "0 = no limit"},
	{ID: AltDown, Label: "Alternative download limit", Section: "bandwidth", Kind: Integer, Unit: "KiB/s", Min: 0, Max: maxRateKiB, Server: true, Hint: "0 = unlimited"},
	{ID: AltUp, Label: "Alternative upload limit", Section: "bandwidth", Kind: Integer, Unit: "KiB/s", Min: 0, Max: maxRateKiB, Server: true, Hint: "0 = unlimited"},
	{ID: AltSchedule, Label: "Alternative limits schedule", Section: "bandwidth", Kind: Text, Server: true, Hint: `Days and hours, e.g. "mon-fri 09:00-18:00"; empty for none`},
	{ID: AltEnabled, Label: "Alternative limits on", Section: "bandwidth", Kind: Boolean, Server: true},
	{ID: "directory.default", Label: "Default download directory", Section: "directories", Getter: "directory.default", Setter: "directory.default.set", Kind: Text, Path: true},
	{ID: IncompleteDir, Label: "Keep incomplete downloads in", Section: "directories", Kind: Text, Path: true, Server: true, Hint: "Inside a download root. Torrents added without a folder of your choosing download here, then rtorrent moves them to their label's folder or the default directory when they finish. A label can have its own (Settings › Labels). Empty: off."},
	{ID: MoveCompleted, Label: "Move completed to", Section: "directories", Kind: Text, Hint: "rtorrent moves each finished download here itself, even when no console is running; {label} becomes the torrent's label. Empty: downloads stay where they are."},
	{ID: QueueOn, Label: "Download queue", Section: "queue", Kind: Boolean, Server: true, Hint: "Enforced only while this server holds the queue lease"},
	{ID: QueueDown, Label: "Max active downloads", Section: "queue", Kind: Integer, Min: 0, Max: 100000, Server: true, Hint: "0 = unlimited"},
	{ID: QueueSeeds, Label: "Max active seeds", Section: "queue", Kind: Integer, Min: 0, Max: 100000, Server: true, Hint: "0 = unlimited"},
	{ID: QueueSlow, Label: "Don't count torrents slower than", Section: "queue", Kind: Integer, Unit: "KiB/s", Min: 0, Max: 1 << 20, Server: true, Hint: "0 = count every torrent"},
	{ID: QueueSlowM, Label: "…for at least", Section: "queue", Kind: Integer, Unit: "minutes", Min: 0, Max: 1440, Server: true},
	// rtorrent's seeding ratio group (docs/spec/automation.md): the daemon applies it, with or without this server.
	{ID: RatioEnabled, Label: "Stop seeding at ratio", Section: "queue", Getter: RatioEnabled, Kind: Boolean, Hint: "rtorrent checks every minute and stops seeding torrents that reached the ratio, even when no console is running. A torrent it stopped keeps seeding if you start it again."},
	{ID: RatioMin, Label: "…once the ratio reaches", Section: "queue", Getter: RatioMin, Setter: RatioMin + ".set", Kind: Integer, Unit: "%", Min: 0, Max: 100000, Hint: "200% is a ratio of 2.0"},
	{ID: RatioUpload, Label: "…and it has uploaded", Section: "queue", Getter: RatioUpload, Setter: RatioUpload + ".set", Kind: Integer, Unit: "MiB", Min: 0, Max: 1 << 30, Scale: mib},
	{ID: RatioMax, Label: "Or once the ratio passes", Section: "queue", Getter: RatioMax, Setter: RatioMax + ".set", Kind: Integer, Unit: "%", Min: 0, Max: 100000, Hint: "0 = no maximum"},
}

// Describe returns the public controls in the order the server applies them.
func Describe() []protocol.SettingKey {
	catalogue := make([]protocol.SettingKey, 0, len(Catalogue))
	for _, key := range Catalogue {
		entry := protocol.SettingKey{ID: key.ID, Label: key.Label, Section: key.Section, Kind: string(key.Kind),
			Unit: key.Unit, Hint: key.Hint, Min: key.Min, Max: key.Max, Path: key.Path}
		for _, option := range key.Options {
			entry.Options = append(entry.Options, protocol.SettingOption{Value: option.Value, Label: option.Label})
		}
		catalogue = append(catalogue, entry)
	}
	return catalogue
}

// Lookup finds a key by id.
func Lookup(id string) (Key, bool) {
	i := slices.IndexFunc(Catalogue, func(k Key) bool { return k.ID == id })
	if i < 0 {
		return Key{}, false
	}
	return Catalogue[i], true
}

// Validate checks a JSON value (numbers arrive as float64) and returns it
// in the API's normal form: int64, bool or string.
func (k Key) Validate(value any) (any, error) {
	switch k.Kind {
	case Integer:
		n, ok := value.(float64)
		if !ok || n != math.Trunc(n) {
			return nil, errors.New("expected a whole number")
		}
		if int64(n) < k.Min || int64(n) > k.Max {
			return nil, fmt.Errorf("expected %d to %d", k.Min, k.Max)
		}
		return int64(n), nil
	case Boolean:
		b, ok := value.(bool)
		if !ok {
			return nil, errors.New("expected true or false")
		}
		return b, nil
	case Choice:
		s, ok := value.(string)
		if !ok || !slices.ContainsFunc(k.Options, func(o Option) bool { return o.Value == s }) {
			names := make([]string, len(k.Options))
			for i, o := range k.Options {
				names[i] = o.Value
			}
			return nil, fmt.Errorf("expected one of %s", strings.Join(names, ", "))
		}
		return s, nil
	case Text:
		s, ok := value.(string)
		if !ok || strings.ContainsAny(s, "\x00\r\n") || len(s) > 4096 {
			return nil, errors.New("expected a single line of text")
		}
		s = strings.TrimSpace(s)
		switch {
		case k.Path && !(k.ID == IncompleteDir && s == "") && (!filepath.IsAbs(s) || filepath.Clean(s) != s && filepath.Clean(s)+"/" != s):
			return nil, errors.New("expected an absolute path")
		case k.ID == "network.port_range":
			return s, validPortRange(s)
		case k.ID == MoveCompleted:
			if _, _, _, err := SplitMoveTemplate(s); err != nil {
				return nil, err
			}
		case k.ID == AltSchedule && s != "":
			if _, err := ParseSchedule(s); err != nil {
				return nil, err
			}
		}
		return s, nil
	}
	return nil, errors.New("unknown setting type")
}

func validPortRange(s string) error {
	low, high, isRange := strings.Cut(s, "-")
	if !isRange {
		high = low
	}
	a, errA := strconv.Atoi(strings.TrimSpace(low))
	b, errB := strconv.Atoi(strings.TrimSpace(high))
	if errA != nil || errB != nil || a < 1 || b > 65535 || a > b {
		return errors.New("expected a port from 1 to 65535, or a range such as 6881-6889")
	}
	return nil
}

// Args returns the setter's arguments after the empty target.
func (k Key) Args(value any) []any {
	switch v := value.(type) {
	case int64:
		if k.Scale != 0 {
			return []any{v * k.Scale}
		}
		return []any{v}
	case bool:
		if v {
			return []any{int64(1)}
		}
		return []any{int64(0)}
	case string:
		if k.Kind == Choice {
			for _, o := range k.Options {
				if o.Value == v {
					args := make([]any, len(o.Args))
					for i, a := range o.Args {
						args[i] = a
					}
					return args
				}
			}
		}
		if k.ID == "network.port_range" && !strings.Contains(v, "-") {
			v = v + "-" + v
		}
		return []any{v}
	}
	return nil
}

// FromDaemon converts a getter's result to the API form.
func (k Key) FromDaemon(raw any) (any, bool) {
	switch k.Kind {
	case Integer:
		n, ok := raw.(int64)
		if !ok {
			return nil, false
		}
		if k.Scale != 0 {
			n /= k.Scale
		}
		return n, true
	case Boolean:
		switch v := raw.(type) {
		case int64:
			return v != 0, true
		case bool:
			return v, true
		}
	case Text:
		s, ok := raw.(string)
		return s, ok
	}
	return nil, false
}

// Snippet renders rtorrent's settings as .rtorrent.rc lines. Server-side
// settings have no rc equivalent and are listed as comments.
func Snippet(values map[string]any) string {
	yes := func(v any) string {
		if b, _ := v.(bool); b {
			return "yes"
		}
		return "no"
	}
	lines := []string{"# Generated by rstorrent-web from the running daemon."}
	ratioOn, template := false, ""
	for _, k := range Catalogue {
		v, ok := values[k.ID]
		if k.Server {
			continue
		}
		if k.ID == MoveCompleted {
			template, _ = v.(string)
			continue
		}
		if k.ID == RatioEnabled {
			ratioOn = v == true
			continue
		}
		if !ok || v == nil {
			lines = append(lines, fmt.Sprintf("# %s: rtorrent can't report it; set it in the console to include it", k.Setter))
			continue
		}
		switch k.Kind {
		case Boolean:
			lines = append(lines, fmt.Sprintf("%s = %s", k.Setter, yes(v)))
		case Choice:
			args := k.Args(v)
			parts := make([]string, len(args))
			for i, a := range args {
				parts[i] = fmt.Sprint(a)
			}
			lines = append(lines, fmt.Sprintf("%s = %s", k.Setter, strings.Join(parts, ",")))
		case Integer:
			if k.Scale == kib {
				lines = append(lines, fmt.Sprintf("%s_kb = %d", k.Setter, v))
			} else if k.Scale != 0 {
				lines = append(lines, fmt.Sprintf("%s = %d", k.Setter, k.Args(v)[0]))
			} else {
				lines = append(lines, fmt.Sprintf("%s = %d", k.Setter, v))
			}
		case Text:
			lines = append(lines, fmt.Sprintf("%s = %s", k.Setter, quoteRC(fmt.Sprint(k.Args(v)[0]))))
		}
	}
	if rc := MoveRC(template); rc != "" {
		lines = append(lines, "# Move finished downloads to "+template+" (rtorrent does it, docs/spec/automation.md).", strings.TrimSuffix(rc, "\n"))
	}
	if ratioOn {
		lines = append(lines, "method.insert = "+RatioEnabled+", value, 1", "group.seeding.ratio.enable =")
	}
	lines = append(lines, "# Alternative limits, their schedule and the download queue are kept by rstorrent-web.")
	return strings.Join(lines, "\n") + "\n"
}

func quoteRC(s string) string {
	if strings.ContainsAny(s, " \t\"\\,;") {
		return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(s) + `"`
	}
	return s
}
