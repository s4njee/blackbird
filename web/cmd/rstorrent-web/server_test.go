package main

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestRoutes(t *testing.T) {
	handler := routes()
	for _, tc := range []struct {
		method, path string
		status       int
		contentType  string
		body         string
	}{
		{http.MethodGet, "/healthz", http.StatusOK, "text/plain; charset=utf-8", "ok\n"},
		{http.MethodGet, "/", http.StatusOK, "text/html; charset=utf-8", "<!doctype html>"},
		{http.MethodGet, "/settings/general", http.StatusOK, "text/html; charset=utf-8", "<!doctype html>"},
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
