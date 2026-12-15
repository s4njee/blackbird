// Package ui serves the embedded console.
package ui

import (
	"bytes"
	"io/fs"
	"mime"
	"net/http"
	"path"
	"regexp"
	"strconv"
	"strings"
	"time"
)

var hashedAsset = regexp.MustCompile(`-[a-zA-Z0-9_-]{8,}\.[a-zA-Z0-9]+$`)

// Register mounts the SPA paths and Vite's assets without hiding missing API routes.
// basePath is "" or a normalized prefix such as "/rtorrent"; the mux itself
// sees paths with the prefix already stripped.
func Register(mux *http.ServeMux, basePath string) {
	files, err := fs.Sub(bundle, bundleDir)
	if err != nil {
		panic(err)
	}
	register(mux, files, basePath)
}

func register(mux *http.ServeMux, files fs.FS, basePath string) {
	page, pageErr := fs.ReadFile(files, "index.html")
	if pageErr == nil {
		page = rewriteIndex(page, basePath)
	}
	index := func(w http.ResponseWriter, r *http.Request) {
		if pageErr != nil {
			http.Error(w, "Could not read embedded UI", http.StatusInternalServerError)
			return
		}
		w.Header().Set("Cache-Control", "no-cache")
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		http.ServeContent(w, r, "index.html", time.Time{}, bytes.NewReader(page))
	}
	for _, route := range []string{"/{$}", "/login", "/add", "/stats", "/traffic", "/torrent-history", "/settings", "/settings/{section}", "/dev/gallery"} {
		mux.HandleFunc("GET "+route, index)
	}
	mux.HandleFunc("GET /assets/{file}", func(w http.ResponseWriter, r *http.Request) {
		name := r.PathValue("file")
		if !fs.ValidPath(name) || strings.ContainsAny(name, `/\`) ||
			strings.HasSuffix(name, ".gz") || strings.HasSuffix(name, ".br") {
			http.NotFound(w, r)
			return
		}
		original := "assets/" + name
		info, err := fs.Stat(files, original)
		if err != nil || !info.Mode().IsRegular() {
			http.NotFound(w, r)
			return
		}

		w.Header().Add("Vary", "Accept-Encoding")
		encoded, coding := negotiate(files, original, r.Header.Values("Accept-Encoding"))
		if encoded == "" {
			http.Error(w, "No acceptable encoding", http.StatusNotAcceptable)
			return
		}
		if coding != "" {
			w.Header().Set("Content-Encoding", coding)
		}
		if hashedAsset.MatchString(name) {
			w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
		} else {
			w.Header().Set("Cache-Control", "no-cache")
		}
		serveFile(files, w, r, encoded, original)
	})
}

// rewriteIndex points Vite's root-relative asset URLs below basePath and
// tells the app its base with a meta tag (no inline script, for the CSP).
func rewriteIndex(page []byte, basePath string) []byte {
	base := basePath + "/"
	if basePath != "" {
		for _, attr := range []string{`src="/`, `href="/`} {
			page = bytes.ReplaceAll(page, []byte(attr), []byte(attr+strings.TrimPrefix(base, "/")))
		}
	}
	meta := []byte(`<meta name="blackbird-base" content="` + base + `">` + "\n  </head>")
	return bytes.Replace(page, []byte("</head>"), meta, 1)
}

func serveFile(files fs.FS, w http.ResponseWriter, r *http.Request, file, original string) {
	data, err := fs.ReadFile(files, file)
	if err != nil {
		http.Error(w, "Could not read embedded UI", http.StatusInternalServerError)
		return
	}
	if media := mime.TypeByExtension(path.Ext(original)); media != "" {
		w.Header().Set("Content-Type", media)
	}
	http.ServeContent(w, r, original, time.Time{}, bytes.NewReader(data))
}

func negotiate(files fs.FS, original string, headers []string) (string, string) {
	qualities := make(map[string]float64)
	for _, entry := range strings.Split(strings.Join(headers, ","), ",") {
		coding, params, _ := strings.Cut(entry, ";")
		coding = strings.ToLower(strings.TrimSpace(coding))
		if coding == "" {
			continue
		}
		quality := 1.0
		for param := range strings.SplitSeq(params, ";") {
			key, value, _ := strings.Cut(param, "=")
			if strings.TrimSpace(key) == "q" {
				quality, _ = strconv.ParseFloat(strings.TrimSpace(value), 64)
			}
		}
		if !(0 <= quality && quality <= 1) {
			quality = 0
		}
		qualities[coding] = quality
	}

	identity, identityExplicit := qualities["identity"]
	wildcard, wildcardExplicit := qualities["*"]
	if !identityExplicit && !(wildcardExplicit && wildcard == 0) {
		identity = 1
	}
	var selected, encoding string
	best := 0.0
	for _, variant := range []struct{ coding, suffix string }{{"br", ".br"}, {"gzip", ".gz"}} {
		q, explicit := qualities[variant.coding]
		if !explicit {
			q = wildcard
		}
		if q > best {
			if info, err := fs.Stat(files, original+variant.suffix); err == nil && info.Mode().IsRegular() {
				selected, encoding, best = original+variant.suffix, variant.coding, q
			}
		}
	}
	if identityExplicit && identity > best || selected == "" && identity > 0 {
		return original, ""
	}
	return selected, encoding
}
