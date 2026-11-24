#![no_main]
//! HTTP response heads and chunked bodies from a possibly hostile server.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    rtorrent_rpc::transport::fuzz_http_response(data);
});
