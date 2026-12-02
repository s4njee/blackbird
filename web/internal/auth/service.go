package auth

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"errors"
	"log/slog"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"strconv"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/httpx"
	"blackbird/web/protocol"
)

const (
	CookieName = "blackbird_session"
	CSRFHeader = "X-CSRF-Token"
	// oldCookieName is the session cookie before the rename (E33.2). It is
	// still accepted, and swapped for CookieName on the next request, so
	// signed-in browsers stay signed in across the upgrade.
	oldCookieName = "rstorrent_session"
)

// sessionCookie is the request's session cookie, and whether it has the old name.
func sessionCookie(r *http.Request) (cookie *http.Cookie, old bool) {
	if cookie, err := r.Cookie(CookieName); err == nil {
		return cookie, false
	}
	if cookie, err := r.Cookie(oldCookieName); err == nil {
		return cookie, true
	}
	return nil, false
}

// renameCookie moves a session signed in under the old cookie name to the new one.
func (s *Service) renameCookie(w http.ResponseWriter, r *http.Request, principal Principal) {
	if principal.Via != ViaSession {
		return
	}
	cookie, old := sessionCookie(r)
	if !old {
		return
	}
	s.setSessionCookie(w, r, cookie.Value, int(s.opts.SessionMax/time.Second))
	http.SetCookie(w, &http.Cookie{
		Name: oldCookieName, Value: "", Path: s.opts.BasePath + "/", MaxAge: -1,
		HttpOnly: true, Secure: s.Secure(r), SameSite: http.SameSiteStrictMode,
	})
}

func (s *Service) setSessionCookie(w http.ResponseWriter, r *http.Request, id string, maxAge int) {
	http.SetCookie(w, &http.Cookie{
		Name: CookieName, Value: id, Path: s.opts.BasePath + "/",
		MaxAge: maxAge, HttpOnly: true,
		Secure: s.Secure(r), SameSite: http.SameSiteStrictMode,
	})
}

// Via says how a request was authenticated.
type Via string

const (
	ViaSession Via = "session"
	ViaProxy   Via = "proxy"
	ViaNone    Via = "none" // --no-auth on loopback
)

// Principal is the authenticated user of a request.
type Principal struct {
	Name string
	Role string
	Via  Via
	CSRF string
	// SessionKey identifies the session for listing and revoking; empty
	// unless Via is ViaSession.
	SessionKey string
}

type Options struct {
	Users         *Users
	Sessions      *Sessions
	Proxies       []netip.Prefix
	TrustedHeader string
	NoAuth        bool
	BasePath      string
	SessionMax    time.Duration
	Logger        *slog.Logger
}

type Service struct {
	opts    Options
	limiter *Limiter
	secret  []byte
	log     *slog.Logger

	setupMu    sync.Mutex
	setupToken string
}

func New(opts Options) *Service {
	logger := opts.Logger
	if logger == nil {
		logger = slog.New(slog.DiscardHandler)
	}
	secret := make([]byte, 32)
	if _, err := rand.Read(secret); err != nil {
		panic(err)
	}
	return &Service{opts: opts, limiter: NewLimiter(), secret: secret, log: logger}
}

// SetupToken returns a one-time token for creating the first user while
// there are none. It is stable until used.
func (s *Service) SetupToken() (string, bool, error) {
	users, err := s.opts.Users.List()
	if err != nil || len(users) != 0 || s.opts.NoAuth {
		return "", false, err
	}
	s.setupMu.Lock()
	defer s.setupMu.Unlock()
	if s.setupToken == "" {
		s.setupToken = randomToken(24)
	}
	return s.setupToken, true, nil
}

type principalKey struct{}

// PrincipalFrom returns the user stored by Require.
func PrincipalFrom(ctx context.Context) (Principal, bool) {
	p, ok := ctx.Value(principalKey{}).(Principal)
	return p, ok
}

// WithPrincipal is for tests and internal callers.
func WithPrincipal(ctx context.Context, p Principal) context.Context {
	return context.WithValue(ctx, principalKey{}, p)
}

// Authenticate identifies the user of a request without writing a response.
func (s *Service) Authenticate(r *http.Request) (Principal, bool) {
	if s.opts.NoAuth {
		return Principal{Name: "local", Role: RoleAdmin, Via: ViaNone, CSRF: s.derivedToken("none")}, true
	}
	if s.opts.TrustedHeader != "" && s.fromProxy(r) {
		if name := strings.TrimSpace(r.Header.Get(s.opts.TrustedHeader)); name != "" && validName.MatchString(name) {
			return Principal{Name: name, Role: RoleAdmin, Via: ViaProxy, CSRF: s.derivedToken("proxy\x00" + name)}, true
		}
	}
	cookie, _ := sessionCookie(r)
	if cookie == nil {
		return Principal{}, false
	}
	return s.SessionPrincipal(cookie.Value)
}

// SessionPrincipal is the user of a session token, for clients that carry it
// in another cookie (the qBittorrent API's SID).
func (s *Service) SessionPrincipal(id string) (Principal, bool) {
	session, ok := s.opts.Sessions.Get(id)
	if !ok {
		return Principal{}, false
	}
	user, exists, err := s.opts.Users.Lookup(session.User)
	if err != nil || !exists || session.Stamp != passwordStamp(user.Hash) {
		// Removing a user or changing the password, even from the CLI while
		// the server runs, ends their sessions at once.
		return Principal{}, false
	}
	return Principal{Name: user.Name, Role: user.Role, Via: ViaSession, CSRF: session.CSRF, SessionKey: session.Key}, true
}

func (s *Service) derivedToken(subject string) string {
	mac := hmac.New(sha256.New, s.secret)
	mac.Write([]byte(subject))
	return base64.RawURLEncoding.EncodeToString(mac.Sum(nil))
}

// Require rejects unauthenticated requests with 401 and stores the principal.
func (s *Service) Require(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		principal, ok := s.Authenticate(r)
		if !ok {
			httpx.Error(w, http.StatusUnauthorized, "sign in required")
			return
		}
		s.renameCookie(w, r, principal)
		next.ServeHTTP(w, r.WithContext(WithPrincipal(r.Context(), principal)))
	})
}

// RequireMutation is Require plus the Origin and CSRF token checks that
// every state-changing request needs.
func (s *Service) RequireMutation(next http.Handler) http.Handler {
	return s.Require(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if !s.SameOrigin(r) {
			httpx.Error(w, http.StatusForbidden, "cross-origin request refused")
			return
		}
		principal, _ := PrincipalFrom(r.Context())
		token := r.Header.Get(CSRFHeader)
		if token == "" || subtle.ConstantTimeCompare([]byte(token), []byte(principal.CSRF)) != 1 {
			httpx.Error(w, http.StatusForbidden, "missing or stale CSRF token; reload the page")
			return
		}
		next.ServeHTTP(w, r)
	}))
}

// SameOrigin accepts a request whose Origin matches the address it was sent
// to. Browsers always send Origin on cross-site POSTs and WebSocket
// upgrades, so a missing Origin means a non-browser client, which can't
// ride on a victim's cookies.
func (s *Service) SameOrigin(r *http.Request) bool {
	origin := r.Header.Get("Origin")
	if origin == "" {
		return true
	}
	parsed, err := url.Parse(origin)
	if err != nil || parsed.Host == "" {
		return false
	}
	return strings.EqualFold(parsed.Scheme, s.scheme(r)) && strings.EqualFold(parsed.Host, s.host(r))
}

func (s *Service) scheme(r *http.Request) string {
	if r.TLS != nil {
		return "https"
	}
	if s.fromProxy(r) {
		if proto := strings.ToLower(strings.TrimSpace(r.Header.Get("X-Forwarded-Proto"))); proto == "https" || proto == "http" {
			return proto
		}
	}
	return "http"
}

func (s *Service) host(r *http.Request) string {
	if s.fromProxy(r) {
		if host := strings.TrimSpace(strings.Split(r.Header.Get("X-Forwarded-Host"), ",")[0]); host != "" {
			return host
		}
	}
	return r.Host
}

// Secure reports whether the browser reached us over HTTPS.
func (s *Service) Secure(r *http.Request) bool { return s.scheme(r) == "https" }

func (s *Service) fromProxy(r *http.Request) bool {
	addr, ok := remoteAddr(r)
	return ok && s.trusted(addr)
}

func (s *Service) trusted(addr netip.Addr) bool {
	addr = addr.Unmap()
	for _, prefix := range s.opts.Proxies {
		if prefix.Contains(addr) {
			return true
		}
	}
	return false
}

func remoteAddr(r *http.Request) (netip.Addr, bool) {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		host = r.RemoteAddr
	}
	addr, err := netip.ParseAddr(host)
	return addr.Unmap(), err == nil
}

// ClientIP is the browser's address: the connecting peer, or for a trusted
// proxy the nearest untrusted address in X-Forwarded-For.
func (s *Service) ClientIP(r *http.Request) string {
	addr, ok := remoteAddr(r)
	if !ok {
		return r.RemoteAddr
	}
	if !s.trusted(addr) {
		return addr.String()
	}
	hops := strings.Split(r.Header.Get("X-Forwarded-For"), ",")
	for i := len(hops) - 1; i >= 0; i-- {
		hop, err := netip.ParseAddr(strings.TrimSpace(hops[i]))
		if err != nil {
			break
		}
		if !s.trusted(hop) {
			return hop.Unmap().String()
		}
	}
	return addr.String()
}

// Routes mounts the session endpoints.
func (s *Service) Routes(mux *http.ServeMux) {
	mux.HandleFunc("POST /api/v1/session", s.login)
	mux.HandleFunc("GET /api/v1/session", s.current)
	mux.HandleFunc("DELETE /api/v1/session", s.logout)
	mux.HandleFunc("POST /api/v1/setup", s.setup)
	mux.Handle("GET /api/v1/sessions", s.Require(http.HandlerFunc(s.listSessions)))
	mux.Handle("DELETE /api/v1/sessions/{key}", s.RequireMutation(http.HandlerFunc(s.revokeSession)))
	mux.Handle("POST /api/v1/password", s.RequireMutation(http.HandlerFunc(s.changePassword)))
}

func (s *Service) sessionDTO(p Principal) protocol.Session {
	return protocol.Session{User: protocol.User{Name: p.Name, Role: p.Role}, CSRFToken: p.CSRF}
}

func (s *Service) current(w http.ResponseWriter, r *http.Request) {
	principal, ok := s.Authenticate(r)
	if !ok {
		httpx.Error(w, http.StatusUnauthorized, "sign in required")
		return
	}
	s.renameCookie(w, r, principal)
	httpx.WriteJSON(w, http.StatusOK, s.sessionDTO(principal))
}

func (s *Service) login(w http.ResponseWriter, r *http.Request) {
	if !s.SameOrigin(r) {
		httpx.Error(w, http.StatusForbidden, "cross-origin request refused")
		return
	}
	var login protocol.Login
	if !httpx.DecodeJSON(w, r, &login) {
		return
	}
	ip := s.ClientIP(r)
	keys := []string{"ip:" + ip, "user:" + strings.ToLower(login.Username)}
	if wait := s.limiter.Wait(keys...); wait > 0 {
		retryAfter(w, wait)
		httpx.Error(w, http.StatusTooManyRequests, "too many failed sign-ins; try again in %s", wait.Round(time.Second))
		return
	}
	user, exists, err := s.opts.Users.Lookup(login.Username)
	if err != nil {
		s.log.Error("read users file", "error", err)
		httpx.Error(w, http.StatusInternalServerError, "could not read the users file")
		return
	}
	hash := dummyHash()
	if exists {
		hash = user.Hash
	}
	if !VerifyPassword(hash, login.Password) || !exists {
		s.limiter.Fail(keys...)
		s.log.Warn("failed sign-in", "user", login.Username, "address", ip)
		httpx.Error(w, http.StatusUnauthorized, "wrong user name or password")
		return
	}
	s.limiter.Succeed(keys...)
	s.startSession(w, r, user, ip)
}

// ErrWrongPassword and ErrTooManyAttempts are CheckPassword's refusals.
var (
	ErrWrongPassword   = errors.New("wrong user name or password")
	ErrTooManyAttempts = errors.New("too many failed sign-ins")
)

// CheckPassword verifies a sign-in from another API (qBittorrent's), with
// the same rate limits and log lines as the console's. On ErrTooManyAttempts
// wait says how long.
func (s *Service) CheckPassword(r *http.Request, name, password string) (user User, wait time.Duration, err error) {
	ip := s.ClientIP(r)
	keys := []string{"ip:" + ip, "user:" + strings.ToLower(name)}
	if wait := s.limiter.Wait(keys...); wait > 0 {
		return User{}, wait, ErrTooManyAttempts
	}
	user, exists, err := s.opts.Users.Lookup(name)
	if err != nil {
		return User{}, 0, err
	}
	hash := dummyHash()
	if exists {
		hash = user.Hash
	}
	if !VerifyPassword(hash, password) || !exists {
		s.limiter.Fail(keys...)
		s.log.Warn("failed sign-in", "user", name, "address", ip, "via", "qbittorrent-api")
		return User{}, 0, ErrWrongPassword
	}
	s.limiter.Succeed(keys...)
	return user, 0, nil
}

// NewSession starts a session for user and returns its token.
func (s *Service) NewSession(r *http.Request, user User) (string, error) {
	id, _, err := s.opts.Sessions.Create(user.Name, passwordStamp(user.Hash), s.ClientIP(r), r.UserAgent())
	if err == nil {
		s.log.Info("signed in", "user", user.Name, "address", s.ClientIP(r), "via", "qbittorrent-api")
	}
	return id, err
}

// SessionMax is how long a session lasts at most.
func (s *Service) SessionMax() time.Duration { return s.opts.SessionMax }

// BasePath is the prefix the server is served under.
func (s *Service) BasePath() string { return s.opts.BasePath }

func (s *Service) startSession(w http.ResponseWriter, r *http.Request, user User, ip string) {
	id, session, err := s.opts.Sessions.Create(user.Name, passwordStamp(user.Hash), ip, r.UserAgent())
	if err != nil {
		s.log.Error("save sessions", "error", err)
		httpx.Error(w, http.StatusInternalServerError, "could not save the session")
		return
	}
	s.setSessionCookie(w, r, id, int(s.opts.SessionMax/time.Second))
	s.log.Info("signed in", "user", user.Name, "address", ip)
	httpx.WriteJSON(w, http.StatusOK, s.sessionDTO(Principal{Name: user.Name, Role: user.Role, Via: ViaSession, CSRF: session.CSRF}))
}

func (s *Service) logout(w http.ResponseWriter, r *http.Request) {
	if !s.SameOrigin(r) {
		httpx.Error(w, http.StatusForbidden, "cross-origin request refused")
		return
	}
	for _, name := range []string{CookieName, oldCookieName} {
		if cookie, err := r.Cookie(name); err == nil {
			_ = s.opts.Sessions.Delete(cookie.Value)
			http.SetCookie(w, &http.Cookie{
				Name: name, Value: "", Path: s.opts.BasePath + "/", MaxAge: -1,
				HttpOnly: true, Secure: s.Secure(r), SameSite: http.SameSiteStrictMode,
			})
		}
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.OK{OK: true})
}

func (s *Service) setup(w http.ResponseWriter, r *http.Request) {
	if !s.SameOrigin(r) {
		httpx.Error(w, http.StatusForbidden, "cross-origin request refused")
		return
	}
	var request protocol.Setup
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	ip := s.ClientIP(r)
	if wait := s.limiter.Wait("setup:" + ip); wait > 0 {
		retryAfter(w, wait)
		httpx.Error(w, http.StatusTooManyRequests, "too many attempts; try again in %s", wait.Round(time.Second))
		return
	}
	s.setupMu.Lock()
	token := s.setupToken
	valid := token != "" && subtle.ConstantTimeCompare([]byte(request.Token), []byte(token)) == 1
	s.setupMu.Unlock()
	if !valid {
		s.limiter.Fail("setup:" + ip)
		httpx.Error(w, http.StatusForbidden, "this setup link is invalid or already used; check the server log")
		return
	}
	if err := s.opts.Users.AddFirst(request.Username, request.Password); err != nil {
		status := http.StatusBadRequest
		if !errors.Is(err, ErrBadName) && !errors.Is(err, ErrBadPassword) {
			status = http.StatusConflict
		}
		httpx.Error(w, status, "%v", err)
		return
	}
	s.setupMu.Lock()
	s.setupToken = ""
	s.setupMu.Unlock()
	s.log.Info("created the first user", "user", request.Username, "address", ip)
	user, _, err := s.opts.Users.Lookup(request.Username)
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "could not read the users file")
		return
	}
	s.startSession(w, r, user, ip)
}

func (s *Service) listSessions(w http.ResponseWriter, r *http.Request) {
	principal, _ := PrincipalFrom(r.Context())
	list := protocol.SessionList{Sessions: []protocol.SessionInfo{}}
	if principal.Via == ViaSession {
		for _, session := range s.opts.Sessions.List(principal.Name) {
			list.Sessions = append(list.Sessions, protocol.SessionInfo{
				Key: session.Key, Created: uint64(session.Created.Unix()), LastSeen: uint64(session.LastSeen.Unix()),
				Address: session.Address, Agent: session.Agent, Current: session.Key == principal.SessionKey,
			})
		}
	}
	httpx.WriteJSON(w, http.StatusOK, list)
}

func (s *Service) revokeSession(w http.ResponseWriter, r *http.Request) {
	principal, _ := PrincipalFrom(r.Context())
	key := r.PathValue("key")
	for _, session := range s.opts.Sessions.List(principal.Name) {
		if session.Key == key {
			if err := s.opts.Sessions.Revoke(key); err != nil {
				httpx.Error(w, http.StatusInternalServerError, "could not save the sessions")
				return
			}
			httpx.WriteJSON(w, http.StatusOK, protocol.OK{OK: true})
			return
		}
	}
	httpx.Error(w, http.StatusNotFound, "no such session")
}

func (s *Service) changePassword(w http.ResponseWriter, r *http.Request) {
	principal, _ := PrincipalFrom(r.Context())
	if principal.Via != ViaSession {
		httpx.Error(w, http.StatusBadRequest, "this account is managed by the reverse proxy")
		return
	}
	var request protocol.PasswordChange
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	keys := []string{"ip:" + s.ClientIP(r), "user:" + strings.ToLower(principal.Name)}
	if wait := s.limiter.Wait(keys...); wait > 0 {
		retryAfter(w, wait)
		httpx.Error(w, http.StatusTooManyRequests, "too many attempts; try again in %s", wait.Round(time.Second))
		return
	}
	user, exists, err := s.opts.Users.Lookup(principal.Name)
	if err != nil || !exists || !VerifyPassword(user.Hash, request.Current) {
		s.limiter.Fail(keys...)
		httpx.Error(w, http.StatusForbidden, "the current password is wrong")
		return
	}
	if err := s.opts.Users.SetPassword(principal.Name, request.New); err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	// The new hash ends every session; drop them and give this browser a new one.
	if err := s.opts.Sessions.RevokeUser(principal.Name); err != nil {
		httpx.Error(w, http.StatusInternalServerError, "could not save the sessions")
		return
	}
	s.log.Info("changed password", "user", principal.Name)
	user, _, err = s.opts.Users.Lookup(principal.Name)
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "could not read the users file")
		return
	}
	s.startSession(w, r, user, s.ClientIP(r))
}

// passwordStamp fingerprints a password hash without revealing it.
func passwordStamp(hash string) string {
	sum := sha256.Sum256([]byte(hash))
	return base64.RawURLEncoding.EncodeToString(sum[:12])
}

func retryAfter(w http.ResponseWriter, wait time.Duration) {
	w.Header().Set("Retry-After", strconv.Itoa(int((wait+time.Second-1)/time.Second)))
}
