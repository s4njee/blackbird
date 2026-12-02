package api

import (
	"bufio"
	"bytes"
	"encoding/json"
	"io"
	"mime/multipart"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"os"
	"sort"
	"strings"
	"testing"

	"blackbird/web/internal/config"
)

// recorded is one line of testdata/qbt-*.jsonl, made with BLACKBIRD_QBT_RECORD
// while Sonarr 4.0.20 and Radarr 7.0.3 drove the API (docs/spec/qbittorrent-api.md).
type recorded struct {
	Method, Path, Query, ContentType, UserAgent, Response string
	Form                                                  map[string][]string
	Files                                                 []qbtRecordFile
	Status                                                int
}

func readRecording(t *testing.T, path string) []recorded {
	t.Helper()
	file, err := os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	var out []recorded
	scanner := bufio.NewScanner(file)
	scanner.Buffer(make([]byte, 1<<20), 16<<20)
	for scanner.Scan() {
		var r recorded
		if err := json.Unmarshal(scanner.Bytes(), &r); err != nil {
			t.Fatal(err)
		}
		out = append(out, r)
	}
	return out
}

// shape is a JSON value's structure: object keys (recursively for the first
// element of arrays), so a replay can be compared without its values.
func shape(v any) any {
	switch x := v.(type) {
	case map[string]any:
		keys := make([]string, 0, len(x))
		for k := range x {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		return keys
	case []any:
		if len(x) == 0 {
			return "empty list"
		}
		return []any{shape(x[0])}
	}
	return "value"
}

func missingKeys(want, got any) []string {
	w, wok := want.([]string)
	g, gok := got.([]string)
	if !wok || !gok {
		wl, wl2 := want.([]any)
		gl, gl2 := got.([]any)
		if wl2 && gl2 && len(wl) == 1 && len(gl) == 1 {
			return missingKeys(wl[0], gl[0])
		}
		return nil
	}
	have := map[string]bool{}
	for _, k := range g {
		have[k] = true
	}
	var missing []string
	for _, k := range w {
		if !have[k] {
			missing = append(missing, k)
		}
	}
	return missing
}

func TestQbittorrentAPIReplaysSonarrAndRadarr(t *testing.T) {
	for _, app := range []string{"sonarr", "radarr"} {
		t.Run(app, func(t *testing.T) {
			h := newHarness(t, 20, func(c *config.Config) { c.QBittorrent.Enabled = true })
			jar, _ := cookiejar.New(nil)
			client := &http.Client{Jar: jar}
			for i, r := range readRecording(t, "testdata/qbt-"+app+".jsonl") {
				// The app asked without its session here (a fresh HTTP client);
				// so does the replay, keeping the session for what follows.
				do := client.Do
				if r.Status == http.StatusForbidden {
					do = http.DefaultClient.Do
				}
				target := h.http.URL + r.Path
				if r.Query != "" {
					target += "?" + r.Query
				}
				var body io.Reader
				contentType := r.ContentType
				form := url.Values{}
				for k, v := range r.Form {
					form[k] = v
				}
				if _, ok := form["password"]; ok {
					form.Set("username", "admin")
					form.Set("password", "correct horse")
				}
				switch {
				case strings.HasPrefix(contentType, "multipart/form-data"):
					var buf bytes.Buffer
					writer := multipart.NewWriter(&buf)
					for k, vs := range form {
						for _, v := range vs {
							writer.WriteField(k, v)
						}
					}
					for _, f := range r.Files {
						part, _ := writer.CreateFormFile(f.Field, f.Name)
						part.Write(f.Data)
					}
					writer.Close()
					body, contentType = &buf, writer.FormDataContentType()
				case len(form) > 0:
					body = strings.NewReader(form.Encode())
				}
				request, _ := http.NewRequest(r.Method, target, body)
				if contentType != "" {
					request.Header.Set("Content-Type", contentType)
				}
				request.Header.Set("User-Agent", r.UserAgent)
				response, err := do(request)
				if err != nil {
					t.Fatal(err)
				}
				got, _ := io.ReadAll(response.Body)
				response.Body.Close()
				where := r.Method + " " + r.Path + "?" + r.Query
				if response.StatusCode != r.Status {
					t.Fatalf("#%d %s = %d, recorded %d: %s", i, where, response.StatusCode, r.Status, got)
				}
				var want, have any
				if json.Unmarshal([]byte(r.Response), &want) == nil && json.Unmarshal(got, &have) == nil {
					// Categories are keyed by name: compare one entry's shape.
					if strings.HasSuffix(r.Path, "torrents/categories") {
						want, have = firstValue(want), firstValue(have)
					}
					if missing := missingKeys(shape(want), shape(have)); len(missing) > 0 {
						t.Fatalf("#%d %s lacks %v", i, where, missing)
					}
					if wantList, ok := want.([]any); ok {
						haveList, isList := have.([]any)
						if !isList || len(wantList) > 0 && len(haveList) == 0 {
							t.Fatalf("#%d %s = %s, but the app saw %d entries", i, where, got, len(wantList))
						}
					}
				} else if strings.TrimSpace(string(got)) != strings.TrimSpace(r.Response) && r.Status == 200 {
					t.Fatalf("#%d %s = %q, recorded %q", i, where, got, r.Response)
				}
			}
		})
	}
}

func firstValue(v any) any {
	m, ok := v.(map[string]any)
	if !ok || len(m) == 0 {
		return v
	}
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return m[keys[0]]
}
