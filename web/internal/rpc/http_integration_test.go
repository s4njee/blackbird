//go:build integration

package rpc

import (
	"bytes"
	"os"
	"testing"
)

func TestHTTPTorrentNginx(t *testing.T) {
	address := os.Getenv("RSTORRENT_HTTP_URL")
	if address == "" {
		port := os.Getenv("RSTORRENT_HTTP_PORT")
		if port == "" {
			port = "18080"
		}
		address = "http://127.0.0.1:" + port + "/RPC2"
	}
	anonymous := testTransport(t, address, TransportOptions{})
	_, err := versionRequest(t.Context(), anonymous)
	requireKind(t, err, Unauthorized, "HTTP 401")

	const envName = "RSTORRENT_NGINX_FIXTURE_PASSWORD"
	t.Setenv(envName, "rstorrent-test")
	c := testTransport(t, address, TransportOptions{HTTP: HTTPOptions{Username: "rstorrent", PasswordEnv: envName}})
	t.Cleanup(c.CloseIdleConnections)
	for _, tc := range []struct{ contentType, body string }{
		{"text/xml", versionXML},
		{"application/json", `{"jsonrpc":"2.0","id":0,"method":"system.client_version","params":[]}`},
	} {
		body, err := c.RoundTrip(t.Context(), "system.client_version", []byte(tc.body), tc.contentType)
		if err != nil || !bytes.Contains(body, []byte("0.15.")) {
			t.Fatalf("unexpected %s response: %q, %v", tc.contentType, body, err)
		}
	}
}
