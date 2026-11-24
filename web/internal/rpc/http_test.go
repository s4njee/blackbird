package rpc

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/pem"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
)

func TestHTTPEndpoint(t *testing.T) {
	for input, want := range map[string]string{
		"http://localhost":                     "http://localhost/RPC2",
		"https://[::1]:8443/rutorrent/RPC2":    "https://[::1]:8443/rutorrent/RPC2",
		"https://example.test/RPC2?key=hidden": "https://example.test/RPC2",
	} {
		ep, err := ParseEndpoint(input)
		if err != nil || ep.String() != want {
			t.Errorf("ParseEndpoint(%q) = %v, %v; want %q", input, ep, err, want)
		}
	}
	for _, invalid := range []string{"http://", "https://:443/", "http://host:/", "http://host:65536/", "http://user:private@host/"} {
		if _, err := ParseEndpoint(invalid); err == nil || strings.Contains(err.Error(), "private") {
			t.Errorf("expected a redacted endpoint error for %q", invalid)
		}
	}
}

func TestHTTPAuthAndKeepAlive(t *testing.T) {
	const token = "file-secret with spaces "
	t.Setenv("RPC_TEST_PASSWORD", token)
	passwordPath := filepath.Join(t.TempDir(), "password")
	if err := os.WriteFile(passwordPath, []byte(token+"\r\n"), 0o600); err != nil {
		t.Fatal(err)
	}
	handler := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/RPC2" || r.Method != "POST" || r.Header.Get("Content-Type") != "text/xml" {
			t.Errorf("bad RPC request path, method or content type")
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		user, pass, ok := r.BasicAuth()
		if !ok || user != "rpc-user" || pass != token {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		raw, err := io.ReadAll(r.Body)
		if err != nil || string(raw) != versionXML {
			t.Error("unexpected RPC body")
		}
		// Force a chunked reply, like a streaming reverse proxy.
		io.WriteString(w, "chunk ")
		w.(http.Flusher).Flush()
		io.WriteString(w, "reply")
	})
	var connections atomic.Int32
	server := httptest.NewUnstartedServer(handler)
	server.Config.ConnState = func(_ net.Conn, state http.ConnState) {
		if state == http.StateNew {
			connections.Add(1)
		}
	}
	server.Start()
	t.Cleanup(server.Close)
	anon := testTransport(t, server.URL, TransportOptions{})
	_, err := versionRequest(t.Context(), anon)
	requireKind(t, err, Unauthorized, "wrong user name or password")
	for _, options := range []HTTPOptions{
		{Username: "rpc-user", PasswordFile: passwordPath},
		{Username: "rpc-user", PasswordEnv: "RPC_TEST_PASSWORD"},
	} {
		start := connections.Load()
		c := testTransport(t, server.URL, TransportOptions{HTTP: options})
		t.Cleanup(c.CloseIdleConnections)
		for range 4 {
			body, err := versionRequest(t.Context(), c)
			if err != nil || string(body) != "chunk reply" {
				t.Fatalf("body = %q, error = %v", body, err)
			}
		}
		if connections.Load() != start+1 {
			t.Fatal("HTTP transport did not reuse the connection")
		}
	}
}

func TestHTTPTLSCustomCAAndPin(t *testing.T) {
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		io.WriteString(w, "ok")
	}))
	t.Cleanup(server.Close)
	defaultTrust := testTransport(t, server.URL, TransportOptions{})
	_, err := versionRequest(t.Context(), defaultTrust)
	requireKind(t, err, TLSFailure, "certificate")

	ca := filepath.Join(t.TempDir(), "ca.pem")
	der := server.Certificate().Raw
	if err := os.WriteFile(ca, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	pin := sha256.Sum256(der)
	fingerprint := strings.ToUpper(hex.EncodeToString(pin[:]))
	parts := make([]string, 0, sha256.Size)
	for i := 0; i < len(fingerprint); i += 2 {
		parts = append(parts, fingerprint[i:i+2])
	}
	for _, options := range []HTTPOptions{{CAFile: ca}, {PinSHA256: strings.Join(parts, ":")}} {
		c := testTransport(t, server.URL, TransportOptions{HTTP: options})
		t.Cleanup(c.CloseIdleConnections)
		body, err := versionRequest(t.Context(), c)
		if err != nil || !bytes.Equal(body, []byte("ok")) {
			t.Fatalf("body = %q, error = %v", body, err)
		}
	}
	wrong := testTransport(t, server.URL, TransportOptions{HTTP: HTTPOptions{PinSHA256: strings.Repeat("FF", 32)}})
	_, err = versionRequest(t.Context(), wrong)
	requireKind(t, err, TLSFailure, "does not match")
}

func TestHTTPStatusWithoutRedirect(t *testing.T) {
	var redirected atomic.Bool
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
		redirected.Store(true)
		io.WriteString(w, "not the daemon")
	}))
	t.Cleanup(target.Close)
	source := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL, http.StatusTemporaryRedirect)
	}))
	t.Cleanup(source.Close)
	c := testTransport(t, source.URL, TransportOptions{})
	_, err := versionRequest(t.Context(), c)
	requireKind(t, err, NotRtorrent, "HTTP status 307")
	if redirected.Load() {
		t.Fatal("followed the redirect")
	}
}
