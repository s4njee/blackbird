#![no_main]
use libfuzzer_sys::fuzz_target;
use rtorrent_rpc::jsonrpc;

fuzz_target!(|data: &[u8]| {
    let _ = jsonrpc::decode_response(data);
    let _ = jsonrpc::decode_batch(data, 3);
    let _ = jsonrpc::decode_requests(data);
});
