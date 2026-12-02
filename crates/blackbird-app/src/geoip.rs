//! Peer countries (plan E7.3), from a MaxMind-format database the user supplies (DB-IP
//! Lite or GeoLite2 Country). Nothing is bundled: those databases come with licence terms
//! (attribution for DB-IP, an account for MaxMind) that are the user's to accept.

use std::net::IpAddr;
use std::path::Path;

pub struct GeoIp {
    reader: maxminddb::Reader<Vec<u8>>,
    /// The database's own description, shown as attribution.
    pub source: String,
}

impl GeoIp {
    pub fn open(path: &Path) -> Result<GeoIp, String> {
        let reader = maxminddb::Reader::open_readfile(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let meta = reader.metadata();
        let kind = meta.database_type.to_ascii_lowercase();
        if !kind.contains("country") && !kind.contains("city") {
            return Err(format!(
                "{} is a {} database, not a country one",
                path.display(),
                meta.database_type
            ));
        }
        let source = meta
            .description
            .get("en")
            .cloned()
            .unwrap_or_else(|| meta.database_type.clone());
        Ok(GeoIp { reader, source })
    }

    /// The ISO 3166-1 code for `ip`, if the database knows it.
    pub fn country(&self, ip: &str) -> Option<String> {
        let ip: IpAddr = ip.trim_matches(['[', ']']).parse().ok()?;
        let found = self.reader.lookup(ip).ok()?;
        let c: maxminddb::geoip2::Country = found.decode().ok()??;
        c.country.iso_code.map(str::to_owned)
    }
}

/// `DE` → 🇩🇪 (regional indicator symbols).
pub fn flag(code: &str) -> String {
    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
        return String::new();
    }
    code.to_ascii_uppercase()
        .chars()
        .filter_map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal MaxMind DB: one tree node whose both branches point at
    /// `{"country": {"iso_code": "DE"}}`, so every IPv4 address is in Germany.
    fn tiny_mmdb() -> Vec<u8> {
        fn s(out: &mut Vec<u8>, v: &str) {
            out.push(0x40 | v.len() as u8);
            out.extend_from_slice(v.as_bytes());
        }
        fn u16v(out: &mut Vec<u8>, v: u16) {
            out.push(0xA0 | 2);
            out.extend_from_slice(&v.to_be_bytes());
        }
        let mut db = vec![0, 0, 17, 0, 0, 17]; // node_count 1 + 16 + data offset 0
        db.extend_from_slice(&[0; 16]);
        db.push(0xE1);
        s(&mut db, "country");
        db.push(0xE1);
        s(&mut db, "iso_code");
        s(&mut db, "DE");
        db.extend_from_slice(b"\xAB\xCD\xEFMaxMind.com");
        db.push(0xE0 | 9);
        s(&mut db, "node_count");
        db.extend_from_slice(&[0xC0 | 1, 1]);
        s(&mut db, "record_size");
        u16v(&mut db, 24);
        s(&mut db, "ip_version");
        u16v(&mut db, 4);
        s(&mut db, "database_type");
        s(&mut db, "Test-Country");
        s(&mut db, "languages");
        db.extend_from_slice(&[1, 4]); // array of 1 (extended type 11)
        s(&mut db, "en");
        s(&mut db, "binary_format_major_version");
        u16v(&mut db, 2);
        s(&mut db, "binary_format_minor_version");
        u16v(&mut db, 0);
        s(&mut db, "build_epoch");
        db.extend_from_slice(&[1, 2, 1]); // uint64 (extended type 9) = 1
        s(&mut db, "description");
        db.push(0xE1);
        s(&mut db, "en");
        s(&mut db, "Test DB");
        db
    }

    #[test]
    fn looks_up_countries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiny.mmdb");
        std::fs::write(&path, tiny_mmdb()).unwrap();
        let g = GeoIp::open(&path).unwrap();
        assert_eq!(g.source, "Test DB");
        assert_eq!(g.country("203.0.113.7").as_deref(), Some("DE"));
        assert_eq!(g.country("not an ip"), None);
    }

    #[test]
    fn flags_and_bad_files() {
        assert_eq!(flag("de"), "🇩🇪");
        assert_eq!(flag("XYZ"), "");
        assert!(GeoIp::open(Path::new("/nonexistent.mmdb")).is_err());
        let dir = tempfile::tempdir().unwrap();
        let junk = dir.path().join("junk.mmdb");
        std::fs::write(&junk, b"not a database").unwrap();
        assert!(GeoIp::open(&junk).is_err());
    }
}
