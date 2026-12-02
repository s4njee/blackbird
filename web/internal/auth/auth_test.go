package auth

import (
	"bytes"
	"crypto/tls"
	"encoding/json"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"blackbird/web/protocol"
)

func TestPasswordHash(t *testing.T) {
	hash, err := HashPassword("correct horse")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(hash, "$argon2id$v=19$m=65536,t=3,p=2$") {
		t.Fatalf("unexpected hash format %q", hash)
	}
	if !VerifyPassword(hash, "correct horse") || VerifyPassword(hash, "correct horsE") {
		t.Fatal("verification is wrong")
	}
	for _, bad := range []string{"", "plain", "$argon2i$v=19$m=65536,t=3,p=2$AAAA$AAAA", "$argon2id$v=19$m=1,t=1,p=1$AAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAA"} {
		if VerifyPassword(bad, "x") {
			t.Errorf("malformed hash %q matched", bad)
		}
	}
	other, _ := HashPassword("correct horse")
	if other == hash {
		t.Error("salts must differ")
	}
}

func TestUsersFile(t *testing.T) {
	path := filepath.Join(t.TempDir(), "sub", "users.toml")
	users, err := OpenUsers(path)
	if err != nil {
		t.Fatal(err)
	}
	if list, _ := users.List(); len(list) != 0 {
		t.Fatal("a missing file means no users")
	}
	if err := users.Add("bad name", "longenough"); err != ErrBadName {
		t.Errorf("bad name: %v", err)
	}
	if err := users.Add("admin", "short"); err != ErrBadPassword {
		t.Errorf("short password: %v", err)
	}
	if err := users.AddFirst("admin", "longenough"); err != nil {
		t.Fatal(err)
	}
	if err := users.AddFirst("second", "longenough"); err == nil {
		t.Error("AddFirst must refuse once a user exists")
	}
	if err := users.Add("admin", "longenough"); err != ErrUserExists {
		t.Errorf("duplicate: %v", err)
	}
	info, err := os.Stat(path)
	if err != nil || info.Mode().Perm() != 0o600 {
		t.Fatalf("users file mode = %v, %v", info.Mode(), err)
	}

	// A second handle (the CLI) changes the file; the first sees it.
	cli, _ := OpenUsers(path)
	if err := cli.Add("bob", "longenough2"); err != nil {
		t.Fatal(err)
	}
	if _, ok, _ := users.Lookup("bob"); !ok {
		t.Error("external additions must be picked up")
	}
	before, _, _ := users.Lookup("admin")
	if err := cli.SetPassword("admin", "different1"); err != nil {
		t.Fatal(err)
	}
	after, _, _ := users.Lookup("admin")
	if after.Hash == before.Hash || !VerifyPassword(after.Hash, "different1") || after.Role != RoleAdmin {
		t.Error("password change not visible")
	}
	if err := cli.Remove("bob"); err != nil {
		t.Fatal(err)
	}
	if err := cli.Remove("bob"); err != ErrNoSuchUser {
		t.Errorf("second removal: %v", err)
	}
	if _, ok, _ := users.Lookup("bob"); ok {
		t.Error("external removal must be picked up")
	}
}

func TestSessionsExpiryAndPersistence(t *testing.T) {
	path := filepath.Join(t.TempDir(), "sessions.json")
	sessions, err := OpenSessions(path, time.Hour, 24*time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	clock := time.Unix(1_800_000_000, 0)
	sessions.now = func() time.Time { return clock }

	id, session, err := sessions.Create("admin", "stamp", "192.0.2.1", "agent")
	if err != nil {
		t.Fatal(err)
	}
	if len(id) < 43 || session.CSRF == "" || session.Key == id {
		t.Fatal("ids must be 256-bit and stored hashed")
	}
	data, _ := os.ReadFile(path)
	if bytes.Contains(data, []byte(id)) {
		t.Fatal("the sessions file must not contain the cookie value")
	}
	if _, ok := sessions.Get(id); !ok {
		t.Fatal("new session not found")
	}

	// Survives a restart.
	reopened, err := OpenSessions(path, time.Hour, 24*time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	reopened.now = sessions.now
	if got, ok := reopened.Get(id); !ok || got.User != "admin" || got.CSRF != session.CSRF {
		t.Fatal("session lost across restart")
	}

	// Idle expiry, refreshed by use.
	clock = clock.Add(50 * time.Minute)
	if _, ok := sessions.Get(id); !ok {
		t.Fatal("session expired too early")
	}
	clock = clock.Add(61 * time.Minute)
	if _, ok := sessions.Get(id); ok {
		t.Fatal("idle session must expire")
	}

	// Absolute expiry despite activity.
	id, _, _ = sessions.Create("admin", "stamp", "", "")
	for range 30 {
		clock = clock.Add(50 * time.Minute)
		sessions.Get(id)
	}
	if _, ok := sessions.Get(id); ok {
		t.Fatal("session must end after session_max")
	}

	id, _, _ = sessions.Create("admin", "stamp", "", "")
	list := sessions.List("admin")
	if len(list) != 1 || sessions.Revoke(list[0].Key) != nil {
		t.Fatalf("list = %+v", list)
	}
	if _, ok := sessions.Get(id); ok {
		t.Fatal("revoked session still works")
	}
}

func TestLimiterBackoff(t *testing.T) {
	limiter := NewLimiter()
	clock := time.Unix(1_800_000_000, 0)
	limiter.now = func() time.Time { return clock }
	for range freeFailures {
		limiter.Fail("ip:a")
	}
	if limiter.Wait("ip:a") != 0 {
		t.Fatal("the first failures are free")
	}
	limiter.Fail("ip:a")
	if w := limiter.Wait("ip:a", "user:x"); w != time.Second {
		t.Fatalf("wait = %v", w)
	}
	limiter.Fail("ip:a")
	if w := limiter.Wait("ip:a"); w != 2*time.Second {
		t.Fatalf("wait doubles, got %v", w)
	}
	for range 20 {
		limiter.Fail("ip:a")
	}
	if w := limiter.Wait("ip:a"); w != maxLockout {
		t.Fatalf("wait caps at %v, got %v", maxLockout, w)
	}
	limiter.Succeed("ip:a")
	if limiter.Wait("ip:a") != 0 {
		t.Fatal("success clears")
	}
}

type harness struct {
	t       *testing.T
	service *Service
	users   *Users
	handler http.Handler
	logs    *bytes.Buffer
}

func newHarness(t *testing.T, mutate func(*Options)) *harness {
	t.Helper()
	dir := t.TempDir()
	users, err := OpenUsers(filepath.Join(dir, "users.toml"))
	if err != nil {
		t.Fatal(err)
	}
	sessions, err := OpenSessions(filepath.Join(dir, "sessions.json"), time.Hour, 24*time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	logs := &bytes.Buffer{}
	opts := Options{Users: users, Sessions: sessions, BasePath: "/rt", SessionMax: 24 * time.Hour, Logger: slog.New(slog.NewTextHandler(logs, nil))}
	if mutate != nil {
		mutate(&opts)
	}
	service := New(opts)
	mux := http.NewServeMux()
	service.Routes(mux)
	mux.Handle("POST /api/v1/mutate", service.RequireMutation(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		p, _ := PrincipalFrom(r.Context())
		w.Write([]byte("mutated by " + p.Name))
	})))
	mux.Handle("GET /api/v1/read", service.Require(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Write([]byte("read"))
	})))
	return &harness{t: t, service: service, users: users, handler: mux, logs: logs}
}

type reply struct {
	*httptest.ResponseRecorder
}

func (r reply) session() protocol.Session {
	var s protocol.Session
	json.Unmarshal(r.Body.Bytes(), &s)
	return s
}

func (r reply) cookie() *http.Cookie {
	for _, c := range r.Result().Cookies() {
		if c.Name == CookieName {
			return c
		}
	}
	return nil
}

func (h *harness) do(method, path, body string, edit func(*http.Request)) reply {
	h.t.Helper()
	request := httptest.NewRequest(method, "http://console.test"+path, strings.NewReader(body))
	request.RemoteAddr = "192.0.2.10:5000"
	if edit != nil {
		edit(request)
	}
	recorder := httptest.NewRecorder()
	h.handler.ServeHTTP(recorder, request)
	return reply{recorder}
}

func withCookie(c *http.Cookie) func(*http.Request) {
	return func(r *http.Request) { r.AddCookie(c) }
}

func TestLoginSessionAndCSRF(t *testing.T) {
	h := newHarness(t, nil)
	if err := h.users.Add("admin", "correct horse"); err != nil {
		t.Fatal(err)
	}
	if got := h.do("GET", "/api/v1/session", "", nil); got.Code != 401 {
		t.Fatalf("anonymous session = %d", got.Code)
	}
	if got := h.do("GET", "/api/v1/read", "", nil); got.Code != 401 {
		t.Fatalf("anonymous read = %d", got.Code)
	}

	bad := h.do("POST", "/api/v1/session", `{"username":"admin","password":"wrong"}`, nil)
	if bad.Code != 401 || bad.cookie() != nil || !strings.Contains(h.logs.String(), "failed sign-in") {
		t.Fatalf("wrong password: %d %s", bad.Code, h.logs)
	}
	if got := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, func(r *http.Request) {
		r.Header.Set("Origin", "https://evil.test")
	}); got.Code != 403 {
		t.Fatalf("cross-origin login = %d", got.Code)
	}

	login := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, func(r *http.Request) {
		r.Header.Set("Origin", "http://console.test")
	})
	cookie := login.cookie()
	if login.Code != 200 || cookie == nil {
		t.Fatalf("login = %d %s", login.Code, login.Body)
	}
	if !cookie.HttpOnly || cookie.SameSite != http.SameSiteStrictMode || cookie.Path != "/rt/" || cookie.Secure || cookie.MaxAge != 86400 {
		t.Errorf("cookie attributes: %+v", cookie)
	}
	session := login.session()
	if session.User.Name != "admin" || session.User.Role != "admin" || session.CSRFToken == "" {
		t.Fatalf("session = %+v", session)
	}
	if got := h.do("GET", "/api/v1/session", "", withCookie(cookie)); got.Code != 200 || got.session().CSRFToken != session.CSRFToken {
		t.Fatalf("GET session = %d", got.Code)
	}

	for name, edit := range map[string]func(*http.Request){
		"no token":    func(r *http.Request) {},
		"wrong token": func(r *http.Request) { r.Header.Set(CSRFHeader, "nope") },
		"cross origin": func(r *http.Request) {
			r.Header.Set(CSRFHeader, session.CSRFToken)
			r.Header.Set("Origin", "http://evil.test")
		},
		"other scheme": func(r *http.Request) {
			r.Header.Set(CSRFHeader, session.CSRFToken)
			r.Header.Set("Origin", "https://console.test")
		},
	} {
		got := h.do("POST", "/api/v1/mutate", "", func(r *http.Request) { r.AddCookie(cookie); edit(r) })
		if got.Code != 403 {
			t.Errorf("%s: mutation = %d", name, got.Code)
		}
	}
	ok := h.do("POST", "/api/v1/mutate", "", func(r *http.Request) {
		r.AddCookie(cookie)
		r.Header.Set(CSRFHeader, session.CSRFToken)
		r.Header.Set("Origin", "http://console.test")
	})
	if ok.Code != 200 || ok.Body.String() != "mutated by admin" {
		t.Fatalf("mutation = %d %s", ok.Code, ok.Body)
	}

	// Changing the password from the CLI ends the session at once.
	cli, _ := OpenUsers(h.users.Path())
	if err := cli.SetPassword("admin", "battery staple"); err != nil {
		t.Fatal(err)
	}
	if got := h.do("GET", "/api/v1/read", "", withCookie(cookie)); got.Code != 401 {
		t.Fatalf("session after password change = %d", got.Code)
	}

	login = h.do("POST", "/api/v1/session", `{"username":"admin","password":"battery staple"}`, nil)
	cookie = login.cookie()
	logout := h.do("DELETE", "/api/v1/session", "", withCookie(cookie))
	if logout.Code != 200 || logout.cookie() == nil || logout.cookie().MaxAge >= 0 {
		t.Fatalf("logout = %d", logout.Code)
	}
	if got := h.do("GET", "/api/v1/read", "", withCookie(cookie)); got.Code != 401 {
		t.Fatal("logged-out session still works")
	}
}

func TestLoginRateLimit(t *testing.T) {
	h := newHarness(t, nil)
	h.users.Add("admin", "correct horse")
	for range freeFailures + 1 {
		h.do("POST", "/api/v1/session", `{"username":"admin","password":"wrong"}`, nil)
	}
	// Even the right password waits, from the same address or for the same user.
	got := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, nil)
	if got.Code != 429 || got.Header().Get("Retry-After") == "" {
		t.Fatalf("locked login = %d", got.Code)
	}
	elsewhere := h.do("POST", "/api/v1/session", `{"username":"ADMIN","password":"correct horse"}`, func(r *http.Request) { r.RemoteAddr = "198.51.100.1:1" })
	if elsewhere.Code != 429 {
		t.Fatalf("per-user lock = %d", elsewhere.Code)
	}
	other := h.do("POST", "/api/v1/session", `{"username":"nobody","password":"x"}`, func(r *http.Request) { r.RemoteAddr = "198.51.100.2:1" })
	if other.Code != 401 {
		t.Fatalf("unrelated address and user = %d", other.Code)
	}
}

func TestSetupFlow(t *testing.T) {
	h := newHarness(t, nil)
	token, ok, err := h.service.SetupToken()
	if err != nil || !ok || token == "" {
		t.Fatalf("setup token: %q %v %v", token, ok, err)
	}
	if again, _, _ := h.service.SetupToken(); again != token {
		t.Fatal("the token is stable until used")
	}
	if got := h.do("POST", "/api/v1/setup", `{"token":"wrong","username":"admin","password":"correct horse"}`, nil); got.Code != 403 {
		t.Fatalf("wrong token = %d", got.Code)
	}
	if got := h.do("POST", "/api/v1/setup", `{"token":"`+token+`","username":"admin","password":"short"}`, nil); got.Code != 400 {
		t.Fatalf("short password = %d", got.Code)
	}
	created := h.do("POST", "/api/v1/setup", `{"token":"`+token+`","username":"admin","password":"correct horse"}`, nil)
	if created.Code != 200 || created.cookie() == nil || created.session().User.Name != "admin" {
		t.Fatalf("setup = %d %s", created.Code, created.Body)
	}
	if got := h.do("POST", "/api/v1/setup", `{"token":"`+token+`","username":"eve","password":"correct horse"}`, nil); got.Code != 403 {
		t.Fatalf("reused token = %d", got.Code)
	}
	if _, ok, _ := h.service.SetupToken(); ok {
		t.Fatal("no setup once a user exists")
	}
}

func TestProxyHeaderAndNoAuth(t *testing.T) {
	h := newHarness(t, func(o *Options) {
		o.Proxies = []netip.Prefix{netip.MustParsePrefix("10.0.0.0/8")}
		o.TrustedHeader = "Remote-User"
	})
	fromProxy := func(r *http.Request) {
		r.RemoteAddr = "10.1.2.3:443"
		r.Header.Set("Remote-User", "alice")
		r.Header.Set("X-Forwarded-For", "203.0.113.9, 10.9.9.9")
		r.Header.Set("X-Forwarded-Proto", "https")
		r.Header.Set("X-Forwarded-Host", "torrents.example")
	}
	got := h.do("GET", "/api/v1/session", "", fromProxy)
	if got.Code != 200 || got.session().User.Name != "alice" {
		t.Fatalf("proxy user = %d %s", got.Code, got.Body)
	}
	csrf := got.session().CSRFToken
	ok := h.do("POST", "/api/v1/mutate", "", func(r *http.Request) {
		fromProxy(r)
		r.Header.Set(CSRFHeader, csrf)
		r.Header.Set("Origin", "https://torrents.example")
	})
	if ok.Code != 200 {
		t.Fatalf("proxy mutation = %d %s", ok.Code, ok.Body)
	}
	spoofed := h.do("GET", "/api/v1/session", "", func(r *http.Request) { r.Header.Set("Remote-User", "alice") })
	if spoofed.Code != 401 {
		t.Fatal("the header must be ignored from untrusted addresses")
	}
	request := httptest.NewRequest("GET", "/", nil)
	fromProxy(request)
	if ip := h.service.ClientIP(request); ip != "203.0.113.9" {
		t.Errorf("client IP = %s", ip)
	}
	if !h.service.Secure(request) {
		t.Error("forwarded https from a trusted proxy is secure")
	}
	request.TLS, request.RemoteAddr = &tls.ConnectionState{}, "192.0.2.1:1"
	if !h.service.Secure(request) {
		t.Error("direct TLS is secure")
	}

	open := newHarness(t, func(o *Options) { o.NoAuth = true })
	if got := open.do("GET", "/api/v1/read", "", nil); got.Code != 200 {
		t.Fatalf("no-auth read = %d", got.Code)
	}
	token := open.do("GET", "/api/v1/session", "", nil).session().CSRFToken
	if got := open.do("POST", "/api/v1/mutate", "", nil); got.Code != 403 {
		t.Fatal("no-auth still needs the CSRF token")
	}
	if got := open.do("POST", "/api/v1/mutate", "", func(r *http.Request) { r.Header.Set(CSRFHeader, token) }); got.Code != 200 {
		t.Fatalf("no-auth mutation = %d", got.Code)
	}
}

func TestSessionListAndPasswordChange(t *testing.T) {
	h := newHarness(t, nil)
	h.users.Add("admin", "correct horse")
	first := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, nil)
	second := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, nil)
	csrf := second.session().CSRFToken
	mutate := func(c *http.Cookie, token string) func(*http.Request) {
		return func(r *http.Request) { r.AddCookie(c); r.Header.Set(CSRFHeader, token) }
	}

	var list protocol.SessionList
	json.Unmarshal(h.do("GET", "/api/v1/sessions", "", withCookie(second.cookie())).Body.Bytes(), &list)
	if len(list.Sessions) != 2 {
		t.Fatalf("sessions = %+v", list)
	}
	var firstKey string
	for _, s := range list.Sessions {
		if !s.Current {
			firstKey = s.Key
		}
	}
	if got := h.do("DELETE", "/api/v1/sessions/"+firstKey, "", mutate(second.cookie(), csrf)); got.Code != 200 {
		t.Fatalf("revoke = %d", got.Code)
	}
	if got := h.do("GET", "/api/v1/read", "", withCookie(first.cookie())); got.Code != 401 {
		t.Fatal("revoked session still works")
	}

	if got := h.do("POST", "/api/v1/password", `{"current":"wrong","new":"battery staple"}`, mutate(second.cookie(), csrf)); got.Code != 403 {
		t.Fatalf("wrong current password = %d", got.Code)
	}
	changed := h.do("POST", "/api/v1/password", `{"current":"correct horse","new":"battery staple"}`, mutate(second.cookie(), csrf))
	if changed.Code != 200 || changed.cookie() == nil {
		t.Fatalf("change = %d %s", changed.Code, changed.Body)
	}
	if got := h.do("GET", "/api/v1/read", "", withCookie(second.cookie())); got.Code != 401 {
		t.Fatal("old session survives a password change")
	}
	if got := h.do("GET", "/api/v1/read", "", withCookie(changed.cookie())); got.Code != 200 {
		t.Fatal("the browser that changed the password gets a new session")
	}
}

// A browser signed in before the rename (E33.2) carries rstorrent_session. It
// stays signed in, and its cookie is swapped for blackbird_session.
func TestOldSessionCookieSurvivesTheRename(t *testing.T) {
	h := newHarness(t, nil)
	if err := h.users.Add("admin", "correct horse"); err != nil {
		t.Fatal(err)
	}
	login := h.do("POST", "/api/v1/session", `{"username":"admin","password":"correct horse"}`, func(r *http.Request) {
		r.Header.Set("Origin", "http://console.test")
	})
	if login.Code != 200 || login.cookie() == nil {
		t.Fatalf("login = %d %s", login.Code, login.Body)
	}
	old := &http.Cookie{Name: "rstorrent_session", Value: login.cookie().Value}

	for _, path := range []string{"/api/v1/session", "/api/v1/read"} {
		got := h.do("GET", path, "", withCookie(old))
		if got.Code != 200 {
			t.Fatalf("%s with the old cookie = %d %s", path, got.Code, got.Body)
		}
		renamed := got.cookie()
		if renamed == nil || renamed.Value != old.Value || renamed.MaxAge <= 0 || !renamed.HttpOnly {
			t.Fatalf("%s: new cookie = %+v", path, renamed)
		}
		var expired bool
		for _, c := range got.Result().Cookies() {
			expired = expired || c.Name == "rstorrent_session" && c.MaxAge < 0
		}
		if !expired {
			t.Errorf("%s doesn't expire the old cookie: %v", path, got.Result().Cookies())
		}
	}

	// Once renamed, nothing more is set.
	if got := h.do("GET", "/api/v1/session", "", withCookie(login.cookie())); got.Code != 200 || len(got.Result().Cookies()) != 0 {
		t.Errorf("new cookie: %d, sets %v", got.Code, got.Result().Cookies())
	}

	// Signing out with the old cookie ends the session.
	out := h.do("DELETE", "/api/v1/session", "", func(r *http.Request) {
		r.AddCookie(old)
		r.Header.Set("Origin", "http://console.test")
	})
	if out.Code != 200 {
		t.Fatalf("logout = %d %s", out.Code, out.Body)
	}
	if got := h.do("GET", "/api/v1/session", "", withCookie(login.cookie())); got.Code != 401 {
		t.Errorf("session after logout = %d", got.Code)
	}
}
