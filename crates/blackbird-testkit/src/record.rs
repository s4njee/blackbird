//! Record real daemon responses as test fixtures for `rtorrent-rpc` (plan E1.5).
//!
//! Each request uses *every* field of its field enum, so decoding the recordings in
//! `crates/rtorrent-rpc/tests/recorded.rs` checks each field's declared kind against what
//! rtorrent actually returns.

use std::path::Path;

use anyhow::{Context, Result};
use rtorrent_rpc::cmd::{self, DownloadField, FileField, PeerField, TrackerField};
use rtorrent_rpc::{Call, Client, Protocol, Value, jsonrpc, xmlrpc};

fn encode(protocol: Protocol, call: &Call) -> Result<Vec<u8>> {
    Ok(match protocol {
        Protocol::Xml => xmlrpc::encode_call(&call.method, &call.params)?.into_bytes(),
        Protocol::Json => jsonrpc::encode_call(0, &call.method, &call.params)?,
    })
}

/// Record fixtures into `out`; returns the files written.
pub async fn record(client: &Client, out: &Path) -> Result<Vec<String>> {
    std::fs::create_dir_all(out)?;
    // Pick a started multi-file torrent so t/f rows are interesting.
    let rows = client
        .run(&cmd::d::multicall2(
            "main",
            &[
                DownloadField::Hash,
                DownloadField::IsMultiFile,
                DownloadField::State,
            ],
        ))
        .await?
        .into_array()
        .context("rows")?;
    let pick = |want_multi: bool| {
        rows.iter()
            .filter_map(|r| r.as_array())
            .find(|r| r[1].as_i64() == Some(want_multi as i64) && r[2].as_i64() == Some(1))
    };
    let hash = pick(true)
        .or_else(|| pick(false))
        .and_then(|r| r[0].as_str())
        .context("load fixtures first")?
        .to_owned();

    let unknown = "0000000000000000000000000000000000000000";
    let requests: Vec<(&str, Call)> = vec![
        ("client_version", cmd::system::client_version()),
        (
            "d_multicall2_all",
            cmd::d::multicall2("main", DownloadField::ALL),
        ),
        (
            "t_multicall_all",
            cmd::t::multicall(&hash, TrackerField::ALL),
        ),
        ("f_multicall_all", cmd::f::multicall(&hash, FileField::ALL)),
        ("p_multicall_all", cmd::p::multicall(&hash, PeerField::ALL)),
        (
            "fault_unknown_hash",
            cmd::d::get(unknown, DownloadField::Name),
        ),
        ("fault_no_method", Call::new("no.such.method", vec![])),
        ("dht_statistics", cmd::system::dht_statistics()),
    ];
    let mut written = Vec::new();
    for protocol in [Protocol::Xml, Protocol::Json] {
        let ext = match protocol {
            Protocol::Xml => "xml",
            Protocol::Json => "json",
        };
        for (name, call) in &requests {
            let body = client
                .round_trip(&encode(protocol, call)?, protocol.content_type())
                .await?;
            let file = format!("{name}.{ext}");
            std::fs::write(out.join(&file), body)?;
            written.push(file);
        }
        // A mixed multicall: success, bad target, unknown method.
        let mixed = [
            cmd::system::client_version(),
            cmd::d::get(unknown, DownloadField::Name),
            Call::new("no.such.method", vec![]),
        ];
        let body = match protocol {
            Protocol::Xml => {
                let list = mixed
                    .iter()
                    .map(|c| {
                        Value::Struct(vec![
                            ("methodName".into(), Value::from(c.method.as_str())),
                            ("params".into(), Value::Array(c.params.clone())),
                        ])
                    })
                    .collect();
                xmlrpc::encode_call("system.multicall", &[Value::Array(list)])?.into_bytes()
            }
            Protocol::Json => jsonrpc::encode_batch(
                mixed
                    .iter()
                    .map(|c| (c.method.as_str(), c.params.as_slice())),
            )?,
        };
        let resp = client.round_trip(&body, protocol.content_type()).await?;
        let file = format!("multicall_mixed.{ext}");
        std::fs::write(out.join(&file), resp)?;
        written.push(file);
    }
    Ok(written)
}
