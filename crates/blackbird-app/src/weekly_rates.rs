//! Persist the desktop's normal caps separately for each scheduled server.
use super::*;
use blackbird_core::transfer_schedule::Mode;

impl Shell {
    pub(super) fn weekly_mode(&self, server: &str) -> Mode {
        self.state
            .transfer_schedules
            .get(server)
            .map(|s| s.mode(jiff::Timestamp::now()))
            .unwrap_or_default()
    }

    pub(super) fn tick_weekly_rates(&mut self, server: &str) {
        let mode = self.weekly_mode(server);
        if matches!(mode, Mode::Pause | Mode::Seed) {
            return;
        } // Keep the existing caps.
        let (handle, normal) = if self.profile.as_ref().is_some_and(|p| p.name == server) {
            let Some(handle) = &self.engine else {
                return;
            };
            if !matches!(self.connection, Some(ConnectionState::Connected(_))) {
                return;
            }
            (
                handle,
                self.state
                    .alt
                    .saved
                    .unwrap_or((self.global.down_limit, self.global.up_limit)),
            )
        } else {
            let Some(other) = self
                .others
                .iter()
                .find(|s| s.profile.name == server && s.connected())
            else {
                return;
            };
            (
                &other.engine,
                (other.global.down_limit, other.global.up_limit),
            )
        };
        if self.weekly_pending.keys().any(|(name, _)| name == server) {
            return;
        }
        let saved = self.state.weekly_normal.get(server).copied();
        let is_limited = mode == Mode::Alternative || mode.profile_index().is_some();
        let target = if let Some(profile) = mode.profile_index().and_then(|i| {
            self.state
                .transfer_schedules
                .get(server)
                .map(|s| &s.profiles[i])
        }) {
            (profile.down_kib * 1024, profile.up_kib * 1024)
        } else if mode == Mode::Alternative {
            (self.state.alt.down_kib * 1024, self.state.alt.up_kib * 1024)
        } else if let Some(caps) = saved {
            caps
        } else {
            self.weekly_applied.remove(server);
            return;
        };
        if self.weekly_applied.get(server) == Some(&(mode, target)) {
            return;
        }
        let handle = handle.clone();
        if is_limited && saved.is_none() {
            self.state.weekly_normal.insert(server.into(), normal);
            self.save_state();
        }
        let id = handle.send(
            Action::SetGlobalLimits {
                down: target.0,
                up: target.1,
            },
            vec![],
        );
        self.weekly_pending
            .insert((server.into(), id), (mode, target));
    }

    pub(super) fn weekly_command(&mut self, server: &str, event: &Event) -> bool {
        if matches!(
            event,
            Event::Connection(ConnectionState::Connected(_) | ConnectionState::Reconnecting { .. })
        ) {
            self.weekly_applied.remove(server);
            self.weekly_pending.retain(|(name, _), _| name != server);
        }
        let Event::CommandDone { id, error } = event else {
            return false;
        };
        let Some((mode, target)) = self.weekly_pending.remove(&(server.into(), *id)) else {
            return false;
        };
        if error.is_none() {
            self.weekly_applied.insert(server.into(), (mode, target));
            if mode != Mode::Alternative && mode.profile_index().is_none() {
                self.state.weekly_normal.remove(server);
                self.save_state();
            }
        } else {
            tracing::warn!(
                server,
                error = error.as_deref().unwrap_or_default(),
                "transfer schedule bandwidth"
            );
        }
        true
    }
}
