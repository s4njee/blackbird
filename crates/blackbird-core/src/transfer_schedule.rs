//! Hourly, Monday-first local time schedule shared by the desktop editor and engine.
use jiff::{Timestamp, Zoned, tz::TimeZone};
use serde::{Deserialize, Serialize};

pub(crate) const HOLD: &str = "rstorrent.schedule_held";
pub const HOURS: usize = 7 * 24;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Leave the original alternative-limit schedule in charge of the rates.
    #[default]
    Legacy,
    Normal,
    Alternative,
    Seed,
    Pause,
    Limit1,
    Limit2,
    Limit3,
}

impl Mode {
    pub const ALL: [Self; 8] = [
        Self::Legacy,
        Self::Normal,
        Self::Alternative,
        Self::Seed,
        Self::Pause,
        Self::Limit1,
        Self::Limit2,
        Self::Limit3,
    ];

    pub fn blocks(self, complete: bool) -> bool {
        self == Self::Pause || self == Self::Seed && !complete
    }

    pub fn profile_index(self) -> Option<usize> {
        match self {
            Self::Limit1 => Some(0),
            Self::Limit2 => Some(1),
            Self::Limit3 => Some(2),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Legacy => "Existing schedule",
            Self::Normal => "Normal",
            Self::Alternative => "Alternative limits",
            Self::Seed => "Seeding only",
            Self::Pause => "Pause all",
            Self::Limit1 => "Limited 1",
            Self::Limit2 => "Limited 2",
            Self::Limit3 => "Limited 3",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateProfile {
    pub name: String,
    pub down_kib: u64,
    pub up_kib: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferSchedule {
    pub enabled: bool,
    pub timezone: String,
    pub hours: Vec<Mode>,
    pub profiles: [RateProfile; 3],
}

impl Default for TransferSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            timezone: TimeZone::system().iana_name().unwrap_or("UTC").to_owned(),
            hours: vec![Mode::Legacy; HOURS],
            profiles: std::array::from_fn(|i| RateProfile {
                name: format!("Limited {}", i + 1),
                down_kib: 0,
                up_kib: 0,
            }),
        }
    }
}

impl TransferSchedule {
    pub fn validate(&self) -> Result<(), String> {
        if self.hours.len() != HOURS {
            return Err("The transfer schedule must contain 168 hours.".into());
        }
        for (i, profile) in self.profiles.iter().enumerate() {
            if profile.name.trim().is_empty()
                || profile.name.chars().count() > 40
                || profile.name.chars().any(char::is_control)
            {
                return Err(format!(
                    "Rate profile {} needs a name of up to 40 characters.",
                    i + 1
                ));
            }
            if profile.down_kib > 1_000_000_000 || profile.up_kib > 1_000_000_000 {
                return Err(format!(
                    "Rate profile {} has an invalid rate. Use 0 for unlimited.",
                    i + 1
                ));
            }
        }
        TimeZone::get(&self.timezone)
            .map_err(|_| "Enter an IANA time zone, such as America/Chicago or UTC.".to_owned())?;
        Ok(())
    }

    pub fn title(&self, mode: Mode) -> &str {
        mode.profile_index()
            .map(|i| self.profiles[i].name.as_str())
            .unwrap_or_else(|| mode.title())
    }

    pub fn mode(&self, time: Timestamp) -> Mode {
        if !self.enabled {
            return Mode::Legacy;
        }
        let Ok(zone) = TimeZone::get(&self.timezone) else {
            return Mode::Legacy;
        };
        self.mode_in(time.to_zoned(zone))
    }

    fn mode_in(&self, local: Zoned) -> Mode {
        let hour = local.weekday().to_monday_zero_offset() as usize * 24 + local.hour() as usize;
        self.hours.get(hour).copied().unwrap_or_default()
    }

    pub fn next(&self, now: Timestamp) -> Option<(Zoned, Mode)> {
        if !self.enabled {
            return None;
        }
        let zone = TimeZone::get(&self.timezone).ok()?;
        let active = self.mode_in(now.to_zoned(zone.clone()));
        if self.hours.iter().all(|m| *m == active) {
            return None;
        }
        let start = now.as_second().div_euclid(60) * 60;
        (1..=8 * 24 * 60).find_map(|minute| {
            let at = Timestamp::from_second(start + 60 * minute)
                .ok()?
                .to_zoned(zone.clone());
            let mode = self.mode_in(at.clone());
            (mode != active).then_some((at, mode))
        })
    }

    /// Apply a half-open range to each selected day. A range that wraps after
    /// midnight applies its morning hours to the next day, including Sunday→Monday.
    pub fn apply(&mut self, days: [bool; 7], start: usize, end: usize, mode: Mode) -> bool {
        if !days.contains(&true)
            || start >= 24
            || end > 24
            || start == end
            || self.hours.len() != HOURS
        {
            return false;
        }
        let count = if end > start {
            end - start
        } else {
            24 - start + end
        };
        for (day, selected) in days.into_iter().enumerate() {
            if selected {
                for offset in 0..count {
                    self.hours[(day * 24 + start + offset) % HOURS] = mode;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_blocks_and_wrap_week() {
        let mut week = TransferSchedule::default();
        assert!(week.apply(
            [true, true, true, true, true, false, false],
            9,
            17,
            Mode::Seed
        ));
        assert_eq!(week.hours.iter().filter(|m| **m == Mode::Seed).count(), 40);
        assert!(week.apply(
            [false, false, false, false, false, false, true],
            22,
            2,
            Mode::Pause
        ));
        assert_eq!(week.hours[167], Mode::Pause);
        assert_eq!(week.hours[..3], [Mode::Pause, Mode::Pause, Mode::Legacy]);
        assert!(!week.apply([true; 7], 2, 2, Mode::Seed));
    }
}
