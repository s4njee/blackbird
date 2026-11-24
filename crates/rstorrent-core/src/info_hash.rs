use std::fmt;
use std::str::FromStr;

/// A v1 (SHA-1) info-hash, the key rtorrent uses for every download.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InfoHash(pub [u8; 20]);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("info-hash must be 40 hex characters, got {0:?}")]
pub struct ParseInfoHashError(pub String);

impl FromStr for InfoHash {
    type Err = ParseInfoHashError;

    /// Parses the 40-character hex form rtorrent returns from `d.hash` (upper case).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseInfoHashError(s.to_owned());
        let bytes = s.as_bytes();
        if bytes.len() != 40 {
            return Err(err());
        }
        let mut out = [0u8; 20];
        for (i, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
            let hi = (pair[0] as char).to_digit(16).ok_or_else(err)?;
            let lo = (pair[1] as char).to_digit(16).ok_or_else(err)?;
            out[i] = (hi << 4 | lo) as u8;
        }
        Ok(InfoHash(out))
    }
}

impl fmt::Display for InfoHash {
    /// Upper-case hex, matching rtorrent so the string can be passed straight back as a target.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            write!(f, "{b:02X}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for InfoHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "InfoHash({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = "0123456789ABCDEF0123456789ABCDEF01234567";
        let h: InfoHash = s.parse().unwrap();
        assert_eq!(h.to_string(), s);
        assert_eq!(s.to_lowercase().parse::<InfoHash>().unwrap(), h);
    }

    #[test]
    fn rejects_bad_input() {
        assert!("abc".parse::<InfoHash>().is_err());
        assert!(
            "zz23456789ABCDEF0123456789ABCDEF01234567"
                .parse::<InfoHash>()
                .is_err()
        );
    }
}
