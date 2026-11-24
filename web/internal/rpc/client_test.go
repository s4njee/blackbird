package rpc

import (
	"bytes"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"slices"
	"strings"
	"sync"
	"testing"
)

func TestNegotiationUsesConfiguredProtocol(t *testing.T) {
	for _, tc := range []struct {
		name     string
		pref     Protocol
		json     bool
		want     Protocol
		requests []string
	}{
		{"auto uses JSON", Auto, true, JSON, []string{"application/json", "application/json"}},
		{"auto falls back to XML", Auto, false, XML, []string{"application/json", "text/xml", "text/xml"}},
		{"forced XML", XML, true, XML, []string{"text/xml", "text/xml"}},
		{"forced JSON", JSON, true, JSON, []string{"application/json", "application/json"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var mu sync.Mutex
			var requests []string
			server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				mu.Lock()
				defer mu.Unlock()
				contentType := r.Header.Get("Content-Type")
				requests = append(requests, contentType)
				if contentType == "application/json" && tc.json {
					io.WriteString(w, `{"id":0,"jsonrpc":"2.0","result":"0.15.7"}`)
				} else {
					io.WriteString(w, "<methodResponse><params><param><value><string>0.15.7</string></value></param></params></methodResponse>")
				}
			}))
			t.Cleanup(server.Close)
			transport := testTransport(t, server.URL+"?auth=private-query-value", TransportOptions{})
			t.Cleanup(transport.CloseIdleConnections)
			var logs bytes.Buffer
			client, err := Connect(t.Context(), transport, tc.pref, slog.New(slog.NewTextHandler(&logs, nil)))
			if err != nil {
				t.Fatal(err)
			}
			if info := client.Info(); info.Protocol != tc.want || info.Version != "0.15.7" || info.LibTorrent != "0.15.7" {
				t.Fatalf("unexpected negotiation: %+v", info)
			}
			mu.Lock()
			defer mu.Unlock()
			if !slices.Equal(requests, tc.requests) {
				t.Fatalf("requests = %v; want %v", requests, tc.requests)
			}
			if log := logs.String(); !strings.Contains(log, "rpc="+string(tc.want)) ||
				!strings.Contains(log, "version=0.15.7") || strings.Contains(log, "private-query-value") {
				t.Fatalf("unexpected connection metadata log: %s", log)
			}
		})
	}
}

func TestNegotiationSelectsXMLForRawLoadAndNestedBinary(t *testing.T) {
	var mu sync.Mutex
	var saw []string
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, err := io.ReadAll(r.Body)
		if err != nil {
			t.Error(err)
			return
		}
		if r.Header.Get("Content-Type") == "text/xml" {
			mu.Lock()
			saw = append(saw, string(body))
			mu.Unlock()
			io.WriteString(w, "<methodResponse><params><param><value><i8>0</i8></value></param></params></methodResponse>")
		} else {
			io.WriteString(w, `{"id":0,"jsonrpc":"2.0","result":"0.15.7"}`)
		}
	}))
	t.Cleanup(server.Close)
	c, err := Connect(t.Context(), testTransport(t, server.URL, TransportOptions{}), Auto, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(c.CloseIdleConnections)
	for _, call := range []Call{
		{Method: "load.raw_start", Params: []any{"", []byte{1}}},
		{Method: "load.raw", Params: []any{"", "placeholder"}},
		{Method: "demo.echo", Params: []any{[]any{[]byte{2}}}},
	} {
		if _, err := c.Call(t.Context(), call.Method, call.Params...); err != nil {
			t.Fatal(err)
		}
	}
	mu.Lock()
	defer mu.Unlock()
	if len(saw) != 3 || !strings.Contains(saw[0], "<base64>AQ==</base64>") ||
		!strings.Contains(saw[1], "<methodName>load.raw</methodName>") ||
		!strings.Contains(saw[2], "<base64>Ag==</base64>") {
		t.Fatal("raw or binary calls did not use XML-RPC")
	}
}
