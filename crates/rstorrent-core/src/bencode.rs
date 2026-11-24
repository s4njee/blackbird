//! Minimal bencode: enough to read `.torrent` files, compute their info-hash, and write
//! them (fixtures, fast-resume data).

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Bencode {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Bencode>),
    Dict(BTreeMap<Vec<u8>, Bencode>),
}

impl Bencode {
    pub fn str(s: &str) -> Self {
        Bencode::Bytes(s.as_bytes().to_vec())
    }

    pub fn dict<const N: usize>(entries: [(&str, Bencode); N]) -> Self {
        Bencode::Dict(
            entries
                .into_iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&Bencode> {
        match self {
            Bencode::Dict(d) => d.get(key.as_bytes()),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Bencode::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Bencode::Bytes(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Bencode]> {
        match self {
            Bencode::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out);
        out
    }

    fn encode_into(&self, out: &mut Vec<u8>) {
        match self {
            Bencode::Int(i) => out.extend_from_slice(format!("i{i}e").as_bytes()),
            Bencode::Bytes(b) => {
                out.extend_from_slice(format!("{}:", b.len()).as_bytes());
                out.extend_from_slice(b);
            }
            Bencode::List(items) => {
                out.push(b'l');
                items.iter().for_each(|i| i.encode_into(out));
                out.push(b'e');
            }
            // BTreeMap iterates in sorted key order, as bencode requires.
            Bencode::Dict(map) => {
                out.push(b'd');
                for (k, v) in map {
                    Bencode::Bytes(k.clone()).encode_into(out);
                    v.encode_into(out);
                }
                out.push(b'e');
            }
        }
    }
}

/// Decode a whole document.
pub fn decode(data: &[u8]) -> Option<Bencode> {
    let (v, end) = parse(data, 0)?;
    (end == data.len()).then_some(v)
}

/// SHA-1 of the raw `info` dictionary bytes: the v1 info-hash, upper-case hex like rtorrent.
pub fn info_hash_hex(torrent: &[u8]) -> Option<String> {
    let span = info_span(torrent)?;
    Some(
        sha1_smol::Sha1::from(&torrent[span])
            .digest()
            .to_string()
            .to_uppercase(),
    )
}

fn info_span(data: &[u8]) -> Option<std::ops::Range<usize>> {
    if data.first() != Some(&b'd') {
        return None;
    }
    let mut pos = 1;
    while data.get(pos) != Some(&b'e') {
        let (key, after_key) = parse(data, pos)?;
        let (_, after_val) = parse(data, after_key)?;
        if key.as_bytes() == Some(b"info") {
            return Some(after_key..after_val);
        }
        pos = after_val;
    }
    None
}

fn parse(data: &[u8], pos: usize) -> Option<(Bencode, usize)> {
    match *data.get(pos)? {
        b'i' => {
            let end = pos + data[pos..].iter().position(|&b| b == b'e')?;
            let n = std::str::from_utf8(&data[pos + 1..end])
                .ok()?
                .parse()
                .ok()?;
            Some((Bencode::Int(n), end + 1))
        }
        b'l' => {
            let mut items = Vec::new();
            let mut p = pos + 1;
            while *data.get(p)? != b'e' {
                let (v, next) = parse(data, p)?;
                items.push(v);
                p = next;
            }
            Some((Bencode::List(items), p + 1))
        }
        b'd' => {
            let mut map = BTreeMap::new();
            let mut p = pos + 1;
            while *data.get(p)? != b'e' {
                let (k, next) = parse(data, p)?;
                let (v, next) = parse(data, next)?;
                map.insert(k.as_bytes()?.to_vec(), v);
                p = next;
            }
            Some((Bencode::Dict(map), p + 1))
        }
        b'0'..=b'9' => {
            let colon = pos + data[pos..].iter().position(|&b| b == b':')?;
            let len: usize = std::str::from_utf8(&data[pos..colon]).ok()?.parse().ok()?;
            let start = colon + 1;
            let bytes = data.get(start..start + len)?.to_vec();
            Some((Bencode::Bytes(bytes), start + len))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_info_hash() {
        let info = Bencode::dict([
            ("name", Bencode::str("x")),
            ("length", Bencode::Int(3)),
            ("piece length", Bencode::Int(16384)),
            ("pieces", Bencode::Bytes(vec![0; 20])),
        ]);
        let doc = Bencode::dict([
            ("announce", Bencode::str("http://t/a")),
            ("info", info.clone()),
        ]);
        let bytes = doc.encode();
        assert_eq!(decode(&bytes), Some(doc));
        let expected = sha1_smol::Sha1::from(info.encode())
            .digest()
            .to_string()
            .to_uppercase();
        assert_eq!(info_hash_hex(&bytes), Some(expected));
        assert_eq!(decode(b"i1e trailing"), None);
    }
}
