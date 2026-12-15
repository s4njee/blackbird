package ui

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"testing/fstest"
)

func TestEmbeddedAssetNegotiation(t *testing.T) {
	const asset = "assets/app-aB3deF45.js"
	mux := http.NewServeMux()
	register(mux, fstest.MapFS{
		"index.html":   {Data: []byte("<!doctype html>")},
		asset:          {Data: []byte("identity")},
		asset + ".br":  {Data: []byte("brotli")},
		asset + ".gz":  {Data: []byte("gzip")},
		"assets/a.css": {Data: []byte("opaque")},
	}, "")
	for _, tc := range []struct {
		name, accept, encoding, body string
		status                       int
	}{
		{"identity", "", "", "identity", 200},
		{"prefer Brotli on a tie", "gzip, br", "br", "brotli", 200},
		{"honor explicit preference", "gzip;q=1, br;q=0.2", "gzip", "gzip", 200},
		{"honor explicit identity", "identity, br;q=0.5", "", "identity", 200},
		{"apply wildcard to other encodings", "br;q=0, *;q=0.6", "gzip", "gzip", 200},
		{"all excluded", "*;q=0", "", "No acceptable encoding\n", 406},
	} {
		t.Run(tc.name, func(t *testing.T) {
			request := httptest.NewRequest("GET", "/"+asset, nil)
			request.Header.Set("Accept-Encoding", tc.accept)
			response := httptest.NewRecorder()
			mux.ServeHTTP(response, request)
			if response.Code != tc.status || response.Body.String() != tc.body {
				t.Fatalf("got %d %q, want %d %q", response.Code, response.Body, tc.status, tc.body)
			}
			if got := response.Header().Get("Content-Encoding"); got != tc.encoding {
				t.Errorf("Content-Encoding = %q, want %q", got, tc.encoding)
			}
			if response.Header().Get("Vary") != "Accept-Encoding" {
				t.Error("Vary header must include Accept-Encoding")
			}
			if tc.status == 200 && response.Header().Get("Cache-Control") != "public, max-age=31536000, immutable" {
				t.Error("hashed asset must be cacheable")
			}
		})
	}

	for _, tc := range []struct {
		path, cache string
		status      int
	}{
		{"/settings/general", "no-cache", 200},
		{"/traffic", "no-cache", 200},
		{"/torrent-history", "no-cache", 200},
		{"/assets/a.css", "no-cache", 200},
		{"/api/v1/missing", "", 404},
		{"/" + asset + ".br", "", 404},
	} {
		response := httptest.NewRecorder()
		mux.ServeHTTP(response, httptest.NewRequest("GET", tc.path, nil))
		if response.Code != tc.status || response.Header().Get("Cache-Control") != tc.cache {
			t.Errorf("%s: got %d (%q)", tc.path, response.Code, response.Header().Get("Cache-Control"))
		}
	}
}

func TestIndexBasePath(t *testing.T) {
	page := []byte(`<head>
    <script type="module" crossorigin src="/assets/index-6SQeParo.js"></script>
    <link rel="stylesheet" crossorigin href="/assets/index-BpghQ5eW.css">
  </head>`)
	for _, tc := range []struct{ base, script, css, meta string }{
		{"", `src="/assets/index-6SQeParo.js"`, `href="/assets/index-BpghQ5eW.css"`, `content="/"`},
		{"/rtorrent", `src="/rtorrent/assets/index-6SQeParo.js"`, `href="/rtorrent/assets/index-BpghQ5eW.css"`, `content="/rtorrent/"`},
	} {
		got := string(rewriteIndex(append([]byte(nil), page...), tc.base))
		for _, want := range []string{tc.script, tc.css, `<meta name="blackbird-base" ` + tc.meta + `>`} {
			if !strings.Contains(got, want) {
				t.Errorf("base %q: %q lacks %q", tc.base, got, want)
			}
		}
	}
}
