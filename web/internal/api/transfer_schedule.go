package api

import (
	"net/http"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/httpx"
	"blackbird/web/protocol"
)

func (st *stateStore) transferSchedule() *protocol.TransferSchedule {
	st.mu.Lock()
	defer st.mu.Unlock()
	return st.data.TransferSchedule
}

func (s *Server) getTransferSchedule(w http.ResponseWriter, _ *http.Request) {
	settings := s.state.transferSchedule()
	if settings == nil {
		zone := time.Local.String()
		if _, err := time.LoadLocation(zone); zone == "Local" || err != nil {
			zone = "UTC"
		}
		settings = &protocol.TransferSchedule{Timezone: zone, Hours: make([]string, 168), Profiles: engine.DefaultRateProfiles()}
		for i := range settings.Hours {
			settings.Hours[i] = string(engine.ScheduleLegacy)
		}
	}
	out := protocol.TransferScheduleStatus{Schedule: *settings, Active: string(engine.ScheduleLegacy)}
	if schedule, err := engine.NewTransferSchedule(*settings); err == nil {
		now := time.Now()
		out.Schedule = schedule.Settings()
		out.Active = string(schedule.Mode(now))
		if at, mode := schedule.Next(now); !at.IsZero() {
			out.NextAt, out.NextMode = &at, string(mode)
		}
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func (s *Server) putTransferSchedule(w http.ResponseWriter, r *http.Request) {
	var settings protocol.TransferSchedule
	if !httpx.DecodeJSON(w, r, &settings) {
		return
	}
	schedule, err := engine.NewTransferSchedule(settings)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	settings = schedule.Settings()
	st := s.state
	st.mu.Lock()
	previous := st.data.TransferSchedule
	st.data.TransferSchedule = &settings
	err = st.saveLocked()
	if err != nil {
		st.data.TransferSchedule = previous
	}
	st.mu.Unlock()
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "%v", err)
		return
	}
	if s.daemon != nil {
		s.daemon.engine.SetTransferSchedule(schedule)
		s.altTick(r.Context(), time.Now())
	}
	s.audit(r, "transfer-schedule", nil, "enabled", settings.Enabled, "timezone", settings.Timezone)
	s.getTransferSchedule(w, r)
}
