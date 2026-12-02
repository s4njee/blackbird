package main

import (
	"encoding/json"
	"io"
	"maps"
	"mime"
	"net/http"
	"slices"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/settings"
	"blackbird/web/protocol"
)

const api = "/api/v1/"

func (m *model) routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /healthz", func(w http.ResponseWriter, _ *http.Request) {
		io.WriteString(w, "ok\n")
	})
	mux.HandleFunc("GET /api/live", m.live)

	session := protocol.Session{User: mockUser, CSRFToken: "fakelive"}
	mux.HandleFunc("GET "+api+"session", response(session))
	mux.HandleFunc("POST "+api+"session", echoJSON[protocol.Login](func(protocol.Login) any { return session }))
	mux.HandleFunc("DELETE "+api+"session", response(protocol.OK{OK: true}))

	mux.HandleFunc("POST "+api+"torrents", add)
	mux.HandleFunc("POST "+api+"torrents/actions", batch(m, func(r protocol.ActionRequest) protocol.Targets { return r.Targets }))
	mux.HandleFunc("POST "+api+"torrents/remove", batch(m, func(r protocol.RemoveRequest) protocol.Targets { return r.Targets }))
	mux.HandleFunc("POST "+api+"torrents/move", batch(m, func(r protocol.MoveRequest) protocol.Targets { return r.Targets }))
	for _, tab := range []string{"files", "peers", "trackers", "transfer", "pieces"} {
		mux.HandleFunc("GET "+api+"torrents/{hash}/"+tab, m.torrent(func(id int, r *http.Request) any {
			return m.detail(id, tab, m.sequence(time.Now()))
		}))
	}
	mux.HandleFunc("GET "+api+"torrents/{hash}/magnet", m.torrent(func(id int, _ *http.Request) any {
		return protocol.Magnet{URI: "magnet:?xt=urn:btih:" + hash(id)}
	}))
	mux.HandleFunc("POST "+api+"torrents/{hash}/files/priority", m.torrentMutation(
		echoJSON[protocol.FilePriority](func(protocol.FilePriority) any { return protocol.OK{OK: true} })))
	mux.HandleFunc("POST "+api+"torrents/{hash}/trackers", m.torrentMutation(
		echoJSON[protocol.TrackerMutation](func(protocol.TrackerMutation) any { return protocol.OK{OK: true} })))

	mountSettings(mux)
	mux.HandleFunc("GET "+api+"sessions", response(protocol.SessionList{Sessions: []protocol.SessionInfo{}}))
	total, free := uint64(8000000000000), uint64(4900000000000)
	mux.HandleFunc("GET "+api+"stats", response(protocol.Stats{
		Volumes:  []protocol.Volume{{Path: "/mnt/data", Name: "data", Total: &total, Free: &free}},
		Labels:   []protocol.LabelUsage{{Label: "iso", Bytes: 4100000000000}},
		Uploaded: 18400000000000, Downloaded: 7600000000000,
	}))
	mux.HandleFunc("GET "+api+"fs/complete", func(w http.ResponseWriter, r *http.Request) {
		var results = []string{}
		for _, dir := range dictionary.Directories {
			if strings.HasPrefix(dir, r.URL.Query().Get("path")) {
				results = append(results, dir)
			}
		}
		reply(w, http.StatusOK, protocol.CompletePath{Paths: results})
	})
	mux.HandleFunc("GET "+api+"prefs", response(protocol.Preferences{}))
	mux.HandleFunc("PATCH "+api+"prefs", echoJSON[protocol.Preferences](func(r protocol.Preferences) any { return r }))
	return mux
}

// mountSettings keeps settings in the fake process so the UI can read back changes.
func mountSettings(mux *http.ServeMux) {
	var mu sync.Mutex
	values := make(map[string]any, len(settings.Catalogue))
	for _, key := range settings.Catalogue {
		switch key.Kind {
		case settings.Boolean:
			values[key.ID] = false
		case settings.Integer:
			values[key.ID] = max(key.Min, 0)
		case settings.Text:
			values[key.ID] = ""
		default:
			values[key.ID] = nil
		}
	}
	values["network.port_range"] = "51413-51413"
	values["protocol.pex"] = true
	values["directory.default"] = "/mnt/data"
	values[settings.QueueDown] = 5
	values[settings.QueueSlowM] = 2
	catalogue := settings.Describe()
	mux.HandleFunc("GET "+api+"settings", func(w http.ResponseWriter, _ *http.Request) {
		mu.Lock()
		snapshot := maps.Clone(values)
		mu.Unlock()
		reply(w, http.StatusOK, protocol.Settings{Values: snapshot, Catalogue: catalogue})
	})
	mux.HandleFunc("PATCH "+api+"settings", echoJSON[protocol.Settings](func(request protocol.Settings) any {
		mu.Lock()
		defer mu.Unlock()
		result := protocol.SettingsResult{Failed: []protocol.SettingFailure{}}
		for _, id := range slices.Sorted(maps.Keys(request.Values)) {
			if _, ok := settings.Lookup(id); !ok {
				result.Failed = append(result.Failed, protocol.SettingFailure{Key: id, Fault: "unknown setting"})
			}
		}
		for _, key := range settings.Catalogue {
			raw, ok := request.Values[key.ID]
			if !ok {
				continue
			}
			value, err := key.Validate(raw)
			if err != nil {
				result.Failed = append(result.Failed, protocol.SettingFailure{Key: key.ID, Fault: err.Error()})
			} else {
				values[key.ID] = value
			}
		}
		result.Values = maps.Clone(values)
		return result
	}))
	mux.HandleFunc("GET "+api+"settings/rc-snippet", func(w http.ResponseWriter, _ *http.Request) {
		mu.Lock()
		text := settings.Snippet(values)
		mu.Unlock()
		reply(w, http.StatusOK, protocol.RCSnippet{Text: text})
	})
}

func reply(w http.ResponseWriter, status int, data any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(data)
}

func fail(w http.ResponseWriter, status int, reason string) {
	reply(w, status, protocol.ErrorResponse{Error: reason})
}

func response(data any) http.HandlerFunc {
	return func(w http.ResponseWriter, _ *http.Request) { reply(w, http.StatusOK, data) }
}

func readJSON[T any](w http.ResponseWriter, r *http.Request) (T, bool) {
	var data T
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 2<<20))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&data); err != nil || dec.Decode(new(any)) != io.EOF {
		fail(w, http.StatusBadRequest, "invalid JSON body")
		return data, false
	}
	return data, true
}

func echoJSON[T any](result func(T) any) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if data, ok := readJSON[T](w, r); ok {
			reply(w, http.StatusOK, result(data))
		}
	}
}

func (m *model) torrent(get func(int, *http.Request) any) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if id, ok := m.lookup(r.PathValue("hash")); ok {
			reply(w, http.StatusOK, get(id, r))
		} else {
			fail(w, http.StatusNotFound, "unknown torrent")
		}
	}
}

func (m *model) torrentMutation(handler http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if _, ok := m.lookup(r.PathValue("hash")); !ok {
			fail(w, http.StatusNotFound, "unknown torrent")
			return
		}
		handler(w, r)
	}
}

func add(w http.ResponseWriter, r *http.Request) {
	result := protocol.AddResult{Accepted: []string{}, Failed: []protocol.AddFailure{}}
	media, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if media == "multipart/form-data" {
		r.Body = http.MaxBytesReader(w, r.Body, 16<<20)
		if err := r.ParseMultipartForm(1 << 20); err != nil {
			fail(w, http.StatusBadRequest, "invalid multipart form")
			return
		}
		defer r.MultipartForm.RemoveAll()
		for _, file := range r.MultipartForm.File["files"] {
			result.Accepted = append(result.Accepted, file.Filename)
		}
	} else {
		data, ok := readJSON[protocol.AddLinks](w, r)
		if !ok {
			return
		}
		result.Accepted = data.URIs
	}
	if len(result.Accepted) == 0 {
		fail(w, http.StatusBadRequest, "provide torrent links or files")
		return
	}
	reply(w, http.StatusOK, result)
}

func batch[T any](m *model, targets func(T) protocol.Targets) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		data, ok := readJSON[T](w, r)
		if !ok {
			return
		}
		target := targets(data)
		if (len(target.Hashes) == 0) == (target.Selector == nil) {
			fail(w, http.StatusBadRequest, "provide hashes or a selector")
			return
		}

		result := protocol.BatchResult{OK: []string{}, Failed: []protocol.Failure{}}
		if target.Selector == nil {
			for _, h := range target.Hashes {
				if _, ok := m.lookup(h); ok {
					result.OK = append(result.OK, h)
				} else if len(h) == 40 && strings.Trim(h, "0123456789ABCDEF") == "" {
					result.Failed = append(result.Failed, protocol.Failure{Hash: h, Fault: "unknown torrent"})
				} else {
					fail(w, http.StatusBadRequest, "invalid torrent hash")
					return
				}
			}
		} else {
			selector := target.Selector
			for id := range m.count {
				if matches(id, selector.Filter) && !slices.Contains(selector.Except, hash(id)) {
					result.OK = append(result.OK, hash(id))
				}
			}
		}
		reply(w, http.StatusOK, result)
	}
}

func matches(id int, filter protocol.Filter) bool {
	if filter.Label != nil && *filter.Label != dictionary.Labels[id%len(dictionary.Labels)] ||
		filter.Tracker != nil && *filter.Tracker != dictionary.Trackers[id%len(dictionary.Trackers)] {
		return false
	}
	state := strings.ToLower(status(id))
	switch state {
	case "stalled", "fetching metadata":
		state = "downloading"
	case "paused", "completed", "queued":
		state = "stopped"
	}
	return (filter.Status == "" || filter.Status == "all" || filter.Status == state) &&
		(filter.Search == "" || strings.Contains(strings.ToLower(name(id)), strings.ToLower(filter.Search)))
}
