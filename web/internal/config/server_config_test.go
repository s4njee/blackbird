package config

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"math/big"
	"net/netip"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func clearEnv(t *testing.T) {
	t.Helper()
	for _, key := range []string{"RSTORRENT_WEB_LISTEN", "RSTORRENT_WEB_BASE_PATH", "RSTORRENT_WEB_DAEMON_URL"} {
		t.Setenv(key, "")
		os.Unsetenv(key)
	}
}

func TestLoadServerSettings(t *testing.T) {
	clearEnv(t)
	dir := t.TempDir()
	t.Setenv("XDG_DATA_HOME", filepath.Join(dir, "data"))
	cert, key := writeKeyPair(t, dir)
	downloads := filepath.Join(dir, "downloads")
	if err := os.Mkdir(downloads, 0o755); err != nil {
		t.Fatal(err)
	}

	cfg, err := Load(writeConfig(t, dir, `
listen = "0.0.0.0:8443"
base_path = "/rtorrent/"
trusted_proxies = ["10.0.0.0/8", "192.168.1.5"]
download_roots = ["`+downloads+`/"]

[tls]
cert = "`+filepath.Base(cert)+`"
key = "`+key+`"

[daemon]
url = "unix:///run/rtorrent/rpc.socket"

[auth]
session_idle = "12h"
session_max = "14d"
trusted_header = "remote-user"

[[volumes]]
path = "/mnt/data"
name = "data"

[[volumes]]
path = "/mnt/archive"

[fetch]
allow_private = true

[polling]
full = "20s"
idle_global = "10s"
`))
	if err != nil {
		t.Fatal(err)
	}

	if cfg.Listen != "0.0.0.0:8443" || cfg.Loopback() || cfg.BasePath != "/rtorrent" {
		t.Errorf("listen/base: %q %v %q", cfg.Listen, cfg.Loopback(), cfg.BasePath)
	}
	wantProxies := []netip.Prefix{netip.MustParsePrefix("10.0.0.0/8"), netip.MustParsePrefix("192.168.1.5/32")}
	if len(cfg.Proxies) != 2 || cfg.Proxies[0] != wantProxies[0] || cfg.Proxies[1] != wantProxies[1] {
		t.Errorf("proxies = %v", cfg.Proxies)
	}
	if !cfg.TLS.Enabled() || cfg.TLS.Cert != cert || cfg.TLS.Key != key {
		t.Errorf("tls = %+v (relative cert resolves next to the config)", cfg.TLS)
	}
	if got := cfg.DownloadRoots; len(got) != 1 || got[0] != downloads {
		t.Errorf("download_roots = %v", got)
	}
	if cfg.Auth.SessionIdle.Std() != 12*time.Hour || cfg.Auth.SessionMax.Std() != 14*24*time.Hour ||
		cfg.Auth.TrustedHeader != "Remote-User" ||
		cfg.Auth.UsersFile != filepath.Join(dir, "data", "rstorrent-web", "users.toml") {
		t.Errorf("auth = %+v", cfg.Auth)
	}
	if len(cfg.Volumes) != 2 || cfg.Volumes[0] != (Volume{"/mnt/data", "data"}) || cfg.Volumes[1] != (Volume{"/mnt/archive", "/mnt/archive"}) {
		t.Errorf("volumes = %+v", cfg.Volumes)
	}
	intervals := cfg.Polling.Intervals()
	if intervals.Full != 20*time.Second || intervals.IdleGlobal != 10*time.Second || intervals.Active != 0 {
		t.Errorf("polling = %+v", intervals)
	}
	if !cfg.Fetch.AllowPrivate {
		t.Error("fetch.allow_private should be set")
	}
	// TLS and proxies are configured, so only the private-fetch warning remains.
	if w := cfg.Warnings(); len(w) != 1 || !strings.Contains(w[0], "allow_private") {
		t.Errorf("warnings = %q", w)
	}
}

func TestLoadDefaults(t *testing.T) {
	clearEnv(t)
	dir := t.TempDir()
	t.Setenv("XDG_DATA_HOME", "")
	t.Setenv("HOME", dir)
	cfg, err := Load(writeConfig(t, dir, ``))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Listen != "127.0.0.1:8080" || !cfg.Loopback() || cfg.BasePath != "" || cfg.TLS.Enabled() ||
		cfg.Auth.SessionIdle.Std() != 7*24*time.Hour || cfg.Auth.SessionMax.Std() != 30*24*time.Hour ||
		cfg.Auth.UsersFile != filepath.Join(dir, ".local", "share", "rstorrent-web", "users.toml") ||
		len(cfg.Warnings()) != 0 {
		t.Fatalf("defaults = %+v, warnings %q", cfg, cfg.Warnings())
	}
}

func TestExposureWarning(t *testing.T) {
	clearEnv(t)
	for _, tc := range []struct {
		contents string
		warn     bool
	}{
		{`listen = "127.0.0.1:8080"`, false},
		{`listen = "[::1]:8080"`, false},
		{`listen = "0.0.0.0:8080"`, true},
		{`listen = ":8080"`, true},
		{`listen = "192.168.1.2:8080"` + "\n" + `trusted_proxies = ["192.168.1.1"]`, false},
	} {
		cfg, err := Load(writeConfig(t, t.TempDir(), tc.contents))
		if err != nil {
			t.Fatalf("%s: %v", tc.contents, err)
		}
		warnings := cfg.Warnings()
		if got := len(warnings) == 1 && strings.Contains(warnings[0], "plain HTTP"); got != tc.warn {
			t.Errorf("%s: warnings = %q, want warning %v", tc.contents, warnings, tc.warn)
		}
	}
}

func TestLoadRejectsInvalidServerSettings(t *testing.T) {
	clearEnv(t)
	dir := t.TempDir()
	file := filepath.Join(dir, "file")
	if err := os.WriteFile(file, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ name, contents, want string }{
		{"host name", `listen = "localhost:8080"`, `"localhost" is not an IP address`},
		{"base without slash", `base_path = "rtorrent"`, `must start with "/"`},
		{"base traversal", `base_path = "/a/../b"`, "use letters, digits"},
		{"base quote", `base_path = "/a\"b"`, "use letters, digits"},
		{"base double slash", `base_path = "/a//b"`, "use letters, digits"},
		{"proxy", `trusted_proxies = ["10.0.0.0/33"]`, "trusted_proxies"},
		{"tls half", "[tls]\ncert = \"c.pem\"", "tls: set both cert and key"},
		{"tls missing", "[tls]\ncert = \"c.pem\"\nkey = \"k.pem\"", "tls: load certificate"},
		{"header without proxy", "[auth]\ntrusted_header = \"Remote-User\"", "trusted_header needs trusted_proxies"},
		{"bad header", "trusted_proxies = [\"10.0.0.1\"]\n[auth]\ntrusted_header = \"Remote User\"", "not a valid header name"},
		{"idle past max", "[auth]\nsession_idle = \"31d\"", "session_idle can't be longer"},
		{"bad duration", "[auth]\nsession_max = \"forever\"", `invalid duration "forever"`},
		{"relative root", `download_roots = ["downloads"]`, "must be an absolute path"},
		{"missing root", `download_roots = ["` + filepath.Join(dir, "nope") + `"]`, "can't be read"},
		{"file root", `download_roots = ["` + file + `"]`, "is not a directory"},
		{"filesystem root", `download_roots = ["/"]`, "filesystem root"},
		{"volume path", "[[volumes]]\nname = \"x\"", "path is required"},
		{"relative volume", "[[volumes]]\npath = \"data\"", "must be an absolute path"},
		{"fast poll", "[polling]\nfull = \"100ms\"", "polling: full must be at least 250ms"},
		{"unknown nested key", "[fetch]\nallow_privat = true", "unknown TOML keys: fetch.allow_privat"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := Load(writeConfig(t, t.TempDir(), tc.contents))
			if err == nil || !strings.Contains(err.Error(), tc.want) {
				t.Errorf("Load error = %v, want %q", err, tc.want)
			}
		})
	}
}

func TestBasePathEnvironment(t *testing.T) {
	clearEnv(t)
	t.Setenv("RSTORRENT_WEB_BASE_PATH", "/")
	cfg, err := Load(writeConfig(t, t.TempDir(), `base_path = "/ignored"`))
	if err != nil || cfg.BasePath != "" {
		t.Fatalf("got %q, %v", cfg.BasePath, err)
	}
	t.Setenv("RSTORRENT_WEB_BASE_PATH", "x")
	if _, err := Load(writeConfig(t, t.TempDir(), ``)); err == nil || !strings.Contains(err.Error(), "RSTORRENT_WEB_BASE_PATH") {
		t.Fatalf("error should name the variable: %v", err)
	}
}

// writeKeyPair writes a self-signed certificate for 127.0.0.1 and returns the paths.
func writeKeyPair(t *testing.T, dir string) (string, string) {
	t.Helper()
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	template := x509.Certificate{
		SerialNumber: big.NewInt(1),
		Subject:      pkix.Name{CommonName: "rstorrent-web test"},
		NotBefore:    time.Now().Add(-time.Hour),
		NotAfter:     time.Now().Add(time.Hour),
		DNSNames:     []string{"localhost"},
	}
	der, err := x509.CreateCertificate(rand.Reader, &template, &template, &key.PublicKey, key)
	if err != nil {
		t.Fatal(err)
	}
	keyDER, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	certPath, keyPath := filepath.Join(dir, "cert.pem"), filepath.Join(dir, "key.pem")
	for path, block := range map[string]*pem.Block{
		certPath: {Type: "CERTIFICATE", Bytes: der},
		keyPath:  {Type: "EC PRIVATE KEY", Bytes: keyDER},
	} {
		if err := os.WriteFile(path, pem.EncodeToMemory(block), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return certPath, keyPath
}
