use std::io;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
    #[error("request timed out after {0:?}")]
    Timeout(std::time::Duration),
    #[error("invalid endpoint {0:?}: {1}")]
    Endpoint(String, &'static str),
    #[error("malformed SCGI response: {0}")]
    Scgi(String),
    #[error("HTTP status {0} from rtorrent")]
    Status(u16),
    #[error("malformed HTTP response: {0}")]
    Http(String),
    #[error("TLS: {0}")]
    Tls(String),
    #[error("malformed RPC payload: {0}")]
    Decode(String),
    #[error("cannot encode value: {0}")]
    Encode(&'static str),
    #[error("rtorrent fault {code}: {message}")]
    Fault { code: i64, message: String },
    /// SCGI over SSH: ssh couldn't connect or forward (E25.2).
    #[error("{0}")]
    Ssh(#[from] crate::ssh::SshError),
}

impl Error {
    pub(crate) fn decode(msg: impl Into<String>) -> Self {
        Error::Decode(msg.into())
    }
}
