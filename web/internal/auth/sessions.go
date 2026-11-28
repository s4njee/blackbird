package auth

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"slices"
	"sync"
	"time"
)

// Session is a signed-in browser. The cookie carries a random 256-bit id;
// only its SHA-256 is kept, so the sessions file holds no bearer tokens.
type Session struct {
	Key      string    `json:"key"` // hex SHA-256 of the cookie value
	User     string    `json:"user"`
	Stamp    string    `json:"stamp"` // changes with the password, ending old sessions
	CSRF     string    `json:"csrf"`
	Created  time.Time `json:"created"`
	LastSeen time.Time `json:"lastSeen"`
	Address  string    `json:"address"`
	Agent    string    `json:"agent"`
}

// Sessions keeps sessions in memory and in a JSON file so restarts don't
// sign everyone out. Last-seen times are written at most once a minute.
type Sessions struct {
	path      string
	idle, max time.Duration
	now       func() time.Time

	mu      sync.Mutex
	byKey   map[string]*Session
	flushed time.Time
	dirty   bool
}

func OpenSessions(path string, idle, max time.Duration) (*Sessions, error) {
	s := &Sessions{path: path, idle: idle, max: max, now: time.Now, byKey: map[string]*Session{}}
	data, err := os.ReadFile(path)
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		return nil, err
	}
	if len(data) > 0 {
		var saved []*Session
		if err := json.Unmarshal(data, &saved); err != nil {
			return nil, errors.New("sessions file is damaged; delete " + path + " to sign everyone out")
		}
		for _, session := range saved {
			s.byKey[session.Key] = session
		}
	}
	s.mu.Lock()
	s.expireLocked()
	s.mu.Unlock()
	return s, nil
}

func sessionKey(id string) string {
	sum := sha256.Sum256([]byte(id))
	return hex.EncodeToString(sum[:])
}

// Create returns the cookie value for a new session.
func (s *Sessions) Create(user, stamp, address, agent string) (string, Session, error) {
	id := randomToken(32)
	now := s.now()
	session := &Session{Key: sessionKey(id), User: user, Stamp: stamp, CSRF: randomToken(32), Created: now, LastSeen: now, Address: address, Agent: truncate(agent, 200)}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.byKey[session.Key] = session
	return id, *session, s.saveLocked()
}

// Get returns a live session and refreshes its idle timer.
func (s *Sessions) Get(id string) (Session, bool) {
	if id == "" {
		return Session{}, false
	}
	key := sessionKey(id)
	now := s.now()
	s.mu.Lock()
	defer s.mu.Unlock()
	session, ok := s.byKey[key]
	if !ok {
		return Session{}, false
	}
	if s.expired(session, now) {
		delete(s.byKey, key)
		s.dirty = true
		return Session{}, false
	}
	session.LastSeen = now
	s.dirty = true
	if now.Sub(s.flushed) > time.Minute {
		_ = s.saveLocked()
	}
	return *session, true
}

func (s *Sessions) expired(session *Session, now time.Time) bool {
	return now.Sub(session.LastSeen) > s.idle || now.Sub(session.Created) > s.max
}

// Delete ends the session with the given cookie value.
func (s *Sessions) Delete(id string) error {
	return s.Revoke(sessionKey(id))
}

// Revoke ends a session by key (from List).
func (s *Sessions) Revoke(key string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if _, ok := s.byKey[key]; !ok {
		return errors.New("no such session")
	}
	delete(s.byKey, key)
	return s.saveLocked()
}

// RevokeUser ends every session of a user, e.g. after a password change.
func (s *Sessions) RevokeUser(user string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	for key, session := range s.byKey {
		if session.User == user {
			delete(s.byKey, key)
		}
	}
	return s.saveLocked()
}

// List returns a user's sessions, newest first.
func (s *Sessions) List(user string) []Session {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.expireLocked()
	var out []Session
	for _, session := range s.byKey {
		if session.User == user {
			out = append(out, *session)
		}
	}
	slices.SortFunc(out, func(a, b Session) int { return b.Created.Compare(a.Created) })
	return out
}

// Flush writes pending last-seen times, for shutdown.
func (s *Sessions) Flush() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.dirty {
		return nil
	}
	return s.saveLocked()
}

func (s *Sessions) expireLocked() {
	now := s.now()
	for key, session := range s.byKey {
		if s.expired(session, now) {
			delete(s.byKey, key)
			s.dirty = true
		}
	}
}

func (s *Sessions) saveLocked() error {
	s.expireLocked()
	all := make([]*Session, 0, len(s.byKey))
	for _, session := range s.byKey {
		all = append(all, session)
	}
	slices.SortFunc(all, func(a, b *Session) int { return a.Created.Compare(b.Created) })
	data, err := json.Marshal(all)
	if err != nil {
		return err
	}
	s.flushed, s.dirty = s.now(), false
	return writeAtomic(s.path, data)
}

func truncate(s string, n int) string {
	if len(s) <= n {
		return s
	}
	return s[:n]
}
