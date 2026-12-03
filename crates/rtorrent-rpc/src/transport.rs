//! Byte transports: SCGI over Unix sockets / TCP (one connection per request, as rtorrent
//! closes after each response) and HTTP/1.1 with keep-alive, basic auth and optional TLS.

use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use futures_lite::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use futures_rustls::TlsConnector;

use crate::endpoint::HttpUrl;
use crate::tls::{self, Fingerprint};
use crate::{Endpoint, Error, Result, scgi};

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// One SCGI request/response over a fresh connection.
pub(crate) async fn scgi_round_trip(
    endpoint: &Endpoint,
    body: &[u8],
    content_type: &str,
) -> Result<Vec<u8>> {
    let request = scgi::encode_request(body, content_type);
    let raw = match endpoint {
        #[cfg(unix)]
        Endpoint::Unix(path) => {
            let mut s = async_net::unix::UnixStream::connect(path).await?;
            write_then_read_to_end(&mut s, &request).await?
        }
        #[cfg(not(unix))]
        Endpoint::Unix(_) => {
            return Err(Error::Endpoint(
                endpoint.to_string(),
                "Unix sockets need a Unix OS",
            ));
        }
        Endpoint::Tcp(addr) => {
            let mut s = async_net::TcpStream::connect(addr.as_str()).await?;
            s.set_nodelay(true)?;
            write_then_read_to_end(&mut s, &request).await?
        }
        Endpoint::Http(_) => unreachable!("HTTP endpoints use HttpTransport"),
        Endpoint::Ssh(_) => unreachable!("SSH endpoints go through their tunnel's socket"),
    };
    let (status, body) = scgi::decode_response(&raw)?;
    if status != 200 {
        return Err(Error::Status(status));
    }
    Ok(body.to_vec())
}

async fn write_then_read_to_end<S: Stream>(stream: &mut S, request: &[u8]) -> Result<Vec<u8>> {
    stream.write_all(request).await?;
    stream.flush().await?;
    let mut raw = Vec::with_capacity(16 * 1024);
    stream.read_to_end(&mut raw).await?;
    Ok(raw)
}

const MAX_IDLE: usize = 4;
const MAX_HEADER: usize = 64 * 1024;

struct Conn {
    stream: Box<dyn Stream>,
    buf: Vec<u8>,
}

/// HTTP/1.1 client for one origin. Idle connections are kept for reuse.
pub(crate) struct HttpTransport {
    url: HttpUrl,
    authorization: Option<String>,
    pin: Option<Fingerprint>,
    tls: OnceLock<std::result::Result<TlsConnector, String>>,
    idle: Mutex<Vec<Conn>>,
}

/// Outcome of one exchange on a connection.
enum Failure {
    /// Nothing came back on a reused connection: the server had closed it. Safe to retry.
    Stale(Error),
    Fatal(Error),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure::Fatal(e)
    }
}

impl HttpTransport {
    pub(crate) fn new(
        url: HttpUrl,
        basic_auth: Option<(String, String)>,
        pin: Option<Fingerprint>,
    ) -> Self {
        let authorization = basic_auth.map(|(user, pass)| {
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
            )
        });
        HttpTransport {
            url,
            authorization,
            pin,
            tls: OnceLock::new(),
            idle: Mutex::new(Vec::new()),
        }
    }

    pub(crate) async fn post(&self, body: &[u8], content_type: &str) -> Result<Vec<u8>> {
        let reused = self.idle.lock().unwrap().pop();
        if let Some(conn) = reused {
            match self.exchange(conn, body, content_type, true).await {
                Ok(r) => return Ok(r),
                Err(Failure::Stale(_)) => {}
                Err(Failure::Fatal(e)) => return Err(e),
            }
        }
        let conn = self.connect().await?;
        match self.exchange(conn, body, content_type, false).await {
            Ok(r) => Ok(r),
            Err(Failure::Stale(e) | Failure::Fatal(e)) => Err(e),
        }
    }

    async fn connect(&self) -> Result<Conn> {
        let tcp = async_net::TcpStream::connect(self.url.socket_addr()).await?;
        tcp.set_nodelay(true)?;
        let stream: Box<dyn Stream> = if self.url.tls {
            let connector = self
                .tls
                .get_or_init(|| tls::connector(self.pin).map_err(|e| e.to_string()))
                .clone()
                .map_err(Error::Tls)?;
            let tls = connector
                .connect(tls::server_name(&self.url.host)?, tcp)
                .await
                .map_err(|e| Error::Tls(e.to_string()))?;
            Box::new(tls)
        } else {
            Box::new(tcp)
        };
        Ok(Conn {
            stream,
            buf: Vec::new(),
        })
    }

    async fn exchange(
        &self,
        mut conn: Conn,
        body: &[u8],
        content_type: &str,
        reused: bool,
    ) -> Result<Vec<u8>, Failure> {
        let mut head = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Blackbird/{}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccept: */*\r\n",
            self.url.path,
            self.url.authority(),
            env!("CARGO_PKG_VERSION"),
            body.len()
        );
        if let Some(a) = &self.authorization {
            head.push_str("Authorization: ");
            head.push_str(a);
            head.push_str("\r\n");
        }
        head.push_str("\r\n");
        let stale = |e: Error| {
            if reused {
                Failure::Stale(e)
            } else {
                Failure::Fatal(e)
            }
        };
        let mut request = head.into_bytes();
        request.extend_from_slice(body);
        conn.stream
            .write_all(&request)
            .await
            .map_err(|e| stale(e.into()))?;
        conn.stream.flush().await.map_err(|e| stale(e.into()))?;

        // Response head.
        let head_end = loop {
            if let Some(i) = find(&conn.buf, b"\r\n\r\n") {
                break i + 4;
            }
            if conn.buf.len() > MAX_HEADER {
                return Err(Error::Http("response headers too large".into()).into());
            }
            let n = read_more(&mut conn).await.map_err(|e| {
                if conn.buf.is_empty() {
                    stale(e)
                } else {
                    e.into()
                }
            })?;
            if n == 0 {
                let e = Error::Http("connection closed before a response".into());
                return Err(if conn.buf.is_empty() {
                    stale(e)
                } else {
                    e.into()
                });
            }
        };
        let head = parse_head(&conn.buf[..head_end])?;

        // Body.
        let (payload, consumed, reusable) = if head.chunked {
            loop {
                if let Some((payload, used)) = decode_chunked(&conn.buf[head_end..])? {
                    break (payload, head_end + used, !head.close);
                }
                if read_more(&mut conn).await? == 0 {
                    return Err(
                        Error::Http("connection closed inside a chunked body".into()).into(),
                    );
                }
            }
        } else if let Some(len) = head.content_length {
            if len > scgi::MAX_BODY {
                return Err(Error::Http(format!(
                    "Content-Length {len} exceeds the {}-byte limit",
                    scgi::MAX_BODY
                ))
                .into());
            }
            while conn.buf.len() < head_end + len {
                if read_more(&mut conn).await? == 0 {
                    return Err(Error::Http("connection closed before the full body".into()).into());
                }
            }
            (
                conn.buf[head_end..head_end + len].to_vec(),
                head_end + len,
                !head.close,
            )
        } else {
            while read_more(&mut conn).await? > 0 {
                if conn.buf.len() > head_end + scgi::MAX_BODY {
                    return Err(Error::Http("response body exceeds the size limit".into()).into());
                }
            }
            (conn.buf[head_end..].to_vec(), conn.buf.len(), false)
        };

        conn.buf.drain(..consumed);
        if reusable && conn.buf.is_empty() {
            let mut idle = self.idle.lock().unwrap();
            if idle.len() < MAX_IDLE {
                idle.push(conn);
            }
        }
        if head.status != 200 {
            return Err(Error::Status(head.status).into());
        }
        Ok(payload)
    }
}

/// Read whatever is available onto the end of the connection buffer. The buffer grows on the
/// heap: a large array here would be copied into every future that awaits it.
async fn read_more(conn: &mut Conn) -> Result<usize> {
    const CHUNK: usize = 64 * 1024;
    let len = conn.buf.len();
    conn.buf.resize(len + CHUNK, 0);
    let n = conn.stream.read(&mut conn.buf[len..]).await;
    conn.buf.truncate(len + *n.as_ref().unwrap_or(&0));
    Ok(n?)
}

struct Head {
    status: u16,
    content_length: Option<usize>,
    chunked: bool,
    close: bool,
    location: Option<String>,
}

fn parse_head(raw: &[u8]) -> Result<Head> {
    let text =
        std::str::from_utf8(raw).map_err(|_| Error::Http("non-UTF-8 response headers".into()))?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") {
        return Err(Error::Http(format!(
            "not an HTTP/1.x response: {status_line:?}"
        )));
    }
    let status = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Http(format!("bad status line {status_line:?}")))?;
    let mut head = Head {
        status,
        content_length: None,
        chunked: false,
        close: version == "HTTP/1.0",
        location: None,
    };
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim();
        if k.eq_ignore_ascii_case("content-length") {
            head.content_length = Some(
                v.parse()
                    .map_err(|_| Error::Http(format!("bad Content-Length {v:?}")))?,
            );
        } else if k.eq_ignore_ascii_case("transfer-encoding") {
            head.chunked = v.to_ascii_lowercase().contains("chunked");
        } else if k.eq_ignore_ascii_case("location") {
            head.location = Some(v.to_owned());
        } else if k.eq_ignore_ascii_case("connection") {
            let v = v.to_ascii_lowercase();
            head.close = v.contains("close") || (head.close && !v.contains("keep-alive"));
        }
    }
    Ok(head)
}

/// GET `url` (http or https, system roots), following up to 5 redirects, with a body
/// limit and an overall timeout. For `.torrent` links the client downloads itself (E6.2).
pub async fn http_get(url: &str, max_body: usize, timeout: std::time::Duration) -> Result<Vec<u8>> {
    let fetch = async {
        let mut url = url.to_owned();
        for _ in 0..=5 {
            let target = get_url(&url)?;
            let (head, body) = get_once(&target, max_body).await?;
            match (head.status, head.location) {
                (200, _) => return Ok(body),
                (301 | 302 | 303 | 307 | 308, Some(loc)) => url = resolve(&target, &loc),
                (status, _) => return Err(Error::Status(status)),
            }
        }
        Err(Error::Http("too many redirects".into()))
    };
    futures_lite::future::or(fetch, async {
        async_io::Timer::after(timeout).await;
        Err(Error::Timeout(timeout))
    })
    .await
}

/// Parse an http(s) URL for GET (a missing path is `/`, not the RPC default).
fn get_url(url: &str) -> Result<HttpUrl> {
    let Endpoint::Http(mut u) = url.parse::<Endpoint>()? else {
        return Err(Error::Http(format!("not an http(s) URL: {url}")));
    };
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or_default();
    if !rest.contains('/') {
        u.path = "/".into();
    }
    Ok(u)
}

fn resolve(base: &HttpUrl, location: &str) -> String {
    if location.starts_with("http://") || location.starts_with("https://") {
        return location.to_owned();
    }
    let scheme = if base.tls { "https" } else { "http" };
    if location.starts_with('/') {
        format!("{scheme}://{}{location}", base.authority())
    } else {
        let dir = base.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        format!("{scheme}://{}{dir}/{location}", base.authority())
    }
}

async fn get_once(url: &HttpUrl, max_body: usize) -> Result<(Head, Vec<u8>)> {
    let transport = HttpTransport::new(url.clone(), None, None);
    let mut conn = transport.connect().await?;
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Blackbird/{}\r\nAccept: application/x-bittorrent, */*\r\nConnection: close\r\n\r\n",
        url.path,
        url.authority(),
        env!("CARGO_PKG_VERSION")
    );
    conn.stream.write_all(request.as_bytes()).await?;
    conn.stream.flush().await?;
    // `Connection: close`: read to the end, within the limit.
    while read_more(&mut conn).await? > 0 {
        if conn.buf.len() > max_body + MAX_HEADER {
            return Err(Error::Http(format!(
                "response is larger than {max_body} bytes"
            )));
        }
    }
    let head_end = find(&conn.buf, b"\r\n\r\n")
        .ok_or_else(|| Error::Http("connection closed before a response".into()))?
        + 4;
    let head = parse_head(&conn.buf[..head_end])?;
    let rest = &conn.buf[head_end..];
    let body = if head.chunked {
        decode_chunked(rest)?
            .ok_or_else(|| Error::Http("connection closed inside a chunked body".into()))?
            .0
    } else if let Some(len) = head.content_length {
        rest.get(..len)
            .ok_or_else(|| Error::Http("connection closed before the full body".into()))?
            .to_vec()
    } else {
        rest.to_vec()
    };
    if body.len() > max_body {
        return Err(Error::Http(format!(
            "response is larger than {max_body} bytes"
        )));
    }
    Ok((head, body))
}

/// Decode a complete chunked body; `Ok(None)` if more bytes are needed.
fn decode_chunked(buf: &[u8]) -> Result<Option<(Vec<u8>, usize)>> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let Some(line_end) = find(&buf[pos..], b"\r\n") else {
            return Ok(None);
        };
        let size_line = std::str::from_utf8(&buf[pos..pos + line_end])
            .map_err(|_| Error::Http("bad chunk size".into()))?;
        let size_hex = size_line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_hex, 16)
            .map_err(|_| Error::Http(format!("bad chunk size {size_hex:?}")))?;
        if size > scgi::MAX_BODY || out.len() + size > scgi::MAX_BODY {
            return Err(Error::Http(format!(
                "chunked body exceeds the {}-byte limit",
                scgi::MAX_BODY
            )));
        }
        let data = pos + line_end + 2;
        if size == 0 {
            // Skip trailers up to the final empty line.
            return Ok(
                find(&buf[pos + line_end..], b"\r\n\r\n").map(|i| (out, pos + line_end + i + 4))
            );
        }
        if buf.len() < data + size + 2 {
            return Ok(None);
        }
        out.extend_from_slice(&buf[data..data + size]);
        pos = data + size + 2;
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Entry points for the fuzz targets only.
#[doc(hidden)]
pub fn fuzz_http_response(data: &[u8]) {
    if let Some(i) = find(data, b"\r\n\r\n") {
        let _ = parse_head(&data[..i + 4]);
        let _ = decode_chunked(&data[i + 4..]);
    }
    let _ = decode_chunked(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_bodies() {
        let body = b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n";
        assert_eq!(
            decode_chunked(body).unwrap(),
            Some((b"hello world".to_vec(), body.len()))
        );
        assert_eq!(decode_chunked(&body[..10]).unwrap(), None);
        assert_eq!(
            decode_chunked(b"0\r\nX-Trailer: y\r\n\r\n").unwrap(),
            Some((vec![], 19))
        );
        assert!(decode_chunked(b"zz\r\n").is_err());
        assert!(
            decode_chunked(b"ffffffffffffffff\r\nx").is_err(),
            "huge chunk sizes must not overflow"
        );
    }

    #[test]
    fn response_heads() {
        let h = parse_head(
            b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 12\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
        assert_eq!(
            (h.status, h.content_length, h.chunked, h.close),
            (401, Some(12), false, true)
        );
        let h = parse_head(b"HTTP/1.0 200 OK\r\nConnection: keep-alive\r\n\r\n").unwrap();
        assert!(!h.close);
        assert!(parse_head(b"SSH-2.0-OpenSSH\r\n\r\n").is_err());
    }
}
