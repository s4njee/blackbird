package rpc

import (
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"testing"

	"rstorrent/web/internal/rpc/jsonrpc"
	"rstorrent/web/internal/rpc/xmlrpc"
)

func TestFieldCatalogueMatchesDesktopDocsAndRecordings(t *testing.T) {
	root := filepath.Join("..", "..", "..")
	rust := string(readRecording(t, filepath.Join(root, "crates", "rtorrent-rpc", "src", "cmd.rs")))
	document := string(readRecording(t, filepath.Join(root, "docs", "field-mapping.md")))
	d, derr := DownloadMulticall("main", DownloadFields()...)
	f, ferr := FileMulticall("hash", FileFields()...)
	p, perr := PeerMulticall("hash", PeerFields()...)
	tr, terr := TrackerMulticall("hash", TrackerFields()...)
	if derr != nil || ferr != nil || perr != nil || terr != nil {
		t.Fatalf("build the recorded field lists: %v %v %v %v", derr, ferr, perr, terr)
	}
	for _, tc := range []struct {
		name, recording string
		request         RowRequest
	}{
		{"Download", "d_multicall2_all", d},
		{"Tracker", "t_multicall_all", tr},
		{"File", "f_multicall_all", f},
		{"Peer", "p_multicall_all", p},
	} {
		t.Run(tc.name, func(t *testing.T) {
			block := section(t, rust, tc.name+"Field {", "\n    }")
			spec := regexp.MustCompile(`(?m)^\s*\w+\s*=\s*("(?:[^"\\]|\\.)*")\s*:\s*(Str|Int),`)
			fields := spec.FindAllStringSubmatch(block, -1)
			if len(fields) != len(tc.request.columns) {
				t.Fatalf("Rust has %d columns, Go has %d", len(fields), len(tc.request.columns))
			}
			docs := section(t, document, "### "+tc.name+" fields\n", "\n### ")
			for i, capture := range fields {
				field := tc.request.columns[i]
				method, err := strconv.Unquote(capture[1])
				if err != nil || method != field.Method || (capture[2] == "Int") != (field.Kind == FieldInt) {
					t.Fatalf("Rust field %d %q does not match Go field %+v", i, capture[0], field)
				}
				bullet := "- `" + field.Method + "` — " + string(field.Kind) + ", " + string(field.Unit) + "\n"
				if !strings.Contains(docs+"\n", bullet) {
					t.Fatalf("field %d is missing from the catalogue: %s", i, bullet)
				}
			}
			fixtures := filepath.Join(root, "crates", "rtorrent-rpc", "tests", "fixtures")
			for _, codec := range []struct {
				ext    string
				decode func([]byte, RowFunc) (int, error)
			}{{"xml", xmlrpc.DecodeRows}, {"json", jsonrpc.DecodeRows}} {
				body := readRecording(t, filepath.Join(fixtures, tc.recording+"."+codec.ext))
				n, err := codec.decode(body, tc.request.validate)
				if err != nil || (n == 0 && tc.name != "Peer") {
					t.Fatalf("%s recording gave %d rows: %v", codec.ext, n, err)
				}
			}
		})
	}
}

func section(t *testing.T, text, start, end string) string {
	t.Helper()
	_, rest, ok := strings.Cut(text, start)
	if !ok {
		t.Fatalf("missing section %q", start)
	}
	block, _, _ := strings.Cut(rest, end)
	return block
}
