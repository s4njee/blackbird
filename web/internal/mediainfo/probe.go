// Package mediainfo inspects one already opened file with ffprobe. The child
// receives a seekable stdin, never a filename or network URL.
package mediainfo

import (
	"bytes"
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"time"
	"unicode"

	"blackbird/web/protocol"
)

//go:embed args.txt
var arguments string

const maxOutput = 256 << 10

var (
	ErrUnavailable = errors.New("MediaInfo needs ffprobe from FFmpeg 6.1 or newer on the Blackbird server")
	ErrTimeout     = errors.New("the media inspection timed out")
	ErrUnsupported = errors.New("no supported media streams were found in this file")
	ErrLimit       = errors.New("the file's media report is too large")
)

type capped struct{ bytes.Buffer }

func (b *capped) Write(p []byte) (int, error) {
	if b.Len()+len(p) > maxOutput {
		return 0, ErrLimit
	}
	return b.Buffer.Write(p)
}

func Inspect(ctx context.Context, file *os.File, name string, size int64) (protocol.MediaInfo, error) {
	ctx, cancel := context.WithTimeout(ctx, 12*time.Second)
	defer cancel()
	command := exec.CommandContext(ctx, "ffprobe", strings.Fields(arguments)...)
	var out capped
	// The first diagnostic is sufficient to identify an obsolete tool. Never
	// return stderr to the client because it can contain untrusted media tags.
	var diagnostic capped
	command.Stdin, command.Stdout, command.Stderr = file, &out, &diagnostic
	err := command.Run()
	if ctx.Err() != nil {
		return protocol.MediaInfo{}, ErrTimeout
	}
	if errors.Is(err, exec.ErrNotFound) || errors.Is(err, os.ErrNotExist) || errors.Is(err, os.ErrPermission) ||
		strings.Contains(diagnostic.String(), "Protocol not found") {
		return protocol.MediaInfo{}, ErrUnavailable
	}
	if errors.Is(err, ErrLimit) || out.Len() >= maxOutput {
		return protocol.MediaInfo{}, ErrLimit
	}
	if err != nil {
		return protocol.MediaInfo{}, ErrUnsupported
	}
	return parse(out.Bytes(), name, size)
}

type values map[string]any

func clean(raw string) string {
	var s strings.Builder
	for _, ch := range raw {
		if s.Len() >= 256 {
			break
		}
		if unicode.IsControl(ch) || unicode.Is(unicode.Cf, ch) {
			continue
		}
		s.WriteRune(ch)
	}
	return strings.TrimSpace(s.String())
}

func (v values) text(k string) string {
	s, _ := v[k].(string)
	s = clean(s)
	if s == "N/A" || s == "unknown" {
		return ""
	}
	return s
}

func (v values) object(k string) values { m, _ := v[k].(map[string]any); return m }

func (v values) number(k string) float64 {
	n, ok := v[k].(float64)
	if !ok {
		n, _ = strconv.ParseFloat(v.text(k), 64)
	}
	if n <= 0 || math.IsInf(n, 0) || math.IsNaN(n) || n > 1e15 {
		return 0
	}
	return n
}

func duration(n float64) string {
	if n <= 0 {
		return ""
	}
	ms := int64(math.Round(n * 1000))
	return fmt.Sprintf("%02d:%02d:%02d.%03d", ms/3600000, ms/60000%60, ms/1000%60, ms%1000)
}

func unit(n float64, suffix string) string {
	if n <= 0 {
		return ""
	}
	if suffix == "" {
		return strconv.FormatFloat(n, 'f', -1, 64)
	}
	return strconv.FormatFloat(n, 'f', -1, 64) + " " + suffix
}

func frameRate(raw string) string {
	a, b, ok := strings.Cut(raw, "/")
	if !ok {
		return ""
	}
	dividend, e1 := strconv.ParseUint(a, 10, 32)
	divisor, e2 := strconv.ParseUint(b, 10, 32)
	if e1 != nil || e2 != nil || dividend == 0 || divisor == 0 {
		return ""
	}
	fps := float64(dividend) / float64(divisor)
	return unit(math.Round(fps*1000)/1000, "fps")
}

func (f *track) field(label, value string) {
	if value != "" {
		f.Fields = append(f.Fields, protocol.MediaField{Label: label, Value: value})
	}
}

type track protocol.MediaTrack

func parse(data []byte, name string, size int64) (protocol.MediaInfo, error) {
	var raw struct {
		Format  values   `json:"format"`
		Streams []values `json:"streams"`
	}
	if err := json.Unmarshal(data, &raw); err != nil {
		return protocol.MediaInfo{}, ErrUnsupported
	}
	general := track{Title: "General"}
	general.field("Container", raw.Format.text("format_long_name"))
	general.field("Duration", duration(raw.Format.number("duration")))
	general.field("File size", fmt.Sprintf("%d bytes", size))
	general.field("Overall bitrate", unit(raw.Format.number("bit_rate")/1000, "kb/s"))
	report := protocol.MediaInfo{Name: clean(name), Tracks: []protocol.MediaTrack{protocol.MediaTrack(general)}}
	counts := map[string]int{}
	for _, row := range raw.Streams {
		kind := map[string]string{"video": "Video", "audio": "Audio", "subtitle": "Subtitles"}[row.text("codec_type")]
		if kind == "" {
			continue
		}
		if len(report.Tracks) >= 33 {
			report.Truncated = true
			break
		}
		disposition, tags := row.object("disposition"), row.object("tags")
		if kind == "Video" && disposition.number("attached_pic") != 0 {
			kind = "Cover art"
		}
		counts[kind]++
		section := track{Title: fmt.Sprintf("%s %d", kind, counts[kind])}
		codec := row.text("codec_long_name")
		if codec == "" {
			codec = row.text("codec_name")
		}
		section.field("Codec", codec)
		section.field("Profile", row.text("profile"))
		if w, h := row.number("width"), row.number("height"); w > 0 && h > 0 {
			section.field("Resolution", fmt.Sprintf("%.0f × %.0f", w, h))
		}
		section.field("Frame rate", frameRate(row.text("avg_frame_rate")))
		section.field("Pixel format", row.text("pix_fmt"))
		section.field("Color space", row.text("color_space"))
		section.field("Color primaries", row.text("color_primaries"))
		section.field("Color transfer", row.text("color_transfer"))
		section.field("Sample rate", unit(row.number("sample_rate"), "Hz"))
		section.field("Channels", unit(row.number("channels"), ""))
		section.field("Channel layout", row.text("channel_layout"))
		section.field("Bitrate", unit(row.number("bit_rate")/1000, "kb/s"))
		section.field("Language", tags.text("language"))
		section.field("Title", tags.text("title"))
		var flags []string
		if disposition.number("default") != 0 {
			flags = append(flags, "Default")
		}
		if disposition.number("forced") != 0 {
			flags = append(flags, "Forced")
		}
		section.field("Flags", strings.Join(flags, ", "))
		if len(section.Fields) > 0 {
			report.Tracks = append(report.Tracks, protocol.MediaTrack(section))
		}
	}
	if len(report.Tracks) == 1 {
		return protocol.MediaInfo{}, ErrUnsupported
	}
	return report, nil
}
