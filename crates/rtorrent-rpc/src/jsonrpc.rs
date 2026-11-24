//! JSON-RPC 2.0 codec as implemented by rtorrent 0.15.2+.
//!
//! Differences from plain JSON-RPC that matter to us:
//! - params must be a positional array; for commands that take a target the first element
//!   is the target string (`""` for none).
//! - floats are rejected, and binary data can't be sent because rtorrent parses the body as
//!   UTF-8 JSON. Use XML-RPC (`<base64>`) for `load.raw*`.
//! - batches (a JSON array of requests) are supported and replace `system.multicall`.

use serde_json::{Map, Number, Value as Json, json};

use crate::{Error, Result, Value};

pub const CONTENT_TYPE: &str = "application/json";

pub fn to_json(v: &Value) -> Result<Json> {
    Ok(match v {
        Value::Int(i) => Json::Number((*i).into()),
        Value::Bool(b) => Json::Bool(*b),
        Value::Double(d) => {
            Json::Number(Number::from_f64(*d).ok_or(Error::Encode("non-finite double"))?)
        }
        Value::String(s) => Json::String(s.clone()),
        Value::Base64(_) => return Err(Error::Encode("binary data cannot be sent over JSON-RPC")),
        Value::Array(items) => Json::Array(items.iter().map(to_json).collect::<Result<_>>()?),
        Value::Struct(members) => {
            let mut map = Map::with_capacity(members.len());
            for (k, v) in members {
                map.insert(k.clone(), to_json(v)?);
            }
            Json::Object(map)
        }
    })
}

pub fn from_json(j: Json) -> Value {
    match j {
        // rtorrent never sends null; mirror its default object value (0) if a peer does.
        Json::Null => Value::Int(0),
        Json::Bool(b) => Value::Bool(b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Double(n.as_f64().unwrap_or(0.0)),
        },
        Json::String(s) => Value::String(s),
        Json::Array(items) => Value::Array(items.into_iter().map(from_json).collect()),
        Json::Object(map) => {
            Value::Struct(map.into_iter().map(|(k, v)| (k, from_json(v))).collect())
        }
    }
}

fn request(id: u64, method: &str, params: &[Value]) -> Result<Json> {
    let params: Vec<Json> = params.iter().map(to_json).collect::<Result<_>>()?;
    Ok(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
}

pub fn encode_call(id: u64, method: &str, params: &[Value]) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&request(id, method, params)?).expect("json values always serialize"))
}

/// Encode a batch; request ids are the indices into `calls`.
pub fn encode_batch<'a>(
    calls: impl IntoIterator<Item = (&'a str, &'a [Value])>,
) -> Result<Vec<u8>> {
    let batch: Vec<Json> = calls
        .into_iter()
        .enumerate()
        .map(|(i, (m, p))| request(i as u64, m, p))
        .collect::<Result<_>>()?;
    Ok(serde_json::to_vec(&batch).expect("json values always serialize"))
}

fn response_result(mut obj: Json) -> Result<Value> {
    if let Some(err) = obj.get_mut("error").filter(|e| !e.is_null()) {
        return Err(Error::Fault {
            code: err.get("code").and_then(Json::as_i64).unwrap_or(0),
            message: err
                .get("message")
                .and_then(Json::as_str)
                .unwrap_or("unknown error")
                .to_owned(),
        });
    }
    match obj.get_mut("result") {
        Some(r) => Ok(from_json(r.take())),
        None => Err(Error::decode("response has neither result nor error")),
    }
}

pub fn decode_response(body: &[u8]) -> Result<Value> {
    let obj: Json =
        serde_json::from_slice(body).map_err(|e| Error::decode(format!("json: {e}")))?;
    response_result(obj)
}

/// Decode a batch response into per-call results, ordered by request id (`0..len`).
pub fn decode_batch(body: &[u8], len: usize) -> Result<Vec<Result<Value>>> {
    let parsed: Json =
        serde_json::from_slice(body).map_err(|e| Error::decode(format!("json: {e}")))?;
    let items = match parsed {
        Json::Array(items) => items,
        // A whole-batch failure comes back as a single error object.
        obj @ Json::Object(_) => return response_result(obj).map(|_| Vec::new()),
        _ => return Err(Error::decode("batch response is not an array")),
    };
    let mut out: Vec<Option<Result<Value>>> = (0..len).map(|_| None).collect();
    for item in items {
        let id = item
            .get("id")
            .and_then(Json::as_u64)
            .filter(|&id| (id as usize) < len)
            .ok_or_else(|| Error::decode("batch response item has a missing or unknown id"))?;
        out[id as usize] = Some(response_result(item));
    }
    out.into_iter()
        .enumerate()
        .map(|(i, r)| r.ok_or_else(|| Error::decode(format!("no response for batch item {i}"))))
        .collect()
}

// ---------------------------------------------------------------- server side (mock)

/// One decoded request. `id: None` marks a notification (no response expected).
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: Option<Json>,
    pub method: String,
    pub params: Vec<Value>,
}

/// Decode a request body: a single request object or a batch array.
pub fn decode_requests(body: &[u8]) -> std::result::Result<(Vec<Request>, bool), Json> {
    let parsed: Json = serde_json::from_slice(body)
        .map_err(|e| error_object(Json::Null, -32700, &e.to_string()))?;
    let (items, is_batch) = match parsed {
        Json::Array(items) if items.is_empty() => {
            return Err(error_object(
                Json::Null,
                -32600,
                "invalid request: empty batch",
            ));
        }
        Json::Array(items) => (items, true),
        obj => (vec![obj], false),
    };
    let reqs = items
        .into_iter()
        .map(|mut item| {
            let id = item.get_mut("id").map(Json::take);
            let method = item
                .get("method")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let params = match item.get_mut("params").map(Json::take) {
                Some(Json::Array(p)) => p.into_iter().map(from_json).collect(),
                _ => Vec::new(),
            };
            Request { id, method, params }
        })
        .collect();
    Ok((reqs, is_batch))
}

pub fn result_object(id: Json, result: &Value) -> Json {
    match to_json(result) {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => error_object(id, -32000, &e.to_string()),
    }
}

pub fn error_object(id: Json, code: i64, message: &str) -> Json {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_round_trip() {
        let v = Value::Array(vec![
            Value::Int(-1),
            Value::from("x"),
            Value::Struct(vec![("a".into(), Value::Int(1))]),
        ]);
        assert_eq!(from_json(to_json(&v).unwrap()), v);
        assert!(to_json(&Value::base64(vec![1])).is_err());
    }

    #[test]
    fn batch_results_are_reordered_by_id() {
        let body = br#"[{"jsonrpc":"2.0","id":1,"result":"b"},
                        {"jsonrpc":"2.0","id":0,"error":{"code":-32601,"message":"method not found: x"}}]"#;
        let out = decode_batch(body, 2).unwrap();
        assert!(matches!(&out[0], Err(Error::Fault { code: -32601, .. })));
        assert_eq!(out[1].as_ref().unwrap(), &Value::from("b"));
    }

    #[test]
    fn missing_batch_item_is_an_error() {
        let body = br#"[{"jsonrpc":"2.0","id":0,"result":1}]"#;
        assert!(decode_batch(body, 2).is_err());
    }

    #[test]
    fn request_decoding() {
        let body = encode_batch([
            ("system.client_version", &[][..]),
            ("d.name", &[Value::from("ABC")][..]),
        ])
        .unwrap();
        let (reqs, batch) = decode_requests(&body).unwrap();
        assert!(batch);
        assert_eq!(reqs[1].method, "d.name");
        assert_eq!(reqs[1].params, vec![Value::from("ABC")]);
        assert_eq!(reqs[1].id, Some(json!(1)));
    }
}
