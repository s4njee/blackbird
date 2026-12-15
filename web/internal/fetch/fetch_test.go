package fetch

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"strings"
	"testing"
	"time"
)

func TestPublic(t *testing.T) {
	for addr, want := range map[string]bool{
		"93.184.216.34": true, "2606:4700::1111": true, "8.8.8.8": true,
		"127.0.0.1": false, "::1": false, "10.1.2.3": false, "172.16.0.1": false, "192.168.1.1": false,
		"169.254.169.254": false, "fe80::1": false, "fc00::1": false, "0.0.0.0": false, "::": false,
		"100.64.0.1": false, "224.0.0.1": false, "255.255.255.255": false, "::ffff:127.0.0.1": false,
		"::ffff:10.0.0.1": false, "198.18.0.1": false,
		"64:ff9b::127.0.0.1": false,
	} {
		if got := Public(netip.MustParseAddr(addr)); got != want {
			t.Errorf("Public(%s) = %v", addr, got)
		}
	}
}

func TestGetResourceResolvesRedirectWithoutLeakingReferrer(t *testing.T) {
	target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Referer() != "" {
			t.Error("redirect included the private source URL as a referrer")
		}
		if r.Header.Get("Accept") != "application/rss+xml" {
			t.Error("redirect did not preserve the accept header")
		}
		w.Write([]byte("<rss/>"))
	}))
	defer target.Close()
	feed := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+"/final.xml", http.StatusFound)
	}))
	defer feed.Close()
	got, final, err := New(true, time.Second, 1024).GetResource(t.Context(), feed.URL+"/start?passkey=secret", "application/rss+xml")
	if err != nil || string(got) != "<rss/>" || final.String() != target.URL+"/final.xml" {
		t.Fatalf("body %q, final URL %v, error %v", got, final, err)
	}
}

func TestFetchGuardsAndLimits(t *testing.T) {
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/ok.torrent":
			w.Write([]byte("d4:infodee"))
		case "/big":
			w.Write([]byte(strings.Repeat("x", 2048)))
		case "/slow":
			time.Sleep(2 * time.Second)
		case "/missing":
			http.NotFound(w, r)
		case "/redirect":
			http.Redirect(w, r, "/redirect", http.StatusFound)
		}
	}))
	defer server.Close()
	ctx := context.Background()

	guarded := New(false, time.Second, 1024)
	if _, err := guarded.Get(ctx, server.URL+"/ok.torrent"); !errors.Is(err, ErrBlocked) {
		t.Fatalf("loopback fetch: %v", err)
	}
	if _, err := guarded.Get(ctx, "http://localhost:"+strings.Split(server.URL, ":")[2]+"/ok.torrent"); !errors.Is(err, ErrBlocked) {
		t.Fatalf("a name resolving to loopback: %v", err)
	}

	open := New(true, 500*time.Millisecond, 1024)
	if data, err := open.Get(ctx, server.URL+"/ok.torrent"); err != nil || string(data) != "d4:infodee" {
		t.Fatalf("allowed fetch: %q %v", data, err)
	}
	for path, want := range map[string]string{
		"/big":      "larger than",
		"/slow":     "timed out",
		"/missing":  "404",
		"/redirect": "redirects",
	} {
		if _, err := open.Get(ctx, server.URL+path); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want %q", path, err, want)
		}
	}
	for _, bad := range []string{"ftp://x/y", "file:///etc/passwd", "http://user:pw@example.com/a", "not a url"} {
		if _, err := open.Get(ctx, bad); err == nil {
			t.Errorf("%s: fetched", bad)
		}
	}
}
