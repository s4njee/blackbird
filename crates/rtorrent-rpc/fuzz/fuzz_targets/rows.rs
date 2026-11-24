#![no_main]
//! The streaming row decoders must never panic, and must agree with the tree decoder on
//! inputs both accept.
use libfuzzer_sys::fuzz_target;
use rtorrent_rpc::rows::{self, OwnedCell, Table};
use rtorrent_rpc::{Value, xmlrpc};

fuzz_target!(|data: &[u8]| {
    let mut t = Table::default();
    if rows::decode_xml(data, &mut t).is_ok()
        && let Ok(Value::Array(tree)) = xmlrpc::decode_response(data)
    {
        let flat: Vec<OwnedCell> = tree
            .into_iter()
            .flat_map(|r| r.into_array().unwrap_or_default())
            .map(|c| match c {
                Value::Int(i) => OwnedCell::Int(i),
                Value::Bool(b) => OwnedCell::Int(b as i64),
                Value::String(s) => OwnedCell::Str(s),
                other => panic!("streaming accepted a {other:?} cell"),
            })
            .collect();
        assert_eq!(flat, t.cells);
    }
    let _ = rows::decode_json(data, &mut Table::default());
});
