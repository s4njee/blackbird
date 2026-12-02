//! Torrent status as the UI shows it, derived from rtorrent's raw flags (plan §3.4, E2.3).
//!
//! Two rtorrent behaviours shape these rules (spike S1):
//! - F5: a closed torrent reports `d.complete = 0` even with all data on disk, so completion
//!   is remembered from when it was open, or taken from `d.timestamp.finished`.
//! - F6: a storage error at start is invisible over RPC and looks exactly like a pause.
//!   Blackbird tags the pauses it makes (`d.custom=rstorrent.paused`); the store flags an
//!   untagged paused torrent with [`external_pause`] so the UI can hint "paused outside
//!   Blackbird, or failed to start".

/// The statuses in the design's sidebar, plus Checking (plan open question Q1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Status {
    Errored,
    Checking,
    Downloading,
    Stalled,
    Seeding,
    Queued,
    Paused,
    Completed,
}

impl Status {
    pub const ALL: [Status; 8] = [
        Status::Errored,
        Status::Checking,
        Status::Downloading,
        Status::Stalled,
        Status::Seeding,
        Status::Queued,
        Status::Paused,
        Status::Completed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Status::Errored => "Errored",
            Status::Checking => "Checking",
            Status::Downloading => "Downloading",
            Status::Stalled => "Stalled",
            Status::Seeding => "Seeding",
            Status::Queued => "Queued",
            Status::Paused => "Paused",
            Status::Completed => "Completed",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Transferring or able to transfer right now.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Status::Downloading | Status::Stalled | Status::Seeding | Status::Checking
        )
    }
}

/// How serious a `d.message` is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageClass {
    #[default]
    None,
    /// Tracker trouble: shown, but not an error while peers can still be found.
    Tracker,
    /// Storage, hash or load failure.
    Error,
}

pub fn classify_message(message: &str) -> MessageClass {
    let m = message.trim();
    if m.is_empty() {
        MessageClass::None
    } else if m.starts_with("Tracker:")
        || m.starts_with("Tracker ")
        || (m.contains("tracker") && !m.contains("Storage"))
    {
        MessageClass::Tracker
    } else {
        MessageClass::Error
    }
}

/// Everything status derivation looks at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inputs {
    /// `d.state`: started (1) or stopped (0).
    pub started: bool,
    pub open: bool,
    /// `d.is_active`: false while paused or stopped.
    pub active: bool,
    /// Complete, as best known (see F5 handling in the store).
    pub complete: bool,
    pub hashing: bool,
    pub message: MessageClass,
    /// Every enabled tracker failed on its last attempt and no peers are connected.
    pub trackers_all_failing: bool,
    pub queued: bool,
    /// Seconds the torrent has been downloading-but-receiving-nothing.
    pub zero_down_secs: u64,
    pub has_metadata: bool,
}

/// Default seconds without download before an active torrent counts as stalled.
pub const STALL_AFTER_SECS: u64 = 60;

/// Started but paused, and not by Blackbird (F6). `paused_by_us` is `d.custom=rstorrent.paused`.
pub fn external_pause(status: Status, i: &Inputs, paused_by_us: bool) -> bool {
    status == Status::Paused && i.started && !paused_by_us
}

/// Derive the status.
pub fn derive(i: &Inputs, stall_after_secs: u64) -> Status {
    if i.hashing {
        return Status::Checking;
    }
    if i.message == MessageClass::Error {
        return Status::Errored;
    }
    // Dead trackers only block a download that has nobody else to get data from; a seed
    // with no peers and a dead tracker is still seeding.
    let downloading = i.started && i.active && !i.complete;
    if downloading && i.message == MessageClass::Tracker && i.trackers_all_failing {
        return Status::Errored;
    }
    if i.started && i.active {
        if i.complete {
            return Status::Seeding;
        }
        // A magnet without metadata is "downloading" its metadata, never stalled.
        if i.has_metadata && i.zero_down_secs >= stall_after_secs {
            return Status::Stalled;
        }
        return Status::Downloading;
    }
    // Waiting in Blackbird's queue (downloads and, with a seed limit, seeds).
    if !i.started && i.queued {
        return Status::Queued;
    }
    if i.complete && !i.started {
        return Status::Completed;
    }
    Status::Paused
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Inputs {
        Inputs {
            started: true,
            open: true,
            active: true,
            has_metadata: true,
            ..Default::default()
        }
    }

    #[test]
    fn active_states() {
        assert_eq!(derive(&base(), 60), Status::Downloading);
        assert_eq!(
            derive(
                &Inputs {
                    complete: true,
                    ..base()
                },
                60
            ),
            Status::Seeding
        );
        assert_eq!(
            derive(
                &Inputs {
                    zero_down_secs: 60,
                    ..base()
                },
                60
            ),
            Status::Stalled
        );
        assert_eq!(
            derive(
                &Inputs {
                    zero_down_secs: 59,
                    ..base()
                },
                60
            ),
            Status::Downloading
        );
        // Magnets fetching metadata are never stalled.
        assert_eq!(
            derive(
                &Inputs {
                    zero_down_secs: 999,
                    has_metadata: false,
                    ..base()
                },
                60
            ),
            Status::Downloading
        );
        assert_eq!(
            derive(
                &Inputs {
                    hashing: true,
                    active: false,
                    ..base()
                },
                60
            ),
            Status::Checking
        );
    }

    #[test]
    fn inactive_states() {
        let paused = Inputs {
            active: false,
            ..base()
        };
        assert_eq!(derive(&paused, 60), Status::Paused);
        // Started but paused stays Paused even when complete (it isn't seeding).
        assert_eq!(
            derive(
                &Inputs {
                    complete: true,
                    ..paused
                },
                60
            ),
            Status::Paused
        );
        let stopped = Inputs {
            started: false,
            open: false,
            active: false,
            ..base()
        };
        assert_eq!(derive(&stopped, 60), Status::Paused);
        assert_eq!(
            derive(
                &Inputs {
                    complete: true,
                    ..stopped
                },
                60
            ),
            Status::Completed
        );
        assert_eq!(
            derive(
                &Inputs {
                    queued: true,
                    ..stopped
                },
                60
            ),
            Status::Queued
        );
        // A seed waiting for a seeding slot (E10.1).
        assert_eq!(
            derive(
                &Inputs {
                    queued: true,
                    complete: true,
                    ..stopped
                },
                60
            ),
            Status::Queued
        );
    }

    #[test]
    fn external_pauses() {
        let paused = Inputs {
            active: false,
            ..base()
        };
        assert!(external_pause(Status::Paused, &paused, false));
        assert!(!external_pause(Status::Paused, &paused, true));
        let stopped = Inputs {
            started: false,
            ..paused
        };
        assert!(!external_pause(Status::Paused, &stopped, false));
    }

    #[test]
    fn messages() {
        assert_eq!(classify_message(""), MessageClass::None);
        assert_eq!(
            classify_message("Tracker: [Couldn't resolve host name]"),
            MessageClass::Tracker
        );
        assert_eq!(
            classify_message("Storage error: [File chunk write error: No space left on device]"),
            MessageClass::Error
        );
        assert_eq!(
            classify_message("Command on torrent creation failed: Junk at end of input."),
            MessageClass::Error
        );
        let tracker = Inputs {
            message: MessageClass::Tracker,
            ..base()
        };
        assert_eq!(
            derive(&tracker, 60),
            Status::Downloading,
            "tracker trouble alone is not an error"
        );
        assert_eq!(
            derive(
                &Inputs {
                    trackers_all_failing: true,
                    ..tracker
                },
                60
            ),
            Status::Errored
        );
        // …but not for seeds or paused torrents.
        assert_eq!(
            derive(
                &Inputs {
                    trackers_all_failing: true,
                    complete: true,
                    ..tracker
                },
                60
            ),
            Status::Seeding
        );
        assert_eq!(
            derive(
                &Inputs {
                    trackers_all_failing: true,
                    active: false,
                    ..tracker
                },
                60
            ),
            Status::Paused
        );
        assert_eq!(
            derive(
                &Inputs {
                    message: MessageClass::Error,
                    ..base()
                },
                60
            ),
            Status::Errored
        );
    }

    #[test]
    fn order_is_the_sort_order() {
        let mut v = Status::ALL.to_vec();
        v.sort();
        assert_eq!(v, Status::ALL);
        assert_eq!(
            Status::ALL.iter().map(|s| s.index()).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
    }
}
