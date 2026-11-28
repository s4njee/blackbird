package api

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"rstorrent/web/internal/auth"
	"rstorrent/web/protocol"
)

// signedIn starts a test server with one user and returns its URL, the
// session cookie and the CSRF token.
func signedIn(t *testing.T, server *Server) (*httptest.Server, *http.Cookie, string) {
	t.Helper()
	if err := server.users.Add("admin", "correct horse"); err != nil {
		t.Fatal(err)
	}
	ts := httptest.NewServer(server.Handler())
	t.Cleanup(ts.Close)
	response, err := http.Post(ts.URL+"/api/v1/session", "application/json", strings.NewReader(`{"username":"admin","password":"correct horse"}`))
	if err != nil {
		t.Fatal(err)
	}
	defer response.Body.Close()
	var session protocol.Session
	json.NewDecoder(response.Body).Decode(&session)
	for _, c := range response.Cookies() {
		if c.Name == auth.CookieName {
			return ts, c, session.CSRFToken
		}
	}
	t.Fatalf("no session cookie (%d)", response.StatusCode)
	return nil, nil, ""
}

func TestLiveRequiresSessionAndOrigin(t *testing.T) {
	server := newTestServer(t, testConfig(t), Options{Version: "1.2.3"})
	ts, cookie, _ := signedIn(t, server)
	url := "ws" + strings.TrimPrefix(ts.URL, "http") + "/api/live"
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()

	if _, response, err := websocket.Dial(ctx, url, nil); err == nil || response.StatusCode != http.StatusUnauthorized {
		t.Fatalf("anonymous upgrade: %v %v", err, response)
	}
	header := http.Header{"Cookie": {cookie.String()}, "Origin": {"http://evil.test"}}
	if _, response, err := websocket.Dial(ctx, url, &websocket.DialOptions{HTTPHeader: header}); err == nil || response.StatusCode != http.StatusForbidden {
		t.Fatalf("cross-origin upgrade: %v %v", err, response)
	}

	header.Set("Origin", ts.URL)
	conn, _, err := websocket.Dial(ctx, url, &websocket.DialOptions{HTTPHeader: header})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.CloseNow()
	var hello protocol.Hello
	if _, data, err := conn.Read(ctx); err != nil || json.Unmarshal(data, &hello) != nil {
		t.Fatalf("hello: %v %s", err, data)
	}
	if hello.T != "hello" || hello.User.Name != "admin" || hello.ServerVersion != "1.2.3" || hello.Daemon != nil {
		t.Fatalf("hello = %+v (no daemon is configured)", hello)
	}
	_, data, err := conn.Read(ctx)
	if err != nil || !strings.HasPrefix(string(data), `{"t":"snapshot","epoch":"none","seq":0,"ids":[]`) {
		t.Fatalf("snapshot: %v %s", err, data)
	}
}
