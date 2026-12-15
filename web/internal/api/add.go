package api

import (
	"context"
	"errors"
	"fmt"
	"io"
	"mime"
	"net/http"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/fetch"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

const (
	maxTorrentBytes = fetch.DefaultMaxBytes
	maxAddItems     = 100
	queuePosition   = "rstorrent.qpos"
)

// addItem is one .torrent file, magnet link or URL from an add request.
type addItem struct {
	source string // what the user sent: a file name or the link itself
	raw    []byte // .torrent contents, for files and fetched URLs
	magnet string
	info   *torrentfile.Torrent
	hash   string
	fault  string
	// directory is where it loads; moveTo, when set, is where rtorrent moves it once finished (E31.3).
	directory, moveTo string
}

func (s *Server) add(w http.ResponseWriter, r *http.Request) {
	options, items, ok := s.readAdd(w, r)
	if !ok {
		return
	}
	options, err := validAddOptions(options)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	result, hashes, err := s.addItems(r.Context(), options, items)
	if err != nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", err)
		return
	}
	s.audit(r, "add", hashes, "items", len(items), "accepted", len(result.Accepted))
	httpx.WriteJSON(w, http.StatusOK, result)
}

// validAddOptions checks and normalises an add request's options.
func validAddOptions(options protocol.AddOptions) (protocol.AddOptions, error) {
	if options.Sequential != nil && *options.Sequential {
		return options, errors.New("rtorrent has no sequential download mode")
	}
	if options.Directory != "" && (!filepath.IsAbs(options.Directory) || strings.ContainsAny(options.Directory, "\x00\n\r")) {
		return options, errors.New("directory must be an absolute path")
	}
	if strings.ContainsAny(options.Label, "\x00\n\r") {
		return options, errors.New("the label has control characters")
	}
	if options.Tags != nil {
		tags, err := engine.NormalizeTags(options.Tags)
		if err != nil {
			return options, err
		}
		options.Tags = tags
	}
	return options, nil
}

// addItems loads items into rtorrent; the REST add and watched folders use it.
// The error is set only when rtorrent can't be reached; per-item problems are in the result.
func (s *Server) addItems(ctx context.Context, options protocol.AddOptions, items []addItem) (protocol.AddResult, []string, error) {
	return s.addPlacedItems(ctx, options, items, nil, false)
}

func (s *Server) addPlacedItems(ctx context.Context, options protocol.AddOptions, items []addItem, override *placement, watch bool) (protocol.AddResult, []string, error) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return protocol.AddResult{}, nil, s.daemon.check(err)
	}

	place := s.placementFor(ctx, options)
	if override != nil {
		place = *override
	}
	s.prepareItems(ctx, items, place.resumeDir(), options)
	result := protocol.AddResult{Accepted: []string{}, Failed: []protocol.AddFailure{}}
	var calls []rpc.Call
	var callers []int
	var hashes []string
	seen := map[string]int{}
	queueStart := s.daemon.engine.QueueStarts()
	for i := range items {
		item := &items[i]
		if item.fault == "" && item.hash != "" {
			if existing, ok := s.source.Torrent(item.hash); ok {
				item.fault = "already added as " + existing.Name
				if options.MergeTrackers != nil && *options.MergeTrackers {
					if added := s.mergeTrackers(ctx, client, existing.Hash, existing.TrackerURLs, item); added > 0 {
						item.fault = fmt.Sprintf("already added as %s; added %d new trackers", existing.Name, added)
					}
				}
			} else if first, dup := seen[item.hash]; dup {
				item.fault = "the same torrent as " + items[first].source
			} else {
				seen[item.hash] = i
			}
		}
		if item.fault != "" {
			continue
		}
		item.directory, item.moveTo = s.forItem(place, item)
		calls = append(calls, s.loadCall(item, options, queueStart))
		callers = append(callers, i)
		if item.hash != "" {
			hashes = append(hashes, item.hash)
		}
	}
	if place.incomplete != "" && len(calls) > 0 {
		// The move to the final folder is rtorrent's rule; make sure it's there.
		if err := s.ensureMoveRule(ctx); err != nil {
			if override != nil {
				return protocol.AddResult{}, nil, fmt.Errorf("set up move on completion: %w", err)
			}
			s.log.Warn("move-on-complete rule", "error", err)
		}
	}
	if len(calls) > 0 {
		replies, err := client.Bulk(ctx, calls)
		s.daemon.check(err)
		for j, i := range callers {
			switch {
			case j < len(replies) && replies[j].Fault != nil:
				items[i].fault = "rtorrent refused it: " + replies[j].Fault.Message
			case j >= len(replies):
				items[i].fault = fmt.Sprintf("rtorrent did not answer: %v", err)
			}
		}
		if err := s.confirmAdded(ctx, client, items); err != nil && watch {
			return protocol.AddResult{}, nil, fmt.Errorf("could not confirm the torrent in rtorrent: %w", err)
		}
		s.daemon.engine.Refresh()
	}
	for _, item := range items {
		if item.fault != "" {
			result.Failed = append(result.Failed, protocol.AddFailure{Source: item.source, Fault: item.fault})
		} else {
			result.Accepted = append(result.Accepted, item.source)
			if item.moveTo != "" && item.hash != "" {
				s.rememberIncomplete(ctx, item.hash, item.directory, item.moveTo)
			}
		}
	}
	return result, hashes, nil
}

// readAdd accepts JSON AddLinks or multipart with repeated "files" parts
// and one JSON "options" part.
func (s *Server) readAdd(w http.ResponseWriter, r *http.Request) (protocol.AddOptions, []addItem, bool) {
	var options protocol.AddOptions
	if s.daemon == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return options, nil, false
	}
	media, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	if media != "multipart/form-data" {
		var links protocol.AddLinks
		if !httpx.DecodeJSON(w, r, &links) {
			return options, nil, false
		}
		if len(links.URIs) == 0 || len(links.URIs) > maxAddItems {
			httpx.Error(w, http.StatusBadRequest, "send 1 to %d links", maxAddItems)
			return options, nil, false
		}
		var items []addItem
		for i, uri := range links.URIs {
			uri = strings.TrimSpace(uri)
			if uri == "" {
				continue
			}
			item := addItem{source: uri}
			lower := strings.ToLower(uri)
			switch {
			case strings.HasPrefix(lower, "magnet:"):
				item.magnet = uri
			case strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://"):
			default:
				item.fault = fmt.Sprintf("line %d: not a magnet link or http(s) URL", i+1)
			}
			items = append(items, item)
		}
		if len(items) == 0 {
			httpx.Error(w, http.StatusBadRequest, "no links to add")
			return options, nil, false
		}
		return links.Options, items, true
	}

	r.Body = http.MaxBytesReader(w, r.Body, maxAddItems*(maxTorrentBytes+1<<10)+1<<20)
	reader, err := r.MultipartReader()
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "invalid multipart body")
		return options, nil, false
	}
	var items []addItem
	for {
		part, err := reader.NextPart()
		if errors.Is(err, io.EOF) {
			break
		}
		var tooLarge *http.MaxBytesError
		if errors.As(err, &tooLarge) {
			httpx.Error(w, http.StatusRequestEntityTooLarge, "the upload is too large")
			return options, nil, false
		}
		if err != nil {
			httpx.Error(w, http.StatusBadRequest, "invalid multipart body")
			return options, nil, false
		}
		switch part.FormName() {
		case "options":
			data, err := io.ReadAll(io.LimitReader(part, httpx.MaxJSONBody))
			if err != nil || httpx.Unmarshal(data, &options) != nil {
				httpx.Error(w, http.StatusBadRequest, "the options part must be AddOptions JSON")
				return options, nil, false
			}
		case "files":
			if len(items) == maxAddItems {
				httpx.Error(w, http.StatusBadRequest, "send at most %d files", maxAddItems)
				return options, nil, false
			}
			name := part.FileName()
			if name == "" {
				name = "file " + strconv.Itoa(len(items)+1)
			}
			data, err := io.ReadAll(io.LimitReader(part, maxTorrentBytes+1))
			item := addItem{source: name, raw: data}
			switch {
			case err != nil:
				httpx.Error(w, http.StatusBadRequest, "could not read %s", name)
				return options, nil, false
			case len(data) > maxTorrentBytes:
				item.raw, item.fault = nil, fmt.Sprintf("larger than %d MiB", maxTorrentBytes>>20)
				io.Copy(io.Discard, part)
			}
			items = append(items, item)
		default:
			httpx.Error(w, http.StatusBadRequest, "unexpected form field %q", part.FormName())
			return options, nil, false
		}
	}
	if len(items) == 0 {
		httpx.Error(w, http.StatusBadRequest, "no files to add")
		return options, nil, false
	}
	return options, items, true
}

// prepareItems fetches URLs (four at a time), parses torrents and magnets,
// and applies skip-hash-check.
func (s *Server) prepareItems(ctx context.Context, items []addItem, directory string, options protocol.AddOptions) {
	fetcher := fetch.New(s.cfg.Fetch.AllowPrivate, fetch.DefaultTimeout, maxTorrentBytes)
	slots := make(chan struct{}, 4)
	var wg sync.WaitGroup
	for i := range items {
		item := &items[i]
		if item.fault != "" || item.raw != nil || item.magnet != "" {
			continue
		}
		wg.Add(1)
		go func() {
			defer wg.Done()
			slots <- struct{}{}
			defer func() { <-slots }()
			data, err := fetcher.Get(ctx, item.source)
			if err != nil {
				item.fault = err.Error()
				return
			}
			item.raw = data
		}()
	}
	wg.Wait()

	skip := options.SkipHashCheck != nil && *options.SkipHashCheck
	for i := range items {
		item := &items[i]
		switch {
		case item.fault != "":
		case item.magnet != "":
			magnet, err := torrentfile.ParseMagnet(item.magnet)
			if err != nil {
				item.fault = err.Error()
			} else if skip {
				item.fault = "skip hash check needs a .torrent file, not a magnet link"
			} else {
				item.hash = magnet.Hash
			}
		default:
			info, err := torrentfile.Parse(item.raw)
			if err != nil {
				item.fault = "not a valid .torrent file: " + err.Error()
				continue
			}
			item.info, item.hash = &info, info.Hash
			if skip {
				item.raw, err = s.fastResume(info, directory)
				if err != nil {
					item.fault = "skip hash check: " + err.Error()
				}
			}
		}
	}
}

// fastResume adds resume data when the files already exist in a download
// root the server can see.
func (s *Server) fastResume(info torrentfile.Torrent, directory string) ([]byte, error) {
	if directory == "" {
		return nil, errors.New("choose a destination directory")
	}
	resolved, _, err := s.roots.Resolve(directory)
	if err != nil {
		return nil, err
	}
	return info.WithFastResume(resolved)
}

func (s *Server) loadCall(item *addItem, options protocol.AddOptions, queueStart bool) rpc.Call {
	load := []rpc.LoadOption{rpc.LoadCustom("addtime", strconv.FormatInt(time.Now().Unix(), 10))}
	if item.directory != "" {
		load = append(load, rpc.LoadDirectory(item.directory))
	}
	if item.moveTo != "" {
		load = append(load, rpc.LoadCustom("rstorrent.move_to", item.moveTo))
	}
	if options.Label != "" {
		load = append(load, rpc.LoadLabel(options.Label))
	}
	if len(options.Tags) > 0 {
		load = append(load, rpc.LoadCustom(engine.TagsKey, engine.JoinTags(options.Tags)))
	}
	if options.TopOfQueue != nil && *options.TopOfQueue {
		// Position 0 sorts first; the queue renumbers positions afterwards.
		load = append(load, rpc.LoadCustom(queuePosition, "0"))
	}
	start := options.Start == nil || *options.Start
	if start && s.daemon != nil && s.daemon.engine.TransferMode(time.Now()).Blocks(false) {
		start = false
		load = append(load, rpc.LoadCustom(engine.ScheduleHoldKey, "1"))
	} else if start && queueStart {
		start = false
		load = append(load, rpc.LoadCustom(engine.QueueWaitingKey, "1"))
	}
	if item.magnet != "" {
		return rpc.LoadURI(item.magnet, start, load...)
	}
	return rpc.LoadRaw(item.raw, start, load...)
}

// mergeTrackers inserts the item's trackers that the existing torrent lacks.
func (s *Server) mergeTrackers(ctx context.Context, client *rpc.Client, hash, existing string, item *addItem) int {
	var trackers []string
	switch {
	case item.info != nil:
		trackers = item.info.Trackers
	case item.magnet != "":
		magnet, _ := torrentfile.ParseMagnet(item.magnet)
		trackers = magnet.Trackers
	}
	have := map[string]bool{}
	for _, url := range strings.Split(existing, "|") {
		have[url] = true
	}
	var calls []rpc.Call
	for _, url := range trackers {
		if !have[url] {
			have[url] = true
			calls = append(calls, rpc.Call{Method: "d.tracker.insert", Params: []any{hash, int64(0), url}})
		}
	}
	if len(calls) == 0 {
		return 0
	}
	replies, err := client.Bulk(ctx, calls)
	s.daemon.check(err)
	added := 0
	for _, reply := range replies {
		if reply.Fault == nil {
			added++
		}
	}
	return added
}

// confirmAdded checks that rtorrent really created each loaded torrent whose
// hash is known. A successful load reply can precede insertion into the
// daemon's inventory. Retry only missing hashes for a short bounded window.
// A load that failed asynchronously still answers 0 and explains why in
// rtorrent's log. URL loads with no known hash cannot be confirmed here.
func (s *Server) confirmAdded(ctx context.Context, client *rpc.Client, items []addItem) error {
	pending := make([]int, 0, len(items))
	for i, item := range items {
		if item.fault == "" && item.hash != "" {
			pending = append(pending, i)
		}
	}
	for _, delay := range []time.Duration{
		0, 20 * time.Millisecond, 50 * time.Millisecond, 100 * time.Millisecond, 200 * time.Millisecond, 350 * time.Millisecond,
	} {
		if len(pending) == 0 {
			return nil
		}
		if delay > 0 {
			wait := time.NewTimer(delay)
			select {
			case <-wait.C:
			case <-ctx.Done():
				wait.Stop()
				return ctx.Err()
			}
		}
		calls := make([]rpc.Call, len(pending))
		for i, owner := range pending {
			calls[i] = rpc.Call{Method: "d.hash", Params: []any{items[owner].hash}}
		}
		results, err := client.Batch(ctx, calls, nil)
		if err != nil {
			return err
		}
		retry := pending[:0]
		for i, result := range results {
			if result.Fault != nil {
				retry = append(retry, pending[i])
			}
		}
		pending = retry
	}
	for _, owner := range pending {
		item := &items[owner]
		if item.magnet != "" {
			item.fault = "rtorrent didn't add it: a magnet link needs DHT, or a tracker in the link (rtorrent's log has the reason)"
		} else {
			item.fault = "rtorrent didn't add it (rtorrent's log has the reason)"
		}
	}
	return nil
}
