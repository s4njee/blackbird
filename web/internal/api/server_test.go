package api

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"errors"
	"io"
	"log/slog"
	"math/big"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/config"
)

func TestServerRoutes(t *testing.T) {
	handler := newTestServer(t, testConfig(t), Options{}).Handler()
	for _, tc := range []struct {
		method, path string
		status       int
		contentType  string
		body         string
	}{
		{http.MethodGet, "/healthz", http.StatusOK, "text/plain; charset=utf-8", "ok\n"},
		{http.MethodGet, "/", http.StatusOK, "text/html; charset=utf-8", "<!doctype html>"},
		{http.MethodGet, "/settings/general", http.StatusOK, "text/html; charset=utf-8", `<meta name="rstorrent-base" content="/">`},
		{http.MethodPost, "/healthz", http.StatusMethodNotAllowed, "", ""},
		{http.MethodGet, "/missing", http.StatusNotFound, "", ""},
	} {
		t.Run(tc.method+" "+tc.path, func(t *testing.T) {
			response := httptest.NewRecorder()
			handler.ServeHTTP(response, httptest.NewRequest(tc.method, tc.path, nil))
			if got := response.Code; got != tc.status {
				t.Errorf("status = %d, want %d", got, tc.status)
			}
			if got := response.Header().Get("Content-Type"); tc.contentType != "" && got != tc.contentType {
				t.Errorf("content type = %q, want %q", got, tc.contentType)
			}
			if got := response.Body.String(); !strings.Contains(got, tc.body) {
				t.Errorf("body %q should contain %q", got, tc.body)
			}
		})
	}
}

func TestServerSecurityHeaders(t *testing.T) {
	handler := newTestServer(t, testConfig(t), Options{}).Handler()
	// Every response carries them, errors included.
	for _, path := range []string{"/", "/healthz", "/missing"} {
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, httptest.NewRequest(http.MethodGet, path, nil))
		h := response.Header()
		csp := h.Get("Content-Security-Policy")
		for _, directive := range []string{"default-src 'none'", "script-src 'self'", "style-src 'self'", "frame-ancestors 'none'", "object-src 'none'"} {
			if !strings.Contains(csp, directive) {
				t.Errorf("%s: CSP %q lacks %q", path, csp, directive)
			}
		}
		if strings.Contains(csp, "unsafe-inline") || strings.Contains(csp, "unsafe-eval") {
			t.Errorf("%s: CSP must not allow inline or eval: %q", path, csp)
		}
		for header, want := range map[string]string{
			"X-Content-Type-Options": "nosniff",
			"Referrer-Policy":        "no-referrer",
			"X-Frame-Options":        "DENY",
		} {
			if got := h.Get(header); got != want {
				t.Errorf("%s: %s = %q, want %q", path, header, got, want)
			}
		}
		if h.Get("Strict-Transport-Security") != "" {
			t.Errorf("%s: HSTS must only be sent over TLS", path)
		}
	}
}

func TestServerBasePath(t *testing.T) {
	cfg := testConfig(t)
	cfg.BasePath = "/rtorrent"
	handler := newTestServer(t, cfg, Options{}).Handler()
	for _, tc := range []struct {
		path     string
		status   int
		location string
		body     string
	}{
		{"/rtorrent/healthz", http.StatusOK, "", "ok\n"},
		{"/rtorrent/", http.StatusOK, "", `<meta name="rstorrent-base" content="/rtorrent/">`},
		{"/rtorrent/settings/general", http.StatusOK, "", "<!doctype html>"},
		{"/rtorrent", http.StatusTemporaryRedirect, "/rtorrent/", ""},
		{"/rtorrent?uri=x", http.StatusTemporaryRedirect, "/rtorrent/?uri=x", ""},
		{"/healthz", http.StatusNotFound, "", ""},
		{"/", http.StatusNotFound, "", ""},
		{"/rtorrentx/healthz", http.StatusNotFound, "", ""},
	} {
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, httptest.NewRequest(http.MethodGet, tc.path, nil))
		if response.Code != tc.status || response.Header().Get("Location") != tc.location ||
			!strings.Contains(response.Body.String(), tc.body) {
			t.Errorf("%s: got %d %q %q", tc.path, response.Code, response.Header().Get("Location"), response.Body)
		}
		if response.Header().Get("Content-Security-Policy") == "" {
			t.Errorf("%s: security headers missing", tc.path)
		}
	}
}

func TestServerNoAuthOnlyOnLoopback(t *testing.T) {
	for _, listen := range []string{"0.0.0.0:8080", ":8080", "192.168.1.2:8080", "[::]:8080"} {
		cfg := testConfig(t)
		cfg.Listen = listen
		if _, err := New(cfg, discard(), Options{NoAuth: true}); !errors.Is(err, ErrNoAuthExposed) {
			t.Errorf("New(%s, --no-auth) = %v, want ErrNoAuthExposed", listen, err)
		}
		if _, err := New(cfg, discard(), Options{}); err != nil {
			t.Errorf("New(%s) with sign-in: %v", listen, err)
		}
	}
	cfg := testConfig(t)
	cfg.Listen = "[::1]:8080"
	if _, err := New(cfg, discard(), Options{NoAuth: true}); err != nil {
		t.Errorf("loopback must allow --no-auth: %v", err)
	}
}

func TestServerLifecycle(t *testing.T) {
	address := freeAddress(t)
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	cfg := testConfig(t)
	cfg.Listen, cfg.BasePath = address, "/rt"
	go func() { done <- Serve(ctx, cfg, discard(), Options{}) }()

	body := waitFor(t, http.DefaultClient, "http://"+address+"/rt/healthz")
	if body != "ok\n" {
		t.Errorf("healthz = %q", body)
	}
	cancel()
	if err := <-done; err != nil {
		t.Fatalf("Serve returned %v after shutdown", err)
	}
}

func TestServerTLS(t *testing.T) {
	dir := t.TempDir()
	certPath, keyPath, pool := writeKeyPair(t, dir)
	address := freeAddress(t)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	cfg := testConfig(t)
	cfg.Listen, cfg.TLS = address, config.TLS{Cert: certPath, Key: keyPath}
	done := make(chan error, 1)
	go func() { done <- Serve(ctx, cfg, discard(), Options{}) }()

	client := &http.Client{Transport: &http.Transport{TLSClientConfig: &tls.Config{RootCAs: pool}}}
	waitFor(t, client, "https://"+address+"/healthz")
	response, err := client.Get("https://" + address + "/")
	if err != nil {
		t.Fatal(err)
	}
	response.Body.Close()
	if response.Header.Get("Strict-Transport-Security") == "" {
		t.Error("HTTPS responses must carry HSTS")
	}
	if response.TLS == nil || response.TLS.Version < tls.VersionTLS12 {
		t.Errorf("TLS state = %+v", response.TLS)
	}

	// Plain HTTP to the TLS port must not be served.
	if response, err := http.Get("http://" + address + "/healthz"); err == nil {
		if response.StatusCode == http.StatusOK {
			t.Error("plain HTTP was served on the TLS listener")
		}
		response.Body.Close()
	}
	cancel()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
}

func TestServerLogsWarnings(t *testing.T) {
	var logs bytes.Buffer
	logger := slog.New(slog.NewTextHandler(&logs, nil))
	ctx, cancel := context.WithCancel(context.Background())
	cfg := testConfig(t)
	cfg.Listen, cfg.Fetch = freeAddress(t), config.Fetch{AllowPrivate: true}
	done := make(chan error, 1)
	go func() { done <- Serve(ctx, cfg, logger, Options{}) }()
	waitFor(t, http.DefaultClient, "http://"+cfg.Listen+"/healthz")
	cancel()
	<-done
	for _, want := range []string{"allow_private", "no users yet", "/login?setup="} {
		if !strings.Contains(logs.String(), want) {
			t.Errorf("startup log lacks %q:\n%s", want, logs.String())
		}
	}
}

// testConfig keeps users and sessions in a temporary directory.
func testConfig(t *testing.T) config.Config {
	t.Helper()
	dir := t.TempDir()
	return config.Config{Listen: "127.0.0.1:0", StateFile: filepath.Join(dir, "state.json"), Auth: config.Auth{
		UsersFile: filepath.Join(dir, "users.toml"), SessionsFile: filepath.Join(dir, "sessions.json"),
		SessionIdle: config.Duration(time.Hour), SessionMax: config.Duration(24 * time.Hour),
	}}
}

func newTestServer(t *testing.T, cfg config.Config, opts Options) *Server {
	t.Helper()
	server, err := New(cfg, discard(), opts)
	if err != nil {
		t.Fatal(err)
	}
	return server
}

func discard() *slog.Logger { return slog.New(slog.NewTextHandler(io.Discard, nil)) }

func freeAddress(t *testing.T) string {
	t.Helper()
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	return listener.Addr().String()
}

func waitFor(t *testing.T, client *http.Client, url string) string {
	t.Helper()
	deadline := time.Now().Add(5 * time.Second)
	for {
		response, err := client.Get(url)
		if err == nil {
			body, _ := io.ReadAll(response.Body)
			response.Body.Close()
			return string(body)
		}
		if time.Now().After(deadline) {
			t.Fatalf("server at %s never answered: %v", url, err)
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func writeKeyPair(t *testing.T, dir string) (string, string, *x509.CertPool) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := x509.Certificate{
		SerialNumber:          big.NewInt(1),
		Subject:               pkix.Name{CommonName: "rstorrent-web test"},
		NotBefore:             time.Now().Add(-time.Hour),
		NotAfter:              time.Now().Add(time.Hour),
		IPAddresses:           []net.IP{net.ParseIP("127.0.0.1")},
		IsCA:                  true,
		BasicConstraintsValid: true,
		KeyUsage:              x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	der, err := x509.CreateCertificate(rand.Reader, &template, &template, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	cert, err := x509.ParseCertificate(der)
	if err != nil {
		t.Fatal(err)
	}
	keyDER, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	certPath, keyPath := filepath.Join(dir, "cert.pem"), filepath.Join(dir, "key.pem")
	if err := os.WriteFile(certPath, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(keyPath, pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER}), 0o600); err != nil {
		t.Fatal(err)
	}
	pool := x509.NewCertPool()
	pool.AddCert(cert)
	return certPath, keyPath, pool
}
