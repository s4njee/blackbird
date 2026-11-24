//! SCGI framing (<https://python.ca/scgi/protocol.txt>).

use crate::{Error, Result};

/// Largest request or response body accepted (1 GiB); anything bigger is an attack or a bug.
pub const MAX_BODY: usize = 1 << 30;

/// Frame a request body. `CONTENT_LENGTH` must be the first header.
pub fn encode_request(body: &[u8], content_type: &str) -> Vec<u8> {
    let len = body.len().to_string();
    let mut headers = Vec::with_capacity(96);
    for (k, v) in [
        ("CONTENT_LENGTH", len.as_str()),
        ("SCGI", "1"),
        ("REQUEST_METHOD", "POST"),
        ("CONTENT_TYPE", content_type),
    ] {
        headers.extend_from_slice(k.as_bytes());
        headers.push(0);
        headers.extend_from_slice(v.as_bytes());
        headers.push(0);
    }
    let mut out = Vec::with_capacity(headers.len() + body.len() + 8);
    out.extend_from_slice(headers.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(&headers);
    out.push(b',');
    out.extend_from_slice(body);
    out
}

/// Split a response into its status code and body. rtorrent sends CGI-style headers
/// (`Status: 200 OK`, `Content-Type`, `Content-Length`); a missing `Status` means 200.
pub fn decode_response(raw: &[u8]) -> Result<(u16, &[u8])> {
    let (head, body) = split_head(raw).ok_or_else(|| Error::Scgi(cut_off_or_foreign(raw)))?;
    let head = std::str::from_utf8(head).map_err(|_| Error::Scgi("non-UTF-8 headers".into()))?;
    let mut status = 200;
    let mut content_length = None;
    for line in head.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        if k.eq_ignore_ascii_case("status") {
            status = v
                .split_whitespace()
                .next()
                .and_then(|c| c.parse().ok())
                .ok_or_else(|| Error::Scgi(format!("bad status line {v:?}")))?;
        } else if k.eq_ignore_ascii_case("content-length") {
            content_length = v.parse::<usize>().ok();
        }
    }
    let body = match content_length {
        Some(n) if n <= body.len() => &body[..n],
        Some(n) => {
            return Err(Error::Scgi(format!(
                "{INTERRUPTED}: the response was cut off ({} of {n} bytes)",
                body.len()
            )));
        }
        None => body,
    };
    Ok((status, body))
}

/// Prefix of SCGI errors where the daemon stopped mid-response (vs. not speaking SCGI).
pub const INTERRUPTED: &str = "interrupted";

/// Without a header terminator: nothing at all, half a header block, or something that
/// isn't SCGI (an SSH banner, say).
fn cut_off_or_foreign(raw: &[u8]) -> String {
    if raw.is_empty() {
        return format!("{INTERRUPTED}: the connection closed without a response");
    }
    let text = String::from_utf8_lossy(raw);
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .collect();
    let header_like = |l: &&str| {
        l.split_once(':').is_some_and(|(k, _)| {
            !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    };
    // Every complete line looks like `Name: value`: the rest just never arrived.
    let complete = lines.len().saturating_sub(1);
    if lines.iter().take(complete.max(1)).all(header_like) {
        format!("{INTERRUPTED}: the response was cut off in its headers")
    } else {
        "no header terminator".into()
    }
}

fn split_head(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(i) = find(raw, b"\r\n\r\n") {
        return Some((&raw[..i], &raw[i + 4..]));
    }
    find(raw, b"\n\n").map(|i| (&raw[..i], &raw[i + 2..]))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------- server side (mock)

/// A parsed SCGI request.
#[derive(Debug)]
pub struct Request {
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Try to parse a complete request from `buf`. `Ok(None)` means more bytes are needed.
pub fn parse_request(buf: &[u8]) -> Result<Option<Request>> {
    let Some(colon) = buf.iter().position(|&b| b == b':') else {
        return if buf.len() > 10 {
            Err(Error::Scgi("netstring length too long".into()))
        } else {
            Ok(None)
        };
    };
    let hlen: usize = std::str::from_utf8(&buf[..colon])
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Scgi("bad netstring length".into()))?;
    let hstart = colon + 1;
    let hend = hstart
        .checked_add(hlen)
        .ok_or_else(|| Error::Scgi("netstring length overflows".into()))?;
    if buf.len() <= hend {
        return Ok(None);
    }
    if buf[hstart + hlen] != b',' {
        return Err(Error::Scgi("netstring missing ','".into()));
    }
    let mut fields = buf[hstart..hstart + hlen].split(|&b| b == 0);
    let mut headers = Vec::new();
    while let (Some(k), Some(v)) = (fields.next(), fields.next()) {
        if k.is_empty() {
            break;
        }
        headers.push((
            String::from_utf8_lossy(k).into_owned(),
            String::from_utf8_lossy(v).into_owned(),
        ));
    }
    let clen: usize = headers
        .first()
        .filter(|(k, _)| k == "CONTENT_LENGTH")
        .and_then(|(_, v)| v.parse().ok())
        .ok_or_else(|| Error::Scgi("CONTENT_LENGTH must be the first header".into()))?;
    if clen > MAX_BODY {
        return Err(Error::Scgi(format!(
            "CONTENT_LENGTH {clen} exceeds the {MAX_BODY}-byte limit"
        )));
    }
    let bstart = hend + 1;
    if buf.len() < bstart + clen {
        return Ok(None);
    }
    Ok(Some(Request {
        headers,
        body: buf[bstart..bstart + clen].to_vec(),
    }))
}

/// Frame a response the way rtorrent does.
pub fn encode_response(body: &[u8], content_type: &str) -> Vec<u8> {
    let mut out = format!(
        "Status: 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_round_trip() {
        let framed = encode_request(b"<xml/>", "text/xml");
        assert!(framed.starts_with(b"66:CONTENT_LENGTH\x006\x00"));
        assert!(
            parse_request(&framed[..framed.len() - 1])
                .unwrap()
                .is_none()
        );
        let req = parse_request(&framed).unwrap().unwrap();
        assert_eq!(req.body, b"<xml/>");
        assert_eq!(req.header("CONTENT_TYPE"), Some("text/xml"));
    }

    #[test]
    fn huge_lengths_are_rejected_not_overflowed() {
        // Found by cargo-fuzz: CONTENT_LENGTH = usize::MAX overflowed `bstart + clen`.
        let crash = b"66:CONTENT_LENGTH\x0000000000018446744073709551615\x0000000aRNTENT_L\x00\x00\x00\x00xml\x00,/";
        assert!(parse_request(crash).is_err());
        assert!(parse_request(b"18446744073709551615:x").is_err());
        let too_big = encode_request(b"", "text/xml");
        let too_big = String::from_utf8(too_big).unwrap().replacen(
            "CONTENT_LENGTH\x000",
            "CONTENT_LENGTH\x002000000000",
            1,
        );
        let fixed_len = format!(
            "{}:{}",
            too_big
                .split_once(':')
                .unwrap()
                .1
                .split_once(',')
                .unwrap()
                .0
                .len(),
            too_big.split_once(':').unwrap().1
        );
        assert!(parse_request(fixed_len.as_bytes()).is_err());
    }

    #[test]
    fn response_parsing() {
        let raw = encode_response(b"hello", "text/xml");
        assert_eq!(decode_response(&raw).unwrap(), (200, &b"hello"[..]));
        assert_eq!(
            decode_response(b"Status: 500 Internal\r\n\r\nx").unwrap().0,
            500
        );
        assert_eq!(
            decode_response(b"Content-Type: text/xml\n\nbody").unwrap(),
            (200, &b"body"[..])
        );
        assert!(decode_response(b"Content-Length: 10\r\n\r\nshort").is_err());
        assert!(decode_response(b"no headers").is_err());
    }
}
