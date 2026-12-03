use std::sync::Arc;
use std::time::Duration;

use async_lock::Semaphore;
use futures_lite::future;

use crate::tls::Fingerprint;
use crate::transport::{self, HttpTransport};
use crate::{Endpoint, Error, Result, Value, jsonrpc, xmlrpc};

/// Wire protocol spoken to rtorrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Xml,
    Json,
}

impl Protocol {
    pub fn content_type(self) -> &'static str {
        match self {
            Protocol::Xml => xmlrpc::CONTENT_TYPE,
            Protocol::Json => jsonrpc::CONTENT_TYPE,
        }
    }
}

/// One call inside a multicall.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: String,
    pub params: Vec<Value>,
}

impl Call {
    pub fn new(method: impl Into<String>, params: Vec<Value>) -> Self {
        Self {
            method: method.into(),
            params,
        }
    }

    fn has_binary(&self) -> bool {
        self.params.iter().any(contains_binary)
    }
}

fn contains_binary(v: &Value) -> bool {
    match v {
        Value::Base64(_) => true,
        Value::Array(items) => items.iter().any(contains_binary),
        Value::Struct(members) => members.iter().any(|(_, v)| contains_binary(v)),
        _ => false,
    }
}

/// Methods that walk many downloads and get the longer timeout.
fn is_bulk(method: &str) -> bool {
    method.ends_with("multicall") || method.ends_with("multicall2") || method == "view.filter_all"
}

/// Default limits (plan E1.1).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_MULTICALL_TIMEOUT: Duration = Duration::from_secs(30);
/// rtorrent serves RPC on its single main thread; more parallelism only queues there.
pub const DEFAULT_CONCURRENCY: usize = 2;

struct Shared {
    endpoint: Endpoint,
    limit: Semaphore,
    http: Option<HttpTransport>,
    ssh: Option<crate::ssh::SshTransport>,
}

/// An rtorrent client. Cheap to clone; clones share the connection limit and HTTP pool.
#[derive(Clone)]
pub struct Client {
    shared: Arc<Shared>,
    protocol: Protocol,
    timeout: Duration,
    multicall_timeout: Duration,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("endpoint", &self.shared.endpoint.to_string())
            .field("protocol", &self.protocol)
            .finish()
    }
}

pub struct ClientBuilder {
    endpoint: Endpoint,
    protocol: Protocol,
    timeout: Duration,
    multicall_timeout: Duration,
    concurrency: usize,
    basic_auth: Option<(String, String)>,
    pin: Option<Fingerprint>,
    ssh_identity: Option<String>,
}

impl ClientBuilder {
    pub fn protocol(mut self, p: Protocol) -> Self {
        self.protocol = p;
        self
    }

    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    pub fn multicall_timeout(mut self, t: Duration) -> Self {
        self.multicall_timeout = t;
        self
    }

    /// Maximum requests in flight (default 2).
    pub fn concurrency(mut self, n: usize) -> Self {
        self.concurrency = n.max(1);
        self
    }

    /// HTTP basic auth; ignored for SCGI endpoints.
    pub fn basic_auth(mut self, user: impl Into<String>, password: impl Into<String>) -> Self {
        self.basic_auth = Some((user.into(), password.into()));
        self
    }

    /// Trust exactly this certificate instead of the system roots (HTTPS only).
    pub fn pin_certificate(mut self, fp: Fingerprint) -> Self {
        self.pin = Some(fp);
        self
    }

    /// SCGI over SSH: use this agent key (a public key line, as `ssh-add -L` prints it).
    pub fn ssh_identity(mut self, public_key: impl Into<String>) -> Self {
        self.ssh_identity = Some(public_key.into());
        self
    }

    pub fn build(self) -> Client {
        let http = match &self.endpoint {
            Endpoint::Http(url) => Some(HttpTransport::new(url.clone(), self.basic_auth, self.pin)),
            _ => None,
        };
        let ssh = match &self.endpoint {
            Endpoint::Ssh(url) => Some(crate::ssh::SshTransport::new(
                url.clone(),
                self.ssh_identity.clone(),
            )),
            _ => None,
        };
        Client {
            shared: Arc::new(Shared {
                endpoint: self.endpoint,
                limit: Semaphore::new(self.concurrency),
                http,
                ssh,
            }),
            protocol: self.protocol,
            timeout: self.timeout,
            multicall_timeout: self.multicall_timeout,
        }
    }
}

impl Client {
    pub fn builder(endpoint: Endpoint) -> ClientBuilder {
        ClientBuilder {
            endpoint,
            protocol: Protocol::Xml,
            timeout: DEFAULT_TIMEOUT,
            multicall_timeout: DEFAULT_MULTICALL_TIMEOUT,
            concurrency: DEFAULT_CONCURRENCY,
            basic_auth: None,
            pin: None,
            ssh_identity: None,
        }
    }

    pub fn new(endpoint: Endpoint) -> Self {
        Self::builder(endpoint).build()
    }

    /// Same connection pool and limit, different protocol.
    pub fn with_protocol(mut self, protocol: Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// Same connection pool and limit, one timeout for single and bulk calls alike.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.multicall_timeout = timeout;
        self
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.shared.endpoint
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Call one method. For commands that take a target, pass it as the first param (`""`).
    /// Calls carrying binary data always use XML-RPC (JSON can't carry it).
    pub async fn call(&self, method: &str, params: Vec<Value>) -> Result<Value> {
        let protocol = if params.iter().any(contains_binary) {
            Protocol::Xml
        } else {
            self.protocol
        };
        self.call_with(protocol, method, &params, |p, body| match p {
            Protocol::Xml => xmlrpc::decode_response(body),
            Protocol::Json => jsonrpc::decode_response(body),
        })
        .await
    }

    /// Call one method and decode the raw response body with `decode` (e.g. a streaming
    /// row decoder), avoiding the generic [`Value`] tree.
    pub async fn call_with<T>(
        &self,
        protocol: Protocol,
        method: &str,
        params: &[Value],
        decode: impl FnOnce(Protocol, &[u8]) -> Result<T>,
    ) -> Result<T> {
        let body = match protocol {
            Protocol::Xml => xmlrpc::encode_call(method, params)?.into_bytes(),
            Protocol::Json => jsonrpc::encode_call(0, method, params)?,
        };
        let timeout = if is_bulk(method) {
            self.multicall_timeout
        } else {
            self.timeout
        };
        let resp = self
            .round_trip_timeout(&body, protocol.content_type(), timeout)
            .await?;
        decode(protocol, &resp)
    }

    /// Several calls in one round trip: `system.multicall` over XML-RPC, a batch over JSON-RPC.
    /// The outer `Result` fails for transport errors; each inner one for that call's fault.
    pub async fn multicall(&self, calls: &[Call]) -> Result<Vec<Result<Value>>> {
        if calls.is_empty() {
            return Ok(Vec::new());
        }
        let protocol = if calls.iter().any(Call::has_binary) {
            Protocol::Xml
        } else {
            self.protocol
        };
        match protocol {
            Protocol::Xml => {
                let list = calls
                    .iter()
                    .map(|c| {
                        // rtorrent requires methodName to be the first member.
                        Value::Struct(vec![
                            ("methodName".into(), Value::String(c.method.clone())),
                            ("params".into(), Value::Array(c.params.clone())),
                        ])
                    })
                    .collect();
                let results = self
                    .clone()
                    .with_protocol(Protocol::Xml)
                    .call("system.multicall", vec![Value::Array(list)])
                    .await?;
                let results = results
                    .into_array()
                    .ok_or_else(|| Error::decode("system.multicall did not return an array"))?;
                if results.len() != calls.len() {
                    return Err(Error::decode(format!(
                        "system.multicall returned {} results for {} calls",
                        results.len(),
                        calls.len()
                    )));
                }
                Ok(results.into_iter().map(xmlrpc::multicall_item).collect())
            }
            Protocol::Json => {
                let body = jsonrpc::encode_batch(
                    calls
                        .iter()
                        .map(|c| (c.method.as_str(), c.params.as_slice())),
                )?;
                let resp = self
                    .round_trip_timeout(&body, jsonrpc::CONTENT_TYPE, self.multicall_timeout)
                    .await?;
                jsonrpc::decode_batch(&resp, calls.len())
            }
        }
    }

    /// Ask the daemon whether it speaks JSON-RPC (rtorrent 0.15.2+). XML-RPC is the fallback.
    pub async fn detect_protocol(&self) -> Result<Protocol> {
        let json = self.clone().with_protocol(Protocol::Json);
        let protocol = match json.call("system.client_version", vec![]).await {
            Ok(_) => Protocol::Json,
            Err(Error::Decode(_) | Error::Fault { .. } | Error::Status(_) | Error::Http(_)) => {
                self.clone()
                    .with_protocol(Protocol::Xml)
                    .call("system.client_version", vec![])
                    .await?;
                Protocol::Xml
            }
            Err(e) => return Err(e),
        };
        tracing::info!(endpoint = %self.endpoint(), ?protocol, "negotiated RPC protocol");
        Ok(protocol)
    }

    /// Send one request body and return the response body (single-call timeout).
    pub async fn round_trip(&self, body: &[u8], content_type: &str) -> Result<Vec<u8>> {
        self.round_trip_timeout(body, content_type, self.timeout)
            .await
    }

    async fn round_trip_timeout(
        &self,
        body: &[u8],
        content_type: &str,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        // SSH: the tunnel opens (or reopens) before the request's own timeout starts.
        let tunnel = match &self.shared.ssh {
            Some(ssh) => Some(Endpoint::Unix(ssh.local().await?)),
            None => None,
        };
        let exchange = async {
            let _permit = self.shared.limit.acquire().await;
            match (&self.shared.http, &tunnel) {
                (Some(http), _) => http.post(body, content_type).await,
                (None, Some(local)) => transport::scgi_round_trip(local, body, content_type).await,
                (None, None) => {
                    transport::scgi_round_trip(&self.shared.endpoint, body, content_type).await
                }
            }
        };
        let r = future::or(exchange, async {
            async_io::Timer::after(timeout).await;
            Err(Error::Timeout(timeout))
        })
        .await;
        match (r, &self.shared.ssh) {
            (Err(e), Some(ssh)) => Err(ssh.explain(e).await),
            (r, _) => r,
        }
    }
}
