package api

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"sync"
)

// A development aid for E32.2: with BLACKBIRD_QBT_RECORD set to a file,
// every /api/v2 request and response is appended to it as one JSON line,
// with passwords and session cookies redacted. The recordings of Sonarr and
// Radarr in internal/api/testdata were made this way and are replayed by
// the tests.

type qbtRecord struct {
	Method      string              `json:"method"`
	Path        string              `json:"path"`
	Query       string              `json:"query,omitempty"`
	ContentType string              `json:"contentType,omitempty"`
	Form        map[string][]string `json:"form,omitempty"`
	Files       []qbtRecordFile     `json:"files,omitempty"`
	UserAgent   string              `json:"userAgent,omitempty"`
	Status      int                 `json:"status"`
	Response    string              `json:"response"`
}

type qbtRecordFile struct {
	Field, Name string
	Data        []byte // a .torrent is small; kept so the replay can add it again
}

type qbtRecorder struct {
	mu   sync.Mutex
	file *os.File
}

func newQbtRecorder() *qbtRecorder {
	path := os.Getenv("BLACKBIRD_QBT_RECORD")
	if path == "" {
		return nil
	}
	file, err := os.OpenFile(path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o600)
	if err != nil {
		return nil
	}
	return &qbtRecorder{file: file}
}

type capture struct {
	http.ResponseWriter
	status int
	body   bytes.Buffer
}

func (c *capture) WriteHeader(status int) { c.status = status; c.ResponseWriter.WriteHeader(status) }
func (c *capture) Write(b []byte) (int, error) {
	if c.status == 0 {
		c.status = http.StatusOK
	}
	if c.body.Len() < 256<<10 {
		c.body.Write(b)
	}
	return c.ResponseWriter.Write(b)
}

func (rec *qbtRecorder) wrap(next http.Handler) http.Handler {
	if rec == nil {
		return next
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, _ := io.ReadAll(io.LimitReader(r.Body, 64<<20))
		r.Body = io.NopCloser(bytes.NewReader(body))
		entry := qbtRecord{Method: r.Method, Path: r.URL.Path, Query: r.URL.RawQuery, ContentType: r.Header.Get("Content-Type"), UserAgent: r.UserAgent()}
		// Parse a copy for the record; the handler parses its own.
		copyReq := r.Clone(r.Context())
		copyReq.Body = io.NopCloser(bytes.NewReader(body))
		if strings.HasPrefix(entry.ContentType, "multipart/form-data") {
			if copyReq.ParseMultipartForm(64<<20) == nil {
				entry.Form = copyReq.MultipartForm.Value
				for field, headers := range copyReq.MultipartForm.File {
					for _, h := range headers {
						f, err := h.Open()
						if err != nil {
							continue
						}
						data, _ := io.ReadAll(f)
						f.Close()
						entry.Files = append(entry.Files, qbtRecordFile{Field: field, Name: h.Filename, Data: data})
					}
				}
			}
		} else if values, err := url.ParseQuery(string(body)); err == nil && len(body) > 0 {
			entry.Form = values
		}
		if _, ok := entry.Form["password"]; ok {
			entry.Form["password"] = []string{"(redacted)"}
		}
		c := &capture{ResponseWriter: w}
		next.ServeHTTP(c, r)
		entry.Status = c.status
		entry.Response = c.body.String()
		if entry.Path == "/api/v2/auth/login" {
			entry.Response = strings.TrimSpace(entry.Response)
		}
		line, _ := json.Marshal(entry)
		rec.mu.Lock()
		rec.file.Write(append(line, '\n'))
		rec.mu.Unlock()
	})
}
