package mediainfo

import (
	"encoding/json"
	"errors"
	"os"
	"strings"
	"testing"
)

func TestMediaInfoBuildsAnOrderedReportWithoutLocalPaths(t *testing.T) {
	result, err := parse([]byte(`{
		"format":{"filename":"/private/file.mkv","format_long_name":"Matroska","duration":"2.125"},
		"streams":[
		  {"codec_type":"video","codec_name":"h264","height":1080,"width":1920,"avg_frame_rate":"24000/1001"},
		  {"codec_type":"audio","codec_long_name":"AAC","channels":6,"sample_rate":"48000"},
		  {"codec_type":"subtitle","codec_name":"subrip","tags":{"language":"eng","title":"Signs\u001b"},"disposition":{"forced":1}},
		  {"codec_type":"attachment","codec_name":"ttf"}
		]}`), "file.mkv", 1920)
	if err != nil || len(result.Tracks) != 4 {
		t.Fatalf("report %+v, error %v", result, err)
	}
	encoded, _ := json.Marshal(result)
	for _, value := range []string{"General", "Matroska", "00:00:02.125", "Video 1", "1920 × 1080", "23.976 fps", "Audio 1", "48000 Hz", "Subtitles 1", "Signs", "Forced"} {
		if !strings.Contains(string(encoded), value) {
			t.Errorf("missing %q in %s", value, encoded)
		}
	}
	for _, hidden := range []string{"/private", "ttf", `\u001b`} {
		if strings.Contains(string(encoded), hidden) {
			t.Errorf("unexpected %q in %s", hidden, encoded)
		}
	}
	if _, err := parse([]byte(`{"streams":[{"codec_type":"data","codec_name":"bin_data"}]}`), "blob", 1); !errors.Is(err, ErrUnsupported) {
		t.Fatalf("non-media %v", err)
	}
}

func TestMediaInfoProbesAnOpenFile(t *testing.T) {
	file, err := os.Open("testdata/tone.wav")
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	info, err := file.Stat()
	if err != nil {
		t.Fatal(err)
	}
	report, err := Inspect(t.Context(), file, "tone.wav", info.Size())
	if errors.Is(err, ErrUnavailable) {
		t.Skip("ffprobe with fd protocol isn't installed")
	}
	if err != nil || len(report.Tracks) != 2 || report.Tracks[1].Title != "Audio 1" {
		t.Fatalf("report %+v, error %v", report, err)
	}
}
