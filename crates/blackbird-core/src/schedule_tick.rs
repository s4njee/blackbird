//! Daemon-side hold marker transitions for the desktop engine.
use super::*;
use crate::transfer_schedule::{HOLD, Mode};

impl Engine {
    pub(super) fn transfer_mode(&self) -> Mode {
        self.inputs
            .lock()
            .unwrap()
            .schedule
            .as_ref()
            .map(|schedule| schedule.mode(jiff::Timestamp::now()))
            .unwrap_or_default()
    }

    pub(super) async fn run_transfer_schedule(
        &mut self,
        client: &Client,
        now: Instant,
    ) -> Result<(), RpcError> {
        let configured = self.inputs.lock().unwrap().schedule.is_some();
        if !configured {
            return Ok(());
        }
        let mode = self.transfer_mode();
        if self
            .schedule_check
            .is_some_and(|(at, prior)| prior == mode && now < at)
        {
            return Ok(());
        }
        self.schedule_check = Some((now + Duration::from_secs(5), mode));
        let call = Call::new(
            "d.multicall2",
            [
                "",
                "main",
                "d.hash=",
                "d.complete=",
                "d.state=",
                "d.is_active=",
                "d.hashing=",
                "d.custom=rstorrent.paused",
                "d.custom=rstorrent.schedule_held",
            ]
            .into_iter()
            .map(Value::from)
            .collect::<Vec<_>>(),
        );
        let response = self.timed(client.run(&call)).await?;
        let Value::Array(rows) = response else {
            return Err(RpcError::Decode(
                "schedule inventory was not an array".into(),
            ));
        };
        let queued =
            self.inputs.lock().unwrap().queue.is_some() || self.queue_lease.other_owns(now);
        let mut writes = Vec::new();
        for row in rows {
            let Value::Array(fields) = row else {
                continue;
            };
            let [hash, complete, state, active, hashing, paused, held] = fields.as_slice() else {
                continue;
            };
            let Some(hash) = hash.as_str() else {
                continue;
            };
            let Ok(info_hash) = hash.parse() else {
                continue;
            };
            let blocked = mode.blocks(complete.as_i64().unwrap_or_default() != 0);
            let started = state.as_i64().unwrap_or_default() != 0;
            let running = active.as_i64().unwrap_or_default() != 0
                || hashing.as_i64().unwrap_or_default() != 0;
            let manual = paused.as_str() == Some("1");
            let marked = held.as_str() == Some("1");
            let clear = || cmd::d::custom_set(hash, HOLD, "");
            let change = match (marked, blocked, started, running, manual) {
                (true, _, _, _, true) => (clear(), None),
                (_, _, _, _, true) => continue,
                (false, true, true, true, false) => (
                    cmd::d::custom_set(hash, HOLD, "1"),
                    Some(cmd::d::stop(hash)),
                ),
                (true, true, true, _, false) => (cmd::d::stop(hash), None),
                (true, false, true, true, false) => (clear(), None),
                (true, false, _, _, false) if queued => (
                    cmd::d::custom_set(hash, crate::queue::QUEUED_KEY, "1"),
                    Some(clear()),
                ),
                (true, false, _, _, false) => (cmd::d::start(hash), Some(clear())),
                _ => continue,
            };
            writes.push(change);
            self.reconcile.push(info_hash);
            if writes.len() == 100 {
                break;
            }
        }
        if writes.is_empty() {
            return Ok(());
        }
        self.full_soon = true;
        self.queue_needs_fresh |= queued;
        let mut warning = None;
        for chunk in writes.chunks(self.config.batch.max(1)) {
            let calls: Vec<_> = chunk.iter().map(|(first, _)| first.clone()).collect();
            let replies = self.timed(client.multicall(&calls)).await?;
            let mut next = Vec::new();
            for ((_, after), reply) in chunk.iter().zip(replies) {
                match reply {
                    Ok(_) => next.extend(after.iter().cloned()),
                    Err(e) => {
                        warning.get_or_insert_with(|| e.to_string());
                    }
                }
            }
            if !next.is_empty()
                && let Some(error) = self.run_chunked(client, next).await?
            {
                warning.get_or_insert(error);
            }
        }
        if let Some(warning) = warning {
            self.note(None, Level::Warn, format!("Transfer schedule: {warning}"));
        }
        Ok(())
    }
}
