package api

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"maps"
	"mime"
	"net/http"
	"net/http/httptest"
	"slices"
	"strconv"
	"strings"
	"time"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/automation"
	"rstorrent/web/internal/detail"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/internal/qbt"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/settings"
	"rstorrent/web/protocol"
)

// The qBittorrent-compatible API (E32.2, docs/spec/qbittorrent-api.md):
// /api/v2 in qBittorrent's terms, for Sonarr, Radarr and the like, on top of
// the same command path, audit log and guards as the native API.

const qbtCookie = "SID"

// qbtRoutes registers /api/v2 when [qbittorrent] enabled is set.
func (s *Server) qbtRoutes(mux *http.ServeMux) {
	recorder := newQbtRecorder()
	read := func(handler http.HandlerFunc) http.Handler { return recorder.wrap(s.qbtAuth(handler, false)) }
	write := func(handler http.HandlerFunc) http.Handler { return recorder.wrap(s.qbtAuth(handler, true)) }
	mux.Handle("POST /api/v2/auth/login", recorder.wrap(http.HandlerFunc(s.qbtLogin)))
	mux.Handle("POST /api/v2/auth/logout", write(s.qbtLogout))
	for path, handler := range map[string]http.HandlerFunc{
		"app/version":         func(w http.ResponseWriter, _ *http.Request) { qbtText(w, qbt.AppVersion) },
		"app/webapiVersion":   func(w http.ResponseWriter, _ *http.Request) { qbtText(w, qbt.WebAPIVersion) },
		"app/buildInfo":       s.qbtBuildInfo,
		"app/preferences":     s.qbtPreferences,
		"app/defaultSavePath": func(w http.ResponseWriter, _ *http.Request) { qbtText(w, s.source.Snapshot().Global.DefaultDirectory) },
		"transfer/info":       s.qbtTransferInfo,
		"torrents/info":       s.qbtInfo,
		"torrents/properties": s.qbtProperties,
		"torrents/files":      s.qbtFiles,
		"torrents/trackers":   s.qbtTrackers,
		"torrents/categories": s.qbtCategories,
		"torrents/tags":       s.qbtTags,
	} {
		mux.Handle("GET /api/v2/"+path, read(handler))
		mux.Handle("POST /api/v2/"+path, read(handler))
	}
	for path, handler := range map[string]http.HandlerFunc{
		"app/setPreferences":        s.qbtSetPreferences,
		"torrents/add":              s.qbtAdd,
		"torrents/delete":           s.qbtDelete,
		"torrents/pause":            s.qbtCommand(engine.Stop),
		"torrents/stop":             s.qbtCommand(engine.Stop),
		"torrents/resume":           s.qbtCommand(engine.Start),
		"torrents/start":            s.qbtCommand(engine.Start),
		"torrents/recheck":          s.qbtCommand(engine.Recheck),
		"torrents/reannounce":       s.qbtCommand(engine.Reannounce),
		"torrents/setForceStart":    s.qbtForceStart,
		"torrents/topPrio":          s.qbtQueue("top"),
		"torrents/bottomPrio":       s.qbtQueue("bottom"),
		"torrents/increasePrio":     s.qbtQueue("up"),
		"torrents/decreasePrio":     s.qbtQueue("down"),
		"torrents/setCategory":      s.qbtSetCategory,
		"torrents/createCategory":   s.qbtCreateCategory,
		"torrents/editCategory":     s.qbtCreateCategory,
		"torrents/removeCategories": s.qbtRemoveCategories,
		"torrents/addTags":          s.qbtTagCommand(engine.AddTags),
		"torrents/removeTags":       s.qbtTagCommand(engine.RemoveTags),
		"torrents/createTags":       func(w http.ResponseWriter, _ *http.Request) { qbtOK(w) },
		"torrents/deleteTags":       s.qbtDeleteTags,
		"torrents/setLocation":      s.qbtSetLocation,
		"torrents/setShareLimits":   s.qbtShareLimits,
		"torrents/filePrio":         s.qbtFilePrio,
	} {
		mux.Handle("POST /api/v2/"+path, write(handler))
	}
}

// qbtAuth signs requests in like qBittorrent: the SID cookie from
// auth/login (or the console's own session, a trusted proxy or --no-auth).
// Mutations refuse cross-origin browsers, as qBittorrent's CSRF check does.
func (s *Server) qbtAuth(handler http.HandlerFunc, mutation bool) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		principal, ok := s.auth.Authenticate(r)
		if !ok {
			if cookie, err := r.Cookie(qbtCookie); err == nil {
				principal, ok = s.auth.SessionPrincipal(cookie.Value)
			}
		}
		if !ok {
			http.Error(w, "Forbidden", http.StatusForbidden)
			return
		}
		if mutation && r.Header.Get("Origin") != "" && !s.auth.SameOrigin(r) {
			http.Error(w, "Forbidden", http.StatusForbidden)
			return
		}
		if s.daemon == nil {
			http.Error(w, errNoDaemon.Error(), http.StatusServiceUnavailable)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		handler(w, r.WithContext(auth.WithPrincipal(r.Context(), principal)))
	})
}

func qbtText(w http.ResponseWriter, text string) {
	w.Header().Set("Content-Type", "text/plain; charset=UTF-8")
	io.WriteString(w, text)
}

func qbtOK(w http.ResponseWriter) { qbtText(w, "Ok.") }

func qbtFail(w http.ResponseWriter, status int, message string) {
	http.Error(w, message, status)
}

// qbtForm parses a urlencoded or multipart body.
func qbtForm(r *http.Request) error {
	media, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if media == "multipart/form-data" {
		return r.ParseMultipartForm(maxAddItems * (maxTorrentBytes + 1<<10))
	}
	return r.ParseForm()
}

func (s *Server) qbtLogin(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	user, wait, err := s.auth.CheckPassword(r, r.FormValue("username"), r.FormValue("password"))
	switch {
	case errors.Is(err, auth.ErrTooManyAttempts):
		w.Header().Set("Retry-After", strconv.Itoa(int(wait.Seconds())+1))
		qbtFail(w, http.StatusForbidden, "Your IP address has been banned after too many failed authentication attempts.")
		return
	case errors.Is(err, auth.ErrWrongPassword):
		qbtText(w, "Fails.")
		return
	case err != nil:
		qbtFail(w, http.StatusInternalServerError, "could not read the users file")
		return
	}
	id, err := s.auth.NewSession(r, user)
	if err != nil {
		qbtFail(w, http.StatusInternalServerError, "could not save the session")
		return
	}
	http.SetCookie(w, &http.Cookie{
		Name: qbtCookie, Value: id, Path: s.auth.BasePath() + "/", HttpOnly: true,
		MaxAge: int(s.auth.SessionMax() / time.Second), Secure: s.auth.Secure(r), SameSite: http.SameSiteStrictMode,
	})
	qbtOK(w)
}

func (s *Server) qbtLogout(w http.ResponseWriter, r *http.Request) {
	if cookie, err := r.Cookie(qbtCookie); err == nil {
		s.sessions.Delete(cookie.Value)
	}
	http.SetCookie(w, &http.Cookie{Name: qbtCookie, Value: "", Path: s.auth.BasePath() + "/", MaxAge: -1})
	qbtOK(w)
}

func (s *Server) qbtBuildInfo(w http.ResponseWriter, _ *http.Request) {
	httpx.WriteJSON(w, http.StatusOK, map[string]any{
		"qt": "", "libtorrent": "", "boost": "", "openssl": "", "zlib": "", "bitness": 64,
		"blackbird": s.opts.Version,
	})
}

// qbtPreferences reports what tools read: the default save path, the
// incomplete folder, share limits and the queue.
func (s *Server) qbtPreferences(w http.ResponseWriter, r *http.Request) {
	snapshot := s.source.Snapshot()
	limits := s.state.shareLimits()
	prefs := map[string]any{
		"save_path": snapshot.Global.DefaultDirectory, "temp_path_enabled": false, "temp_path": "",
		"max_ratio_enabled": false, "max_ratio": -1, "max_seeding_time_enabled": false, "max_seeding_time": -1,
		"max_inactive_seeding_time_enabled": false, "max_inactive_seeding_time": -1, "max_ratio_act": 0,
		"queueing_enabled": snapshot.Queue.Config.Enabled, "max_active_downloads": snapshot.Queue.Config.MaxDownloads,
		"max_active_uploads": snapshot.Queue.Config.MaxSeeds, "max_active_torrents": snapshot.Queue.Config.MaxDownloads + snapshot.Queue.Config.MaxSeeds,
		"dht": true, "pex": true, "lsd": false, "auto_tmm_enabled": false, "listen_port": snapshot.Global.ListenPort,
		"dl_limit": snapshot.Global.DownLimit, "up_limit": snapshot.Global.UpLimit, "create_subfolder_enabled": true,
		"torrent_content_layout": "Original", "start_paused_enabled": false, "add_stopped_enabled": false,
	}
	if dir, ok := s.state.value(settings.IncompleteDir); ok {
		if text, _ := dir.(string); text != "" {
			prefs["temp_path_enabled"], prefs["temp_path"] = true, text
		}
	}
	if group, err := s.ratioGroup(r.Context()); err == nil && group.Enabled {
		prefs["max_ratio_enabled"], prefs["max_ratio"] = true, float64(group.MinPercent)/100
	}
	if m := limits.Global.SeedingMinutes; m != nil && *m > 0 {
		prefs["max_seeding_time_enabled"], prefs["max_seeding_time"] = true, *m
	}
	if m := limits.Global.InactiveMinutes; m != nil && *m > 0 {
		prefs["max_inactive_seeding_time_enabled"], prefs["max_inactive_seeding_time"] = true, *m
	}
	if a := limits.Global.Action; a != nil {
		prefs["max_ratio_act"] = map[string]int{automation.LimitStop: 0, automation.LimitRemove: 1, automation.LimitRemoveData: 3}[*a]
	}
	httpx.WriteJSON(w, http.StatusOK, prefs)
}

// qbtSetPreferences accepts and ignores changes: Blackbird's settings are
// changed in its own console. Logged so it isn't silent.
func (s *Server) qbtSetPreferences(w http.ResponseWriter, r *http.Request) {
	principal, _ := auth.PrincipalFrom(r.Context())
	s.log.Info("qBittorrent API: app/setPreferences ignored; change settings in the console", "user", principal.Name)
	qbtOK(w)
}

func (s *Server) qbtTransferInfo(w http.ResponseWriter, _ *http.Request) {
	snapshot := s.source.Snapshot()
	g := snapshot.Global
	status := "disconnected"
	if snapshot.Connection.Phase == engine.Connected {
		status = "connected"
	}
	nodes := int64(0)
	if g.DHTNodes != nil {
		nodes = *g.DHTNodes
	}
	httpx.WriteJSON(w, http.StatusOK, map[string]any{
		"dl_info_speed": g.DownRate, "dl_info_data": g.DownTotal, "up_info_speed": g.UpRate, "up_info_data": g.UpTotal,
		"dl_rate_limit": g.DownLimit, "up_rate_limit": g.UpLimit, "dht_nodes": nodes, "connection_status": status,
	})
}

// qbtTorrent is one torrents/info entry.
func (s *Server) qbtTorrent(t engine.Torrent, now time.Time) map[string]any {
	save, content := qbt.Paths(t)
	progress := 0.0
	if t.Size > 0 {
		progress = float64(t.Completed) / float64(t.Size)
	}
	ratio := 0.0
	if t.Completed > 0 {
		ratio = float64(t.UpTotal) / float64(t.Completed)
	}
	eta := int64(qbt.InfiniteETA)
	if e := detail.ETA(t); e != nil {
		eta = int64(*e)
	}
	seeding := int64(0)
	if t.Size > 0 && t.Completed >= t.Size {
		if finished := max(t.FinishedAt, t.AddedAt); finished > 0 {
			seeding = max(0, now.Unix()-finished)
		}
	}
	active := int64(0)
	if t.StartedAt > 0 && t.Flags.Has(engine.Started) {
		active = max(0, now.Unix()-t.StartedAt)
	}
	lastActivity := max(t.FinishedAt, t.AddedAt)
	if s.limitsRule != nil {
		if at, ok := s.limitsRule.LastActive(t.Hash); ok {
			lastActivity = at
		}
	}
	if t.DownRate+t.UpRate > 0 {
		lastActivity = now.Unix()
	}
	own := automation.ParseLimits(t.Limits)
	limit := func(v *int64) int64 {
		if v == nil {
			return -2
		}
		return *v
	}
	ratioLimit := -2.0
	if own.Ratio != nil {
		ratioLimit = *own.Ratio
	}
	effective := s.effectiveLimits(t)
	maxRatio, maxSeeding, maxInactive := -1.0, int64(-1), int64(-1)
	if e := effective.Ratio; e != nil && e.Value > 0 {
		maxRatio = e.Value
	}
	if e := effective.SeedingMinutes; e != nil && e.Value > 0 {
		maxSeeding = int64(e.Value)
	}
	if e := effective.InactiveMinutes; e != nil && e.Value > 0 {
		maxInactive = int64(e.Value)
	}
	trackers := qbt.Trackers(t)
	tracker := ""
	if len(trackers) > 0 {
		tracker = trackers[0]
	}
	swarm := func(v engine.OptionalUint32) int64 {
		if !v.Valid {
			return -1
		}
		return int64(v.Value)
	}
	priority := int64(0)
	if t.Flags.Has(engine.Queued) && t.QueuePosition.Valid {
		priority = int64(t.QueuePosition.Value)
	}
	completion := int64(-1)
	if t.FinishedAt > 0 {
		completion = t.FinishedAt
	}
	return map[string]any{
		"hash": strings.ToLower(t.Hash), "infohash_v1": strings.ToLower(t.Hash), "infohash_v2": "",
		"name": t.Name, "size": t.Size, "total_size": t.Size, "progress": progress, "state": qbt.State(t),
		"eta": eta, "dlspeed": t.DownRate, "upspeed": t.UpRate, "downloaded": t.Completed, "downloaded_session": t.Completed,
		"uploaded": t.UpTotal, "uploaded_session": t.UpTotal, "amount_left": t.Size - min(t.Completed, t.Size), "completed": t.Completed,
		"ratio": ratio, "ratio_limit": ratioLimit, "seeding_time_limit": limit(own.SeedingMinutes),
		"inactive_seeding_time_limit": limit(own.InactiveMinutes), "max_ratio": maxRatio, "max_seeding_time": maxSeeding,
		"max_inactive_seeding_time": maxInactive, "seeding_time": seeding, "time_active": active,
		"category": t.Label, "tags": qbt.Tags(t), "save_path": save, "content_path": content, "download_path": "",
		"added_on": t.AddedAt, "completion_on": completion, "last_activity": lastActivity, "seen_complete": completion,
		"num_seeds": t.Seeds, "num_leechs": t.Peers, "num_complete": swarm(t.SwarmSeeds), "num_incomplete": swarm(t.SwarmPeers),
		"tracker": tracker, "trackers_count": len(trackers), "priority": priority, "force_start": t.Flags.Has(engine.Forced),
		"auto_tmm": false, "seq_dl": false, "f_l_piece_prio": false, "super_seeding": false, "private": t.Flags.Has(engine.Private),
		"dl_limit": -1, "up_limit": -1, "availability": -1, "magnet_uri": qbt.Magnet(t), "reannounce": 0, "comment": "",
		"popularity": 0, "has_metadata": t.Size > 0,
	}
}

// qbtHashes reads the hashes parameter ("a|b" or "all").
func (s *Server) qbtHashes(r *http.Request) []string {
	value := r.FormValue("hashes")
	if value == "" {
		value = r.FormValue("hash")
	}
	if strings.EqualFold(value, "all") {
		var all []string
		for _, row := range s.source.Snapshot().Rows {
			all = append(all, row.Hash)
		}
		return all
	}
	var out []string
	for _, h := range qbt.SplitList(value, "|") {
		out = append(out, strings.ToUpper(h))
	}
	return out
}

func (s *Server) qbtInfo(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	filter := r.FormValue("filter")
	if _, ok := qbt.Filter(engine.Torrent{}, filter); !ok {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	_, categoryGiven := r.Form["category"]
	category := r.FormValue("category")
	_, tagGiven := r.Form["tag"]
	tag := r.FormValue("tag")
	var wanted map[string]bool
	if r.FormValue("hashes") != "" {
		wanted = map[string]bool{}
		for _, h := range s.qbtHashes(r) {
			wanted[h] = true
		}
	}
	now := time.Now()
	list := []map[string]any{}
	for _, row := range s.source.Snapshot().Rows {
		if !row.Flags.Has(engine.HasStatic) {
			continue
		}
		if match, _ := qbt.Filter(row, filter); !match {
			continue
		}
		if categoryGiven && row.Label != category {
			continue
		}
		if tagGiven && !qbtHasTag(row.Tags, tag) {
			continue
		}
		if wanted != nil && !wanted[row.Hash] {
			continue
		}
		list = append(list, s.qbtTorrent(row, now))
	}
	if key := r.FormValue("sort"); key != "" {
		qbt.Sort(list, key, strings.EqualFold(r.FormValue("reverse"), "true"))
	}
	offset, _ := strconv.Atoi(r.FormValue("offset"))
	if offset < 0 {
		offset = max(0, len(list)+offset)
	}
	list = list[min(offset, len(list)):]
	if limit, err := strconv.Atoi(r.FormValue("limit")); err == nil && limit > 0 && limit < len(list) {
		list = list[:limit]
	}
	httpx.WriteJSON(w, http.StatusOK, list)
}

// qbtHasTag matches qBittorrent's tag filter; "" means untagged.
func qbtHasTag(tags, tag string) bool {
	if tag == "" {
		return tags == ""
	}
	return slices.Contains(strings.Split(tags, ","), tag)
}

// qbtTorrentParam finds the hash parameter's torrent, or answers 404.
func (s *Server) qbtTorrentParam(w http.ResponseWriter, r *http.Request) (engine.Torrent, bool) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return engine.Torrent{}, false
	}
	t, ok := s.source.Torrent(strings.ToUpper(r.FormValue("hash")))
	if !ok {
		qbtFail(w, http.StatusNotFound, "Torrent hash was not found")
	}
	return t, ok
}

func (s *Server) qbtProperties(w http.ResponseWriter, r *http.Request) {
	t, ok := s.qbtTorrentParam(w, r)
	if !ok {
		return
	}
	info := s.qbtTorrent(t, time.Now())
	meta := s.meta.Load(r.Context(), t.Hash)
	save, _ := qbt.Paths(t)
	pieces := int64(0)
	if t.ChunkSize > 0 {
		pieces = (int64(t.Size) + int64(t.ChunkSize) - 1) / int64(t.ChunkSize)
	}
	httpx.WriteJSON(w, http.StatusOK, map[string]any{
		"hash": info["hash"], "name": t.Name, "save_path": save, "download_path": "",
		"creation_date": t.CreatedAt, "piece_size": t.ChunkSize, "pieces_num": pieces, "pieces_have": pieces * int64(t.Completed) / max(int64(t.Size), 1),
		"comment": meta.Comment, "created_by": meta.CreatedBy, "is_private": t.Flags.Has(engine.Private), "isPrivate": t.Flags.Has(engine.Private),
		"total_wasted": 0, "total_uploaded": t.UpTotal, "total_uploaded_session": t.UpTotal,
		"total_downloaded": t.Completed, "total_downloaded_session": t.Completed, "total_size": t.Size,
		"up_limit": -1, "dl_limit": -1, "time_elapsed": info["time_active"], "seeding_time": info["seeding_time"],
		"nb_connections": t.Peers + t.Seeds, "nb_connections_limit": -1, "share_ratio": info["ratio"],
		"addition_date": t.AddedAt, "completion_date": info["completion_on"], "last_seen": info["seen_complete"],
		"dl_speed": t.DownRate, "up_speed": t.UpRate, "dl_speed_avg": 0, "up_speed_avg": 0, "eta": info["eta"],
		"peers": t.Peers, "peers_total": info["num_incomplete"], "seeds": t.Seeds, "seeds_total": info["num_complete"],
		"reannounce": 0, "has_metadata": t.Size > 0, "progress": info["progress"],
	})
}

func (s *Server) qbtFiles(w http.ResponseWriter, r *http.Request) {
	t, ok := s.qbtTorrentParam(w, r)
	if !ok {
		return
	}
	request, err := rpc.FileMulticall(t.Hash, detail.FileColumns...)
	if err != nil {
		qbtFail(w, http.StatusInternalServerError, err.Error())
		return
	}
	rows, err := s.rows(r.Context(), request)
	if err != nil {
		qbtFail(w, http.StatusServiceUnavailable, err.Error())
		return
	}
	out := []map[string]any{}
	for i, f := range detail.Files(rows, t.ChunkSize) {
		progress := 1.0
		if f.Size > 0 {
			progress = float64(f.Done) / float64(f.Size)
		}
		name := f.Path
		if t.Flags.Has(engine.MultiFile) {
			name = t.Name + "/" + f.Path
		}
		out = append(out, map[string]any{
			"index": i, "name": name, "size": f.Size, "progress": progress, "priority": qbt.FilePriority(f.Priority),
			"is_seed": progress >= 1, "piece_range": []int{0, 0}, "availability": -1,
		})
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func (s *Server) qbtTrackers(w http.ResponseWriter, r *http.Request) {
	t, ok := s.qbtTorrentParam(w, r)
	if !ok {
		return
	}
	request, err := rpc.TrackerMulticall(t.Hash, detail.TrackerColumns...)
	if err != nil {
		qbtFail(w, http.StatusInternalServerError, err.Error())
		return
	}
	rows, err := s.rows(r.Context(), request)
	if err != nil {
		qbtFail(w, http.StatusServiceUnavailable, err.Error())
		return
	}
	out := []map[string]any{}
	count := func(v *uint32) int64 {
		if v == nil {
			return -1
		}
		return int64(*v)
	}
	for tier, tr := range detail.Trackers(rows, s.source.Snapshot().Global, t.Flags.Has(engine.Private)) {
		if strings.HasPrefix(tr.URL, "[") {
			continue // rtorrent's DHT and PeX pseudo-trackers
		}
		// A tracker with scrape numbers has answered.
		success := int64(0)
		if tr.Seeds != nil || tr.Peers != nil {
			success = 1
		}
		out = append(out, map[string]any{
			"url": tr.URL, "status": qbt.TrackerStatus(tr.Enabled, success, int64(tr.Failures)), "tier": tier,
			"num_peers": count(tr.Peers), "num_seeds": count(tr.Seeds), "num_leeches": count(tr.Peers), "num_downloaded": -1, "msg": "",
		})
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

// Categories are labels; ones created through this API without torrents
// are kept in the state file with their save path.
func (st *stateStore) qbtCategories() map[string]string {
	st.mu.Lock()
	defer st.mu.Unlock()
	return maps.Clone(st.data.QbtCategories)
}

func (st *stateStore) setQbtCategory(name, path string, remove bool) error {
	st.mu.Lock()
	defer st.mu.Unlock()
	if st.data.QbtCategories == nil {
		st.data.QbtCategories = map[string]string{}
	}
	if remove {
		delete(st.data.QbtCategories, name)
	} else {
		st.data.QbtCategories[name] = path
	}
	return st.saveLocked()
}

func (s *Server) qbtCategories(w http.ResponseWriter, _ *http.Request) {
	out := map[string]any{}
	add := func(name, path string) {
		out[name] = map[string]any{"name": name, "savePath": path, "download_path": nil}
	}
	for _, row := range s.source.Snapshot().Rows {
		if row.Label != "" {
			add(row.Label, "")
		}
	}
	for name, path := range s.state.qbtCategories() {
		add(name, path)
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func validCategory(name string) bool {
	return strings.TrimSpace(name) != "" && len(name) <= 200 && !strings.ContainsAny(name, "\x00\r\n\\") &&
		!strings.HasPrefix(name, "/") && !strings.HasSuffix(name, "/") && !strings.Contains(name, "//")
}

func (s *Server) qbtCreateCategory(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	name, path := r.FormValue("category"), strings.TrimSpace(r.FormValue("savePath"))
	if name == "" {
		qbtFail(w, http.StatusBadRequest, "Category name is empty")
		return
	}
	if !validCategory(name) || path != "" && !strings.HasPrefix(path, "/") {
		qbtFail(w, http.StatusConflict, "Category name is invalid")
		return
	}
	if err := s.state.setQbtCategory(name, path, false); err != nil {
		qbtFail(w, http.StatusInternalServerError, err.Error())
		return
	}
	s.audit(r, "qbt-create-category", nil, "category", name)
	qbtOK(w)
}

func (s *Server) qbtRemoveCategories(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	for _, name := range strings.Split(r.FormValue("categories"), "\n") {
		if name = strings.TrimSpace(name); name == "" {
			continue
		}
		s.state.setQbtCategory(name, "", true)
		// Torrents in it lose the label, as in qBittorrent.
		var hashes []string
		for _, row := range s.source.Snapshot().Rows {
			if row.Label == name {
				hashes = append(hashes, row.Hash)
			}
		}
		if len(hashes) > 0 {
			s.runCommand(r.Context(), engine.Command{Action: engine.SetLabel, Hashes: hashes})
		}
	}
	qbtOK(w)
}

func (s *Server) qbtTags(w http.ResponseWriter, _ *http.Request) {
	seen := map[string]bool{}
	for _, row := range s.source.Snapshot().Rows {
		for _, tag := range strings.Split(row.Tags, ",") {
			if tag != "" {
				seen[tag] = true
			}
		}
	}
	tags := slices.Sorted(maps.Keys(seen))
	if tags == nil {
		tags = []string{}
	}
	httpx.WriteJSON(w, http.StatusOK, tags)
}

// qbtRun runs one engine command for the hashes parameter.
func (s *Server) qbtRun(w http.ResponseWriter, r *http.Request, command engine.Command, label string) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	hashes := s.qbtHashes(r)
	known := hashes[:0]
	for _, h := range hashes {
		if _, ok := s.source.Torrent(h); ok {
			known = append(known, h)
		}
	}
	if len(known) == 0 {
		qbtOK(w) // qBittorrent ignores unknown hashes
		return
	}
	command.Hashes = known
	s.audit(r, label, known, "api", "qbittorrent")
	if _, status, err := s.runCommand(r.Context(), command); err != nil {
		qbtFail(w, status, err.Error())
		return
	}
	qbtOK(w)
}

func (s *Server) qbtCommand(action engine.Action) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		s.qbtRun(w, r, engine.Command{Action: action}, string(action))
	}
}

func (s *Server) qbtForceStart(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	action := engine.ReturnToQueue
	if strings.EqualFold(r.FormValue("value"), "true") {
		action = engine.ForceStart
	}
	s.qbtRun(w, r, engine.Command{Action: action}, string(action))
}

func (s *Server) qbtQueue(move string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		s.qbtRun(w, r, engine.Command{Action: engine.QueueMove, Move: move}, "queue-"+move)
	}
}

func (s *Server) qbtSetCategory(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	category := r.FormValue("category")
	if category != "" && !validCategory(category) {
		qbtFail(w, http.StatusConflict, "Category name does not exist")
		return
	}
	s.qbtRun(w, r, engine.Command{Action: engine.SetLabel, Label: category}, "set-label")
}

func (s *Server) qbtTagCommand(action engine.Action) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if err := qbtForm(r); err != nil {
			qbtFail(w, http.StatusBadRequest, "Bad Request")
			return
		}
		tags, err := engine.NormalizeTags(qbt.SplitList(r.FormValue("tags"), ","))
		if err != nil || len(tags) == 0 {
			qbtFail(w, http.StatusBadRequest, "Bad Request")
			return
		}
		s.qbtRun(w, r, engine.Command{Action: action, Tags: tags}, string(action))
	}
}

// qbtDeleteTags removes tags from every torrent that has them.
func (s *Server) qbtDeleteTags(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	tags, err := engine.NormalizeTags(qbt.SplitList(r.FormValue("tags"), ","))
	if err != nil || len(tags) == 0 {
		qbtOK(w)
		return
	}
	var hashes []string
	for _, row := range s.source.Snapshot().Rows {
		for _, tag := range tags {
			if qbtHasTag(row.Tags, tag) {
				hashes = append(hashes, row.Hash)
				break
			}
		}
	}
	if len(hashes) > 0 {
		s.audit(r, string(engine.RemoveTags), hashes, "api", "qbittorrent")
		s.runCommand(r.Context(), engine.Command{Action: engine.RemoveTags, Hashes: hashes, Tags: tags})
	}
	qbtOK(w)
}

// qbtShareLimits maps -2 (use global) to inherit, -1 to no limit.
func (s *Server) qbtShareLimits(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	var limits protocol.ShareLimits
	if v, err := strconv.ParseFloat(r.FormValue("ratioLimit"), 64); err == nil && v != -2 {
		limits.Ratio = &v
	}
	minutes := func(name string) *int64 {
		v, err := strconv.ParseInt(r.FormValue(name), 10, 64)
		if err != nil || v == -2 {
			return nil
		}
		return &v
	}
	limits.SeedingMinutes, limits.InactiveMinutes = minutes("seedingTimeLimit"), minutes("inactiveSeedingTimeLimit")
	if limits.Ratio != nil && *limits.Ratio == 0 {
		limits.Ratio = nil
	}
	if err := automation.ValidLimits(limits); err != nil {
		qbtFail(w, http.StatusBadRequest, err.Error())
		return
	}
	s.qbtRun(w, r, engine.Command{Action: engine.SetLimits, Limits: automation.EncodeLimits(limits)}, "set-limits")
}

func (s *Server) qbtFilePrio(w http.ResponseWriter, r *http.Request) {
	t, ok := s.qbtTorrentParam(w, r)
	if !ok {
		return
	}
	priority := map[string]string{"0": "skip", "1": "normal", "6": "high", "7": "high"}[r.FormValue("priority")]
	if priority == "" {
		qbtFail(w, http.StatusBadRequest, "Priority is invalid")
		return
	}
	var indexes []uint32
	for _, id := range qbt.SplitList(r.FormValue("id"), "|") {
		n, err := strconv.ParseUint(id, 10, 32)
		if err != nil {
			qbtFail(w, http.StatusBadRequest, "File IDs must be integers")
			return
		}
		indexes = append(indexes, uint32(n))
	}
	body, _ := json.Marshal(protocol.FilePriority{Indexes: indexes, Priority: priority})
	s.qbtForward(w, r, http.MethodPost, "/api/v1/torrents/"+t.Hash+"/files/priority", body, s.filePriority)
}

// qbtCall runs a native handler with a translated JSON body, as the same
// user: its status, and the per-torrent failures of a BatchResult.
func (s *Server) qbtCall(r *http.Request, method, path string, body []byte, handler http.HandlerFunc) (int, string, []protocol.Failure) {
	inner := httptest.NewRequestWithContext(r.Context(), method, path, bytes.NewReader(body))
	inner.Header.Set("Content-Type", "application/json")
	inner.RemoteAddr, inner.Host = r.RemoteAddr, r.Host
	for _, part := range strings.Split(path, "/") {
		if validHash(strings.ToUpper(part)) {
			inner.SetPathValue("hash", part)
		}
	}
	recorder := httptest.NewRecorder()
	handler(recorder, inner)
	if recorder.Code >= 400 {
		var problem struct{ Error string }
		json.Unmarshal(recorder.Body.Bytes(), &problem)
		return recorder.Code, problem.Error, nil
	}
	var result protocol.BatchResult
	json.Unmarshal(recorder.Body.Bytes(), &result)
	return recorder.Code, "", result.Failed
}

// qbtForward answers a forwarded call in qBittorrent's terms: Ok., or the
// first refusal (a 200 with per-torrent failures is a refusal too).
func (s *Server) qbtForward(w http.ResponseWriter, r *http.Request, method, path string, body []byte, handler http.HandlerFunc) {
	status, message, failed := s.qbtCall(r, method, path, body, handler)
	switch {
	case status >= 400:
		qbtFail(w, status, message)
	case len(failed) > 0:
		qbtFail(w, http.StatusConflict, failed[0].Fault)
	default:
		qbtOK(w)
	}
}

func (s *Server) qbtDelete(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	var known []string
	for _, h := range s.qbtHashes(r) {
		if _, ok := s.source.Torrent(h); ok {
			known = append(known, h)
		}
	}
	if len(known) == 0 {
		qbtOK(w)
		return
	}
	withData := strings.EqualFold(r.FormValue("deleteFiles"), "true")
	body, _ := json.Marshal(protocol.RemoveRequest{Targets: protocol.Targets{Hashes: known}, WithData: withData})
	status, message, failed := s.qbtCall(r, http.MethodPost, "/api/v1/torrents/remove", body, s.remove)
	if status >= 400 && !withData {
		qbtFail(w, status, message)
		return
	}
	if withData && (status >= 400 || len(failed) > 0) {
		// The tools mean "remove it from the client". When its data can't be
		// deleted (none on disk yet, or outside the download roots), remove
		// the torrent anyway and say why the data stayed.
		why := map[string]string{}
		retry := known
		if status < 400 {
			retry = nil
			for _, f := range failed {
				why[strings.ToUpper(f.Hash)], retry = f.Fault, append(retry, strings.ToUpper(f.Hash))
			}
		}
		principal, _ := auth.PrincipalFrom(r.Context())
		for _, h := range retry {
			reason := why[h]
			if reason == "" {
				reason = message
			}
			s.daemon.engine.Record(engine.Warn, h, principal.Name, "Removed through the qBittorrent API; its data wasn't deleted: "+reason)
		}
		body, _ = json.Marshal(protocol.RemoveRequest{Targets: protocol.Targets{Hashes: retry}})
		status, message, failed = s.qbtCall(r, http.MethodPost, "/api/v1/torrents/remove", body, s.remove)
	}
	switch {
	case status >= 400:
		qbtFail(w, status, message)
	case len(failed) > 0:
		qbtFail(w, http.StatusConflict, failed[0].Fault)
	default:
		qbtOK(w)
	}
}

func (s *Server) qbtSetLocation(w http.ResponseWriter, r *http.Request) {
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	location := strings.TrimSpace(r.FormValue("location"))
	if location == "" {
		qbtFail(w, http.StatusBadRequest, "Save path cannot be empty")
		return
	}
	var known []string
	for _, h := range s.qbtHashes(r) {
		if _, ok := s.source.Torrent(h); ok {
			known = append(known, h)
		}
	}
	if len(known) == 0 {
		qbtOK(w)
		return
	}
	body, _ := json.Marshal(protocol.MoveRequest{Targets: protocol.Targets{Hashes: known}, Directory: location})
	s.qbtForward(w, r, http.MethodPost, "/api/v1/torrents/move", body, s.move)
}

// qbtAdd is torrents/add: urls (one per line) and torrents files, with
// savepath, category, tags, paused/stopped and skip_checking.
func (s *Server) qbtAdd(w http.ResponseWriter, r *http.Request) {
	r.Body = http.MaxBytesReader(w, r.Body, maxAddItems*(maxTorrentBytes+1<<10)+1<<20)
	if err := qbtForm(r); err != nil {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	var items []addItem
	for _, line := range strings.Split(r.FormValue("urls"), "\n") {
		line = strings.TrimSpace(line)
		lower := strings.ToLower(line)
		switch {
		case line == "":
		case strings.HasPrefix(lower, "magnet:"):
			items = append(items, addItem{source: line, magnet: line})
		case strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://"):
			items = append(items, addItem{source: line})
		case validHash(strings.ToUpper(line)) || len(line) == 32:
			items = append(items, addItem{source: line, magnet: "magnet:?xt=urn:btih:" + line})
		}
	}
	if r.MultipartForm != nil {
		for _, header := range r.MultipartForm.File["torrents"] {
			file, err := header.Open()
			if err != nil {
				continue
			}
			data, err := io.ReadAll(io.LimitReader(file, maxTorrentBytes+1))
			file.Close()
			item := addItem{source: header.Filename, raw: data}
			if err != nil || len(data) > maxTorrentBytes {
				item.raw, item.fault = nil, "too large"
			}
			items = append(items, item)
		}
	}
	if len(items) == 0 || len(items) > maxAddItems {
		qbtFail(w, http.StatusBadRequest, "Bad Request")
		return
	}
	truth := func(name string) *bool {
		v := r.FormValue(name)
		if v == "" {
			return nil
		}
		b := strings.EqualFold(v, "true")
		return &b
	}
	options := protocol.AddOptions{
		Directory: strings.TrimSpace(r.FormValue("savepath")), Label: r.FormValue("category"),
		Tags: qbt.SplitList(r.FormValue("tags"), ","), SkipHashCheck: truth("skip_checking"),
	}
	if p := truth("stopped"); p != nil {
		start := !*p
		options.Start = &start
	} else if p := truth("paused"); p != nil {
		start := !*p
		options.Start = &start
	}
	if options.Directory == "" && options.Label != "" {
		options.Directory = s.state.qbtCategories()[options.Label]
	}
	if len(options.Tags) == 0 {
		options.Tags = nil
	}
	options, err := validAddOptions(options)
	if err != nil {
		qbtFail(w, http.StatusBadRequest, err.Error())
		return
	}
	result, hashes, err := s.addItems(r.Context(), options, items)
	if err != nil {
		qbtFail(w, http.StatusServiceUnavailable, err.Error())
		return
	}
	s.audit(r, "add", hashes, "items", len(items), "accepted", len(result.Accepted), "api", "qbittorrent")
	s.awaitTorrents(r.Context(), hashes, 3*time.Second)
	duplicate := func(f protocol.AddFailure) bool { return strings.HasPrefix(f.Fault, "already added") }
	if len(result.Accepted) == 0 && !slices.ContainsFunc(result.Failed, duplicate) {
		for _, f := range result.Failed {
			s.log.Info("qBittorrent API: add failed", "source", f.Source, "fault", f.Fault)
		}
		if slices.ContainsFunc(result.Failed, func(f protocol.AddFailure) bool { return strings.HasPrefix(f.Fault, "not a valid .torrent") }) {
			qbtFail(w, http.StatusUnsupportedMediaType, "Fails.")
			return
		}
		qbtText(w, "Fails.")
		return
	}
	qbtOK(w)
}

// awaitTorrents waits, briefly, until the engine knows the added torrents
// with their details: qBittorrent lists a torrent as soon as torrents/add
// returns, and tools may ask straight away.
func (s *Server) awaitTorrents(ctx context.Context, hashes []string, limit time.Duration) {
	deadline := time.Now().Add(limit)
	for _, hash := range hashes {
		for {
			if t, ok := s.source.Torrent(hash); ok && t.Flags.Has(engine.HasStatic) {
				break
			}
			if time.Now().After(deadline) || ctx.Err() != nil {
				return
			}
			s.daemon.engine.Refresh()
			time.Sleep(50 * time.Millisecond)
		}
	}
}
