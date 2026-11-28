package api

import "net/http"

// routes mounts the REST API (web/protocol/protocol.md).
func (s *Server) routes(mux *http.ServeMux) {
	mux.Handle("POST /api/v1/torrents", s.auth.RequireMutation(http.HandlerFunc(s.add)))
	mux.Handle("POST /api/v1/torrents/actions", s.mutation(s.actions))
}
