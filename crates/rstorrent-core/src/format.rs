//! Display formatting shared by the app and the CLI (binary units, as in the design).

/// `1.38 GiB`, `228 MiB`, `512 B`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    match u {
        0 => format!("{n} B"),
        _ if v >= 100.0 => format!("{v:.0} {}", UNITS[u]),
        _ => format!("{v:.2} {}", UNITS[u]),
    }
}

/// `18.4 MiB/s`, `412 KiB/s`, `—` for zero (the design's rate cells).
pub fn rate(bytes_per_sec: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes_per_sec == 0 {
        "—".into()
    } else if bytes_per_sec as f64 >= MIB {
        format!("{:.1} MiB/s", bytes_per_sec as f64 / MIB)
    } else {
        format!("{} KiB/s", (bytes_per_sec as f64 / 1024.0).round().max(1.0))
    }
}

/// `31s`, `1m 44s`, `1h 22m`, `3d 4h`; `∞` while seeding, `—` otherwise when unknown.
pub fn eta(secs: Option<u32>, seeding: bool) -> String {
    match secs {
        None if seeding => "∞".into(),
        None => "—".into(),
        Some(s) => {
            let s = s as u64;
            match s {
                0..60 => format!("{s}s"),
                60..3600 => format!("{}m {}s", s / 60, s % 60),
                3600..86400 => format!("{}h {}m", s / 3600, (s % 3600) / 60),
                _ => format!("{}d {}h", s / 86400, (s % 86400) / 3600),
            }
        }
    }
}

/// `0.08`, `3.41` from per-mille.
pub fn ratio(permille: u32) -> String {
    format!("{:.2}", permille as f64 / 1000.0)
}

/// `10-31 09:14` in local time, as in the design's Added column; `—` for 0.
pub fn short_date(unix: i64) -> String {
    local(unix)
        .map(|t| t.strftime("%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

/// `2026-10-31 09:14` in local time; `—` for 0.
pub fn long_date(unix: i64) -> String {
    local(unix)
        .map(|t| t.strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

fn local(unix: i64) -> Option<jiff::Zoned> {
    if unix <= 0 {
        return None;
    }
    let ts = jiff::Timestamp::from_second(unix).ok()?;
    Some(ts.to_zoned(jiff::tz::TimeZone::system()))
}

/// `48 (1204)`: connected (swarm), `?` before the first scrape.
pub fn peers(connected: u32, swarm: Option<u32>) -> String {
    match swarm {
        Some(s) => format!("{connected} ({s})"),
        None => format!("{connected} (?)"),
    }
}

/// `62.0%`.
pub fn percent(fraction: f32) -> String {
    format!("{:.1}%", (fraction * 100.0).clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(228 * 1024 * 1024), "228 MiB");
        assert_eq!(bytes(1_481_763_717), "1.38 GiB");
        assert_eq!(rate(0), "—");
        assert_eq!(rate(19_293_798), "18.4 MiB/s");
        assert_eq!(rate(421_888), "412 KiB/s");
        assert_eq!(rate(10), "1 KiB/s");
    }

    #[test]
    fn etas_and_ratios() {
        assert_eq!(eta(Some(31), false), "31s");
        assert_eq!(eta(Some(104), false), "1m 44s");
        assert_eq!(eta(Some(4920), false), "1h 22m");
        assert_eq!(eta(Some(3 * 86400 + 4 * 3600), false), "3d 4h");
        assert_eq!(eta(None, true), "∞");
        assert_eq!(eta(None, false), "—");
        assert_eq!(ratio(3410), "3.41");
        assert_eq!(percent(0.274), "27.4%");
        assert_eq!(peers(48, Some(1204)), "48 (1204)");
        assert_eq!(peers(0, None), "0 (?)");
    }

    #[test]
    fn dates() {
        assert_eq!(short_date(0), "—");
        let s = short_date(1_793_495_000);
        assert_eq!(s.len(), 11, "{s}");
        assert_eq!(long_date(1_793_495_000).len(), 16);
    }
}
