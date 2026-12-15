package api

import (
	"net/http"

	"blackbird/web/internal/detail"
)

// routes mounts the REST API (web/protocol/protocol.md).
func (s *Server) routes(mux *http.ServeMux) {
	mux.Handle("POST /api/v1/torrents", s.auth.RequireMutation(http.HandlerFunc(s.add)))
	mux.Handle("POST /api/v1/torrents/actions", s.mutation(s.actions))
	mux.Handle("POST /api/v1/torrents/remove", s.mutation(s.remove))
	mux.Handle("POST /api/v1/torrents/move", s.mutation(s.move))
	mux.Handle("GET /api/v1/fs/complete", s.read(s.complete))
	for _, tab := range []detail.Tab{detail.GeneralTab, detail.FilesTab, detail.PeersTab, detail.TrackersTab, detail.TransferTab, detail.PiecesTab} {
		mux.Handle("GET /api/v1/torrents/{hash}/"+string(tab), s.read(s.detailHandler(tab)))
	}
	mux.Handle("GET /api/v1/torrents/{hash}/magnet", s.read(s.magnet))
	mux.Handle("GET /api/v1/torrents/{hash}/why", s.read(s.why))
	mux.Handle("GET /api/v1/torrents/{hash}/files/{index}/data", s.read(s.fileData))
	mux.Handle("GET /api/v1/torrents/{hash}/files/{index}/media-info", s.read(s.fileMediaInfo))
	mux.Handle("GET /api/v1/torrents/{hash}/data.zip", s.read(s.zipData))
	mux.Handle("POST /api/v1/torrents/{hash}/files/priority", s.mutation(s.filePriority))
	mux.Handle("POST /api/v1/torrents/{hash}/trackers", s.mutation(s.trackerMutation))
	mux.Handle("POST /api/v1/torrents/{hash}/peers", s.mutation(s.peerAction))
	mux.Handle("POST /api/v1/torrents/{hash}/extract", s.mutation(s.requestExtraction))
	mux.Handle("GET /api/v1/autoextract", s.read(s.getExtraction))
	mux.Handle("PUT /api/v1/autoextract", s.mutation(s.putExtraction))
	mux.Handle("POST /api/v1/autoextract/{id}/retry", s.mutation(s.retryExtraction))
	if s.cfg.QBittorrent.Enabled {
		s.qbtRoutes(mux)
	}
	mux.Handle("GET /api/v1/settings", s.read(s.getSettings))
	mux.Handle("GET /api/v1/transfer-schedule", s.read(s.getTransferSchedule))
	mux.Handle("PUT /api/v1/transfer-schedule", s.mutation(s.putTransferSchedule))
	mux.Handle("GET /api/v1/share-limits", s.read(s.getShareLimits))
	mux.Handle("GET /api/v1/watch-folders", s.read(s.getWatchFolders))
	mux.Handle("PUT /api/v1/watch-folders", s.mutation(s.putWatchFolders))
	mux.Handle("POST /api/v1/watch-folders/preview", s.mutation(s.previewWatchFolder))
	mux.Handle("GET /api/v1/watch-folders/history", s.read(s.getWatchHistory))
	mux.Handle("PUT /api/v1/share-limits", s.mutation(s.putShareLimits))
	mux.Handle("GET /api/v1/share-limits/torrents", s.read(s.torrentLimitList))
	mux.Handle("POST /api/v1/share-limits/preview", s.read(s.previewShareLimits))
	mux.Handle("GET /api/v1/torrents/{hash}/share-limits", s.read(s.torrentShareLimits))
	mux.Handle("PATCH /api/v1/settings", s.mutation(s.patchSettings))
	mux.Handle("GET /api/v1/settings/rc-snippet", s.read(s.rcSnippet))
	mux.Handle("GET /api/v1/stats", s.read(s.stats))
	mux.Handle("GET /api/v1/disk-space", s.read(s.getDiskSpace))
	mux.Handle("PUT /api/v1/disk-space", s.mutation(admin(s.putDiskSpace)))
	mux.Handle("GET /api/v1/traffic", s.read(s.getTraffic))
	mux.Handle("GET /api/v1/torrent-history", s.read(s.getTorrentHistory))
	mux.Handle("GET /api/v1/rss", s.read(admin(s.getRSS)))
	mux.Handle("PUT /api/v1/rss", s.mutation(admin(s.putRSS)))
	mux.Handle("POST /api/v1/rss/preview", s.mutation(admin(s.previewRSS)))
	mux.Handle("POST /api/v1/rss/{id}/check", s.mutation(admin(s.checkRSS)))
	mux.Handle("GET /api/v1/system-log", s.read(admin(s.getSystemLog)))
	mux.Handle("GET /api/v1/diagnostics", s.read(admin(s.getDiagnostics)))
	mux.Handle("POST /api/v1/diagnostics/port", s.mutation(admin(s.testDiagnosticPort)))
	mux.Handle("GET /api/v1/automation/preview", s.read(s.automationPreview))
	mux.Handle("GET /api/v1/prefs", s.read(s.getPrefs))
	mux.Handle("PATCH /api/v1/prefs", s.mutation(s.putPrefs(false)))
	mux.Handle("PUT /api/v1/prefs", s.mutation(s.putPrefs(true)))
}
