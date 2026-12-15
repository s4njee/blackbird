// Package support stores a bounded journal separate from torrent history and raw host logs.
package support

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"

	"blackbird/web/protocol"
)

const (
	Entries = 2000
	maxFile = 2 << 20
	maxText = 1024
)

type Journal struct {
	mu      sync.Mutex
	path    string
	entries []protocol.SystemLogEntry
	err     error
}

func Open(path string) *Journal {
	j := &Journal{path: path}
	for _, file := range []string{path + ".1", path} {
		f, err := os.Open(file)
		if errors.Is(err, os.ErrNotExist) {
			continue
		}
		if err != nil {
			j.err = err
			continue
		}
		scanner := bufio.NewScanner(io.LimitReader(f, maxFile+8192))
		scanner.Buffer(make([]byte, 8192), 8192)
		for scanner.Scan() {
			var e protocol.SystemLogEntry
			if json.Unmarshal(scanner.Bytes(), &e) == nil && e.Summary != "" {
				j.remember(e)
			}
		}
		if err := scanner.Err(); err != nil {
			j.err = err
		}
		f.Close()
	}
	if err := sealTornLine(path); err != nil {
		j.err = err
	}
	return j
}

func sealTornLine(path string) error {
	f, err := os.OpenFile(path, os.O_RDWR|os.O_APPEND, 0600)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil || info.Size() == 0 {
		return err
	}
	var last [1]byte
	if _, err = f.ReadAt(last[:], info.Size()-1); err != nil {
		return err
	}
	if last[0] == '\n' {
		return nil
	}
	_, err = f.Write([]byte{'\n'})
	return err
}

func (j *Journal) remember(e protocol.SystemLogEntry) {
	if len(j.entries) == Entries {
		j.entries = j.entries[1:]
	}
	j.entries = append(j.entries, e)
}

func (j *Journal) Append(e protocol.SystemLogEntry) {
	if e.At.IsZero() {
		e.At = time.Now().UTC()
	}
	e.Message = Clean(e.Message)
	j.mu.Lock()
	defer j.mu.Unlock()
	j.remember(e)
	if j.path == "" {
		return
	}
	j.err = j.write(e)
}

func (j *Journal) write(e protocol.SystemLogEntry) error {
	if err := os.MkdirAll(filepath.Dir(j.path), 0700); err != nil {
		return err
	}
	raw, err := json.Marshal(e)
	if err != nil {
		return err
	}
	if st, err := os.Stat(j.path); err == nil && st.Size()+int64(len(raw)+1) > maxFile {
		if err := os.Rename(j.path, j.path+".1"); err != nil {
			return err
		}
	}
	f, err := os.OpenFile(j.path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0600)
	if err != nil {
		return err
	}
	_, err = f.Write(append(raw, '\n'))
	return errors.Join(err, f.Close())
}

func (j *Journal) Recent() ([]protocol.SystemLogEntry, error) {
	j.mu.Lock()
	defer j.mu.Unlock()
	return slices.Clone(j.entries), j.err
}

var (
	links   = regexp.MustCompile(`(?i)(?:[a-z][a-z0-9+.-]*://|magnet:\?)[^\s"'<>]+`)
	secrets = regexp.MustCompile(`(?i)\b(authorization|cookie|password|passwd|passkey|token|secret|api[_-]?key|csrf)[=:][ \t]*(?:"[^"]*"|'[^']*'|[^\s,;]+)`)
	bearer  = regexp.MustCompile(`(?i)\b(?:Basic|Bearer)\s+[a-z0-9._~+/=-]+`)
)

// Clean is a display safeguard. Shared exports omit all free-form text entirely.
func Clean(s string) string {
	s = links.ReplaceAllString(s, "[URL hidden]")
	s = bearer.ReplaceAllString(s, "[credentials hidden]")
	s = secrets.ReplaceAllString(s, "$1=[hidden]")
	s = strings.Map(func(r rune) rune {
		if unicode.IsControl(r) || unicode.Is(unicode.Cf, r) {
			return ' '
		}
		return r
	}, s)
	if runes := []rune(s); len(runes) > maxText {
		return string(runes[:maxText]) + "…"
	}
	return s
}

// Tail reads only recent managed-daemon output and never interprets it as HTML.
func Tail(path string, limit int, now time.Time) ([]protocol.SystemLogEntry, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return nil, err
	}
	const bytes = 128 << 10
	r := bufio.NewReader(f)
	if info.Size() > bytes {
		if _, err := f.Seek(info.Size()-bytes, io.SeekStart); err != nil {
			return nil, err
		}
		_, _ = r.ReadString('\n')
	}
	data, err := io.ReadAll(io.LimitReader(r, bytes))
	if err != nil {
		return nil, err
	}
	lines := strings.Split(strings.TrimSpace(string(data)), "\n")
	var out []protocol.SystemLogEntry
	for _, line := range lines[max(0, len(lines)-limit):] {
		line = strings.TrimSpace(line)
		if line == "" {
			continue
		}
		at, timed := ParseHostTime(line)
		if !timed {
			at = info.ModTime().UTC()
			if at.IsZero() {
				at = now
			}
		}
		severity := "info"
		lower := strings.ToLower(line)
		if strings.Contains(lower, "error") || strings.Contains(lower, "fatal") || strings.Contains(lower, "could not") {
			severity = "error"
		} else if strings.Contains(lower, "warn") {
			severity = "warn"
		}
		out = append(out, protocol.SystemLogEntry{At: at, Source: "rtorrent", Level: severity, Message: Clean(line), Summary: "Managed rTorrent output", ApproximateTime: !timed})
	}
	return out, nil
}

func ParseHostTime(line string) (time.Time, bool) {
	word, _, _ := strings.Cut(line, " ")
	t, err := time.Parse(time.RFC3339Nano, word)
	return t, err == nil
}

type recorder struct {
	slog.Handler
	journal   *Journal
	component string
}

func Capture(handler slog.Handler, journal *Journal) slog.Handler {
	return &recorder{Handler: handler, journal: journal}
}

func (r *recorder) Enabled(ctx context.Context, level slog.Level) bool {
	return level >= slog.LevelInfo || r.Handler.Enabled(ctx, level)
}

func (r *recorder) Handle(ctx context.Context, record slog.Record) error {
	if record.Level >= slog.LevelInfo {
		source, summary := "blackbird", "Blackbird service event"
		action, detail := "", ""
		record.Attrs(func(a slog.Attr) bool {
			switch a.Key {
			case "action":
				action = a.Value.String()
			case "error", "reason":
				if detail == "" {
					detail = a.Value.String()
				}
			}
			return true
		})
		if r.component == "rtorrent" {
			summary = "Managed rTorrent service event"
		}
		switch {
		case record.Message == "audit":
			source, summary = "audit", "Blackbird action"
		case strings.HasPrefix(record.Message, "automation") || strings.Contains(record.Message, "schedule"):
			source, summary = "automation", "Blackbird automation event"
		}
		message := record.Message
		if source == "audit" && action != "" {
			message += " · " + action
		}
		if detail != "" {
			message += " — " + detail
		}
		level := "info"
		if record.Level >= slog.LevelError {
			level = "error"
		} else if record.Level >= slog.LevelWarn {
			level = "warn"
		}
		r.journal.Append(protocol.SystemLogEntry{At: record.Time.UTC(), Source: source, Level: level, Message: message, Summary: summary})
	}
	if r.Handler.Enabled(ctx, record.Level) {
		return r.Handler.Handle(ctx, record)
	}
	return nil
}

func (r *recorder) WithAttrs(attrs []slog.Attr) slog.Handler {
	component := r.component
	for _, a := range attrs {
		if a.Key == "component" {
			component = a.Value.String()
		}
	}
	return &recorder{Handler: r.Handler.WithAttrs(attrs), journal: r.journal, component: component}
}
func (r *recorder) WithGroup(name string) slog.Handler {
	return &recorder{Handler: r.Handler.WithGroup(name), journal: r.journal, component: r.component}
}
