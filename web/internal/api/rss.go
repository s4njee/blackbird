package api

import (
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"

	"blackbird/web/internal/automation"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/fetch"
	"blackbird/web/internal/httpx"
	feedparser "blackbird/web/internal/rss"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

const maxRSSFeeds = 24
const maxRSSRules = 24
const maxRSSHistory = 250
const maxRSSSeen = 1600
const maxRSSHashes = 5000

var rssID = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)

type seenRSS struct {
	Initialized bool                 `json:"initialized"`
	Checked     *time.Time           `json:"checked,omitempty"`
	Error       string               `json:"error,omitempty"`
	Seen        []string             `json:"seen,omitempty"`
	Retry       map[string]time.Time `json:"retry,omitempty"`
}
type rssData struct {
	Feeds   []protocol.RSSFeed     `json:"feeds"`
	Status  map[string]*seenRSS    `json:"status"`
	Hashes  []string               `json:"hashes,omitempty"`
	History []protocol.RSSActivity `json:"history,omitempty"`
}
type rssState struct {
	mu        sync.Mutex
	path      string
	data      rssData
	wake      chan struct{}
	check     map[string]time.Time
	preview   chan struct{}
	saveError error
}

func openRSS(path string) (*rssState, error) {
	state := &rssState{path: path, wake: make(chan struct{}, 1), check: make(map[string]time.Time), preview: make(chan struct{}, 2)}
	raw, err := os.ReadFile(path)
	if err == nil {
		if json.Unmarshal(raw, &state.data) != nil {
			return nil, errors.New("RSS state file is damaged")
		}
	} else if !errors.Is(err, os.ErrNotExist) {
		return nil, err
	}
	if state.data.Status == nil {
		state.data.Status = make(map[string]*seenRSS)
	}
	return state, nil
}

func (r *rssState) save() (err error) {
	defer func() { r.saveError = err }()
	if err := os.MkdirAll(filepath.Dir(r.path), 0700); err != nil {
		return err
	}
	f, err := os.CreateTemp(filepath.Dir(r.path), ".rss-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if err := errors.Join(json.NewEncoder(f).Encode(r.data), f.Sync(), f.Close()); err != nil {
		return err
	}
	return os.Rename(f.Name(), r.path)
}

func (r *rssState) signal() {
	select {
	case r.wake <- struct{}{}:
	default:
	}
}

func (r *rssState) view() protocol.RSSView {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := protocol.RSSView{RSSSettings: protocol.RSSSettings{Feeds: append([]protocol.RSSFeed{}, r.data.Feeds...)},
		Statuses: []protocol.RSSStatus{}, History: append([]protocol.RSSActivity{}, r.data.History...)}
	for _, feed := range r.data.Feeds {
		item := protocol.RSSStatus{FeedID: feed.ID}
		if st := r.data.Status[feed.ID]; st != nil {
			item.Checked, item.Error, item.Initialized = st.Checked, st.Error, st.Initialized
		}
		if r.saveError != nil {
			item.Error = "RSS state could not be saved. Automatic downloads are waiting for storage to recover."
		}
		out.Statuses = append(out.Statuses, item)
	}
	return out
}

func validRSSName(s string) bool {
	return s != "" && len(s) <= 128 && strings.IndexFunc(s, unicode.IsControl) < 0
}

func (s *Server) validFeed(f protocol.RSSFeed) (protocol.RSSFeed, error) {
	f.Name, f.URL = strings.TrimSpace(f.Name), strings.TrimSpace(f.URL)
	if !validRSSName(f.Name) {
		return f, errors.New("enter a feed name of up to 128 characters")
	}
	if _, err := feedparser.ValidateURL(f.URL); err != nil {
		return f, err
	}
	if f.IntervalMinutes == 0 {
		f.IntervalMinutes = 15
	}
	if f.IntervalMinutes < 5 || f.IntervalMinutes > 1440 {
		return f, errors.New("check interval must be 5–1440 minutes")
	}
	if len(f.Rules) > maxRSSRules {
		return f, fmt.Errorf("a feed can have at most %d rules", maxRSSRules)
	}
	names := map[string]bool{}
	rules := make([]protocol.RSSRule, 0, len(f.Rules))
	for _, rule := range f.Rules {
		rule.Name = strings.TrimSpace(rule.Name)
		if !validRSSName(rule.Name) || names[strings.ToLower(rule.Name)] {
			return f, errors.New("use a unique name for each rule")
		}
		names[strings.ToLower(rule.Name)] = true
		if rule.Match == "" {
			rule.Match = "words"
		}
		opts, err := validAddOptions(protocol.AddOptions{Directory: strings.TrimSpace(rule.Destination), Label: strings.TrimSpace(rule.Label), Tags: rule.Tags})
		if err != nil {
			return f, err
		}
		rule.Destination, rule.Label, rule.Tags = opts.Directory, opts.Label, opts.Tags

		rules = append(rules, rule)
	}
	f.Rules = rules
	_, err := feedparser.Compile(f.Rules)
	return f, err
}

func (s *Server) getRSS(w http.ResponseWriter, _ *http.Request) {
	httpx.WriteJSON(w, http.StatusOK, s.rss.view())
}
func (s *Server) putRSS(w http.ResponseWriter, r *http.Request) {
	var request protocol.RSSSettings
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if len(request.Feeds) > maxRSSFeeds {
		httpx.Error(w, 400, "at most %d subscriptions", maxRSSFeeds)
		return
	}
	ids := map[string]bool{}
	feeds := make([]protocol.RSSFeed, 0, len(request.Feeds))
	for _, draft := range request.Feeds {
		feed, err := s.validFeed(draft)
		if err != nil {
			httpx.Error(w, 400, "%v", err)
			return
		}
		if feed.ID == "" {
			feed.ID = strings.ToLower(rand.Text())
		}
		if !rssID.MatchString(feed.ID) || ids[feed.ID] {
			httpx.Error(w, 400, "invalid or duplicate subscription ID")
			return
		}
		ids[feed.ID] = true
		feeds = append(feeds, feed)
	}
	state := s.rss
	state.mu.Lock()
	before := state.data
	status := make(map[string]*seenRSS)
	for _, f := range feeds {
		if slices.ContainsFunc(before.Feeds, func(old protocol.RSSFeed) bool { return old.ID == f.ID && old.URL == f.URL }) {
			if st := before.Status[f.ID]; st != nil {
				status[f.ID] = st
			}
		}
		if !slices.ContainsFunc(before.Feeds, func(old protocol.RSSFeed) bool { return reflect.DeepEqual(old, f) }) {
			delete(state.check, f.ID)
		}
	}
	for id := range state.check {
		if !ids[id] {
			delete(state.check, id)
		}
	}
	state.data.Feeds, state.data.Status = feeds, status
	err := state.save()
	if err != nil {
		state.data = before
	}
	state.mu.Unlock()
	if err != nil {
		httpx.Error(w, 500, "could not save RSS settings")
		return
	}
	s.audit(r, "rss-settings", nil, "subscriptions", len(feeds))
	state.signal()
	s.getRSS(w, r)
}

func safeRSSFetch(err error, what string) string {
	if errors.Is(err, fetch.ErrBlocked) {
		return "Private-network access is blocked for this " + what + "."
	}
	if errors.Is(err, context.DeadlineExceeded) || strings.Contains(err.Error(), "timed out") {
		return "Fetching the " + what + " timed out."
	}
	if strings.HasPrefix(err.Error(), "the server answered ") {
		parts := strings.Fields(err.Error())
		if len(parts) > 3 && len(parts[3]) == 3 && strings.Trim(parts[3], "0123456789") == "" {
			return "The " + what + " server answered HTTP " + parts[3] + "."
		}
	}
	return "Could not fetch the " + what + ". Check its URL and connectivity."
}

func (s *Server) fetchRSS(ctx context.Context, f protocol.RSSFeed) ([]feedparser.Item, error) {
	client := fetch.New(s.cfg.Fetch.AllowPrivate, 10*time.Second, feedparser.MaxFeedBytes)
	raw, base, err := client.GetResource(ctx, f.URL, "application/rss+xml, application/atom+xml, application/xml, text/xml")
	if err != nil {
		return nil, errors.New(safeRSSFetch(err, "feed"))
	}
	return feedparser.Parse(raw, base)
}

func (s *Server) previewRSS(w http.ResponseWriter, r *http.Request) {
	var draft protocol.RSSFeed
	if !httpx.DecodeJSON(w, r, &draft) {
		return
	}
	f, err := s.validFeed(draft)
	if err != nil {
		httpx.Error(w, 400, "%v", err)
		return
	}
	select {
	case s.rss.preview <- struct{}{}:
		defer func() { <-s.rss.preview }()
	default:
		httpx.Error(w, 429, "another RSS preview is in progress")
		return
	}
	items, err := s.fetchRSS(r.Context(), f)
	if err != nil {
		httpx.Error(w, 502, "%v", err)
		return
	}
	rules, _ := feedparser.Compile(f.Rules)
	httpx.WriteJSON(w, 200, protocol.RSSPreview{Items: feedparser.Preview(items, rules)})
}

func (s *Server) checkRSS(w http.ResponseWriter, r *http.Request) {
	state := s.rss
	id := r.PathValue("id")
	state.mu.Lock()
	if !slices.ContainsFunc(state.data.Feeds, func(f protocol.RSSFeed) bool { return f.ID == id && f.Enabled }) {
		state.mu.Unlock()
		httpx.Error(w, 404, "save and enable this subscription before checking for downloads")
		return
	}
	if s.daemon == nil || s.daemon.engine.Connection().Phase != engine.Connected {
		state.mu.Unlock()
		httpx.Error(w, 503, "connect to rTorrent before checking for downloads")
		return
	}
	if last := state.check[id]; !last.IsZero() && time.Since(last) < 10*time.Second {
		state.mu.Unlock()
		httpx.Error(w, 429, "this subscription was just checked")
		return
	}
	delete(state.check, id)
	if st := state.data.Status[id]; st != nil {
		st.Retry = nil
	}
	state.mu.Unlock()
	state.signal()
	httpx.WriteJSON(w, http.StatusAccepted, struct {
		Queued bool `json:"queued"`
	}{true})
}

func (r *rssState) due(now time.Time) []protocol.RSSFeed {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.saveError != nil && r.save() != nil {
		return nil
	}
	var result []protocol.RSSFeed
	for _, f := range r.data.Feeds {
		if f.Enabled && now.Sub(r.check[f.ID]) >= time.Duration(f.IntervalMinutes)*time.Minute {
			result = append(result, f)
			r.check[f.ID] = now
		}
	}
	return result
}

func (s *Server) runRSS(ctx context.Context) {
	tick := time.NewTicker(30 * time.Second)
	defer tick.Stop()
	for {
		if s.daemon.engine.Connection().Phase == engine.Connected {
			for _, f := range s.rss.due(time.Now()) {
				if ctx.Err() != nil {
					return
				}
				s.pollRSS(ctx, f)
			}
		}
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		case <-s.rss.wake:
		}
	}
}

func (r *rssState) current(feed protocol.RSSFeed) (*seenRSS, bool) {
	// Caller holds mu. Ignore stale in-flight work after an edit or disable.
	if !slices.ContainsFunc(r.data.Feeds, func(f protocol.RSSFeed) bool { return reflect.DeepEqual(f, feed) && f.Enabled }) {
		return nil, false
	}
	st := r.data.Status[feed.ID]
	if st == nil {
		st = &seenRSS{}
		r.data.Status[feed.ID] = st
	}
	return st, true
}

func rememberRSS(values []string, value string, limit int) []string {
	if !slices.Contains(values, value) {
		values = append(values, value)
	}
	if len(values) > limit {
		values = append([]string(nil), values[len(values)-limit:]...)
	}
	return values
}

func (s *Server) pollRSS(ctx context.Context, feed protocol.RSSFeed) {
	items, err := s.fetchRSS(ctx, feed)
	state := s.rss
	now := time.Now().UTC()
	state.mu.Lock()
	st, ok := state.current(feed)
	if !ok {
		state.mu.Unlock()
		return
	}
	previous := st.Error
	st.Checked = &now
	if err != nil {
		failure := err.Error()
		st.Error = failure
		state.save()
		state.mu.Unlock()
		if failure != previous {
			s.log.Warn("automation RSS feed check failed", "reason", failure)
		}
		return
	}
	st.Error = ""
	live := make(map[string]bool, len(items))
	for _, item := range items {
		live[item.Key] = true
	}
	for k := range st.Retry {
		if !live[k] {
			delete(st.Retry, k)
		}
	}
	if !st.Initialized && !feed.IncludeExisting {
		for _, item := range items {
			st.Seen = rememberRSS(st.Seen, item.Key, maxRSSSeen)
		}
		st.Initialized = true
		state.save()
		state.mu.Unlock()
		return
	}
	st.Initialized = true
	state.save()
	state.mu.Unlock()
	rules, _ := feedparser.Compile(feed.Rules)
	attempts := 0
	// Feed order is normally newest first. Add older matches first.
	for i := len(items) - 1; i >= 0 && ctx.Err() == nil; i-- {
		item := items[i]
		state.mu.Lock()
		st, ok := state.current(feed)
		if !ok || state.saveError != nil {
			state.mu.Unlock()
			return
		}
		if slices.Contains(st.Seen, item.Key) || now.Before(st.Retry[item.Key]) {
			state.mu.Unlock()
			continue
		}
		rule, matched := feedparser.Match(item.Title, rules)
		if !matched {
			st.Seen = rememberRSS(st.Seen, item.Key, maxRSSSeen)
			state.mu.Unlock()
			continue
		}
		state.mu.Unlock()
		if attempts >= feedparser.MaxAutoAdds {
			continue
		}
		attempts++
		s.importRSSItem(ctx, feed, rule, item)
	}
	state.mu.Lock()
	state.save()
	state.mu.Unlock()
}

func (s *Server) importRSSItem(ctx context.Context, feed protocol.RSSFeed, rule protocol.RSSRule, item feedparser.Item) {
	event := protocol.RSSActivity{At: time.Now().UTC(), FeedID: feed.ID, Feed: feed.Name, Title: item.Title, Rule: rule.Name}
	add := addItem{source: item.Title}
	switch {
	case item.Link == "":
		event.Status, event.Message = "skipped", "The entry has no torrent attachment or magnet link."
	case strings.HasPrefix(item.Link, "magnet:"):
		info, err := torrentfile.ParseMagnet(item.Link)
		if err != nil {
			event.Status, event.Message = "skipped", "The magnet link is invalid."
		} else {
			add.magnet, event.Hash = item.Link, info.Hash
		}
	default:
		client := fetch.New(s.cfg.Fetch.AllowPrivate, fetch.DefaultTimeout, maxTorrentBytes)
		data, err := client.Get(ctx, item.Link)
		if err != nil {
			event.Status, event.Message = "failed", safeRSSFetch(err, "torrent attachment")
		} else {
			info, err := torrentfile.Parse(data)
			if err != nil {
				event.Status, event.Message = "skipped", "The attachment did not contain a valid .torrent file."
			} else {
				add.raw, event.Hash = data, info.Hash
			}
		}
	}
	state := s.rss
	state.mu.Lock()
	// Hold the config lock through the short daemon command, not the HTTP fetch.
	st, ok := state.current(feed)
	if !ok || state.saveError != nil || ctx.Err() != nil {
		state.mu.Unlock()
		return
	}
	if event.Status == "" {
		if slices.Contains(state.data.Hashes, event.Hash) {
			event.Status, event.Message = "duplicate", "An RSS subscription already processed this torrent."
		} else {
			opts := protocol.AddOptions{Directory: rule.Destination, Label: rule.Label, Tags: rule.Tags, Start: &rule.Start}
			command, cancel := context.WithTimeout(ctx, 15*time.Second)
			result, _, err := s.addPlacedItems(command, opts, []addItem{add}, nil, true)
			cancel()
			switch {
			case err == nil && len(result.Accepted) > 0:
				event.Status, event.Message = "added", "Sent to rTorrent through the normal add and queue path."
			case err == nil && len(result.Failed) > 0 && strings.HasPrefix(result.Failed[0].Fault, "already added"):
				event.Status, event.Message = "duplicate", "This torrent is already in rTorrent."
			default:
				event.Status, event.Message = "failed", "rTorrent did not confirm the add. Check the connection or torrent log. Blackbird will retry."
			}
		}
	}

	if event.Status != "failed" {
		delete(st.Retry, item.Key)
		st.Seen = rememberRSS(st.Seen, item.Key, maxRSSSeen)
	} else {
		if st.Retry == nil {
			st.Retry = make(map[string]time.Time)
		}
		// Skip at least the next interval so old broken attachments cannot
		// starve newer releases on a busy feed.
		st.Retry[item.Key] = time.Now().Add(time.Duration(feed.IntervalMinutes*2) * time.Minute)
	}
	if event.Status == "added" || event.Status == "duplicate" {
		state.data.Hashes = rememberRSS(state.data.Hashes, event.Hash, maxRSSHashes)
	}
	history := state.data.History
	if at := slices.IndexFunc(history, func(prev protocol.RSSActivity) bool {
		return prev.FeedID == event.FeedID && prev.Title == event.Title && prev.Status == event.Status && prev.Hash == event.Hash
	}); at >= 0 {
		history = slices.Delete(history, at, at+1)
	}
	state.data.History = slices.Insert(history, 0, event)
	if len(state.data.History) > maxRSSHistory {
		state.data.History = state.data.History[:maxRSSHistory]
	}
	state.save()
	state.mu.Unlock()
	level := engine.Info
	if event.Status == "failed" || event.Status == "skipped" {
		level = engine.Warn
	}
	s.daemon.engine.Record(level, event.Hash, automation.User, fmt.Sprintf("RSS · %s · %s — %s", event.Status, event.Title, event.Message))
	journalLevel := slog.LevelInfo
	if level == engine.Warn {
		journalLevel = slog.LevelWarn
	}
	s.log.Log(ctx, journalLevel, "automation RSS outcome", "reason", event.Status+" · "+event.Title+" — "+event.Message)
}
