#![no_main]
//! The XML-RPC tree decoder must never panic, and anything it decodes must re-encode and
//! decode to the same value.
use libfuzzer_sys::fuzz_target;
use rtorrent_rpc::xmlrpc;

fuzz_target!(|data: &[u8]| {
    if let Ok(v) = xmlrpc::decode_response(data)
        && let Ok(xml) = xmlrpc::encode_response(&v)
    {
        assert_eq!(xmlrpc::decode_response(xml.as_bytes()).unwrap(), v);
    }
    let _ = xmlrpc::decode_call(data);
});
