package api

import "net/http"

// routes mounts the REST API (web/protocol/protocol.md).
func (s *Server) routes(mux *http.ServeMux) {
	mux.Handle("POST /api/v1/torrents", s.auth.RequireMutation(http.HandlerFunc(s.add)))
	mux.Handle("POST /api/v1/torrents/actions", s.mutation(s.actions))
	mux.Handle("POST /api/v1/torrents/remove", s.mutation(s.remove))
	mux.Handle("POST /api/v1/torrents/move", s.mutation(s.move))
	mux.Handle("GET /api/v1/fs/complete", s.auth.Require(http.HandlerFunc(s.complete)))
}
