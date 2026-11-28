package auth

import (
	"sync"
	"time"
)

// Limiter slows repeated failed sign-ins per client address and per user.
// The first few failures are free; after that each one doubles the wait,
// up to five minutes. A success clears both keys.
type Limiter struct {
	now   func() time.Time
	mu    sync.Mutex
	state map[string]*attempts
}

type attempts struct {
	failures uint
	until    time.Time
	last     time.Time
}

const (
	freeFailures = 3
	maxLockout   = 5 * time.Minute
	forgetAfter  = 15 * time.Minute
)

func NewLimiter() *Limiter {
	return &Limiter{now: time.Now, state: map[string]*attempts{}}
}

// Wait returns how long the caller must wait before trying any of keys.
func (l *Limiter) Wait(keys ...string) time.Duration {
	l.mu.Lock()
	defer l.mu.Unlock()
	now := l.now()
	var wait time.Duration
	for _, key := range keys {
		if a := l.state[key]; a != nil && a.until.After(now) {
			wait = max(wait, a.until.Sub(now))
		}
	}
	return wait
}

func (l *Limiter) Fail(keys ...string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	now := l.now()
	if len(l.state) > 10_000 {
		for key, a := range l.state {
			if now.Sub(a.last) > forgetAfter {
				delete(l.state, key)
			}
		}
	}
	for _, key := range keys {
		a := l.state[key]
		if a == nil || now.Sub(a.last) > forgetAfter {
			a = &attempts{}
			l.state[key] = a
		}
		a.failures++
		a.last = now
		if a.failures > freeFailures {
			lock := time.Second << min(a.failures-freeFailures-1, 16)
			a.until = now.Add(min(lock, maxLockout))
		}
	}
}

func (l *Limiter) Succeed(keys ...string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	for _, key := range keys {
		delete(l.state, key)
	}
}
