package api

import (
	"bytes"
	"crypto/sha256"
	"io"
	"net/http"
	"sync"
	"time"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/httpx"
)

const idempotencyWindow = 60 * time.Second

// idempotency replays the first response to a mutation for 60 seconds
// when a client retries with the same Idempotency-Key, so a retry after a
// dropped response doesn't run the action twice.
type idempotency struct {
	mu      sync.Mutex
	entries map[string]*idempotent
	now     func() time.Time
}

type idempotent struct {
	body    [32]byte // SHA-256 of the request body
	done    bool
	status  int
	header  http.Header
	reply   []byte
	expires time.Time
}

func newIdempotency() *idempotency {
	return &idempotency{entries: map[string]*idempotent{}, now: time.Now}
}

type recorder struct {
	header http.Header
	status int
	body   bytes.Buffer
}

func (r *recorder) Header() http.Header { return r.header }
func (r *recorder) WriteHeader(status int) {
	if r.status == 0 {
		r.status = status
	}
}
func (r *recorder) Write(p []byte) (int, error) {
	r.WriteHeader(http.StatusOK)
	return r.body.Write(p)
}

func (s *Server) idempotent(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		key := r.Header.Get("Idempotency-Key")
		if key == "" {
			next.ServeHTTP(w, r)
			return
		}
		if len(key) > 200 {
			httpx.Error(w, http.StatusBadRequest, "Idempotency-Key is longer than 200 characters")
			return
		}
		body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, httpx.MaxJSONBody))
		if err != nil {
			httpx.Error(w, http.StatusRequestEntityTooLarge, "the request body is too large")
			return
		}
		r.Body = io.NopCloser(bytes.NewReader(body))
		principal, _ := auth.PrincipalFrom(r.Context())
		id := principal.Name + "\x00" + r.Method + " " + r.URL.Path + "\x00" + key
		sum := sha256.Sum256(body)

		c := s.idem
		c.mu.Lock()
		now := c.now()
		for k, e := range c.entries {
			if e.done && now.After(e.expires) {
				delete(c.entries, k)
			}
		}
		if e, ok := c.entries[id]; ok {
			c.mu.Unlock()
			switch {
			case e.body != sum:
				httpx.Error(w, http.StatusUnprocessableEntity, "this Idempotency-Key was used with a different request")
			case !e.done:
				httpx.Error(w, http.StatusConflict, "a request with this Idempotency-Key is still running")
			default:
				for k, v := range e.header {
					w.Header()[k] = v
				}
				w.Header().Set("Idempotent-Replayed", "true")
				w.WriteHeader(e.status)
				w.Write(e.reply)
			}
			return
		}
		entry := &idempotent{body: sum}
		c.entries[id] = entry
		c.mu.Unlock()

		rec := &recorder{header: http.Header{}}
		next.ServeHTTP(rec, r)
		if rec.status == 0 {
			rec.status = http.StatusOK
		}
		c.mu.Lock()
		if rec.status >= 500 {
			delete(c.entries, id) // let the client retry a server failure
		} else {
			entry.done, entry.status, entry.header, entry.reply = true, rec.status, rec.header.Clone(), rec.body.Bytes()
			entry.expires = c.now().Add(idempotencyWindow)
		}
		c.mu.Unlock()
		for k, v := range rec.header {
			w.Header()[k] = v
		}
		w.WriteHeader(rec.status)
		w.Write(rec.body.Bytes())
	})
}
