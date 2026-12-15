package api

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/extract"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
	"blackbird/web/protocol"
)

type extractOptions struct {
	Enabled   bool     `json:"enabled"`
	Directory string   `json:"directory"`
	Labels    []string `json:"labels"`
	ByLabel   bool     `json:"byLabel"`
	ByTorrent bool     `json:"byTorrent"`
}

type extractJob struct {
	ID        string   `json:"id"`
	Hash      string   `json:"hash"`
	Name      string   `json:"name"`
	Indexes   []int    `json:"indexes,omitempty"`
	State     string   `json:"state"`
	Message   string   `json:"message,omitempty"`
	Outputs   []string `json:"outputs,omitempty"`
	Updated   int64    `json:"updated"`
	WaitSince int64    `json:"waitSince,omitempty"`
	Auto      bool     `json:"auto,omitempty"`
}

type extractState struct {
	Options extractOptions        `json:"options"`
	Since   int64                 `json:"since"`
	Jobs    map[string]extractJob `json:"jobs"`
}

type extraction struct {
	mu   sync.Mutex
	path string
	data extractState
	wake chan struct{}
}

func openExtraction(path string) (*extraction, error) {
	e := &extraction{path: path, wake: make(chan struct{}, 1)}
	raw, err := os.ReadFile(path)
	switch {
	case err == nil:
		if err := json.Unmarshal(raw, &e.data); err != nil {
			return nil, fmt.Errorf("read AutoExtract state: %w", err)
		}
	case !errors.Is(err, os.ErrNotExist):
		return nil, err
	}
	if e.data.Jobs == nil {
		e.data.Jobs = make(map[string]extractJob)
		e.data.Options.ByTorrent = true
	}
	for id, job := range e.data.Jobs {
		if job.State == "running" {
			job.State = "queued"
			e.data.Jobs[id] = job
		}
	}
	return e, nil
}

func (e *extraction) save() error {
	raw, err := json.Marshal(e.data)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(e.path), 0o700); err != nil {
		return err
	}
	f, err := os.CreateTemp(filepath.Dir(e.path), ".extract-state-")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	_, writeErr := f.Write(raw)
	if err := errors.Join(writeErr, f.Close()); err != nil {
		return err
	}
	return os.Rename(f.Name(), e.path)
}

func (e *extraction) signal() {
	select {
	case e.wake <- struct{}{}:
	default:
	}
}

func (s *Server) getExtraction(w http.ResponseWriter, _ *http.Request) {
	e := s.extract
	e.mu.Lock()
	options := e.data.Options
	jobs := make([]extractJob, 0, len(e.data.Jobs))
	for _, job := range e.data.Jobs {
		if job.State != "skipped" {
			jobs = append(jobs, job)
		}
	}
	e.mu.Unlock()
	slices.SortFunc(jobs, func(a, b extractJob) int {
		if a.Updated != b.Updated {
			if a.Updated > b.Updated {
				return -1
			}
			return 1
		}
		return strings.Compare(a.ID, b.ID)
	})
	zip, rar := extract.Available()
	httpx.WriteJSON(w, 200, struct {
		Options extractOptions `json:"options"`
		Jobs    []extractJob   `json:"jobs"`
		ZIP     bool           `json:"zip"`
		RAR     bool           `json:"rar"`
	}{options, jobs[:min(len(jobs), 200)], zip, rar})
}

func (s *Server) putExtraction(w http.ResponseWriter, r *http.Request) {
	var options extractOptions
	if !httpx.DecodeJSON(w, r, &options) {
		return
	}
	options.Directory = strings.TrimSpace(options.Directory)
	if options.Enabled || options.Directory != "" {
		path, _, err := s.roots.Resolve(options.Directory)
		if err == nil {
			var info os.FileInfo
			info, err = os.Stat(path)
			if err == nil && !info.IsDir() {
				err = errors.New("the output path is not a folder")
			}
		}
		if err != nil {
			httpx.Error(w, 400, "output folder: %v", err)
			return
		}
		options.Directory = path
	}
	for i, label := range options.Labels {
		options.Labels[i] = strings.TrimSpace(label)
	}
	options.Labels = slices.DeleteFunc(options.Labels, func(label string) bool { return label == "" })
	e := s.extract
	e.mu.Lock()
	previous, since := e.data.Options, e.data.Since
	if options.Enabled && !previous.Enabled {
		e.data.Since = time.Now().Unix()
	}
	e.data.Options = options
	err := e.save()
	if err != nil {
		e.data.Options, e.data.Since = previous, since
	}
	e.mu.Unlock()
	if err != nil {
		httpx.Error(w, 500, "save AutoExtract settings: %v", err)
		return
	}
	s.audit(r, "autoextract-settings", nil)
	e.signal()
	s.getExtraction(w, r)
}

func (s *Server) requestExtraction(w http.ResponseWriter, r *http.Request) {
	var request struct {
		Indexes []int `json:"indexes"`
	}
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if len(request.Indexes) > 100 || slices.ContainsFunc(request.Indexes, func(i int) bool { return i < 0 }) {
		httpx.Error(w, 400, "choose up to 100 valid file indexes")
		return
	}
	row, ok := s.source.Torrent(strings.ToUpper(r.PathValue("hash")))
	if !ok {
		httpx.Error(w, 404, "torrent not found")
		return
	}
	if !row.Flags.Has(engine.Complete) {
		httpx.Error(w, 409, "finish the torrent before extracting its archives")
		return
	}
	slices.Sort(request.Indexes)
	indexes := slices.Compact(request.Indexes)
	id := row.Hash + ":manual"
	if len(indexes) > 0 {
		for _, i := range indexes {
			id += "." + strconv.Itoa(i)
		}
	}
	s.enqueueExtraction(w, r, extractJob{ID: id, Hash: row.Hash, Name: row.Name, Indexes: indexes})
}

func (s *Server) retryExtraction(w http.ResponseWriter, r *http.Request) {
	e := s.extract
	e.mu.Lock()
	job, ok := e.data.Jobs[r.PathValue("id")]
	e.mu.Unlock()
	if !ok {
		httpx.Error(w, 404, "extraction job not found")
		return
	}
	job.Auto = false
	s.enqueueExtraction(w, r, job)
}

func (s *Server) enqueueExtraction(w http.ResponseWriter, r *http.Request, job extractJob) {
	e := s.extract
	e.mu.Lock()
	if e.data.Options.Directory == "" {
		e.mu.Unlock()
		httpx.Error(w, 409, "choose an output folder in Settings > AutoExtract")
		return
	}
	old, exists := e.data.Jobs[job.ID]
	if exists && (old.State == "queued" || old.State == "running" || old.State == "waiting") {
		e.mu.Unlock()
		httpx.WriteJSON(w, 202, old)
		return
	}
	job.State, job.Message, job.Outputs, job.Updated = "queued", "", nil, time.Now().Unix()
	job.WaitSince = 0
	e.data.Jobs[job.ID] = job
	err := e.save()
	if err != nil {
		if exists {
			e.data.Jobs[job.ID] = old
		} else {
			delete(e.data.Jobs, job.ID)
		}
	}
	e.mu.Unlock()
	if err != nil {
		httpx.Error(w, 500, "save extraction job: %v", err)
		return
	}
	s.audit(r, "extract", []string{job.Hash})
	e.signal()
	httpx.WriteJSON(w, 202, job)
}

func (s *Server) scanExtractions(ctx context.Context) error {
	e := s.extract
	e.mu.Lock()
	options, since := e.data.Options, e.data.Since
	e.mu.Unlock()
	if !options.Enabled {
		return nil
	}
	request, err := rpc.DownloadMulticall("complete", rpc.DownloadHash, rpc.DownloadName, rpc.DownloadCustom1, rpc.DownloadTimestampFinished)
	if err != nil {
		return err
	}
	rows, err := s.rows(ctx, request)
	if err != nil {
		return err
	}
	e.mu.Lock()
	defer e.mu.Unlock()
	if !e.data.Options.Enabled || since != e.data.Since {
		return nil
	}
	changed := false
	for _, row := range rows {
		hash, _ := row[0].String()
		name, _ := row[1].String()
		label, _ := row[2].String()
		finished, _ := row[3].Int()
		if finished <= since || len(options.Labels) > 0 && !slices.Contains(options.Labels, label) {
			continue
		}
		hash = strings.ToUpper(hash)
		id := hash + ":auto:" + strconv.FormatInt(finished, 10)
		if _, ok := e.data.Jobs[id]; !ok {
			e.data.Jobs[id] = extractJob{ID: id, Hash: hash, Name: name, State: "queued", Auto: true, Updated: time.Now().Unix()}
			changed = true
		}
	}
	if changed {
		return e.save()
	}
	return nil
}

func (s *Server) runExtraction(ctx context.Context) {
	ticker := time.NewTicker(5 * time.Second)
	defer ticker.Stop()
	var nextScan time.Time
	for ctx.Err() == nil {
		if s.daemon.engine.Connection().Phase == engine.Connected {
			if !time.Now().Before(nextScan) {
				if err := s.scanExtractions(ctx); err != nil && ctx.Err() == nil {
					s.log.Warn("AutoExtract scan", "error", err)
				}
				nextScan = time.Now().Add(5 * time.Second)
			}
			if s.processExtraction(ctx) {
				continue
			}
		}
		select {
		case <-ctx.Done():
		case <-ticker.C:
		case <-s.extract.wake:
			nextScan = time.Time{}
		}
	}
}

var (
	errExtractWaiting = errors.New("waiting for the torrent's final move")
	errNoArchives     = errors.New("no completed ZIP or RAR archives in the selection")
)

func (s *Server) processExtraction(ctx context.Context) bool {
	e := s.extract
	e.mu.Lock()
	now := time.Now().Unix()
	var job extractJob
	for _, candidate := range e.data.Jobs {
		if candidate.Auto && !e.data.Options.Enabled {
			continue
		}
		if candidate.State != "queued" && (candidate.State != "waiting" || now-candidate.Updated < 5) {
			continue
		}
		if job.ID == "" || candidate.Updated < job.Updated || candidate.Updated == job.Updated && candidate.ID < job.ID {
			job = candidate
		}
	}
	if job.ID == "" {
		e.mu.Unlock()
		return false
	}
	options := e.data.Options
	job.State, job.Message, job.Updated = "running", "Extracting archives", now
	e.data.Jobs[job.ID] = job
	e.mu.Unlock()
	run, cancel := context.WithTimeout(ctx, 2*time.Hour)
	outputs, err := s.extractTorrent(run, options, job)
	cancel()
	job.Updated, job.Outputs, job.State, job.Message = time.Now().Unix(), outputs, "done", ""
	if err != nil {
		job.Message = err.Error()
		switch {
		case ctx.Err() != nil:
			job.State = "queued"
		case errors.Is(err, errExtractWaiting):
			job.State = "waiting"
			if job.WaitSince == 0 {
				job.WaitSince = job.Updated
			} else if job.Updated-job.WaitSince >= int64((5*time.Minute)/time.Second) {
				job.State, job.Message = "failed", "the final move is still pending. Check Move data or the torrent's log, then retry"
			}
		case job.Auto && errors.Is(err, errNoArchives):
			job.State = "skipped"
		default:
			job.State = "failed"
		}
	}
	e.mu.Lock()
	e.data.Jobs[job.ID] = job
	saveErr := e.save()
	e.mu.Unlock()
	if saveErr != nil {
		s.log.Warn("save AutoExtract job", "error", saveErr)
	}
	if job.State == "done" || job.State == "failed" {
		level, message := "info", fmt.Sprintf("AutoExtract · %s — extracted %d archive(s).", job.Name, len(outputs))
		if job.State == "failed" {
			level, message = "error", "AutoExtract · "+job.Name+" — "+job.Message
		}
		s.journal.Append(protocol.SystemLogEntry{Source: "automation", Level: level, Hash: job.Hash, JobID: job.ID, Summary: "AutoExtract job outcome", Message: message})
	}
	switch job.State {
	case "done":
		s.daemon.engine.Record(engine.Info, job.Hash, "autoextract", fmt.Sprintf("Extracted %d archive(s).", len(outputs)))
	case "failed":
		s.daemon.engine.Record(engine.Warn, job.Hash, "autoextract", "Extraction failed: "+job.Message)
	}
	return true
}

func (s *Server) extractTorrent(ctx context.Context, options extractOptions, job extractJob) ([]string, error) {
	row, ok := s.source.Torrent(job.Hash)
	if !ok || !row.Flags.Has(engine.HasStatic) {
		return nil, errors.New("the torrent's files are not available")
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return nil, err
	}
	calls := []rpc.Call{
		{Method: "d.complete", Params: []any{job.Hash}},
		{Method: "d.directory", Params: []any{job.Hash}},
		{Method: "d.custom", Params: []any{job.Hash, "rstorrent.move_to"}},
		{Method: "d.custom", Params: []any{job.Hash, "rstorrent.move_error"}},
	}
	values, err := client.Bulk(ctx, calls)
	if err != nil {
		return nil, err
	}
	for _, value := range values {
		if value.Fault != nil {
			return nil, value.Fault
		}
	}
	switch values[0].Value {
	case int64(1), true:
	default:
		return nil, errors.New("finish the torrent before extracting its archives")
	}
	row.Directory, _ = values[1].Value.(string)
	if target, _ := values[2].Value.(string); target != "" {
		return nil, errExtractWaiting
	}
	if failed, _ := values[3].Value.(string); failed != "" && failed != row.Directory && job.Auto {
		return nil, fmt.Errorf("the final move failed. Move the files first, then use Extract now")
	}
	files, err := s.dataFiles(ctx, row)
	if err != nil {
		return nil, err
	}
	root, _, err := s.roots.Resolve(options.Directory)
	if err != nil {
		return nil, err
	}
	groups := []string{}
	if options.ByLabel && row.Label != "" {
		groups = append(groups, row.Label)
	}
	if options.ByTorrent {
		groups = append(groups, row.Name)
	}
	var outputs []string
	for i, file := range files {
		_, format, first := extract.First(file.rel)
		if !first || !file.complete || file.skipped {
			continue
		}
		if len(job.Indexes) > 0 && !slices.Contains(job.Indexes, i) {
			if format != "rar" || !slices.ContainsFunc(job.Indexes, func(index int) bool {
				return index < len(files) && extract.SameSet(file.rel, files[index].rel)
			}) {
				continue
			}
		}
		source, err := s.extractFile(file)
		if err != nil {
			return outputs, err
		}
		volumes := []string{source}
		if format == "rar" {
			for j, sibling := range files {
				if j == i || !extract.SameSet(file.rel, sibling.rel) {
					continue
				}
				path, err := s.extractFile(sibling)
				if err != nil {
					return outputs, err
				}
				volumes = append(volumes, path)
			}
		}
		output, err := extract.Run(ctx, root, groups, source, volumes, job.Hash+"\n"+file.rel)
		if err != nil {
			return outputs, err
		}
		outputs = append(outputs, output)
	}
	if len(outputs) == 0 {
		return nil, errNoArchives
	}
	return outputs, nil
}

func (s *Server) extractFile(file dataFile) (string, error) {
	path, _, err := s.roots.Resolve(file.full)
	if err != nil {
		return "", err
	}
	info, err := os.Lstat(file.full)
	if err != nil || !info.Mode().IsRegular() || !file.complete || file.skipped || info.Size() != file.size {
		return "", fmt.Errorf("archive volume %q is missing, incomplete or not a regular file", file.rel)
	}
	return path, nil
}
